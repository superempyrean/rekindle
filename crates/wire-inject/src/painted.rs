//! The colours the guest's `transition_style` worklets paint from the
//! motion engine's values.
//!
//! A channel of kind 2 ([`Worklet::painted_colors`]) paints its view's
//! colour each frame from four values, alpha, red, green and blue, whatever
//! the view's cell holds, so the recolour of the cell never shows. The
//! guest's App Theme screen draws its texts this way, to ease them from one
//! theme's colours to the next. [`Painted`] keeps the value the guest last
//! gave each id. In the guest's ops that set or animate one of the four, it
//! writes the recoloured colour's part instead, and when the recolours
//! change it sets each colour again.

use std::collections::BTreeMap;

use rekindle_wire::motion::op::{Anim, Field, Op, Program, code};
use rekindle_wire::motion::worklet::Worklet;
use rekindle_wire::{NodeId, PropId};

/// The painted colours and the guest's values for them.
#[derive(Debug, Default)]
pub(crate) struct Painted {
    /// Each colour by its four value ids, with its view and the cell its
    /// channel paints.
    colors: BTreeMap<[u32; 4], (NodeId, PropId)>,
    /// The colour each value id is a part of.
    part_of: BTreeMap<u32, [u32; 4]>,
    /// The value the guest last set each of those ids to, or animated it
    /// towards.
    own: BTreeMap<u32, f32>,
    /// The colour each was last shown as, `0xAARRGGBB`, when that isn't the
    /// guest's own.
    shown: BTreeMap<[u32; 4], u32>,
}

impl Painted {
    /// Read `node`'s `worklet` cell, which replaces what its last one
    /// painted. `None` takes the node's colours out.
    pub(crate) fn watch(&mut self, node: NodeId, worklet: Option<&Worklet>) {
        let gone: Vec<[u32; 4]> = self
            .colors
            .iter()
            .filter(|(_, (n, _))| *n == node)
            .map(|(ids, _)| *ids)
            .collect();
        for ids in gone {
            self.forget(ids);
        }
        for (channel, ids) in worklet.map(Worklet::painted_colors).unwrap_or_default() {
            let Some(prop) = channel.prop() else {
                continue;
            };
            if ids.iter().any(|id| self.part_of.contains_key(id)) {
                continue;
            }
            self.colors.insert(ids, (node, prop));
            for id in ids {
                self.part_of.insert(id, ids);
            }
        }
    }

    fn forget(&mut self, ids: [u32; 4]) {
        self.colors.remove(&ids);
        self.shown.remove(&ids);
        for id in ids {
            self.part_of.remove(&id);
        }
    }

    /// The guest's motion op words with `paint` applied to the colours they
    /// set, `None` when they are unchanged. `paint` gives the colour a
    /// node's cell shows for the guest's `0xAARRGGBB`.
    pub(crate) fn rewrite(
        &mut self,
        words: &[u32],
        paint: impl Fn(NodeId, PropId, u32) -> u32,
    ) -> Option<Vec<u32>> {
        let mut program = Program::decode(words);
        // The guest's values first, so a colour whose four parts move in
        // one turn is read whole.
        let mut touched = Vec::new();
        for op in &program.ops {
            if op.opcode == code::DROP {
                if let Some(id) = op.word(0) {
                    self.own.remove(&id);
                    if let Some(ids) = self.part_of.get(&id).copied() {
                        self.forget(ids);
                    }
                }
                continue;
            }
            let Some((id, to)) = target(op) else {
                continue;
            };
            self.own.insert(id, to);
            if let Some(ids) = self.part_of.get(&id) {
                touched.push(*ids);
            }
        }
        if touched.is_empty() {
            return None;
        }
        let mut changed = false;
        for ids in touched {
            let (Some(own), Some(&(node, prop))) = (self.own_color(ids), self.colors.get(&ids))
            else {
                continue;
            };
            let to = paint(node, prop, own);
            if to == own {
                self.shown.remove(&ids);
                continue;
            }
            self.shown.insert(ids, to);
            for op in &mut program.ops {
                if let Some(id) = target(op).map(|(id, _)| id)
                    && let Some(i) = ids.iter().position(|x| *x == id)
                {
                    set_target(op, part(to, i));
                    changed = true;
                }
            }
        }
        changed.then(|| program.to_words())
    }

    /// The ops that show each colour as `paint` gives it now, for the
    /// colours shown otherwise. `live` says whether a view is in the host's
    /// tree.
    pub(crate) fn again(
        &mut self,
        paint: impl Fn(NodeId, PropId, u32) -> u32,
        live: impl Fn(NodeId) -> bool,
    ) -> Vec<u32> {
        let mut words = Vec::new();
        let colors: Vec<_> = self.colors.iter().map(|(k, v)| (*k, *v)).collect();
        for (ids, (node, prop)) in colors {
            let Some(own) = self.own_color(ids).filter(|_| live(node)) else {
                continue;
            };
            let to = paint(node, prop, own);
            let shown = self.shown.get(&ids).copied().unwrap_or(own);
            if to == shown {
                continue;
            }
            if to == own {
                self.shown.remove(&ids);
            } else {
                self.shown.insert(ids, to);
            }
            for (i, id) in ids.into_iter().enumerate() {
                words.extend([code::SET, id, part(to, i).to_bits()]);
            }
        }
        words
    }

    /// The guest's colour for `ids`, once it has given all four values.
    fn own_color(&self, ids: [u32; 4]) -> Option<u32> {
        ids.iter().try_fold(0, |argb, id| {
            let v = self.own.get(id)?;
            Some(argb << 8 | v.round().clamp(0.0, 255.0) as u32)
        })
    }
}

/// Part `i` of `argb`, alpha first.
fn part(argb: u32, i: usize) -> f32 {
    (argb >> (24 - 8 * i) & 0xff) as f32
}

/// The value id an op sets or animates, and the value it ends at.
fn target(op: &Op) -> Option<(u32, f32)> {
    let id = op.word(0)?;
    match op.opcode {
        code::SET | code::INIT => Some((id, f32::from_bits(op.word(1)?))),
        code::ANIMATE => Some((id, end(op.anim()?)?)),
        _ => None,
    }
}

/// The value `anim` ends at, if it moves to one.
fn end(anim: &Anim) -> Option<f32> {
    match anim {
        Anim::Timing { to, .. } | Anim::Spring { to, .. } => Some(*to),
        Anim::Delay { then: a, .. } | Anim::Exempt(a) => end(a),
        Anim::Sequence(items) => end(items.last()?),
        Anim::Decay { .. } | Anim::Repeat { .. } => None,
    }
}

/// Make the op [`target`] reads end at `to`.
fn set_target(op: &mut Op, to: f32) {
    match op.opcode {
        code::SET | code::INIT => op.fields[1] = Field::Word(to.to_bits()),
        code::ANIMATE => {
            if let Some(Field::Anim(a)) = op.fields.get_mut(2) {
                set_end(a, to);
            }
        }
        _ => {}
    }
}

fn set_end(anim: &mut Anim, value: f32) {
    match anim {
        Anim::Timing { to, .. } | Anim::Spring { to, .. } => *to = value,
        Anim::Delay { then: a, .. } | Anim::Exempt(a) => set_end(a, value),
        Anim::Sequence(items) => {
            if let Some(a) = items.last_mut() {
                set_end(a, value);
            }
        }
        Anim::Decay { .. } | Anim::Repeat { .. } => {}
    }
}
