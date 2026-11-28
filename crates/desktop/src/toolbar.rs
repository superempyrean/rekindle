//! The channel header's icon button, which rekindle builds plugins'
//! `channel.toolbar` buttons with.
//!
//! The member list button loads its id, `tb-members`, and right after it
//! calls the header's button builder:
//!
//! ```text
//! lea  rdx, "tb-members"        ; id
//! push 0Ah / pop r8             ; its length
//! mov  r9d, esi                 ; the icon's index in the client's icon table
//! call new(out, id, len, icon, &tooltip, selected, flag, cx)
//! ```
//!
//! The tooltip is a `SharedString` the builder moves out of, and `cx` the
//! `&mut App`. Of the calls that follow, the first that stores an `Rc` and
//! its vtable is `on_click`, which gives the handler's field and, from its
//! return copy, the button's size. The function's last call before it
//! returns is `Div::child`, which puts the button in the header's row. The
//! function itself takes the row and returns it with the button in it,
//! the last of the client's.

use anyhow::{Context, Result, bail};
use iced_x86::{Mnemonic, OpKind, Register};
use serde::Serialize;

use crate::components::{calls, code_at, function_code, only_load, rc_field, return_size};
use crate::image::Image;

const MEMBERS: &[u8] = b"tb-members";

/// The header's icon button.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolbarButton {
    /// `new(out, id: *const u8, id_len, icon: u16, tooltip: *const
    /// SharedString, selected: bool, flag: bool, cx: *mut App) -> out`. The
    /// id is a `&'static str`.
    pub new: u64,
    pub size: usize,
    /// `Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>`.
    pub on_click: usize,
    /// `Div::child::<ToolbarButton>(out, div, button) -> out`.
    pub child: u64,
    /// The function that adds the member list button to the header's row:
    /// `(out: *mut Div, row: *mut Div, env) -> out`.
    pub row: u64,
    /// The icon the member list button passes, for a check against the
    /// icon table.
    pub members_icon: u16,
}

pub fn resolve(image: &Image<'_>) -> Result<ToolbarButton> {
    let lea = only_load(image, MEMBERS)?;
    let (start, end) = image
        .function(lea)
        .context("the member list button's id is loaded outside a function")?;
    let whole = code_at(image, start, end - start)?;
    let from = whole
        .iter()
        .position(|i| i.ip() == lea)
        .context("the id's load isn't on an instruction")?;
    let body = &whole[from..];
    // The calls up to the first return: the code after it is the
    // function's other branches.
    let ret = body
        .iter()
        .position(|i| i.mnemonic() == Mnemonic::Ret)
        .context("no return after the member list button")?;
    let row = calls(&body[..ret]);
    let &(new_site, new) = row
        .first()
        .context("no call after the member list button's id")?;
    let before = whole
        .iter()
        .position(|i| i.ip() == new_site)
        .context("the builder's call isn't on an instruction")?;
    let before = &whole[..before];
    let members_icon = before
        .iter()
        .rev()
        .find(|i| {
            i.mnemonic() == Mnemonic::Mov
                && i.op0_kind() == OpKind::Register
                && matches!(i.op0_register(), Register::R9D | Register::R9W)
        })
        .context("no icon in r9 before the builder")?;
    let members_icon = match members_icon.op1_kind() {
        OpKind::Immediate16 => members_icon.immediate16(),
        OpKind::Immediate32 => u16::try_from(members_icon.immediate32())?,
        // `mov r9d, esi`: the icon is chosen before, as one of two
        // immediates moved into `si`/`esi`.
        OpKind::Register => {
            let reg = members_icon.op1_register();
            before
                .iter()
                .filter(|i| {
                    i.mnemonic() == Mnemonic::Mov
                        && i.op0_kind() == OpKind::Register
                        && i.op0_register().full_register() == reg.full_register()
                        && matches!(i.op1_kind(), OpKind::Immediate16 | OpKind::Immediate32)
                })
                .last()
                .map(|i| match i.op1_kind() {
                    OpKind::Immediate16 => i.immediate16(),
                    _ => i.immediate32() as u16,
                })
                .context("no immediate icon before the builder")?
        }
        _ => bail!("the member list button's icon isn't an immediate"),
    };
    let mut on_click = None;
    for &(_, target) in &row[1..] {
        let code = function_code(image, target, 0x400)?;
        if let Some(at) = rc_field(&code) {
            on_click = Some((at, return_size(&code)));
            break;
        }
    }
    let (on_click, size) = on_click.context("no on_click after the header's button")?;
    let size = size.context("the header button's on_click returns no copy")?;
    let &(_, child) = row.last().context("no call puts the button in the row")?;
    if child == new || on_click + 16 > size {
        bail!(
            "the header button's calls don't fit: child {child:#x}, on_click +{on_click:#x} of {size:#x}"
        );
    }
    Ok(ToolbarButton {
        new,
        size,
        on_click,
        child,
        row: start,
        members_icon,
    })
}
