//! The hook points: the anchor set resolved against the client's own image,
//! and the healed set kept for the next build.

use std::collections::BTreeMap;

use crate::image::image_base;

/// Where to hook gpui's frame: `Window::draw_roots`, or (in a build that
/// inlined it into its caller) `Window::draw` (the frame is then read from
/// `rendered_frame`). `REKINDLE_FRAME_HOOK=draw` forces the fallback (to test
/// it on a build that has both). Returns the hook and its address.
pub(crate) fn frame_hook(hooks: &Hooks) -> anyhow::Result<(rekindle_ui_hook::FrameHook, usize)> {
    use rekindle_ui_hook::FrameHook;
    let forced = std::env::var("REKINDLE_FRAME_HOOK").is_ok_and(|v| v == "draw");
    match hooks.addr("gpui_window_draw_roots") {
        Ok(a) if !forced => Ok((FrameHook::DrawRoots(a), a)),
        _ => {
            let a = hooks.addr("gpui_window_draw")?;
            Ok((FrameHook::Draw(a), a))
        }
    }
}

/// The hook points, resolved: anchor name -> live address (or why not); and
/// operand anchors (`layout:<section>:<key>`) -> the value this build's code
/// carries (or why not).
pub(crate) struct Hooks {
    pub(crate) addrs: BTreeMap<String, Result<usize, String>>,
    pub(crate) values: BTreeMap<String, Result<i64, String>>,
    pub(crate) report: rekindle_anchor::ResolutionReport,
    /// The set resolved: the shipped one, or the one rekindle healed from it.
    pub(crate) set: rekindle_anchor::AnchorSet,
    /// The shipped set's sha256.
    pub(crate) base: String,
    /// The set came from the healed file.
    pub(crate) from_healed: bool,
}

/// The anchor set rekindle healed (`rekindle_anchor::heal`), kept for the
/// next build: `REKINDLE_HOST_HEALED`, or next to the shipped set. It
/// records the shipped set's sha256 and is only used with that set, so a
/// new rekindle release starts from its own anchors again.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Healed {
    pub(crate) base: String,
    pub(crate) set: rekindle_anchor::AnchorSet,
}

pub(crate) fn healed_path(anchors: &str) -> std::path::PathBuf {
    std::env::var_os("REKINDLE_HOST_HEALED")
        .map_or_else(|| format!("{anchors}.healed.json").into(), Into::into)
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    crate::hex(&sha2::Sha256::digest(bytes))
}

/// Anchors this build weakened that [`rekindle_anchor::heal`] would rebuild.
pub(crate) fn healable(report: &rekindle_anchor::ResolutionReport) -> usize {
    report
        .anchors
        .iter()
        .filter(|a| a.corroborated() && a.unique_locators < a.total_locators)
        .count()
}

/// Heal what this build weakened and keep it for the next launch. Returns
/// how many anchors were healed; the file is written only if any were.
pub(crate) fn heal_for_next_build(
    set: &rekindle_anchor::AnchorSet,
    report: &rekindle_anchor::ResolutionReport,
    base: String,
    out: &std::path::Path,
) -> anyhow::Result<usize> {
    let exe = std::fs::read(crate::image::image_path()?)?;
    let h = rekindle_anchor::heal(set, report, &exe);
    if h.healed.is_empty() {
        return Ok(0);
    }
    let tmp = out.with_extension("tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec_pretty(&Healed { base, set: h.set })?,
    )?;
    std::fs::rename(&tmp, out)?;
    Ok(h.healed.len())
}

impl Hooks {
    /// Resolve the anchor set against the client's own image file (what the
    /// loader mapped), then map each anchor's file offset to its live
    /// address. The healed set is used instead of the shipped one when
    /// there is one for it.
    pub(crate) fn resolve(path: &str) -> anyhow::Result<Self> {
        let shipped = std::fs::read(path)?;
        let shipped_sha = sha256_hex(&shipped);
        let healed = std::fs::read(healed_path(path))
            .ok()
            .and_then(|b| serde_json::from_slice::<Healed>(&b).ok())
            .filter(|h| h.base == shipped_sha);
        let from_healed = healed.is_some();
        let set = match healed {
            Some(h) => h.set,
            None => rekindle_anchor::AnchorSet::from_json(&shipped)?,
        };
        #[cfg(target_os = "android")]
        let cache = Resolved::path(path);
        #[cfg(target_os = "android")]
        if let Some(r) = Resolved::load(&cache, &shipped_sha, from_healed) {
            return r.hooks(set, shipped_sha, from_healed);
        }
        let exe = std::fs::read(crate::image::image_path()?)?;
        let report = set.resolve(&exe);
        let base = image_base().ok_or_else(|| anyhow::anyhow!("no image base"))?;
        // The client's image is a PE on Windows and Linux (its exe) and an
        // ELF shared object on Android. An anchor's file offset maps to a
        // live address through the PE's section table, or the ELF's program
        // headers plus the load bias.
        #[cfg(not(target_os = "android"))]
        let pe = rekindle_sigmatch::short::PeImage::parse(&exe)?;
        let to_addr = |off: usize| -> Result<usize, String> {
            #[cfg(not(target_os = "android"))]
            {
                pe.offset_to_rva(off)
                    .map(|r| base + r as usize)
                    .ok_or_else(|| "offset outside sections".to_string())
            }
            #[cfg(target_os = "android")]
            {
                rekindle_hook::elf::offset_to_vaddr(&exe, off as u64)
                    .and_then(|v| rekindle_hook::elf::slot_address(base, v))
                    .ok_or_else(|| "offset outside segments".to_string())
            }
        };
        let operand: std::collections::BTreeSet<&str> = set
            .anchors
            .iter()
            .filter(|a| a.operand.is_some())
            .map(|a| a.name.as_str())
            .collect();
        let mut addrs = BTreeMap::new();
        let mut values = BTreeMap::new();
        for a in &report.anchors {
            if operand.contains(a.name.as_str()) {
                let v = match (a.verdict, a.value) {
                    (rekindle_anchor::Verdict::Resolved, Some(v)) => Ok(v),
                    (verdict, _) => Err(format!("{verdict:?}").to_lowercase()),
                };
                values.insert(a.name.clone(), v);
                continue;
            }
            let addr = match a.offset() {
                Some(off) => to_addr(off),
                None => Err(format!("{:?}", a.verdict).to_lowercase()),
            };
            addrs.insert(a.name.clone(), addr);
        }
        let hooks = Hooks {
            addrs,
            values,
            report,
            set,
            base: shipped_sha,
            from_healed,
        };
        #[cfg(target_os = "android")]
        if let Err(e) = Resolved::save(&hooks, &cache, base) {
            crate::android::log(&format!("anchors: not kept for the next start: {e:#}"));
        }
        Ok(hooks)
    }

    pub(crate) fn addr(&self, name: &str) -> anyhow::Result<usize> {
        match self.addrs.get(name) {
            Some(Ok(a)) => Ok(*a),
            Some(Err(e)) => anyhow::bail!("anchor {name:?} {e}"),
            None => anyhow::bail!("no anchor {name:?}"),
        }
    }
}

/// The anchors as this APK's client library resolved them, kept in the
/// config dir so a later start of the same APK skips reading and indexing
/// the library, which on a phone holds a few hundred MB while the client
/// loads. A new APK, a changed anchor set or a newly healed one resolves
/// again.
#[cfg(target_os = "android")]
#[derive(serde::Serialize, serde::Deserialize)]
struct Resolved {
    /// The APK that holds the client's library and this host
    /// ([`crate::android::apk::identity`]).
    apk: String,
    /// The shipped set's sha256, and whether the healed set was used.
    base: String,
    healed: bool,
    report: rekindle_anchor::ResolutionReport,
    /// Each anchor's virtual address in the library, or why not.
    addrs: BTreeMap<String, Result<u64, String>>,
    values: BTreeMap<String, Result<i64, String>>,
}

#[cfg(target_os = "android")]
impl Resolved {
    fn path(anchors: &str) -> std::path::PathBuf {
        format!("{anchors}.resolved.json").into()
    }

    fn load(path: &std::path::Path, base: &str, healed: bool) -> Option<Self> {
        let apk = crate::android::apk::identity()?;
        let r: Resolved = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
        (r.apk == apk && r.base == base && r.healed == healed).then_some(r)
    }

    fn hooks(
        self,
        set: rekindle_anchor::AnchorSet,
        base: String,
        from_healed: bool,
    ) -> anyhow::Result<Hooks> {
        let bias = image_base().ok_or_else(|| anyhow::anyhow!("no image base"))?;
        let addrs = self
            .addrs
            .into_iter()
            .map(|(name, v)| {
                let addr = v.and_then(|v| {
                    rekindle_hook::elf::slot_address(bias, v).ok_or_else(|| "overflow".to_string())
                });
                (name, addr)
            })
            .collect();
        Ok(Hooks {
            addrs,
            values: self.values,
            report: self.report,
            set,
            base,
            from_healed,
        })
    }

    fn save(hooks: &Hooks, path: &std::path::Path, bias: usize) -> anyhow::Result<()> {
        let apk = crate::android::apk::identity().ok_or_else(|| anyhow::anyhow!("no APK"))?;
        let r = Resolved {
            apk,
            base: hooks.base.clone(),
            healed: hooks.from_healed,
            report: hooks.report.clone(),
            addrs: hooks
                .addrs
                .iter()
                .map(|(name, a)| (name.clone(), a.clone().map(|a| (a - bias) as u64)))
                .collect(),
            values: hooks.values.clone(),
        };
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&r)?)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}
