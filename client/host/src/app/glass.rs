//! Frosted glass behind the surfaces a theme blurs, on the phones.
//!
//! A style rule's `backdrop-blur` puts a layer at the back of its surface
//! ([`style::glass`]), whose fill is a tag of alpha 1 that the platform's
//! own drawing finds it by. Neither phone lets the guest blur what is
//! behind a view, so the blur is the platform's:
//!
//! - On iOS the layer holds a `UIVisualEffectView`, which blurs whatever
//!   the window draws behind it. Its effect is the nearest of UIKit's
//!   materials to the rule's radius, dark or light as the surface's own
//!   fill is. A material tints the blur.
//! - On Android 12 and later the layer holds a copy of the theme's
//!   picture, which the guest blurs with its own `contentBlur` (a
//!   `RenderEffect`). rekindle measures the layer and the picture's layer
//!   on the main thread and places the copy where it lines up with the
//!   picture under the surface. The copy shows once it is placed. It
//!   covers the surface's own fill, so the layer draws that fill again over
//!   it, as the host's tree holds it.
//!
//! Without a picture under the app, and before Android 12, the surface's
//! fill is made denser instead (`styles::denser`).
//!
//! [`poll`] runs every second. It finds a layer once, by a walk of the
//! window's views, and after that only checks that the layer is still in
//! the window and measures it again: a handful of calls on the main
//! thread, none in a frame. While a layer isn't in the window (another
//! screen is open), the walk is tried again at longer and longer
//! intervals, up to [`WALK_EVERY_MAX`].

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use rekindle_wire_inject::style::{self, Glass, Picture, Placed};
use rekindle_wire_inject::{Mount, Selector};

/// The first glass layer's node id; each takes four.
const IDS: rekindle_wire::NodeId = rekindle_wire_inject::RESERVED + 0x0C02_0000;
/// The picture's layer's fill, which the picture covers.
pub(crate) const PICTURE_TAG: u32 = 0x0152_4b00;
/// The first glass layer's fill, and the step to the next one's.
const TAG: u32 = 0x0152_4b10;
const TAG_STEP: u32 = 0x10;

/// How this phone blurs what is behind a surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A `UIVisualEffectView`.
    Effect,
    /// A blurred copy of the theme's picture.
    Copy,
}

fn kind() -> Option<Kind> {
    if cfg!(target_os = "ios") {
        return Some(Kind::Effect);
    }
    (imp::api_level() >= 31).then_some(Kind::Copy)
}

/// A layer the theme wants: its tag, its blur in logical pixels, and the
/// surface whose fill it draws again over a copy.
#[derive(Clone, Debug, PartialEq)]
struct Want {
    tag: u32,
    blur: f32,
    veiled: Option<Selector>,
}

static WANTED: Mutex<Vec<Want>> = Mutex::new(Vec::new());
/// The longest wait between two walks that miss a layer.
const WALK_EVERY_MAX: std::time::Duration = std::time::Duration::from_secs(30);
/// When the last walk was, and how many walks in a row missed a layer.
static WALKED: Mutex<(Option<std::time::Instant>, u32)> = Mutex::new((None, 0));

/// Whether a walk is due: the last one found everything it looked for, or
/// its wait, doubling with each miss, has passed.
fn walk_due() -> bool {
    let (at, misses) = *lock(&WALKED);
    let wait = std::time::Duration::from_secs(1 << misses.min(5)).min(WALK_EVERY_MAX);
    at.is_none_or(|t| t.elapsed() >= wait)
}

/// A walk that found everything, or missed something.
fn walked(all: bool) {
    let mut w = lock(&WALKED);
    *w = (
        Some(std::time::Instant::now()),
        if all { 0 } else { w.1 + 1 },
    );
}
/// Where each layer sits on the picture's layer, by tag, as measured.
static PLACED: Mutex<BTreeMap<u32, Placed>> = Mutex::new(BTreeMap::new());
/// The fill of each layer's surface in the host's tree, by tag.
static VEILS: Mutex<BTreeMap<u32, u32>> = Mutex::new(BTreeMap::new());

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The glass layers for the surfaces `blurs` names (with each one's blur),
/// on the nodes `map` finds, over `picture` when the theme puts one under
/// the app; and the surfaces they blur for real. A surface that isn't
/// among them takes the denser fill.
pub(crate) fn mounts(
    blurs: &[(String, f32)],
    map: &BTreeMap<String, Selector>,
    picture: Option<&Picture>,
) -> (Vec<Mount>, BTreeSet<String>) {
    let kind = kind();
    let mut mounts = Vec::new();
    let mut real = BTreeSet::new();
    let mut wanted = Vec::new();
    let placed = lock(&PLACED).clone();
    let veils = lock(&VEILS).clone();
    for ((name, blur), i) in blurs.iter().zip(0u32..) {
        let Some(under) = map.get(name) else {
            continue;
        };
        let tag = TAG + TAG_STEP * i;
        let copy = match (kind, picture) {
            (Some(Kind::Effect), _) => None,
            (Some(Kind::Copy), Some(p)) => Some(Glass {
                picture: p.clone(),
                blur: *blur,
                placed: placed.get(&tag).copied(),
                veil: veils.get(&tag).copied(),
            }),
            _ => continue,
        };
        mounts.push(style::glass(
            behind(under),
            IDS + 0x10 * i,
            tag,
            copy.as_ref(),
        ));
        real.insert(name.clone());
        wanted.push(Want {
            tag,
            blur: *blur,
            // A list's glass is in its parent, under the list's own fill.
            veiled: copy.is_some().then(|| under.clone()),
        });
    }
    *lock(&WANTED) = wanted;
    (mounts, real)
}

/// Where a surface's glass goes: in the surface's node, or for a list, in
/// its parent, since a list's children are its rows.
fn behind(surface: &Selector) -> Selector {
    use rekindle_wire::ElementKind;
    let list = Selector::Kind(ElementKind::LIST);
    Selector::Any(vec![
        Selector::All(vec![surface.clone(), Selector::Not(Box::new(list.clone()))]),
        Selector::All(vec![surface.clone(), list]).parent_of(),
    ])
}

/// Find, decorate and measure the layers the theme wants. Every second,
/// off the main thread.
pub(crate) fn poll() {
    let wanted = lock(&WANTED).clone();
    if wanted.is_empty() {
        return;
    }
    veils(&wanted);
    imp::poll(wanted);
}

/// The fill each surface under a copy has in the host's tree, kept for the
/// next work. A list's fill draws over its glass, so it has none.
fn veils(wanted: &[Want]) {
    use rekindle_wire::ElementKind;
    let now: BTreeMap<u32, u32> = super::with_engine(|e| {
        wanted
            .iter()
            .filter_map(|w| {
                let n = e.find(w.veiled.as_ref()?)?;
                if e.guest().node(n)?.kind == ElementKind::LIST {
                    return None;
                }
                let fill = e
                    .mirror()
                    .props()
                    .get(n, rekindle_wire::ids::BACKGROUND)?
                    .as_color()?;
                Some((w.tag, fill))
            })
            .collect()
    })
    .unwrap_or_default();
    *lock(&VEILS) = now;
}

/// The layers measured on the main thread: keep what changed for the next
/// work. True if anything did.
#[cfg_attr(
    target_os = "ios",
    expect(dead_code, reason = "iOS needs no copy to place")
)]
fn placed(now: BTreeMap<u32, Placed>) -> bool {
    let mut placed = lock(&PLACED);
    let changed = now
        .iter()
        .any(|(t, p)| placed.get(t).is_none_or(|q| !close(q, p)));
    if changed {
        placed.extend(now);
    }
    changed
}

/// A fill that is `tag`, within the rounding a platform's colour makes.
fn is_tag(fill: u32, tag: u32) -> bool {
    (0..4).all(|i| {
        let (a, b) = ((fill >> (8 * i)) & 0xff, (tag >> (8 * i)) & 0xff);
        a.abs_diff(b) <= 2
    })
}

/// Two measures within half a logical pixel of each other.
#[cfg_attr(
    target_os = "ios",
    expect(dead_code, reason = "iOS needs no copy to place")
)]
fn close(a: &Placed, b: &Placed) -> bool {
    [
        (a.x, b.x),
        (a.y, b.y),
        (a.width, b.width),
        (a.height, b.height),
    ]
    .iter()
    .all(|(p, q)| (p - q).abs() < 0.5)
}

#[cfg(target_os = "android")]
mod imp {
    //! The layers, found and measured through JNI on the main thread.
    use std::collections::BTreeMap;
    use std::sync::Mutex;

    use super::{PICTURE_TAG, Placed, Want};
    use crate::android::jni::{self, Env, Obj};

    /// The views found, as global references, by tag: the picture's layer
    /// and each glass layer.
    static FOUND: Mutex<BTreeMap<u32, usize>> = Mutex::new(BTreeMap::new());
    /// A walk is under way on the main thread.
    static BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    /// The device's API level, from `ro.build.version.sdk`.
    pub(super) fn api_level() -> i32 {
        static LEVEL: std::sync::OnceLock<i32> = std::sync::OnceLock::new();
        *LEVEL.get_or_init(|| {
            let mut buf = [0u8; 92];
            // SAFETY: a property name and a buffer of PROP_VALUE_MAX bytes.
            let n = unsafe {
                libc::__system_property_get(
                    c"ro.build.version.sdk".as_ptr(),
                    buf.as_mut_ptr().cast(),
                )
            };
            std::str::from_utf8(&buf[..n.max(0) as usize])
                .ok()
                .and_then(|s| s.trim().parse().ok())
                .unwrap_or(0)
        })
    }

    pub(super) fn poll(wanted: Vec<Want>) {
        use std::sync::atomic::Ordering;
        if BUSY.swap(true, Ordering::SeqCst) {
            return;
        }
        let queued = crate::android::on_main(Box::new(move || {
            if let Some(env) = Env::current() {
                env.frame(256, || on_main(&env, &wanted));
            }
            BUSY.store(false, Ordering::SeqCst);
        }));
        if !queued {
            BUSY.store(false, Ordering::SeqCst);
        }
    }

    /// The platform's classes and methods the walk and the measure call.
    struct Api {
        group: Obj,
        gradient: Obj,
        layered: Obj,
        wrapper: Obj,
        child_count: Obj,
        child_at: Obj,
        background: Obj,
        color: Obj,
        default_color: Obj,
        layer: Obj,
        wrapped: Obj,
        attached: Obj,
        location: Obj,
        width: Obj,
        height: Obj,
        resources: Obj,
        metrics: Obj,
    }

    fn api(env: &Env) -> Option<Api> {
        let view = env.class(c"android/view/View")?;
        let group = env.class(c"android/view/ViewGroup")?;
        let gradient = env.class(c"android/graphics/drawable/GradientDrawable")?;
        let layered = env.class(c"android/graphics/drawable/LayerDrawable")?;
        let wrapper = env.class(c"android/graphics/drawable/DrawableWrapper")?;
        let states = env.class(c"android/content/res/ColorStateList")?;
        let resources = env.class(c"android/content/res/Resources")?;
        Some(Api {
            child_count: env.method(group, c"getChildCount", c"()I")?,
            child_at: env.method(group, c"getChildAt", c"(I)Landroid/view/View;")?,
            background: env.method(
                view,
                c"getBackground",
                c"()Landroid/graphics/drawable/Drawable;",
            )?,
            color: env.method(
                gradient,
                c"getColor",
                c"()Landroid/content/res/ColorStateList;",
            )?,
            default_color: env.method(states, c"getDefaultColor", c"()I")?,
            layer: env.method(
                layered,
                c"getDrawable",
                c"(I)Landroid/graphics/drawable/Drawable;",
            )?,
            wrapped: env.method(
                wrapper,
                c"getDrawable",
                c"()Landroid/graphics/drawable/Drawable;",
            )?,
            attached: env.method(view, c"isAttachedToWindow", c"()Z")?,
            location: env.method(view, c"getLocationInWindow", c"([I)V")?,
            width: env.method(view, c"getWidth", c"()I")?,
            height: env.method(view, c"getHeight", c"()I")?,
            resources: env.method(view, c"getResources", c"()Landroid/content/res/Resources;")?,
            metrics: env.method(
                resources,
                c"getDisplayMetrics",
                c"()Landroid/util/DisplayMetrics;",
            )?,
            group,
            gradient,
            layered,
            wrapper,
        })
    }

    /// The colour a view's background fills with, through the wrappers the
    /// platform puts round it.
    fn fill(env: &Env, a: &Api, v: Obj) -> Option<u32> {
        let mut d = env.call(v, a.background, &[])?;
        for _ in 0..3 {
            if env.is_instance(d, a.gradient) {
                let c = env.call(d, a.color, &[])?;
                return env
                    .call_int(c, a.default_color, &[])
                    .map(i32::cast_unsigned);
            }
            d = if env.is_instance(d, a.layered) {
                env.call(d, a.layer, &[jni::int(0)])?
            } else if env.is_instance(d, a.wrapper) {
                env.call(d, a.wrapped, &[])?
            } else {
                return None;
            };
        }
        None
    }

    /// Every view of the app's windows whose fill is one of `tags`.
    fn walk(env: &Env, a: &Api, tags: &[u32]) -> (BTreeMap<u32, Obj>, usize) {
        let mut found = BTreeMap::new();
        let mut seen = 0;
        let Some(inspector) = env.class(c"android/view/inspector/WindowInspector") else {
            return (found, seen);
        };
        let Some(list) = env.class(c"java/util/List") else {
            return (found, seen);
        };
        let (Some(roots), Some(size), Some(get)) = (
            env.static_method(inspector, c"getGlobalWindowViews", c"()Ljava/util/List;"),
            env.method(list, c"size", c"()I"),
            env.method(list, c"get", c"(I)Ljava/lang/Object;"),
        ) else {
            return (found, seen);
        };
        let Some(roots) = env.call_static(inspector, roots, &[]) else {
            return (found, seen);
        };
        let n = env.call_int(roots, size, &[]).unwrap_or(0);
        let mut stack: Vec<Obj> = (0..n)
            .filter_map(|i| env.call(roots, get, &[jni::int(i)]))
            .collect();
        while let Some(v) = stack.pop() {
            seen += 1;
            if let Some(c) = fill(env, a, v)
                && let Some(&t) = tags.iter().find(|t| super::is_tag(c, **t))
            {
                found.insert(t, env.global(v));
            }
            if env.is_instance(v, a.group) {
                let n = env.call_int(v, a.child_count, &[]).unwrap_or(0);
                stack.extend((0..n).filter_map(|i| env.call(v, a.child_at, &[jni::int(i)])));
            }
            if seen > 20_000 {
                break;
            }
        }
        (found, seen)
    }

    /// A view's place in its window and its size, in pixels.
    fn rect(env: &Env, a: &Api, v: Obj) -> Option<[f32; 4]> {
        let xy = env.int_array(2)?;
        if !env.call_void(v, a.location, &[jni::obj(xy)]) {
            return None;
        }
        let [x, y] = env.ints::<2>(xy);
        let w = env.call_int(v, a.width, &[])?;
        let h = env.call_int(v, a.height, &[])?;
        Some([x as f32, y as f32, w as f32, h as f32])
    }

    fn on_main(env: &Env, wanted: &[Want]) {
        let Some(a) = api(env) else {
            super::super::log("glass: the platform's view classes are missing");
            return;
        };
        let mut tags: Vec<u32> = wanted.iter().map(|w| w.tag).collect();
        tags.push(PICTURE_TAG);
        let mut found = super::lock(&FOUND);
        // A view the client took out of its window is found again.
        found.retain(|t, v| {
            let live =
                tags.contains(t) && env.call_bool(*v as Obj, a.attached, &[]).unwrap_or(false);
            if !live {
                env.drop_global(*v as Obj);
            }
            live
        });
        if tags.iter().any(|t| !found.contains_key(t)) && super::walk_due() {
            let (now, seen) = walk(env, &a, &tags);
            for (t, v) in now {
                if let Some(old) = found.insert(t, v as usize) {
                    env.drop_global(old as Obj);
                }
            }
            super::walked(found.len() == tags.len());
            if found.len() < tags.len() {
                super::super::log(&format!(
                    "glass: {} of {} layers in {seen} views",
                    found.len(),
                    tags.len()
                ));
            }
        }
        let Some(&picture) = found.get(&PICTURE_TAG) else {
            return;
        };
        let picture = picture as Obj;
        let Some(density) = env
            .call(picture, a.resources, &[])
            .and_then(|r| env.call(r, a.metrics, &[]))
            .and_then(|m| {
                let class = env.class(c"android/util/DisplayMetrics")?;
                env.field_float(m, class, c"density")
            })
            .filter(|d| *d > 0.0)
        else {
            return;
        };
        let Some(base) = rect(env, &a, picture) else {
            return;
        };
        let mut now = BTreeMap::new();
        for w in wanted {
            let Some(&v) = found.get(&w.tag) else {
                continue;
            };
            let Some(r) = rect(env, &a, v as Obj) else {
                continue;
            };
            now.insert(
                w.tag,
                Placed {
                    x: (r[0] - base[0]) / density,
                    y: (r[1] - base[1]) / density,
                    width: base[2] / density,
                    height: base[3] / density,
                },
            );
        }
        drop(found);
        if super::placed(now.clone()) {
            crate::app::runtime::wake();
            super::super::log(&format!("glass: placed {now:?}"));
        }
    }
}

#[cfg(target_os = "ios")]
mod imp {
    //! A `UIVisualEffectView` in each layer, through the Objective-C
    //! runtime on the main queue.
    use std::collections::BTreeMap;
    use std::ffi::{CStr, c_char, c_void};
    use std::sync::Mutex;

    use super::Want;

    type Id = *mut c_void;
    type Sel = *const c_void;

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
        fn dispatch_async_f(queue: *mut c_void, ctx: *mut c_void, work: extern "C" fn(*mut c_void));
        static _dispatch_main_q: u8;
        fn CGColorGetNumberOfComponents(color: Id) -> usize;
        fn CGColorGetComponents(color: Id) -> *const f64;
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct Rect {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
    }

    /// The layers decorated, by tag: the layer and its effect view, both
    /// retained, and the effect's `UIBlurEffectStyle`.
    static FOUND: Mutex<BTreeMap<u32, (usize, usize, isize)>> = Mutex::new(BTreeMap::new());
    static WORK: Mutex<Vec<Want>> = Mutex::new(Vec::new());

    pub(super) fn api_level() -> i32 {
        0
    }

    fn sel(name: &CStr) -> Sel {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    fn send() -> usize {
        objc_msgSend as *const () as usize
    }

    unsafe fn get(o: Id, s: &CStr) -> Id {
        let f: unsafe extern "C" fn(Id, Sel) -> Id = unsafe { std::mem::transmute(send()) };
        unsafe { f(o, sel(s)) }
    }

    pub(super) fn poll(wanted: Vec<Want>) {
        *super::lock(&WORK) = wanted;
        // SAFETY: the main queue, and a function that takes no context.
        unsafe {
            dispatch_async_f(
                (&raw const _dispatch_main_q).cast_mut().cast(),
                std::ptr::null_mut(),
                on_main,
            );
        }
    }

    /// A view's fill as `0xAARRGGBB`, from its `backgroundColor`, or its
    /// layer's.
    unsafe fn fill(v: Id) -> Option<u32> {
        let byte = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
        let color = unsafe { get(v, c"backgroundColor") };
        if color.is_null() {
            let cg = unsafe { get(get(v, c"layer"), c"backgroundColor") };
            if cg.is_null() || unsafe { CGColorGetNumberOfComponents(cg) } != 4 {
                return None;
            }
            // SAFETY: four components, red, green, blue and alpha.
            let c = unsafe { std::slice::from_raw_parts(CGColorGetComponents(cg), 4) };
            return Some(byte(c[3]) << 24 | byte(c[0]) << 16 | byte(c[1]) << 8 | byte(c[2]));
        }
        let rgba: unsafe extern "C" fn(Id, Sel, *mut f64, *mut f64, *mut f64, *mut f64) -> bool =
            unsafe { std::mem::transmute(send()) };
        let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 0.0);
        if !unsafe {
            rgba(
                color,
                sel(c"getRed:green:blue:alpha:"),
                &mut r,
                &mut g,
                &mut b,
                &mut a,
            )
        } {
            return None;
        }
        Some(byte(a) << 24 | byte(r) << 16 | byte(g) << 8 | byte(b))
    }

    /// Whether the nearest fill above `v` that covers a tenth or more is
    /// dark: the surface's own, which the material should match.
    unsafe fn dark_under(v: Id) -> Option<bool> {
        let mut p = unsafe { get(v, c"superview") };
        for _ in 0..8 {
            if p.is_null() {
                return None;
            }
            if let Some(c) = unsafe { fill(p) }
                && c >> 24 >= 26
            {
                let [r, g, b] = [16, 8, 0].map(|s| f64::from((c >> s) & 0xff));
                return Some(0.2126 * r + 0.7152 * g + 0.0722 * b < 128.0);
            }
            p = unsafe { get(p, c"superview") };
        }
        None
    }

    /// The `UIBlurEffectStyle` nearest a blur of `radius` points: the system
    /// materials from ultra-thin to thick, light or dark.
    fn style(radius: f32, dark: bool) -> isize {
        let step = match radius {
            r if r <= 8.0 => 0,
            r if r <= 18.0 => 1,
            r if r <= 32.0 => 2,
            _ => 3,
        };
        if dark { 16 + step } else { 11 + step }
    }

    extern "C" fn on_main(_: *mut c_void) {
        let _ = std::panic::catch_unwind(|| unsafe { decorate() });
    }

    unsafe fn decorate() {
        let wanted = super::lock(&WORK).clone();
        let dark = super::super::theme::shown() != "light";
        let mut found = super::lock(&FOUND);
        let count: unsafe extern "C" fn(Id, Sel) -> usize = unsafe { std::mem::transmute(send()) };
        let at: unsafe extern "C" fn(Id, Sel, usize) -> Id = unsafe { std::mem::transmute(send()) };
        let release = |o: Id| unsafe {
            get(o, c"release");
        };
        // A layer the client took out of its window, or whose effect view
        // it took out, is found again. A layer still in it takes the
        // material of its surface's fill now, which the user's theme
        // changes without a relaunch.
        found.retain(|t, (layer, effect, shown)| {
            let want = wanted.iter().find(|w| w.tag == *t);
            let live = want.is_some()
                && !unsafe { get(*layer as Id, c"window") }.is_null()
                && unsafe { get(*effect as Id, c"superview") } == *layer as Id;
            if !live {
                release(*layer as Id);
                release(*effect as Id);
                return false;
            }
            let dark = unsafe { dark_under(*layer as Id) }.unwrap_or(dark);
            let now = style(want.map_or(0.0, |w| w.blur), dark);
            if now != *shown && unsafe { set_style(*effect as Id, now) } {
                *shown = now;
            }
            true
        });
        if wanted.iter().all(|w| found.contains_key(&w.tag)) || !super::walk_due() {
            return;
        }
        let app = unsafe {
            get(
                objc_getClass(c"UIApplication".as_ptr()),
                c"sharedApplication",
            )
        };
        let windows = unsafe { get(app, c"windows") };
        let mut stack: Vec<Id> = (0..unsafe { count(windows, sel(c"count")) })
            .map(|i| unsafe { at(windows, sel(c"objectAtIndex:"), i) })
            .collect();
        let mut seen = 0usize;
        while let Some(v) = stack.pop() {
            seen += 1;
            if let Some(c) = unsafe { fill(v) }
                && let Some(w) = wanted.iter().find(|w| super::is_tag(c, w.tag))
                && !found.contains_key(&w.tag)
            {
                let dark = unsafe { dark_under(v) }.unwrap_or(dark);
                let style = style(w.blur, dark);
                let effect = unsafe { effect_view(v, style) };
                if !effect.is_null() {
                    unsafe { get(v, c"retain") };
                    found.insert(w.tag, (v as usize, effect as usize, style));
                }
            }
            let subviews = unsafe { get(v, c"subviews") };
            let n = unsafe { count(subviews, sel(c"count")) };
            stack.extend((0..n).map(|i| unsafe { at(subviews, sel(c"objectAtIndex:"), i) }));
            if seen > 20_000 {
                break;
            }
        }
        super::walked(found.len() == wanted.len());
        super::super::log(&format!(
            "glass: {} of {} layers blurred, {seen} views",
            found.len(),
            wanted.len()
        ));
    }

    /// A `UIBlurEffect` of `style`, autoreleased, or null.
    unsafe fn blur(style: isize) -> Id {
        let with_style: unsafe extern "C" fn(Id, Sel, isize) -> Id =
            unsafe { std::mem::transmute(send()) };
        unsafe {
            with_style(
                objc_getClass(c"UIBlurEffect".as_ptr()),
                sel(c"effectWithStyle:"),
                style,
            )
        }
    }

    /// Give `effect`, a `UIVisualEffectView`, a blur of `style`. False if
    /// UIKit made none.
    unsafe fn set_style(effect: Id, style: isize) -> bool {
        let blur = unsafe { blur(style) };
        if blur.is_null() {
            return false;
        }
        let set: unsafe extern "C" fn(Id, Sel, Id) = unsafe { std::mem::transmute(send()) };
        unsafe { set(effect, sel(c"setEffect:"), blur) };
        true
    }

    /// A `UIVisualEffectView` of `style` at the back of `layer`, the size
    /// of it and following its size, taking no touches. Retained.
    unsafe fn effect_view(layer: Id, style: isize) -> Id {
        unsafe {
            let with_effect: unsafe extern "C" fn(Id, Sel, Id) -> Id = std::mem::transmute(send());
            let set_frame: unsafe extern "C" fn(Id, Sel, Rect) = std::mem::transmute(send());
            let bounds: unsafe extern "C" fn(Id, Sel) -> Rect = std::mem::transmute(send());
            let set_int: unsafe extern "C" fn(Id, Sel, usize) = std::mem::transmute(send());
            let set_bool: unsafe extern "C" fn(Id, Sel, bool) = std::mem::transmute(send());
            let insert: unsafe extern "C" fn(Id, Sel, Id, isize) = std::mem::transmute(send());
            let blur = blur(style);
            let class = objc_getClass(c"UIVisualEffectView".as_ptr());
            if blur.is_null() || class.is_null() {
                return std::ptr::null_mut();
            }
            let view = with_effect(get(class, c"alloc"), sel(c"initWithEffect:"), blur);
            if view.is_null() {
                return view;
            }
            set_frame(view, sel(c"setFrame:"), bounds(layer, sel(c"bounds")));
            // Flexible width and height.
            set_int(view, sel(c"setAutoresizingMask:"), 2 | 16);
            set_bool(view, sel(c"setUserInteractionEnabled:"), false);
            insert(layer, sel(c"insertSubview:atIndex:"), view, 0);
            view
        }
    }
}
