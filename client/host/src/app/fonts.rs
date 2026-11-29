//! A theme's fonts on a phone.
//!
//! The phone's host resolves the font a text node asks for from its own
//! table of the client's families, so a `fontFamily` cell naming another
//! family draws in the client's font. rekindle answers the client's primary
//! and code families (`gg sans`, `gg mono`) with the theme's faces, a bold
//! face for the bold weights when the theme has one.
//!
//! On iOS, rekindle registers the theme's font files with Core Text and
//! answers the host's `+[UIFont fontWithName:size:]`, which the host asks
//! each time it draws text.
//!
//! On Android, the host's resolver turns a family and a weight into a face
//! name (`gg sans` at 500 is `ggsans-Medium`) and keeps each face in a
//! static map by that name. A text view, and each typeface span in its
//! text, keeps the Typeface it was given when it was made, often styled
//! again from it. So rekindle puts the theme's faces in that map before the
//! client makes its first view: the host saves the faces it draws in
//! `theme-fonts/active.json`, and the library's initializer queues them on
//! the main thread at the next launch, before the guest's first turn.
//! Every text the client makes then resolves to the theme's faces through
//! its own code. A change while the app runs goes into the map too, and the
//! live text views and spans move to the new faces where their face can be
//! told apart by its measure. The rest follow at the next launch.
//!
//! The resolver's class is found in the app's dex by its method
//! `(Context, String, int, boolean) -> Typeface`, and its map by what its
//! static fields hold, so a renamed build needs no table. Before the
//! client has resolved a face, the map is empty and looks like its map of
//! font files, so the host has the resolver resolve `gg sans` once first.

use std::collections::BTreeMap;

/// The theme's families by the role the client's family plays: `primary`
/// (`gg sans`) and `code` (`gg mono`), each with its font files.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Faces {
    pub(crate) primary: Option<String>,
    pub(crate) code: Option<String>,
}

/// Use `faces` from now on, registering the files in `files` (family,
/// bytes) the first time each is seen. True if the platform draws them.
pub(crate) fn set(faces: &Faces, files: &[(String, std::sync::Arc<[u8]>)]) -> bool {
    imp::set(faces, files)
}

/// Draw the fonts the last launch drew, before the client makes its first
/// view. On the main thread, which the library's initializer queues it on.
#[cfg(target_os = "android")]
pub(crate) fn early() {
    imp::early();
}

/// The theme's faces from its font tokens' values.
pub(crate) fn faces(values: &BTreeMap<String, String>) -> Faces {
    Faces {
        primary: values
            .get("font-primary")
            .or_else(|| values.get("font-headline"))
            .cloned(),
        code: values.get("font-code").cloned(),
    }
}

#[cfg(not(any(target_os = "ios", target_os = "android")))]
mod imp {
    pub(super) fn set(_: &super::Faces, _: &[(String, std::sync::Arc<[u8]>)]) -> bool {
        false
    }
}

/// The client's face names for a family, by its prefix (`ggsans-`), with
/// the weight and italic each one draws.
#[cfg(target_os = "android")]
fn client_faces(prefix: &str) -> Vec<(String, i32, bool)> {
    let weights: &[(&str, i32)] = if prefix == "ggmono-" {
        &[("Normal", 400), ("Bold", 700)]
    } else {
        &[
            ("Normal", 400),
            ("Medium", 500),
            ("Semibold", 600),
            ("Bold", 700),
            ("ExtraBold", 800),
        ]
    };
    let mut out = Vec::new();
    for (name, w) in weights {
        out.push((format!("{prefix}{name}"), *w, false));
        if prefix == "ggsans-" {
            out.push((format!("{prefix}{name}Italic"), *w, true));
        }
    }
    out
}

/// The weight and italic of a face name, from its suffix: for the names
/// the client keeps that [`client_faces`] doesn't list.
#[cfg(target_os = "android")]
fn face_style(name: &str) -> (i32, bool) {
    let lower = name.to_ascii_lowercase();
    let italic = lower.ends_with("italic");
    let weight = [
        ("extrabold", 800),
        ("semibold", 600),
        ("bold", 700),
        ("medium", 500),
        ("black", 900),
        ("light", 300),
        ("thin", 100),
    ]
    .iter()
    .find(|(w, _)| lower.contains(w))
    .map_or(400, |(_, w)| *w);
    (weight, italic)
}

#[cfg(target_os = "android")]
mod imp {
    use std::collections::{BTreeMap, BTreeSet};
    use std::ffi::CStr;
    use std::path::PathBuf;
    use std::sync::{Mutex, OnceLock};

    use serde::{Deserialize, Serialize};

    use crate::android::jni::{self, Env, Obj};

    /// Where a family's faces come from: the theme's files, or a family
    /// the device has installed.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    enum Source {
        Files(Vec<PathBuf>),
        Installed(String),
    }

    /// One of the client's families (`gg sans`), its face names' prefix
    /// (`ggsans-`), and what answers it. `None` gives the family the
    /// client's own faces back.
    #[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
    struct Role {
        family: String,
        prefix: String,
        source: Option<Source>,
    }

    type Plan = Vec<Role>;

    /// The plan the host drew last, saved for the next launch with the app
    /// it was drawn in (the base APK's path and size) and the resolver's
    /// class there.
    #[derive(Debug, Serialize, Deserialize)]
    struct Saved {
        apk: String,
        class: String,
        plan: Plan,
    }

    /// The saved plan's file in the config dir.
    const SAVED: &str = "theme-fonts/active.json";

    /// The resolver's class, from the saved plan or found once in the
    /// app's dex.
    static CLASS: OnceLock<Option<String>> = OnceLock::new();

    /// The plan drawn last, so the same one isn't drawn twice.
    static DRAWN: Mutex<Option<Plan>> = Mutex::new(None);

    /// The faces rekindle replaced, by name: the client's own as a global
    /// reference, or 0 for one the client hadn't loaded.
    static ORIGINAL: Mutex<BTreeMap<String, usize>> = Mutex::new(BTreeMap::new());

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The running app: its base APK's path and size.
    fn apk() -> String {
        crate::android::apk::base_apk()
            .map(|(p, n)| format!("{}:{n}", p.display()))
            .unwrap_or_default()
    }

    fn saved() -> Option<Saved> {
        let text = std::fs::read_to_string(super::super::config_file(SAVED)).ok()?;
        serde_json::from_str::<Saved>(&text)
            .ok()
            .filter(|s| s.apk == apk())
    }

    fn class() -> Option<&'static str> {
        CLASS
            .get_or_init(|| {
                if let Some(s) = saved() {
                    return Some(s.class);
                }
                let dexes = crate::android::apk::dex_files();
                let found: BTreeSet<String> = dexes
                    .iter()
                    .filter_map(|b| crate::dex::Dex::new(b))
                    .flat_map(|d| {
                        d.classes_with_method(
                            "Landroid/graphics/Typeface;",
                            &["Landroid/content/Context;", "Ljava/lang/String;", "I", "Z"],
                        )
                    })
                    .collect();
                super::super::log(&format!(
                    "fonts: {} dex files, resolver {found:?}",
                    dexes.len()
                ));
                if found.len() == 1 {
                    found.into_iter().next()
                } else {
                    None
                }
            })
            .as_deref()
    }

    /// Draw the plan saved by the last launch, on the main thread before
    /// the client makes its first view, so every text the client makes
    /// resolves to the theme's faces.
    pub(crate) fn early() {
        let Some(s) = saved() else {
            return;
        };
        let Some(env) = Env::current() else {
            return;
        };
        let line = env.frame(512, || apply(&env, &s.class, &s.plan));
        super::super::log(&format!("fonts: at start, {line}"));
        *lock(&DRAWN) = Some(s.plan);
    }

    pub(super) fn set(faces: &super::Faces, files: &[(String, std::sync::Arc<[u8]>)]) -> bool {
        let Some(class) = class() else {
            return false;
        };
        let dir = super::super::config_file("theme-fonts");
        let _ = std::fs::create_dir_all(&dir);
        let mut by_family: BTreeMap<&str, Vec<PathBuf>> = BTreeMap::new();
        for (family, bytes) in files {
            use sha2::Digest as _;
            let hash = sha2::Sha256::digest(bytes);
            let name = hash[..8].iter().fold(String::new(), |mut s, b| {
                use std::fmt::Write as _;
                let _ = write!(s, "{b:02x}");
                s
            });
            let path = dir.join(format!("{name}.ttf"));
            if !path.exists() && std::fs::write(&path, bytes).is_err() {
                continue;
            }
            by_family.entry(family).or_default().push(path);
        }
        let source = |family: &Option<String>| {
            let f = family.as_ref()?;
            Some(match by_family.get(f.as_str()) {
                Some(paths) => Source::Files(paths.clone()),
                None => Source::Installed(f.clone()),
            })
        };
        let role = |family: &str, prefix: &str, source: Option<Source>| Role {
            family: family.into(),
            prefix: prefix.into(),
            source,
        };
        let plan: Plan = vec![
            role("gg sans", "ggsans-", source(&faces.primary)),
            role("gg mono", "ggmono-", source(&faces.code)),
        ];
        let save = Saved {
            apk: apk(),
            class: class.to_string(),
            plan: plan.clone(),
        };
        if let Ok(json) = serde_json::to_string(&save) {
            let path = super::super::config_file(SAVED);
            let tmp = path.with_extension("tmp");
            let _ = std::fs::write(&tmp, json).and_then(|()| std::fs::rename(&tmp, &path));
        }
        if lock(&DRAWN).as_ref() == Some(&plan) {
            super::super::log("fonts: drawn since the app started");
            return true;
        }
        crate::android::on_main(Box::new(move || {
            let Some(env) = Env::current() else {
                super::super::log("fonts: no JNI env on the main thread");
                return;
            };
            let line = env.frame(512, || apply(&env, &save.class, &plan));
            super::super::log(&format!("fonts: {line}"));
            *lock(&DRAWN) = Some(plan);
        }))
    }

    /// The resolver's map and refresh, from its class's static fields.
    struct Resolver {
        /// Face name to Typeface.
        cache: Obj,
        /// The client's refresh of its text, a `Function0` of the UI
        /// manager that holds every view.
        refresh: Option<Obj>,
    }

    /// The platform's methods `apply` calls.
    struct Java {
        map_put: Obj,
        map_remove: Obj,
        map_values: Obj,
        map_keys: Obj,
        to_array: Obj,
        typeface: Obj,
    }

    fn java(env: &Env) -> Option<Java> {
        let map = env.class(c"java/util/Map")?;
        let collection = env.class(c"java/util/Collection")?;
        let m = |name: &CStr, sig: &CStr| env.method(map, name, sig);
        Some(Java {
            map_put: m(
                c"put",
                c"(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;",
            )?,
            map_remove: m(c"remove", c"(Ljava/lang/Object;)Ljava/lang/Object;")?,
            map_values: m(c"values", c"()Ljava/util/Collection;")?,
            map_keys: m(c"keySet", c"()Ljava/util/Set;")?,
            to_array: env.method(collection, c"toArray", c"()[Ljava/lang/Object;")?,
            typeface: env.class(c"android/graphics/Typeface")?,
        })
    }

    /// The app's class `name`, through the main thread's class loader.
    fn app_class(env: &Env, name: &str) -> Option<Obj> {
        let thread = env.class(c"java/lang/Thread")?;
        let current = env.static_method(thread, c"currentThread", c"()Ljava/lang/Thread;")?;
        let t = env.call_static(thread, current, &[])?;
        let get = env.method(
            thread,
            c"getContextClassLoader",
            c"()Ljava/lang/ClassLoader;",
        )?;
        let loader = env.call(t, get, &[])?;
        let load = env.method(
            env.class(c"java/lang/ClassLoader")?,
            c"loadClass",
            c"(Ljava/lang/String;)Ljava/lang/Class;",
        )?;
        env.call(loader, load, &[jni::obj(env.string(name)?)])
    }

    /// The first value of a map that isn't null.
    fn first_value(env: &Env, j: &Java, map: Obj) -> Option<Obj> {
        let values = env.call(map, j.map_values, &[])?;
        let array = env.call(values, j.to_array, &[])?;
        env.elements(array).into_iter().find(|x| !x.is_null())
    }

    fn resolver(env: &Env, j: &Java, name: &str) -> Result<Resolver, String> {
        let class = app_class(env, name).ok_or("the resolver's class doesn't load")?;
        let function0 = app_class(env, "kotlin.jvm.functions.Function0")
            .ok_or("no kotlin.jvm.functions.Function0")?;
        let class_class = env.class(c"java/lang/Class").ok_or("no Class")?;
        let field = env.class(c"java/lang/reflect/Field").ok_or("no Field")?;
        let map = env.class(c"java/util/Map").ok_or("no Map")?;
        let declared = env
            .method(
                class_class,
                c"getDeclaredFields",
                c"()[Ljava/lang/reflect/Field;",
            )
            .ok_or("no getDeclaredFields")?;
        let modifiers = env
            .method(field, c"getModifiers", c"()I")
            .ok_or("no getModifiers")?;
        let accessible = env
            .method(field, c"setAccessible", c"(Z)V")
            .ok_or("no setAccessible")?;
        let get = env
            .method(field, c"get", c"(Ljava/lang/Object;)Ljava/lang/Object;")
            .ok_or("no Field.get")?;
        let fields = env
            .call(class, declared, &[])
            .ok_or("the class has no fields")?;
        let scan = || {
            let (mut cache, mut refresh) = (None, None);
            for f in env.elements(fields) {
                // Static fields only (`Modifier.STATIC`).
                if env.call_int(f, modifiers, &[]).unwrap_or(0) & 0x8 == 0 {
                    continue;
                }
                env.call_void(f, accessible, &[jni::boolean(true)]);
                let Some(v) = env.call(f, get, &[jni::obj(std::ptr::null_mut())]) else {
                    continue;
                };
                if env.is_instance(v, function0) {
                    refresh = Some(v);
                } else if env.is_instance(v, map)
                    && first_value(env, j, v).is_some_and(|x| env.is_instance(x, j.typeface))
                {
                    cache = Some(v);
                }
            }
            (cache, refresh)
        };
        let (mut cache, mut refresh) = scan();
        // Before the client has resolved a face its map is empty, and
        // looks like its map of font files. Resolving one fills it.
        if cache.is_none() {
            prime(env, j, class).map_err(|e| format!("no map of faces, and {e}"))?;
            (cache, refresh) = scan();
        }
        Ok(Resolver {
            cache: cache.ok_or("no map of faces")?,
            refresh,
        })
    }

    /// Have the resolver resolve `gg sans` at 400 once, with the app as its
    /// context: its static method that returns a Typeface.
    fn prime(env: &Env, j: &Java, class: Obj) -> Result<(), String> {
        let class_class = env.class(c"java/lang/Class").ok_or("no Class")?;
        let method = env.class(c"java/lang/reflect/Method").ok_or("no Method")?;
        let declared = env
            .method(
                class_class,
                c"getDeclaredMethods",
                c"()[Ljava/lang/reflect/Method;",
            )
            .ok_or("no getDeclaredMethods")?;
        let returns = env
            .method(method, c"getReturnType", c"()Ljava/lang/Class;")
            .ok_or("no getReturnType")?;
        let count = env
            .method(method, c"getParameterCount", c"()I")
            .ok_or("no getParameterCount")?;
        let resolve = env
            .call(class, declared, &[])
            .map(|a| env.elements(a))
            .unwrap_or_default()
            .into_iter()
            .find(|m| {
                env.call(*m, returns, &[])
                    .is_some_and(|r| env.same(r, j.typeface))
                    && env.call_int(*m, count, &[]) == Some(4)
            })
            .ok_or("the resolver has no method that returns a Typeface")?;
        let thread = env
            .class(c"android/app/ActivityThread")
            .ok_or("no ActivityThread")?;
        let current = env
            .static_method(
                thread,
                c"currentApplication",
                c"()Landroid/app/Application;",
            )
            .ok_or("no currentApplication")?;
        let app = env
            .call_static(thread, current, &[])
            .ok_or("no application yet")?;
        let id = env.method_id(resolve);
        let family = env.string("gg sans").ok_or("no string")?;
        env.call_static(
            class,
            id,
            &[
                jni::obj(app),
                jni::obj(family),
                jni::int(400),
                jni::boolean(false),
            ],
        )
        .map(|_| ())
        .ok_or_else(|| "the resolver resolved nothing".into())
    }

    /// A Typeface for `source`'s faces. `None` when none loads.
    fn base(env: &Env, j: &Java, source: &Source) -> Option<Obj> {
        match source {
            Source::Files(paths) => {
                let version = env.class(c"android/os/Build$VERSION")?;
                if env.static_int(version, c"SDK_INT").unwrap_or(0) < 29 {
                    let from = env.static_method(
                        j.typeface,
                        c"createFromFile",
                        c"(Ljava/lang/String;)Landroid/graphics/Typeface;",
                    )?;
                    let path = env.string(&paths.first()?.to_string_lossy())?;
                    return env.call_static(j.typeface, from, &[jni::obj(path)]);
                }
                family(env, paths)
            }
            Source::Installed(name) => {
                let create = env.static_method(
                    j.typeface,
                    c"create",
                    c"(Ljava/lang/String;I)Landroid/graphics/Typeface;",
                )?;
                let tf = env.call_static(
                    j.typeface,
                    create,
                    &[jni::obj(env.string(name)?), jni::int(0)],
                )?;
                // A family the device doesn't have comes back as the
                // default, and the client keeps its own.
                let default =
                    env.static_field(j.typeface, c"DEFAULT", c"Landroid/graphics/Typeface;")?;
                (!env.same(tf, default)).then_some(tf)
            }
        }
    }

    /// One Typeface of the font files at `paths`, each face at the weight
    /// and slant its file declares, so `Typeface.create(.., weight, italic)`
    /// picks the closest.
    fn family(env: &Env, paths: &[PathBuf]) -> Option<Obj> {
        let file = env.class(c"java/io/File")?;
        let font_builder = env.class(c"android/graphics/fonts/Font$Builder")?;
        let build_font = env.method(font_builder, c"build", c"()Landroid/graphics/fonts/Font;")?;
        let fonts: Vec<Obj> = paths
            .iter()
            .filter_map(|p| {
                let path = env.string(&p.to_string_lossy())?;
                let f = env.construct(file, c"(Ljava/lang/String;)V", &[jni::obj(path)])?;
                let b = env.construct(font_builder, c"(Ljava/io/File;)V", &[jni::obj(f)])?;
                env.call(b, build_font, &[])
            })
            .collect();
        let family_builder = env.class(c"android/graphics/fonts/FontFamily$Builder")?;
        let fb = env.construct(
            family_builder,
            c"(Landroid/graphics/fonts/Font;)V",
            &[jni::obj(*fonts.first()?)],
        )?;
        let add = env.method(
            family_builder,
            c"addFont",
            c"(Landroid/graphics/fonts/Font;)Landroid/graphics/fonts/FontFamily$Builder;",
        )?;
        // A second face with the same style throws, and is left out.
        for f in &fonts[1..] {
            let _ = env.call(fb, add, &[jni::obj(*f)]);
        }
        let build_family = env.method(
            family_builder,
            c"build",
            c"()Landroid/graphics/fonts/FontFamily;",
        )?;
        let family = env.call(fb, build_family, &[])?;
        let fallback = env.class(c"android/graphics/Typeface$CustomFallbackBuilder")?;
        let tb = env.construct(
            fallback,
            c"(Landroid/graphics/fonts/FontFamily;)V",
            &[jni::obj(family)],
        )?;
        let build = env.method(fallback, c"build", c"()Landroid/graphics/Typeface;")?;
        env.call(tb, build, &[])
    }

    /// The face names under `prefix`: the client's set, and any other the
    /// client keeps.
    fn names(env: &Env, j: &Java, cache: Obj, prefix: &str) -> Vec<(String, i32, bool)> {
        let mut out = super::client_faces(prefix);
        let keys = env
            .call(cache, j.map_keys, &[])
            .and_then(|k| env.call(k, j.to_array, &[]))
            .map(|a| env.elements(a))
            .unwrap_or_default();
        for k in keys {
            if let Some(name) = env.text(k)
                && name.starts_with(prefix)
                && !out.iter().any(|(n, ..)| *n == name)
            {
                let (w, i) = super::face_style(&name);
                out.push((name, w, i));
            }
        }
        out
    }

    /// Put `plan`'s faces in the resolver's map, or the client's own back,
    /// and refresh the live text. One line on what was done.
    fn apply(env: &Env, class: &str, plan: &Plan) -> String {
        let Some(j) = java(env) else {
            return "the platform's classes are missing".into();
        };
        let r = match resolver(env, &j, class) {
            Ok(r) => r,
            Err(e) => return format!("{class}: {e}"),
        };
        let Some(m) = Measure::new(env, &j) else {
            return "no Paint to measure faces with".into();
        };
        let mut report = Vec::new();
        // Each face the map held and the one that replaces it, and for each
        // family the widths of the faces it had and the face it has now.
        let mut swaps: Vec<(Obj, Obj)> = Vec::new();
        let mut kinds = [Kind::default(), Kind::default()];
        for name in [c"DEFAULT", c"DEFAULT_BOLD"] {
            if let Some(d) = env.static_field(j.typeface, name, c"Landroid/graphics/Typeface;") {
                kinds[0].widths.push(m.width(d));
            }
        }
        let mut original = lock(&ORIGINAL);
        env.synchronized(r.cache, || {
            for (kind, role) in kinds.iter_mut().zip(plan) {
                let (prefix, source) = (role.prefix.as_str(), &role.source);
                let base = source.as_ref().and_then(|s| base(env, &j, s));
                let mut put = 0;
                for (name, weight, italic) in names(env, &j, r.cache, prefix) {
                    let Some(key) = env.string(&name) else {
                        continue;
                    };
                    if let Some(base) = base {
                        let face = m.styled(base, weight, italic);
                        let old = env.call(r.cache, j.map_put, &[jni::obj(key), jni::obj(face)]);
                        if let Some(o) = old.filter(|o| !env.same(*o, face)) {
                            swaps.push((o, face));
                            kind.widths.push(m.width(o));
                        }
                        original
                            .entry(name)
                            .or_insert_with(|| old.map_or(0, |o| env.global(o) as usize));
                        put += 1;
                        continue;
                    }
                    match original.remove(&name) {
                        Some(0) => {
                            let _ = env.call(r.cache, j.map_remove, &[jni::obj(key)]);
                        }
                        Some(o) => {
                            let back = env.local(o as Obj);
                            let ours =
                                env.call(r.cache, j.map_put, &[jni::obj(key), jni::obj(back)]);
                            if let Some(ours) = ours {
                                swaps.push((ours, back));
                                kind.widths.push(m.width(ours));
                            }
                            if weight == 400 && !italic {
                                kind.face = Some(back);
                            }
                            env.drop_global(o as Obj);
                        }
                        None => {}
                    }
                }
                if base.is_some() {
                    kind.face = base;
                }
                report.push(match (source, base) {
                    (None, _) => format!("{prefix}* the client's own"),
                    (Some(s), None) => format!("{prefix}* kept, {s:?} has no face"),
                    (Some(_), Some(_)) => format!("{prefix}* {put} faces"),
                });
            }
        });
        drop(original);
        let Some(views) = r.refresh.and_then(|f| views(env, &j, f)) else {
            report.push("no view map, so only new text has the faces".into());
            return report.join(", ");
        };
        report.push(refresh(env, &m, &swaps, &kinds, &views));
        report.join(", ")
    }

    /// A family's faces as a text view may hold them: the widths of a line
    /// in each face it had, and the face it has now.
    #[derive(Default)]
    struct Kind {
        widths: Vec<f32>,
        face: Option<Obj>,
    }

    /// Faces measured and made at a weight, through one `Paint`.
    struct Measure<'a> {
        paint: Obj,
        set: Obj,
        text_width: Obj,
        line: Obj,
        typeface: Obj,
        styled: Option<Obj>,
        weight: Option<Obj>,
        italic: Option<Obj>,
        default: Option<Obj>,
        env: &'a Env,
    }

    impl<'a> Measure<'a> {
        fn new(env: &'a Env, j: &Java) -> Option<Measure<'a>> {
            let paint_class = env.class(c"android/graphics/Paint")?;
            let paint = env.construct(paint_class, c"()V", &[])?;
            let size = env.method(paint_class, c"setTextSize", c"(F)V")?;
            env.call_void(paint, size, &[u64::from(40.0f32.to_bits())]);
            Some(Measure {
                paint,
                set: env.method(
                    paint_class,
                    c"setTypeface",
                    c"(Landroid/graphics/Typeface;)Landroid/graphics/Typeface;",
                )?,
                text_width: env.method(paint_class, c"measureText", c"(Ljava/lang/String;)F")?,
                line: env.string("The quick brown fox, 0123456789")?,
                typeface: j.typeface,
                styled: env.static_method(
                    j.typeface,
                    c"create",
                    c"(Landroid/graphics/Typeface;IZ)Landroid/graphics/Typeface;",
                ),
                weight: env.method(j.typeface, c"getWeight", c"()I"),
                italic: env.method(j.typeface, c"isItalic", c"()Z"),
                default: env.static_field(j.typeface, c"DEFAULT", c"Landroid/graphics/Typeface;"),
                env,
            })
        }

        fn env(&self) -> &'a Env {
            self.env
        }

        /// The width of a line in `tf` at 40 px; the default face for null.
        fn width(&self, tf: Obj) -> f32 {
            let env = self.env();
            let tf = if tf.is_null() {
                self.default.unwrap_or(tf)
            } else {
                tf
            };
            let _ = env.call(self.paint, self.set, &[jni::obj(tf)]);
            env.call_float(self.paint, self.text_width, &[jni::obj(self.line)])
                .unwrap_or(-1.0)
        }

        /// `base` at `weight`, italic or not.
        fn styled(&self, base: Obj, weight: i32, italic: bool) -> Obj {
            self.styled
                .and_then(|m| {
                    self.env().call_static(
                        self.typeface,
                        m,
                        &[jni::obj(base), jni::int(weight), jni::boolean(italic)],
                    )
                })
                .unwrap_or(base)
        }

        /// `tf`'s weight and slant; the default's for null.
        fn style(&self, tf: Obj) -> (i32, bool) {
            if tf.is_null() {
                return (400, false);
            }
            let env = self.env();
            (
                self.weight
                    .and_then(|m| env.call_int(tf, m, &[]))
                    .unwrap_or(400),
                self.italic
                    .and_then(|m| env.call_bool(tf, m, &[]))
                    .unwrap_or(false),
            )
        }
    }

    /// The values of `o`'s own fields.
    fn fields_of(env: &Env, o: Obj) -> Vec<Obj> {
        let get_class = env
            .class(c"java/lang/Object")
            .and_then(|c| env.method(c, c"getClass", c"()Ljava/lang/Class;"));
        let declared = env
            .class(c"java/lang/Class")
            .and_then(|c| env.method(c, c"getDeclaredFields", c"()[Ljava/lang/reflect/Field;"));
        let field = env.class(c"java/lang/reflect/Field");
        let accessible = field.and_then(|f| env.method(f, c"setAccessible", c"(Z)V"));
        let get =
            field.and_then(|f| env.method(f, c"get", c"(Ljava/lang/Object;)Ljava/lang/Object;"));
        let (Some(get_class), Some(declared), Some(accessible), Some(get)) =
            (get_class, declared, accessible, get)
        else {
            return Vec::new();
        };
        let Some(fields) = env
            .call(o, get_class, &[])
            .and_then(|c| env.call(c, declared, &[]))
        else {
            return Vec::new();
        };
        env.elements(fields)
            .into_iter()
            .filter_map(|f| {
                env.call_void(f, accessible, &[jni::boolean(true)]);
                env.call(f, get, &[jni::obj(o)])
            })
            .collect()
    }

    /// Every view of the client's UI manager: the map of views by node id
    /// held by the object the refresh belongs to.
    fn views(env: &Env, j: &Java, refresh: Obj) -> Option<Vec<Obj>> {
        let view = env.class(c"android/view/View")?;
        let hash_map = env.class(c"java/util/HashMap")?;
        for owner in fields_of(env, refresh) {
            for m in fields_of(env, owner) {
                if !env.is_instance(m, hash_map) {
                    continue;
                }
                let views = env
                    .call(m, j.map_values, &[])
                    .and_then(|c| env.call(c, j.to_array, &[]))
                    .map(|a| env.elements(a))
                    .unwrap_or_default();
                if views.first().is_some_and(|v| env.is_instance(*v, view)) {
                    return Some(views);
                }
            }
        }
        None
    }

    /// The text classes and methods [`refresh`] calls.
    struct TextApi {
        text_view: Obj,
        edit_text: Obj,
        spanned: Obj,
        spannable_string: Obj,
        typeface_span: Obj,
        get_tf: Obj,
        set_tf: Obj,
        get_text: Obj,
        set_text: Obj,
        length: Obj,
        get_spans: Obj,
        start: Obj,
        end: Obj,
        flags: Obj,
        remove: Obj,
        set_span: Obj,
        span_tf: Obj,
    }

    fn text_api(env: &Env) -> Option<TextApi> {
        let text_view = env.class(c"android/widget/TextView")?;
        let spanned = env.class(c"android/text/Spanned")?;
        let spannable = env.class(c"android/text/Spannable")?;
        let typeface_span = env.class(c"android/text/style/TypefaceSpan")?;
        let char_sequence = env.class(c"java/lang/CharSequence")?;
        let m = |c: Obj, name: &CStr, sig: &CStr| env.method(c, name, sig);
        Some(TextApi {
            text_view,
            edit_text: env.class(c"android/widget/EditText")?,
            spanned,
            spannable_string: env.class(c"android/text/SpannableString")?,
            typeface_span,
            get_tf: m(text_view, c"getTypeface", c"()Landroid/graphics/Typeface;")?,
            set_tf: m(text_view, c"setTypeface", c"(Landroid/graphics/Typeface;)V")?,
            get_text: m(text_view, c"getText", c"()Ljava/lang/CharSequence;")?,
            set_text: m(text_view, c"setText", c"(Ljava/lang/CharSequence;)V")?,
            length: m(char_sequence, c"length", c"()I")?,
            get_spans: m(
                spanned,
                c"getSpans",
                c"(IILjava/lang/Class;)[Ljava/lang/Object;",
            )?,
            start: m(spanned, c"getSpanStart", c"(Ljava/lang/Object;)I")?,
            end: m(spanned, c"getSpanEnd", c"(Ljava/lang/Object;)I")?,
            flags: m(spanned, c"getSpanFlags", c"(Ljava/lang/Object;)I")?,
            remove: m(spannable, c"removeSpan", c"(Ljava/lang/Object;)V")?,
            set_span: m(spannable, c"setSpan", c"(Ljava/lang/Object;III)V")?,
            span_tf: m(
                typeface_span,
                c"getTypeface",
                c"()Landroid/graphics/Typeface;",
            )?,
        })
    }

    /// Give every text view, and every typeface span in its text, the face
    /// of the family it draws now: the face that replaced its own, or, for
    /// a face the client styled from its own (a weight, a slant), the new
    /// family's face at that weight and slant. A face is told apart by the
    /// width of a line in it: the code family's first, then the primary
    /// family's, which also takes text in the system's default face. Faces
    /// of neither, such as icon fonts, keep theirs. One line on what moved.
    fn refresh(
        env: &Env,
        m: &Measure<'_>,
        swaps: &[(Obj, Obj)],
        kinds: &[Kind; 2],
        views: &[Obj],
    ) -> String {
        let Some(t) = text_api(env) else {
            return "the platform's text classes are missing".into();
        };
        let same = |a: f32, b: f32| (a - b).abs() < 0.01;
        let new_of = |tf: Obj| -> Option<Obj> {
            if let Some((_, new)) = swaps.iter().find(|(old, _)| env.same(*old, tf)) {
                return Some(*new);
            }
            let w = m.width(tf);
            let kind = [&kinds[1], &kinds[0]]
                .into_iter()
                .find(|k| k.widths.iter().any(|x| same(*x, w)))?;
            let face = kind.face?;
            if env.same(face, tf) {
                return None;
            }
            let (weight, italic) = m.style(tf);
            Some(m.styled(face, weight, italic))
        };
        let (mut faces, mut texts, mut seen) = (0, 0, 0);
        let mut one = |v: Obj| {
            if !env.is_instance(v, t.text_view) {
                return;
            }
            seen += 1;
            let tf = env.call(v, t.get_tf, &[]).unwrap_or(std::ptr::null_mut());
            if let Some(new) = new_of(tf)
                && env.call_void(v, t.set_tf, &[jni::obj(new)])
            {
                faces += 1;
            }
            // A field's text is the user's, and keeps its spans.
            if !env.is_instance(v, t.edit_text) && respan(env, &t, v, &new_of) {
                texts += 1;
            }
        };
        for &v in views {
            env.frame(64, || one(v));
        }
        // Views the map doesn't hold, such as another screen's, are in the
        // window under the same root.
        let root = env
            .class(c"android/view/View")
            .and_then(|c| env.method(c, c"getRootView", c"()Landroid/view/View;"))
            .and_then(|m| env.call(*views.first()?, m, &[]));
        let mut walked = 0;
        if let (Some(root), Some(group)) = (root, Group::new(env)) {
            walk(env, &group, root, &mut |v| {
                walked += 1;
                env.frame(64, || one(v));
            });
        }
        format!(
            "{faces} of {seen} text views and the spans of {texts} texts moved to the new faces ({} views held, {walked} in the window)",
            views.len()
        )
    }

    /// Give the typeface spans in a text view's text the faces `new_of`
    /// answers for theirs, through a copy of the text set back. True if
    /// any moved.
    fn respan(env: &Env, t: &TextApi, v: Obj, new_of: &dyn Fn(Obj) -> Option<Obj>) -> bool {
        let Some(text) = env
            .call(v, t.get_text, &[])
            .filter(|s| env.is_instance(*s, t.spanned))
        else {
            return false;
        };
        let len = env.call_int(text, t.length, &[]).unwrap_or(0);
        let spans = env
            .call(
                text,
                t.get_spans,
                &[jni::int(0), jni::int(len), jni::obj(t.typeface_span)],
            )
            .map(|a| env.elements(a))
            .unwrap_or_default();
        let hits: Vec<(Obj, Obj)> = spans
            .into_iter()
            .filter_map(|s| {
                let tf = env.call(s, t.span_tf, &[])?;
                Some((s, new_of(tf)?))
            })
            .collect();
        if hits.is_empty() {
            return false;
        }
        let Some(copy) = env.construct(
            t.spannable_string,
            c"(Ljava/lang/CharSequence;)V",
            &[jni::obj(text)],
        ) else {
            return false;
        };
        for (span, new) in hits {
            let at = |m: Obj| env.call_int(copy, m, &[jni::obj(span)]).unwrap_or(-1);
            let (a, b, f) = (at(t.start), at(t.end), at(t.flags));
            let Some(replacement) = env.construct(
                t.typeface_span,
                c"(Landroid/graphics/Typeface;)V",
                &[jni::obj(new)],
            ) else {
                continue;
            };
            if a >= 0 && b >= a {
                env.call_void(copy, t.remove, &[jni::obj(span)]);
                env.call_void(
                    copy,
                    t.set_span,
                    &[jni::obj(replacement), jni::int(a), jni::int(b), jni::int(f)],
                );
            }
        }
        env.call_void(v, t.set_text, &[jni::obj(copy)])
    }

    /// A `ViewGroup`'s class and its children.
    struct Group {
        class: Obj,
        count: Obj,
        child: Obj,
    }

    impl Group {
        fn new(env: &Env) -> Option<Group> {
            let class = env.class(c"android/view/ViewGroup")?;
            Some(Group {
                class,
                count: env.method(class, c"getChildCount", c"()I")?,
                child: env.method(class, c"getChildAt", c"(I)Landroid/view/View;")?,
            })
        }
    }

    /// Call `f` on `v` and every view under it, freeing each child's
    /// references once its subtree is done.
    fn walk(env: &Env, g: &Group, v: Obj, f: &mut dyn FnMut(Obj)) {
        f(v);
        if !env.is_instance(v, g.class) {
            return;
        }
        let n = env.call_int(v, g.count, &[]).unwrap_or(0);
        for i in 0..n {
            env.frame(16, || {
                if let Some(c) = env.call(v, g.child, &[jni::int(i)]) {
                    walk(env, g, c, f);
                }
            });
        }
    }
}

#[cfg(target_os = "ios")]
mod imp {
    use std::collections::{BTreeMap, BTreeSet};
    use std::ffi::{CStr, CString, c_char, c_void};
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    type Id = *mut c_void;
    type Sel = *const c_void;
    type CfRef = *const c_void;

    unsafe extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn object_getClass(obj: Id) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn class_getClassMethod(cls: Id, sel: Sel) -> *mut c_void;
        fn method_setImplementation(m: *mut c_void, imp: *const c_void) -> *const c_void;
        fn objc_msgSend();
        fn CFDataCreate(alloc: CfRef, bytes: *const u8, len: isize) -> CfRef;
        fn CGDataProviderCreateWithCFData(data: CfRef) -> CfRef;
        fn CGFontCreateWithDataProvider(provider: CfRef) -> CfRef;
        fn CTFontManagerRegisterGraphicsFont(font: CfRef, error: *mut CfRef) -> bool;
        fn CGFontCopyPostScriptName(font: CfRef) -> CfRef;
        fn CFStringGetCString(s: CfRef, buf: *mut c_char, len: isize, encoding: u32) -> bool;
    }

    /// The registered faces by family, PostScript names.
    static REGISTERED: Mutex<BTreeMap<String, Vec<String>>> = Mutex::new(BTreeMap::new());
    /// The client's family prefix (lowercase, `ggsans`) to the theme's
    /// PostScript name that answers it.
    static ANSWER: Mutex<Vec<(&'static str, Vec<String>)>> = Mutex::new(Vec::new());
    /// Names the host asked for, logged once each.
    static ASKED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());
    static ORIGINAL: AtomicUsize = AtomicUsize::new(0);

    fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn sel(name: &CStr) -> Sel {
        unsafe { sel_registerName(name.as_ptr()) }
    }

    /// Register one font file. Its PostScript name.
    fn register(bytes: &[u8]) -> Option<String> {
        unsafe {
            let data = CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
            if data.is_null() {
                return None;
            }
            let font = CGFontCreateWithDataProvider(CGDataProviderCreateWithCFData(data));
            if font.is_null() {
                return None;
            }
            let mut err: CfRef = std::ptr::null();
            CTFontManagerRegisterGraphicsFont(font, &raw mut err);
            let ps = CGFontCopyPostScriptName(font);
            let mut buf = [0 as c_char; 256];
            if ps.is_null() || !CFStringGetCString(ps, buf.as_mut_ptr(), 256, 0x0800_0100) {
                return None;
            }
            Some(CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
        }
    }

    type FontWithName = unsafe extern "C" fn(Id, Sel, Id, f64) -> Id;

    unsafe fn nsstring(s: &str) -> Id {
        let send: unsafe extern "C" fn(Id, Sel, *const c_char) -> Id =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        let c = CString::new(s).unwrap_or_default();
        unsafe {
            send(
                objc_getClass(c"NSString".as_ptr()),
                sel(c"stringWithUTF8String:"),
                c.as_ptr(),
            )
        }
    }

    unsafe fn utf8(s: Id) -> String {
        if s.is_null() {
            return String::new();
        }
        let send: unsafe extern "C" fn(Id, Sel) -> *const c_char =
            unsafe { std::mem::transmute(objc_msgSend as *const ()) };
        let p = unsafe { send(s, sel(c"UTF8String")) };
        if p.is_null() {
            return String::new();
        }
        unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned()
    }

    /// `+[UIFont fontWithName:size:]`, answering the client's families
    /// with the theme's faces.
    unsafe extern "C" fn font_with_name(cls: Id, cmd: Sel, name: Id, size: f64) -> Id {
        let original: FontWithName =
            unsafe { std::mem::transmute(ORIGINAL.load(Ordering::SeqCst)) };
        let asked = unsafe { utf8(name) };
        {
            let mut seen = lock(&ASKED);
            if seen.len() < 64 && seen.insert(asked.clone()) {
                super::super::log(&format!("fonts: the host asks for {asked:?}"));
            }
        }
        let key = asked.to_ascii_lowercase().replace([' ', '-'], "");
        let bold = key.contains("bold");
        let answer = lock(&ANSWER)
            .iter()
            .find(|(prefix, _)| key.starts_with(prefix))
            .map(|(_, faces)| {
                // A bold face for the client's bold weights, when the theme
                // has one.
                faces
                    .iter()
                    .find(|f| f.to_ascii_lowercase().contains("bold") == bold)
                    .unwrap_or(&faces[0])
                    .clone()
            });
        if let Some(ps) = answer {
            let font = unsafe { original(cls, cmd, nsstring(&ps), size) };
            if !font.is_null() {
                return font;
            }
        }
        unsafe { original(cls, cmd, name, size) }
    }

    fn swizzle() -> bool {
        if ORIGINAL.load(Ordering::SeqCst) != 0 {
            return true;
        }
        unsafe {
            let class = objc_getClass(c"UIFont".as_ptr());
            if class.is_null() {
                return false;
            }
            let m = class_getClassMethod(class, sel(c"fontWithName:size:"));
            if m.is_null() {
                return false;
            }
            let _ = object_getClass;
            let old = method_setImplementation(m, font_with_name as *const c_void);
            ORIGINAL.store(old as usize, Ordering::SeqCst);
        }
        super::super::log("fonts: answering +[UIFont fontWithName:size:]");
        true
    }

    pub(super) fn set(faces: &super::Faces, files: &[(String, std::sync::Arc<[u8]>)]) -> bool {
        if !swizzle() {
            return false;
        }
        let mut registered = lock(&REGISTERED);
        for (family, bytes) in files {
            let names = registered.entry(family.clone()).or_default();
            if let Some(ps) = register(bytes)
                && !names.contains(&ps)
            {
                super::super::log(&format!("fonts: registered {family} as {ps}"));
                names.push(ps);
            }
        }
        // An installed family the theme names, by its own name, when the
        // theme brings no file for it.
        let face = |family: &Option<String>| -> Option<Vec<String>> {
            let f = family.as_ref()?;
            Some(
                registered
                    .get(f)
                    .filter(|n| !n.is_empty())
                    .cloned()
                    .unwrap_or_else(|| vec![f.clone()]),
            )
        };
        let mut answer = Vec::new();
        if let Some(ps) = face(&faces.code) {
            answer.push(("ggmono", ps));
        }
        if let Some(ps) = face(&faces.primary) {
            answer.push(("ggsans", ps));
        }
        *lock(&ANSWER) = answer;
        true
    }
}
