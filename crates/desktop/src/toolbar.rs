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
//! That is Windows' code. The builder is told by the id and the length it
//! takes, read with `flow`, so other platforms' registers read the same.
//!
//! The tooltip is a `SharedString` the builder moves out of, and `cx` the
//! `&mut App`. Of the calls that follow, the first that stores an `Rc` and
//! its vtable is `on_click`, which gives the handler's field and, from its
//! return copy, the button's size. The function's last call before it
//! returns is `Div::child`, which puts the button in the header's row. The
//! function itself takes the row and returns it with the button in it,
//! the last of the client's.

use anyhow::{Context, Result, bail};
use iced_x86::{Instruction, Mnemonic, OpKind, Register};
use serde::Serialize;

use crate::components::{calls, code_at, function_code, only_load, rc_field, return_size};
use crate::flow::{Abi, Reg, Value};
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
    let row = calls(image, &body[..ret]);
    // The builder is the call that takes the id and its length, in
    // whichever registers the platform passes them. Its fourth argument
    // is the icon.
    let id = image.find(MEMBERS);
    let flow = image
        .flow(start)
        .context("the member list button's function has no extent")?;
    let new_call = flow
        .calls
        .iter()
        .find(|c| {
            c.at > lea
                && c.target.is_some()
                && c.arg(1).addr().is_some_and(|a| id.contains(&a))
                && c.arg(2) == Value::Imm(MEMBERS.len() as u64)
        })
        .context("no call takes the member list button's id")?;
    let new = new_call.target.unwrap_or_default();
    // The icon is chosen on two branches, so the pass may not keep it
    // past their join: then follow the copies back to the constant.
    let members_icon = if let Some(icon) = new_call.arg(3).imm() {
        icon
    } else {
        let site = whole
            .iter()
            .position(|i| i.ip() == new_call.at)
            .context("the builder's call isn't on an instruction")?;
        let reg = image
            .arg_register(3)
            .context("the platform passes the icon on the stack")?;
        constant_before(&whole[..site], reg, image.abi())
            .context("the member list button's icon isn't a constant")?
    };
    let members_icon =
        u16::try_from(members_icon & 0xffff).context("the member list button's icon")?;
    let row: Vec<(u64, u64)> = row
        .into_iter()
        .skip_while(|&(site, _)| site != new_call.at)
        .collect();
    if row.first().map(|r| r.1) != Some(new) {
        bail!("the builder {new:#x} isn't among the calls after the id");
    }
    let mut on_click = None;
    for &(_, target) in &row[1..] {
        let code = function_code(image, target, 0x400)?;
        if let Some(at) = rc_field(&code) {
            on_click = Some((at, return_size(image, &code)));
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

/// The constant the code before the end of `insns` last moves into `reg`,
/// following register copies back: `mov si, 0x142` ... `mov r9d, esi`. A
/// call between them is passed over when `abi` keeps the register.
fn constant_before(insns: &[Instruction], reg: Register, abi: Abi) -> Option<u64> {
    let mut reg = reg.full_register();
    for i in insns.iter().rev().take(160) {
        if i.mnemonic() == Mnemonic::Call
            && !abi.callee_saved(Reg((reg as u32 - Register::RAX as u32) as u8))
        {
            return None;
        }
        if i.op0_kind() != OpKind::Register || i.op0_register().full_register() != reg {
            continue;
        }
        if !matches!(i.mnemonic(), Mnemonic::Mov | Mnemonic::Movzx) {
            return None;
        }
        match i.op1_kind() {
            OpKind::Register => reg = i.op1_register().full_register(),
            OpKind::Immediate8
            | OpKind::Immediate16
            | OpKind::Immediate32
            | OpKind::Immediate32to64
            | OpKind::Immediate64 => return Some(i.immediate(1)),
            _ => return None,
        }
    }
    None
}
