//! Recover `StyleRefinement`'s field offsets from the build's own
//! `Debug::fmt`.
//!
//! The client prints a style with a derived `Debug` impl. Each field is
//! emitted as a `lea` to its name, a `mov` of the name length, a `lea` to the
//! field inside `self`, and a call to `DebugStruct::field`. That shape is
//! stable across builds, so the offsets are read out of the code instead of
//! being carried as constants:
//!
//! ```text
//! lea r9,  [rsi + 0x150]       ; &self.background
//! lea rax, [rip + vtable]      ; &dyn Debug for Option<Fill>
//! mov [rsp + 0x20], rax
//! lea rdx, [rip + "background"]
//! mov r8d, 10                  ; the name's length
//! call DebugStruct::field
//! ```
//!
//! A field at `self`'s current address is passed as `mov r9, rsi` instead:
//! the first field (`text`, at offset 0), or one the code reached with
//! `add rsi, 0x18` first, as `EdgesRefinement::fmt` does for `left`.
//!
//! The code is read with [`crate::flow`], which names each argument by
//! where it came from, so the same scan reads the Linux and macOS builds:
//! there the name is in `rsi` and the field in `rcx` (System V), or in `x1`
//! and `x3` (AArch64).
//!
//! Nested structs (`text`, `padding`, `gap`, ...) have their own derived
//! `Debug::fmt`, reached through the field's `&dyn Debug` vtable at `+0x18`.
//! The macOS builds pass that `fmt` itself in the vtable's place.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};
use iced_x86::{Decoder, DecoderOptions, OpKind, Register};

use crate::flow::Flow;
use crate::image::Image;

/// A style field's byte offset, keyed by the name its `Debug::fmt` prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StyleOffsets {
    pub fields: BTreeMap<String, usize>,
    /// The size the fields imply, aligned to 8.
    pub size: usize,
}

impl StyleOffsets {
    pub fn get(&self, name: &str) -> Result<usize> {
        self.fields
            .get(name)
            .copied()
            .with_context(|| format!("the build's StyleRefinement Debug has no {name:?}"))
    }

    pub fn has(&self, name: &str) -> bool {
        self.fields.contains_key(name)
    }
}

/// The fields the native writer needs. A build that loses one is a build the
/// backend refuses rather than guessing.
pub const REQUIRED: &[&str] = &[
    "background",
    "border_color",
    "border_widths",
    "corner_radii",
    "padding",
    "gap",
    "size",
    "min_size",
    "inset",
    "opacity",
    "flex_shrink",
    "overflow",
    "position",
    "display",
    "align_items",
    "justify_content",
];

/// Fields whose value is itself a struct with a derived `Debug`.
const NESTED: &[&str] = &[
    "text",
    "padding",
    "border_widths",
    "corner_radii",
    "inset",
    "gap",
    "size",
    "min_size",
    "max_size",
    "margin",
];

/// The widest value the runtime may write into a field, by name. Used only to
/// bound the struct size; an unknown field is assumed to be one word.
fn width(name: &str) -> usize {
    match name {
        "background" => 72,                  // Option<Fill>
        "border_color" | "text.color" => 20, // Option<Hsla>
        "text.font_family" => 24,            // SharedString
        "border_widths" | "corner_radii" | "padding" | "inset" | "margin" => 32,
        "gap" | "size" | "min_size" | "max_size" => 16,
        // One-byte enums and bools, and the two-byte Point<Overflow>.
        "display"
        | "visibility"
        | "position"
        | "flex_wrap"
        | "flex_direction"
        | "align_items"
        | "align_self"
        | "align_content"
        | "justify_content"
        | "mouse_cursor"
        | "border_style"
        | "allow_concurrent_scroll"
        | "restrict_scroll_to_axis" => 1,
        "overflow" => 2,
        _ => 8,
    }
}

/// Decode the offsets from the image's own `StyleRefinement` Debug impl.
pub fn decode(image: &Image<'_>) -> Result<StyleOffsets> {
    let users = image.str_users(b"StyleRefinement");
    if users.is_empty() {
        bail!("no function passes the string \"StyleRefinement\"");
    }
    let mut found = Vec::new();
    for start in users {
        let fields = scan(image, start, 1);
        if std::env::var_os("REKINDLE_DEBUG_RESOLVE").is_some() {
            eprintln!(
                "debug: StyleRefinement in {start:#x}: {} field(s) {:?}",
                fields.len(),
                fields.keys().collect::<Vec<_>>()
            );
        }
        if fields.contains_key("background")
            && fields.contains_key("padding")
            && fields.contains_key("gap")
        {
            found.push(fields);
        }
    }
    let fields = match found.as_slice() {
        [one] => one.clone(),
        [] => bail!("no function with a StyleRefinement-shaped Debug::fmt"),
        many => bail!(
            "{} functions look like StyleRefinement::fmt; refusing to guess",
            many.len()
        ),
    };
    let mut all = fields;
    let mut nested: Vec<(String, usize)> = Vec::new();
    for key in NESTED {
        // The scan keeps the vtable separately under a hidden key.
        if let Some(vtable) = all.remove(&format!("@{key}")) {
            nested.push(((*key).to_string(), vtable));
        }
    }
    for (key, vtable) in nested {
        // The field's `&dyn Debug` vtable, whose `fmt` is at `+0x18`, or,
        // where the compiler specialized `field` for one type, that `fmt`
        // itself.
        let vtable = vtable as u64;
        let fmt = if image.is_code(vtable) {
            Some(vtable)
        } else {
            image.qword(vtable + 0x18)
        };
        let Some(fmt) = fmt else {
            continue;
        };
        let Some((start, _)) = image.function(fmt) else {
            continue;
        };
        let base = all.get(&key).copied().unwrap_or(0);
        let inner = scan(image, start, 0);
        for (name, offset) in inner {
            if name.starts_with('@') {
                continue;
            }
            all.entry(format!("{key}.{name}")).or_insert(base + offset);
        }
    }
    if let Some(vtable) = all.get("@box_shadow").copied()
        && let Some((none, stride)) = box_shadow_encoding(image, vtable as u64)
    {
        all.insert("box_shadow.none".into(), none as usize);
        all.insert("box_shadow.stride".into(), stride);
    }
    all.retain(|k, _| !k.starts_with('@'));
    for required in REQUIRED {
        if !all.contains_key(*required) {
            bail!("StyleRefinement::fmt is missing {required:?}");
        }
    }
    let max = all
        .iter()
        .filter(|(name, _)| !name.starts_with("box_shadow."))
        .map(|(name, &offset)| offset.saturating_add(width(name)))
        .max()
        .unwrap_or(0);
    Ok(StyleOffsets {
        fields: all,
        size: max.next_multiple_of(8),
    })
}

/// How `box_shadow`, an `Option<Vec<BoxShadow>>`, is stored, from its
/// `Debug::fmt`: the first word's value for `None` (`cmp qword ptr [rcx],
/// imm`), and the size of a `BoxShadow`, the stride of the `Vec`'s
/// `Debug` loop (`add r64, imm`) that the `Some` arm's vtable leads to.
fn box_shadow_encoding(image: &Image<'_>, vtable: u64) -> Option<(u64, usize)> {
    let fmt = image.qword(vtable + 0x18)?;
    let code = image.read(fmt, 0x60)?;
    let mut d = Decoder::with_ip(64, code, fmt, DecoderOptions::NONE);
    let mut none = None;
    let mut inner = None;
    for _ in 0..24 {
        let i = d.decode();
        if none.is_none()
            && i.mnemonic() == iced_x86::Mnemonic::Cmp
            && i.op0_kind() == OpKind::Memory
            && i.memory_base() == Register::RCX
            && i.memory_displacement64() == 0
            && matches!(
                i.op1_kind(),
                OpKind::Immediate8to64 | OpKind::Immediate32to64
            )
        {
            none = Some(i.immediate(1));
        }
        if inner.is_none()
            && i.mnemonic() == iced_x86::Mnemonic::Lea
            && i.memory_base() == Register::RIP
            && i.op0_register() == Register::RCX
        {
            inner = Some(i.ip_rel_memory_address());
        }
    }
    let inner_fmt = image.qword(inner? + 0x18)?;
    let code = image.read(inner_fmt, 0x80)?;
    let mut d = Decoder::with_ip(64, code, inner_fmt, DecoderOptions::NONE);
    let mut stride = None;
    for _ in 0..40 {
        let i = d.decode();
        if i.mnemonic() == iced_x86::Mnemonic::Add
            && i.op0_kind() == OpKind::Register
            && matches!(
                i.op1_kind(),
                OpKind::Immediate8to64 | OpKind::Immediate32to64
            )
            && (8..=256).contains(&i.immediate(1))
        {
            stride = Some(i.immediate(1) as usize);
            break;
        }
    }
    Some((none?, stride?))
}

/// Scan one `Debug::fmt` for `name -> offset` and `@name -> vtable`.
fn scan(image: &Image<'_>, start: u64, depth: u8) -> BTreeMap<String, usize> {
    let Some(flow) = image.flow(start) else {
        return BTreeMap::new();
    };
    scan_flow(&flow, depth, |va, len| image.read(va, len))
}

/// [`scan`] over `flow`, reading field names with `read`. Each field is a
/// call of `DebugStruct::field(&mut builder, name, len, &self.field,
/// vtable)`: the name an address the code formed, its length a constant,
/// the field `self` plus the field's offset, where `self` is the
/// function's first argument or, when the function is the `Debug` of a
/// reference with `T`'s inlined, what that argument points to.
fn scan_flow<'a>(
    flow: &Flow,
    depth: u8,
    read: impl Fn(u64, usize) -> Option<&'a [u8]>,
) -> BTreeMap<String, usize> {
    let mut out = BTreeMap::new();
    for call in &flow.calls {
        let (Some(name_va), Some(name_len)) = (call.arg(1).addr(), call.arg(2).imm()) else {
            continue;
        };
        let Some(offset) = flow.arg_offset(call.arg(3), 0) else {
            continue;
        };
        let (Ok(offset), Ok(name_len)) = (usize::try_from(offset), usize::try_from(name_len))
        else {
            continue;
        };
        if !(1..=64).contains(&name_len) {
            continue;
        }
        let Some(text) = read(name_va, name_len).and_then(|t| std::str::from_utf8(t).ok()) else {
            continue;
        };
        if !text
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b == b'_' || b.is_ascii_digit())
        {
            continue;
        }
        out.entry(text.to_string()).or_insert(offset);
        if depth > 0
            && let Some(vtable) = call.arg(4).addr()
        {
            out.entry(format!("@{text}"))
                .or_insert(usize::try_from(vtable).unwrap_or(0));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flow::Abi;

    const START: u64 = 0x1000;
    const NAMES: u64 = 0x9000;

    /// Hand-assembled `Debug::fmt` bodies, with the field names at `NAMES`.
    struct Asm {
        code: Vec<u8>,
        names: Vec<u8>,
    }

    impl Asm {
        fn new() -> Self {
            // mov rsi, rcx
            Self {
                code: vec![0x48, 0x89, 0xce],
                names: Vec::new(),
            }
        }

        fn ip(&self) -> u64 {
            START + self.code.len() as u64
        }

        /// `lea r9, [rsi + offset]`
        fn lea_field(&mut self, offset: u32) {
            self.code.extend_from_slice(&[0x4c, 0x8d, 0x8e]);
            self.code.extend_from_slice(&offset.to_le_bytes());
        }

        /// `mov r9, rsi`
        fn mov_self(&mut self) {
            self.code.extend_from_slice(&[0x49, 0x89, 0xf1]);
        }

        /// `add rsi, imm8`
        fn add_self(&mut self, by: u8) {
            self.code.extend_from_slice(&[0x48, 0x83, 0xc6, by]);
        }

        /// `jne rel32`, to a target [`Asm::land`] sets.
        fn branch(&mut self) -> usize {
            self.code.extend_from_slice(&[0x0f, 0x85, 0, 0, 0, 0]);
            self.code.len()
        }

        /// The branch that ends at `after` lands here.
        fn land(&mut self, after: usize) {
            let rel = u32::try_from(self.code.len() - after).unwrap();
            self.code[after - 4..after].copy_from_slice(&rel.to_le_bytes());
        }

        fn ret(&mut self) {
            self.code.push(0xc3);
        }

        /// `lea rdx, [rip + name]; mov r8d, len; call DebugStruct::field`
        fn field(&mut self, name: &str) {
            let va = NAMES + self.names.len() as u64;
            self.names.extend_from_slice(name.as_bytes());
            let next = self.ip() + 7;
            self.code.extend_from_slice(&[0x48, 0x8d, 0x15]);
            self.code
                .extend_from_slice(&u32::try_from(va - next).unwrap().to_le_bytes());
            self.code.extend_from_slice(&[0x41, 0xb8]);
            self.code
                .extend_from_slice(&u32::try_from(name.len()).unwrap().to_le_bytes());
            self.code.extend_from_slice(&[0xe8, 0, 0, 0, 0]);
        }

        fn scan(&self) -> BTreeMap<String, usize> {
            let names = self.names.as_slice();
            let flow = crate::flow::read(Abi::Win64, &self.code, START);
            scan_flow(&flow, 0, |va, len| {
                let at = usize::try_from(va.checked_sub(NAMES)?).ok()?;
                names.get(at..at + len)
            })
        }
    }

    #[test]
    fn a_lea_names_the_field_offset() {
        let mut asm = Asm::new();
        asm.lea_field(0x150);
        asm.field("background");
        assert_eq!(asm.scan().get("background"), Some(&0x150));
    }

    #[test]
    fn the_first_field_is_passed_as_self() {
        // `StyleRefinement::fmt` passes `text`, at offset 0, as `mov r9, rsi`.
        let mut asm = Asm::new();
        asm.mov_self();
        asm.field("text");
        asm.lea_field(0x100);
        asm.field("opacity");
        let fields = asm.scan();
        assert_eq!(fields.get("text"), Some(&0));
        assert_eq!(fields.get("opacity"), Some(&0x100));
    }

    #[test]
    fn a_moved_self_is_followed_within_its_block() {
        // `EdgesRefinement::fmt`: `left` is `add rsi, 0x18; mov r9, rsi`,
        // and the block a branch before the `add` reaches starts from
        // `self` again.
        let mut asm = Asm::new();
        asm.mov_self();
        asm.field("top");
        asm.lea_field(0x10);
        asm.field("bottom");
        let branch = asm.branch();
        asm.add_self(0x18);
        asm.mov_self();
        asm.field("left");
        asm.ret();
        asm.land(branch);
        asm.mov_self();
        asm.field("first");
        let fields = asm.scan();
        assert_eq!(fields.get("top"), Some(&0));
        assert_eq!(fields.get("bottom"), Some(&0x10));
        assert_eq!(fields.get("left"), Some(&0x18));
        assert_eq!(fields.get("first"), Some(&0));
    }

    /// One field, `background` at `0x150`, as each calling convention
    /// passes it.
    fn one_field(abi: Abi, code: &[u8]) -> BTreeMap<String, usize> {
        let flow = crate::flow::read(abi, code, START);
        scan_flow(&flow, 0, |va, len| {
            (va == 0x2000 && len == 10).then_some(b"background".as_slice())
        })
    }

    #[test]
    fn system_v_passes_the_name_in_rsi_and_the_field_in_rcx() {
        // mov rbx, rdi; lea rcx, [rbx + 0x150]; lea rsi, [rip + 0x2000];
        // mov edx, 10; call
        let mut code = vec![0x48, 0x89, 0xfb, 0x48, 0x8d, 0x8b, 0x50, 0x01, 0, 0];
        let next = START + code.len() as u64 + 7;
        code.extend_from_slice(&[0x48, 0x8d, 0x35]);
        code.extend_from_slice(&u32::try_from(0x2000 - next).unwrap().to_le_bytes());
        code.extend_from_slice(&[0xba, 10, 0, 0, 0, 0xe8, 0, 0, 0, 0]);
        assert_eq!(one_field(Abi::SysV, &code).get("background"), Some(&0x150));
    }

    #[test]
    fn aarch64_passes_the_name_in_x1_and_the_field_in_x3() {
        let words = [
            0xaa00_03f3u32, // mov x19, x0
            0x9105_4263,    // add x3, x19, #0x150
            0xb000_0001,    // adrp x1, 0x2000 (from 0x1008)
            0x9100_0021,    // add x1, x1, #0
            0x5280_0142,    // mov w2, #10
            0x9400_0000,    // bl
        ];
        let code: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        assert_eq!(
            one_field(Abi::Aapcs64, &code).get("background"),
            Some(&0x150)
        );
    }
}
