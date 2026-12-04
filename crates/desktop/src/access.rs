//! The client's app-access experiment, which gates the client's own
//! notifications and other surfaces.
//!
//! `ops-surfaces`' `client_access` deciders read whether the account is in
//! the `2026-11-phoenix-app-access` experiment and drop a surface's effect
//! when it is not. The client's OS notification effect is one of them: a
//! message raises no toast for an account outside the experiment. The
//! workspace access gate ([`crate::gate`]) is a separate decision, so an
//! account let into the workspace by that bypass still reads as outside the
//! experiment here and gets no notifications.
//!
//! Every `client_access` decision funnels through one access-state lookup:
//!
//! ```text
//! push rsi
//! sub  rsp, 0x20
//! mov  rsi, rcx
//! call readiness            ; is the experiment context ready?
//! mov  ecx, eax
//! mov  al, 2                ; default: unknown
//! test cl, cl
//! je   ret                  ; not ready -> unknown
//! mov  rcx, rsi
//! call membership           ; which bucket is the account in?
//! cmp  al, 1                ; 1 = the treatment bucket
//! sete al
//! ret
//! ```
//!
//! An account with app access differs from a bypassed one only in the
//! bucket `membership` reports; `readiness` is the same for both. The host
//! writes `mov eax, 1; ret` ([`ALLOW_IN`]) over the lookup's entry, so it
//! always reports the treatment bucket and every `client_access` decision
//! behaves as it does for an account with access. Returning before the
//! prologue's `push` keeps the stack balanced and the readiness lock is
//! never taken.
//!
//! The lookup is anchored on the experiment name, not on a fixed address:
//! the functions that form the name's address are the deciders; the calls
//! whose boolean result they branch on are the experiment's locked
//! accessors; and the lookup is the accessor's inner callee that reduces the
//! bucket to a boolean with [`DECISION`]. A build that drops the experiment
//! loses only this point.

use anyhow::{Result, bail};

use crate::image::{Image, one_of};

/// The experiment the `client_access` deciders read.
const NAME: &[u8] = b"2026-11-phoenix-app-access";

/// `cmp al, 1; sete al`: the lookup's reduction of the membership bucket to
/// a boolean, right after the call that reads it.
const DECISION: &[u8] = &[0x3c, 0x01, 0x0f, 0x94, 0xc0];

/// `mov eax, 1; ret`: what goes over the lookup's entry so it always reports
/// the treatment bucket.
pub const ALLOW_IN: [u8; 6] = [0xb8, 0x01, 0x00, 0x00, 0x00, 0xc3];

/// The `client_access` access-state lookup.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Access {
    /// The lookup function's entry, where [`ALLOW_IN`] is written.
    pub lookup: u64,
}

/// Whether `body` holds the [`DECISION`] bytes contiguously.
fn decides(body: &[u8]) -> bool {
    body.windows(DECISION.len()).any(|w| w == DECISION)
}

/// Find the `client_access` access-state lookup in `image`.
pub fn resolve(image: &Image<'_>) -> Result<Access> {
    let places = image.find(NAME);
    if places.is_empty() {
        bail!("no 2026-11-phoenix-app-access experiment; this build has no client_access gate");
    }
    // The functions that form the experiment name's address: the
    // `client_access` deciders in ops-surfaces.
    let mut gates: Vec<u64> = image
        .leas_into(&places)
        .into_iter()
        .filter_map(|(site, _)| Some(image.function(site)?.0))
        .collect();
    gates.sort_unstable();
    gates.dedup();
    // In each decider, the calls whose boolean result selects a branch: the
    // experiment's locked accessors.
    let mut accessors: Vec<u64> = Vec::new();
    for &g in &gates {
        let Some(flow) = image.flow(g) else {
            continue;
        };
        for cmp in &flow.cmps {
            if let Some(call) = flow.call(cmp.value)
                && let Some(target) = call.target
            {
                accessors.push(image.through_thunks(target));
            }
        }
    }
    accessors.sort_unstable();
    accessors.dedup();
    // The lookup is the accessor's inner callee that reduces the bucket to a
    // boolean ([`DECISION`]) after reading it (a small function: the
    // readiness check and the membership query).
    let mut found: Vec<u64> = Vec::new();
    for &a in &accessors {
        let Some(flow) = image.flow(a) else {
            continue;
        };
        for call in &flow.calls {
            let Some(target) = call.target else {
                continue;
            };
            let target = image.through_thunks(target);
            let Some((start, end)) = image.function(target) else {
                continue;
            };
            if end - start >= 0x80 {
                continue;
            }
            let Some(body) = image.read(start, (end - start) as usize) else {
                continue;
            };
            if decides(body) && image.flow(target).is_some_and(|f| f.calls.len() >= 2) {
                found.push(target);
            }
        }
    }
    found.sort_unstable();
    found.dedup();
    let lookup = one_of("the client_access access-state lookup", &found)?;
    Ok(Access { lookup })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allow_in_is_mov_eax_1_ret() {
        // `b8 01 00 00 00` mov eax, 1; `c3` ret.
        assert_eq!(ALLOW_IN, [0xb8, 0x01, 0x00, 0x00, 0x00, 0xc3]);
    }

    #[test]
    fn decides_matches_cmp_al_1_sete_al() {
        assert!(decides(&[
            0x48, 0x83, 0xc4, 0x20, 0x3c, 0x01, 0x0f, 0x94, 0xc0, 0x5e
        ]));
        assert!(!decides(&[0x3c, 0x02, 0x0f, 0x94, 0xc0]));
    }

    #[test]
    fn finds_the_lookup_on_build_2208() {
        let Ok(path) = std::env::var("REKINDLE_DESKTOP_EXE") else {
            eprintln!("REKINDLE_DESKTOP_EXE not set; skipped");
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let image = Image::parse(&bytes).unwrap();
        let a = resolve(&image).unwrap();
        assert_eq!(a.lookup - image.base(), 0xb4c98af);
    }
}
