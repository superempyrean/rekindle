//! A theme's emoji fetched from its pack's URL (`emoji.url`), for the emoji
//! the pack has no file for.
//!
//! A client asks for the emoji it shows, by name ([`EmojiFetch::want`]),
//! and a worker thread fetches each one once. The URL is `https`, on a
//! public name, as for a plugin's `network` hosts, and the reply is an SVG
//! (`image/svg+xml`) of at most [`MAX_BYTES`]. One URL fetches at most
//! [`MAX_FILES`] emoji. A fetched file is kept on disk under the hash of
//! its URL, with the hash of its bytes, and its URL is listed in
//! [`INDEX`]. The first time a launch sees a pack's URL it loads every file
//! it kept for it, before the client asks for any.
//! An emoji that can't be fetched keeps the client's own.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use sha2::{Digest, Sha256};

use crate::model::assets::{Asset, ThemeAssets, emoji_name, emoji_placeholder, emoji_url};
use crate::net::{HttpRequest, Method, NetClient, NetLimits};

/// The largest emoji file fetched.
pub const MAX_BYTES: usize = 256 * 1024;
/// The most emoji one pack's URL fetches, those that failed included.
pub const MAX_FILES: usize = 4096;
/// The file in the fetcher's dir that lists the URL of each file kept.
pub const INDEX: &str = "fetched.txt";

/// The emoji fetched so far, and those waiting.
pub struct EmojiFetch {
    shared: Arc<Shared>,
}

struct Shared {
    dir: PathBuf,
    net: Box<dyn NetClient>,
    state: Mutex<State>,
    wake: Condvar,
}

#[derive(Default)]
struct State {
    /// Each URL asked for: its file, or `None` when it couldn't be fetched.
    done: BTreeMap<String, Option<Asset>>,
    /// URLs waiting for the worker.
    queue: VecDeque<String>,
    /// How many URLs each template has asked for.
    asked: BTreeMap<String, usize>,
    /// Each template's URL for each emoji name asked for or kept. One URL
    /// can serve two names: `{codepoints_noto}` leaves out every `fe0f`.
    names: BTreeMap<String, BTreeMap<String, String>>,
    /// The templates whose kept files were loaded.
    loaded: BTreeSet<String>,
    /// Counts the files fetched, so a reader can tell new ones arrived.
    generation: u64,
    worker: bool,
}

impl EmojiFetch {
    /// Keep the files in `dir`, and fetch them through `net`.
    pub fn new(dir: PathBuf, net: Box<dyn NetClient>) -> EmojiFetch {
        EmojiFetch {
            shared: Arc::new(Shared {
                dir,
                net,
                state: Mutex::new(State::default()),
                wake: Condvar::new(),
            }),
        }
    }

    /// Fetch emoji `names` from `template`, an `https` URL with
    /// `{codepoints}`, unless they were asked for before. A name that isn't
    /// an emoji's, or a URL this fetches nothing from, is left out.
    pub fn want(&self, template: &str, names: impl IntoIterator<Item = String>) {
        if check_url(template).is_err() {
            return;
        }
        let mut state = self.lock();
        if state.loaded.insert(template.to_string()) {
            self.shared.load_kept(&mut state, template);
        }
        let mut queued = false;
        for name in names {
            let Some(name) = emoji_name(&name) else {
                continue;
            };
            let url = emoji_url(template, &name);
            let named = state
                .names
                .entry(template.to_string())
                .or_default()
                .insert(name.clone(), url.clone())
                .is_none();
            if state.done.contains_key(&url) || state.queue.contains(&url) {
                if named && state.done.get(&url).is_some_and(Option::is_some) {
                    // A kept file the client asks for by another name.
                    state.generation += 1;
                    self.shared.index(&url, &[name]);
                }
                continue;
            }
            let asked = state.asked.entry(template.to_string()).or_default();
            if *asked >= MAX_FILES {
                break;
            }
            *asked += 1;
            if let Some(file) = self.shared.cached(&url) {
                state.done.insert(url, Some(file));
                state.generation += 1;
                continue;
            }
            state.queue.push_back(url);
            queued = true;
        }
        if queued && !state.worker {
            state.worker = true;
            let shared = self.shared.clone();
            let started = std::thread::Builder::new()
                .name("rekindle-emoji".into())
                .spawn(move || shared.work());
            if started.is_err() {
                state.worker = false;
            }
        }
        if queued {
            self.shared.wake.notify_one();
        }
    }

    /// The files fetched from `template`, by emoji name.
    pub fn files(&self, template: &str) -> BTreeMap<String, Asset> {
        let state = self.lock();
        let Some(names) = state.names.get(template) else {
            return BTreeMap::new();
        };
        names
            .iter()
            .filter_map(|(name, url)| Some((name.clone(), state.done.get(url)?.clone()?)))
            .collect()
    }

    /// Changes whenever a file arrives.
    pub fn generation(&self) -> u64 {
        self.lock().generation
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared.lock()
    }

    /// Ask for the emoji `names` a client shows from each theme in `assets`
    /// with a URL, those its pack has no file for.
    pub fn want_for(&self, assets: &[(String, ThemeAssets)], names: &BTreeSet<String>) {
        for (_, a) in assets {
            if let Some(url) = &a.emoji_url {
                let missing = names
                    .iter()
                    .filter(|n| emoji_name(n).is_none_or(|k| !a.emoji.contains_key(&k)));
                self.want(url, missing.cloned());
            }
        }
    }

    /// `assets` with the files fetched for each theme's URL added to its
    /// pack. A file of the pack's own wins.
    pub fn add_to(&self, assets: &mut [(String, ThemeAssets)]) {
        for (_, a) in assets {
            if let Some(url) = &a.emoji_url {
                for (name, file) in self.files(url) {
                    a.emoji.entry(name).or_insert(file);
                }
            }
        }
    }
}

impl Shared {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn work(&self) {
        loop {
            let url = {
                let mut state = self.lock();
                loop {
                    if let Some(url) = state.queue.pop_front() {
                        break url;
                    }
                    let (s, timeout) = self
                        .wake
                        .wait_timeout(state, std::time::Duration::from_mins(1))
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    state = s;
                    if timeout.timed_out() && state.queue.is_empty() {
                        state.worker = false;
                        return;
                    }
                }
            };
            let file = self.fetch(&url).map(Asset::from);
            if let Some(f) = &file {
                // The names the client asked for, since a URL can't give
                // back a `fe0f` that `{codepoints_noto}` left out.
                let names: Vec<String> = self
                    .lock()
                    .names
                    .values()
                    .flat_map(|m| m.iter().filter(|(_, u)| **u == url).map(|(n, _)| n.clone()))
                    .collect();
                self.keep(&url, f, &names);
            }
            let mut state = self.lock();
            state.generation += u64::from(file.is_some());
            state.done.insert(url, file);
        }
    }

    /// `url`'s SVG, or `None` when the reply isn't one.
    fn fetch(&self, url: &str) -> Option<Vec<u8>> {
        let limits = NetLimits {
            max_response_bytes: MAX_BYTES,
            ..NetLimits::default()
        };
        let req = HttpRequest {
            method: Method::Get,
            url: url.to_string(),
            headers: vec![("Accept".into(), "image/svg+xml".into())],
            body: None,
        };
        let resp = self.net.send(&req, &limits).ok()?;
        let svg = resp.headers.iter().any(|(k, v)| {
            k.eq_ignore_ascii_case("content-type")
                && v.trim().to_ascii_lowercase().starts_with("image/svg+xml")
        });
        (resp.status == 200 && svg && resp.body.len() <= MAX_BYTES).then_some(resp.body)
    }

    /// The file kept for `url`, if its bytes still have the hash kept with
    /// them.
    fn cached(&self, url: &str) -> Option<Asset> {
        let (file, sum) = self.paths(url);
        let bytes = std::fs::read(file).ok()?;
        let kept = std::fs::read_to_string(sum).ok()?;
        (kept.trim() == hex(&Sha256::digest(&bytes)) && bytes.len() <= MAX_BYTES)
            .then(|| bytes.into())
    }

    fn keep(&self, url: &str, bytes: &[u8], names: &[String]) {
        let (file, sum) = self.paths(url);
        let kept = std::fs::create_dir_all(&self.dir)
            .and_then(|()| std::fs::write(&file, bytes))
            .and_then(|()| std::fs::write(&sum, hex(&Sha256::digest(bytes))));
        if kept.is_ok() {
            self.index(url, names);
        }
    }

    /// List `url` in the index, with the names it answers.
    fn index(&self, url: &str, names: &[String]) {
        use std::io::Write as _;
        let line = names.iter().fold(url.to_string(), |mut l, n| {
            l.push('\t');
            l.push_str(n);
            l
        });
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.dir.join(INDEX))
            .and_then(|mut f| writeln!(f, "{line}"));
    }

    /// Load the files kept for `template`'s URLs on an earlier launch.
    fn load_kept(&self, state: &mut State, template: &str) {
        let Ok(index) = std::fs::read_to_string(self.dir.join(INDEX)) else {
            return;
        };
        let Some((head, tail)) = emoji_placeholder(template).and_then(|p| template.split_once(p))
        else {
            return;
        };
        for line in index.lines() {
            // The URL, then the names it was fetched for.
            let mut fields = line.trim().split('\t');
            let url = fields.next().unwrap_or_default();
            let Some(parsed) = url
                .strip_prefix(head)
                .and_then(|r| r.strip_suffix(tail))
                .and_then(emoji_name)
            else {
                continue;
            };
            let mut names: Vec<String> = fields.filter_map(emoji_name).collect();
            if names.is_empty() {
                names.push(parsed);
            }
            if state.done.get(url).is_some_and(Option::is_some) {
                let kept = state.names.entry(template.to_string()).or_default();
                for name in names {
                    kept.insert(name, url.to_string());
                }
                continue;
            }
            let asked = state.asked.entry(template.to_string()).or_default();
            if *asked >= MAX_FILES {
                break;
            }
            if let Some(file) = self.cached(url) {
                *asked += 1;
                let kept = state.names.entry(template.to_string()).or_default();
                for name in names {
                    kept.insert(name, url.to_string());
                }
                state.done.insert(url.to_string(), Some(file));
                state.generation += 1;
            }
        }
    }

    fn paths(&self, url: &str) -> (PathBuf, PathBuf) {
        let key = hex(&Sha256::digest(url.as_bytes()));
        let at = |ext: &str| Path::new(&self.dir).join(format!("{key}.{ext}"));
        (at("svg"), at("sha256"))
    }
}

/// Whether `template` is a URL emoji are fetched from: `https`, without a
/// user or password, on a public name.
pub fn check_url(template: &str) -> Result<(), String> {
    if emoji_placeholder(template).is_none() {
        return Err("the URL has no `{codepoints}` or `{codepoints_noto}`".into());
    }
    let url = emoji_url(template, "1f525");
    let req = HttpRequest {
        method: Method::Get,
        url,
        headers: Vec::new(),
        body: None,
    };
    let any = BTreeSet::from([crate::manifest::ANY_HOST.to_string()]);
    crate::net::check_request(&req, &any, &NetLimits::default())
        .map(|_| ())
        .map_err(|e| e.to_string())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::{HttpError, HttpResponse};

    /// Answers each URL from a table, and counts the requests.
    struct Table(
        BTreeMap<String, (u16, &'static str, Vec<u8>)>,
        Arc<Mutex<usize>>,
    );

    impl NetClient for Table {
        fn send(&self, req: &HttpRequest, _: &NetLimits) -> Result<HttpResponse, HttpError> {
            *self.1.lock().unwrap() += 1;
            let (status, kind, body) = self
                .0
                .get(&req.url)
                .cloned()
                .ok_or(HttpError::Transport("no route".into()))?;
            Ok(HttpResponse {
                status,
                headers: vec![("Content-Type".into(), kind.into())],
                body,
            })
        }
    }

    /// A directory of its own, removed after the test.
    struct Dir(PathBuf);

    impl Dir {
        fn new() -> Dir {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::env::temp_dir().join(format!("rk-emoji-{}-{n}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            Dir(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const T: &str = "https://packs.example/e/{codepoints}.svg";

    fn fetcher(dir: &Path) -> (EmojiFetch, Arc<Mutex<usize>>) {
        let url = |n: &str| format!("https://packs.example/e/{n}.svg");
        let table = BTreeMap::from([
            (url("1f525"), (200, "image/svg+xml", b"<svg/>".to_vec())),
            (url("2764"), (200, "image/png", b"PNG".to_vec())),
            (url("1f600"), (404, "image/svg+xml", b"<svg/>".to_vec())),
            (
                url("1f601"),
                (200, "image/svg+xml", vec![b' '; MAX_BYTES + 1]),
            ),
        ]);
        let n = Arc::new(Mutex::new(0));
        (
            EmojiFetch::new(dir.to_path_buf(), Box::new(Table(table, n.clone()))),
            n,
        )
    }

    fn settle(f: &EmojiFetch, n: usize) {
        for _ in 0..200 {
            if f.lock().done.len() >= n {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        panic!("not fetched");
    }

    #[test]
    fn only_an_svg_reply_is_kept_and_the_next_fetch_reads_the_disk() {
        let dir = Dir::new();
        let (f, asked) = fetcher(dir.path());
        let names = ["1f525", "2764-fe0f", "1f600", "1f601", "fire"].map(String::from);
        f.want(T, names);
        settle(&f, 4);
        let files = f.files(T);
        assert_eq!(files.keys().collect::<Vec<_>>(), ["1f525"]);
        assert_eq!(&*files["1f525"], b"<svg/>");
        assert_eq!(*asked.lock().unwrap(), 4);
        // Asked again, nothing is fetched.
        f.want(T, ["1f525".to_string(), "1f600".to_string()]);
        assert_eq!(*asked.lock().unwrap(), 4);
        // A new launch has the file from the disk.
        let (again, asked) = fetcher(dir.path());
        again.want(T, ["1f525".to_string()]);
        assert_eq!(&*again.files(T)["1f525"], b"<svg/>");
        assert_eq!(*asked.lock().unwrap(), 0);
        // A new launch that sees the URL loads its kept files before the
        // client asks for them.
        let (fresh, asked) = fetcher(dir.path());
        fresh.want(T, []);
        assert_eq!(fresh.files(T).keys().collect::<Vec<_>>(), ["1f525"]);
        assert_eq!(*asked.lock().unwrap(), 0);
        // A changed file on disk is fetched again.
        let (file, _) = again.shared.paths("https://packs.example/e/1f525.svg");
        std::fs::write(file, b"<svg>changed</svg>").unwrap();
        let (third, asked) = fetcher(dir.path());
        third.want(T, ["1f525".to_string()]);
        settle(&third, 1);
        assert_eq!(*asked.lock().unwrap(), 1);
    }

    #[test]
    fn noto_names_keycaps_and_joined_sequences_its_own_way() {
        const NOTO: &str = "https://packs.example/n/emoji_u{codepoints_noto}.svg";
        assert_eq!(
            emoji_url(NOTO, "31-20e3"),
            "https://packs.example/n/emoji_u0031_20e3.svg"
        );
        assert_eq!(
            emoji_url(NOTO, "1f3f3-fe0f-200d-1f308"),
            "https://packs.example/n/emoji_u1f3f3_200d_1f308.svg"
        );
        assert_eq!(
            emoji_url(T, "31-20e3"),
            "https://packs.example/e/31-20e3.svg"
        );
        let svg = || (200, "image/svg+xml", b"<svg/>".to_vec());
        let table = BTreeMap::from([
            (
                "https://packs.example/n/emoji_u0031_20e3.svg".to_string(),
                svg(),
            ),
            (
                "https://packs.example/n/emoji_u1f3f3_200d_1f308.svg".to_string(),
                svg(),
            ),
        ]);
        let dir = Dir::new();
        let n = Arc::new(Mutex::new(0));
        let f = EmojiFetch::new(dir.path().to_path_buf(), Box::new(Table(table.clone(), n)));
        f.want(NOTO, ["31-20e3", "1f3f3-fe0f-200d-1f308"].map(String::from));
        settle(&f, 2);
        assert_eq!(
            f.files(NOTO).keys().collect::<Vec<_>>(),
            ["1f3f3-fe0f-200d-1f308", "31-20e3"]
        );
        // The next launch has both from the disk, by the names the client
        // asked for, before it asks again.
        let n = Arc::new(Mutex::new(0));
        let again = EmojiFetch::new(
            dir.path().to_path_buf(),
            Box::new(Table(table.clone(), n.clone())),
        );
        again.want(NOTO, []);
        assert!(again.files(NOTO).contains_key("1f3f3-fe0f-200d-1f308"));
        assert_eq!(*n.lock().unwrap(), 0);
        // A file kept without its name is listed again under the name the
        // client asks for.
        let old = Dir::new();
        let n = Arc::new(Mutex::new(0));
        let kept = EmojiFetch::new(old.path().to_path_buf(), Box::new(Table(table.clone(), n)));
        let flag = "https://packs.example/n/emoji_u1f3f3_200d_1f308.svg";
        kept.shared.keep(flag, b"<svg/>", &[]);
        kept.want(NOTO, ["1f3f3-fe0f-200d-1f308".to_string()]);
        let n = Arc::new(Mutex::new(0));
        let next = EmojiFetch::new(old.path().to_path_buf(), Box::new(Table(table, n)));
        next.want(NOTO, []);
        assert!(next.files(NOTO).contains_key("1f3f3-fe0f-200d-1f308"));
    }

    #[test]
    fn a_url_is_https_on_a_public_name() {
        assert!(check_url(T).is_ok());
        for bad in [
            "http://packs.example/{codepoints}.svg",
            "https://192.168.1.2/{codepoints}.svg",
            "https://[::1]/{codepoints}.svg",
            "https://localhost/{codepoints}.svg",
            "https://nas.local/{codepoints}.svg",
            "https://router/{codepoints}.svg",
            "https://u:p@packs.example/{codepoints}.svg",
        ] {
            assert!(check_url(bad).is_err(), "{bad}");
        }
        let dir = Dir::new();
        let (f, asked) = fetcher(dir.path());
        f.want("https://localhost/{codepoints}.svg", ["1f525".to_string()]);
        assert_eq!(*asked.lock().unwrap(), 0);
        assert!(f.lock().queue.is_empty());
    }
}
