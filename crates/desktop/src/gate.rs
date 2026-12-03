//! The client's access gate: the predicate that blocks an account.
//!
//! The client shows an access-gate screen ("This client is only available
//! for select users. Log out to use another account.") when a predicate
//! decides the account is blocked. The predicate reads the account's
//! connection state and its `ClientAccessGate`, and returns 1 in `al` when
//! the account is blocked:
//!
//! ```text
//! sub  rsp, 0x28
//! cmp  dword [rcx + 0x78], 3    ; connection state: connected
//! jne  not_blocked
//! call gate_state
//! cmp  al, 2                    ; 2 = allowed
//! setne al                     ; 1 = blocked
//! ```
//!
//! The host writes `xor eax, eax; ret` ([`ALLOW`]) over the predicate's
//! entry, so it always reports the account is not blocked and the client
//! renders its workspace. The gate screen stays registered; the client
//! never selects it.
//!
//! The resolver anchors on the body, not the prologue. The three-byte entry
//! patch leaves the blocked decision (`cmp al, 2; setne al` after the
//! `call`) and the connection-state check (`cmp dword [reg + disp], 3`
//! before a conditional jump) in place, and the function's extent comes from
//! the image's function table, which a byte patch doesn't touch. So the
//! predicate is found whether or not the patch is already in.

use anyhow::{Result, bail};

use crate::image::{Image, one_of};

/// A line from the access-gate screen, present when the build has the gate.
const GATE_STRING: &[u8] = b"This client is only available for select users.";

/// `cmp al, 2; setne al`: the predicate's blocked decision, right after the
/// call that reads the account's gate state.
const DECISION: &[u8] = &[0x3c, 0x02, 0x0f, 0x95, 0xc0];

/// `xor eax, eax; ret`: what goes over the predicate's prologue so it always
/// reports the account is not blocked.
pub const ALLOW: [u8; 3] = [0x31, 0xc0, 0xc3];

/// The access-gate predicate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gate {
    /// The predicate function's entry, where [`ALLOW`] is written.
    pub predicate: u64,
}

/// Whether `code` holds `cmp dword [reg + disp8], 3` right before a short
/// conditional jump. A raw scan, since a patched prologue would misalign a
/// linear decode from the function's entry.
fn connection_check(code: &[u8]) -> bool {
    // `[41] 83 /7 modrm disp 03 7x`: `cmp dword [reg+disp], 3` (opcode 0x83,
    // reg field 7, not a SIB) before a `jcc` short. build 2208 holds the
    // connection state at a disp8 (`[rcx+0x78]`, mod 01); build 2498 at a
    // disp32 (`[rcx+0x100]`, mod 10), so both displacement forms count.
    let mut i = 0;
    while i + 5 <= code.len() {
        let op = if code[i] == 0x41 { i + 1 } else { i };
        if code.get(op) == Some(&0x83) {
            let modrm = code[op + 1];
            let (mod_, reg, rm) = (modrm >> 6, (modrm >> 3) & 7, modrm & 7);
            // imm follows the displacement: 1 byte at mod 01, 4 at mod 10.
            let imm = match mod_ {
                1 => op + 3,
                2 => op + 6,
                _ => {
                    i += 1;
                    continue;
                }
            };
            if reg == 7
                && rm != 4
                && code.get(imm) == Some(&0x03)
                && code
                    .get(imm + 1)
                    .is_some_and(|&b| (0x70..=0x7f).contains(&b))
            {
                return true;
            }
        }
        i += 1;
    }
    false
}

/// Find the access-gate predicate in `image`.
pub fn resolve(image: &Image<'_>) -> Result<Gate> {
    if image.find(GATE_STRING).is_empty() {
        bail!("no access-gate screen string; this build has no access gate");
    }
    let mut found = Vec::new();
    for site in image.find(DECISION) {
        // The decision is reached from a `call rel32` that returns the gate
        // state, so the five bytes before it open with the call's opcode.
        if image.read(site - 5, 1).map(|b| b[0]) != Some(0xe8) {
            continue;
        }
        let Some((start, _end)) = image.function(site) else {
            continue;
        };
        // Only the function that also checks the connection state is the
        // predicate; the bare decision appears in other functions too.
        let before = usize::try_from(site - start).unwrap_or(0);
        let Some(body) = image.read(start, before) else {
            continue;
        };
        if connection_check(body) {
            found.push(start);
        }
    }
    found.sort_unstable();
    found.dedup();
    let predicate = one_of("the access-gate predicate", &found)?;
    Ok(Gate { predicate })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_is_xor_eax_eax_ret() {
        // `31 c0` xor eax, eax; `c3` ret.
        assert_eq!(ALLOW, [0x31, 0xc0, 0xc3]);
    }

    #[test]
    fn connection_check_matches_the_predicate_prologue() {
        // `sub rsp,0x28; cmp dword [rcx+0x78],3; jne +0xc`.
        let code = [0x48, 0x83, 0xec, 0x28, 0x83, 0x79, 0x78, 0x03, 0x75, 0x0c];
        assert!(connection_check(&code));
        // The same body after the entry is patched to `xor eax,eax; ret`.
        let patched = [0x31, 0xc0, 0xc3, 0x28, 0x83, 0x79, 0x78, 0x03, 0x75, 0x0c];
        assert!(connection_check(&patched));
        // build 2498: `cmp dword [rcx+0x100],3; jne +0xc` at a disp32.
        let wide = [0x83, 0xb9, 0x00, 0x01, 0x00, 0x00, 0x03, 0x75, 0x0c];
        assert!(connection_check(&wide));
        // A `cmp dword [rcx+0x78], 4` is not the connection check.
        let other = [0x83, 0x79, 0x78, 0x04, 0x75, 0x0c];
        assert!(!connection_check(&other));
    }

    #[test]
    fn finds_the_predicate_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let g = resolve(&image).unwrap();
        assert_eq!(g.predicate - image.base(), 0x49b7553);
    }
}
