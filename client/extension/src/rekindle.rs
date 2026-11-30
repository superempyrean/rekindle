//! [`Rekindle`]: the plugin [`Runtime`] and rekindle's own work around it.
//!
//! That is loading installed and dev plugins, first-party updates and the
//! blocklist (checked in the background, applied in [`Rekindle::poll`]),
//! rekindle's own settings panel ([`rekindle_plugin_host::manager`]: turning
//! plugins on and off, installing from a file or the store, reviews), the
//! network guard and fault toasts.
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, mpsc};

use anyhow::{Context as _, Result, bail};
use rekindle_plugin_host::api::{Target, UserRef};
use rekindle_plugin_host::backend::gateway::Dispatch;
use rekindle_plugin_host::backend::gateway::echo::Echoes;
use rekindle_plugin_host::backend::gateway::outgoing;
use rekindle_plugin_host::home::{Home, InstallState};
use rekindle_plugin_host::manager::{self, DevPlugin, Effect, Manager, Synced};
use rekindle_plugin_host::model::{LogLevel, LogRecord, Mods, ToastKind, UiEvent};
use rekindle_plugin_host::net::{
    HttpError, HttpRequest, HttpResponse, NetClient, NetLimits, UreqClient,
};
use rekindle_plugin_host::runtime::{LoadTimes, PluginInfo, Status, StorageLocation};
use rekindle_plugin_host::store::Download;
use rekindle_plugin_host::updates::{self, Outcome, Updater};
use rekindle_plugin_host::{ClientBackend as _, Runtime, SharedBackend, Trust};
use rekindle_plugin_host::{theme, theme_import};

use crate::ExtArgs;
use crate::backend::DetourBackend;
use crate::picker::{Picked, Picker};

/// Where a plugin came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Origin {
    /// The user's home.
    Installed,
    /// A file the host named, loaded as first-party.
    Dev,
}

/// A plugin this session knows of, loaded or not.
struct Source {
    origin: Origin,
    path: PathBuf,
    /// Known once the plugin has loaded.
    id: Option<String>,
    /// Why it didn't load.
    error: Option<String>,
    /// False once the user turned it off for the session.
    enabled: bool,
}

impl Source {
    fn new(origin: Origin, path: PathBuf, id: Option<String>, error: Option<String>) -> Self {
        Self {
            origin,
            path,
            id,
            error,
            enabled: true,
        }
    }
}

/// How many filtered dispatches wait for their delivery at most. A
/// dispatch the client never reports processed is dropped after this many.
const PENDING: usize = 64;

/// The plugin runtime in the client, with rekindle's settings panel and
/// updates.
pub struct Rekindle {
    runtime: Runtime,
    backend: Arc<Mutex<DetourBackend>>,
    /// What gateway dispatches read the client through.
    reader: DetourBackend,
    home: Home,
    sources: Vec<Source>,
    last_status: HashMap<String, Status>,
    updater: Option<Updater>,
    manager: Manager,
    picker: Option<Picker>,
    /// A download running off the UI thread: (plugin id, result).
    download: Option<(String, mpsc::Receiver<Result<Download>>)>,
    /// A check for a newer rekindle running off the UI thread.
    self_update: Option<mpsc::Receiver<Result<Option<String>>>>,
    /// Third-party updates already announced in a toast: (id, version).
    announced: BTreeSet<(String, String)>,
    /// The user pressed "Check for updates now".
    check_asked: bool,
    /// Plugins to start once the client is up ([`Rekindle::start_when_ready`]):
    /// whether to load the installed ones, and the dev paths.
    waiting: Option<(bool, Vec<PathBuf>)>,
    /// Messages the client dispatched twice.
    echoes: Echoes,
    /// The dispatches filtered and not yet delivered, oldest first, each
    /// with what the client held before it.
    pending: std::collections::VecDeque<Dispatch>,
    /// The generated settings page the platform draws, and whose it is.
    settings_shown: Option<(String, rekindle_plugin_host::model::TreeRoot)>,
    /// The theme files of the home's `themes` folder this session loaded:
    /// each one's modification time and the id it loaded as.
    theme_files: std::collections::BTreeMap<PathBuf, (std::time::SystemTime, Option<String>)>,
    /// When the folder was last read.
    themes_read: Option<std::time::Instant>,
    /// When the home's `push` folder was last read.
    push_read: Option<std::time::Instant>,
    /// The network an import fetches a theme's stylesheets over.
    import_net: Arc<dyn NetClient>,
    /// An import running off the UI thread: the CSS and what it imports.
    import: Option<mpsc::Receiver<Fetching>>,
    /// The network a plugin or theme is downloaded from a link over: any
    /// https host the user gives, Discord's attachments among them, with
    /// no credential.
    link_net: Arc<dyn NetClient>,
    /// A download from a link running off the UI thread: (link, result).
    link: Option<(String, mpsc::Receiver<Result<Vec<u8>>>)>,
    /// The images rekindle's panel registered, by id, with a hash of each.
    images: HashMap<String, u64>,
    /// Themes of the catalog fetched for their thumbnails, as they arrive,
    /// and the ones asked for.
    previews: (mpsc::Sender<Fetched>, mpsc::Receiver<Fetched>),
    previews_asked: BTreeSet<String>,
}

/// How often the home's `themes` folder is read.
const THEMES_EVERY: std::time::Duration = std::time::Duration::from_millis(500);
/// How often the home's `push` folder is read.
const PUSH_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// Whether a folder last read at `read` is read again. Reads due within a
/// few milliseconds of each other are made on one tick.
fn watch_due(read: Option<std::time::Instant>, every: std::time::Duration) -> bool {
    const TOGETHER: std::time::Duration = std::time::Duration::from_millis(20);
    read.is_none_or(|t| t.elapsed() + TOGETHER >= every)
}

/// What fetching a theme to import gives: its CSS and the stylesheets it
/// imports.
type Fetching = Result<(String, theme_import::Fetches)>;

/// A theme of the catalog's, fetched for its thumbnail.
type Fetched = (String, Result<Download>);

impl Rekindle {
    /// Start the runtime on `backend` and load the plugins `opts` names.
    /// Fails if the home or the storage directory can't be opened or the
    /// runtime can't start. A plugin that doesn't load is reported, not an
    /// error.
    pub(crate) fn new(
        backend: DetourBackend,
        reader: DetourBackend,
        opts: ExtArgs,
    ) -> Result<Self> {
        let home = match &opts.home {
            Some(root) => Home::new(root),
            None => Home::from_env()?,
        };
        let backend = Arc::new(Mutex::new(backend));
        let shared: SharedBackend = backend.clone();
        let mut config = home.runtime_config();
        config.storage = if opts.memory_storage {
            StorageLocation::Memory
        } else {
            let dir = home.storage_dir();
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("creating storage dir {}", dir.display()))?;
            crate::tweaks::load(home.root().join("tweaks.json"));
            StorageLocation::Dir(dir)
        };
        config.net = if opts.allow_network {
            Arc::new(GuardedNet(UreqClient))
        } else {
            Arc::new(OfflineNet)
        };
        let import_net: Arc<dyn NetClient> = if opts.allow_network {
            Arc::new(GuardedNet(UreqClient))
        } else {
            Arc::new(OfflineNet)
        };
        let link_net: Arc<dyn NetClient> = if opts.allow_network {
            Arc::new(UreqClient)
        } else {
            Arc::new(OfflineNet)
        };
        let runtime = Runtime::new(shared, config)?;

        // rekindle's own panel goes first on the settings page. A session
        // that doesn't use the installed plugins (the self-test) gets an
        // empty home of its own, so nothing it does touches the user's.
        let manager_home = if opts.load_installed {
            home.clone()
        } else {
            Home::new(std::env::temp_dir().join(format!("rekindle-session-{}", std::process::id())))
        };
        let manager = Manager::new(manager_home);
        backend
            .lock()
            .unwrap()
            .show_panel(manager::OWNER, manager.panel(&[]));

        // First-party updates and the blocklist, and third-party updates
        // for review (developer mode), checked off this thread. With no
        // release channel and developer mode off, nothing is contacted.
        let updater = opts
            .load_installed
            .then(|| {
                let location = home.channel_location().unwrap_or_else(|e| {
                    say!("rekindle: release channel: {e:#}");
                    None
                });
                Updater::start(home.clone(), location, updates::CHECK_INTERVAL)
                    .inspect_err(|e| say!("rekindle: updates won't be checked: {e}"))
                    .ok()
            })
            .flatten();
        let mut p = Rekindle {
            runtime,
            backend,
            reader,
            home,
            sources: Vec::new(),
            last_status: HashMap::new(),
            updater,
            manager,
            picker: None,
            download: None,
            self_update: None,
            announced: BTreeSet::new(),
            check_asked: false,
            settings_shown: None,
            theme_files: std::collections::BTreeMap::new(),
            themes_read: None,
            push_read: None,
            import_net,
            import: None,
            link_net,
            link: None,
            images: HashMap::new(),
            previews: mpsc::channel(),
            previews_asked: BTreeSet::new(),
            waiting: Some((opts.load_installed, opts.dev_paths)),
            echoes: Echoes::default(),
            pending: std::collections::VecDeque::new(),
        };
        if !opts.wait_for_client {
            p.start_plugins();
        }
        Ok(p)
    }

    /// Start the plugins once the client is up, so their `activate` can
    /// query it, as they would on a client that loaded them at start-up.
    /// True once they're started.
    pub(crate) fn start_when_ready(&mut self) -> bool {
        if self.waiting.is_some() && rekindle_ui_hook::client::ready() {
            self.start_plugins();
        }
        self.waiting.is_none()
    }

    /// Load the plugins `new` was given, now. A platform that made the
    /// runtime with `wait_for_client` and has nothing to wait for calls it
    /// once what plugins read at `activate` is in place.
    pub fn start_plugins(&mut self) {
        let Some((load_installed, dev_paths)) = self.waiting.take() else {
            return;
        };
        if load_installed {
            self.sources = installed_sources(&self.home, &mut self.runtime);
        }
        if !dev_paths.is_empty() {
            say!(
                "rekindle: the plugins the host named run as first-party, with everything their manifests request"
            );
        }
        let first_dev = self.sources.len();
        self.sources.extend(
            dev_paths
                .into_iter()
                .map(|path| Source::new(Origin::Dev, path, None, None)),
        );
        let p = self;
        for i in first_dev..p.sources.len() {
            p.load_dev(i);
        }
        p.check_faults();
        p.show_manager();
        // Once per session: some plugins' features have nowhere to go on
        // this client build. Their pages on rekindle's settings page say which.
        if p.runtime
            .plugins()
            .iter()
            .any(|i| !i.missing_slots.is_empty())
        {
            let text = "Some plugin features aren't available on this version of Discord. rekindle's Plugins page says which.";
            p.backend
                .lock()
                .unwrap()
                .show_toast(manager::OWNER, text, ToastKind::Info);
        }
    }

    fn load_dev(&mut self, idx: usize) {
        let path = self.sources[idx].path.clone();
        let result = std::fs::read(&path)
            .with_context(|| format!("reading {}", path.display()))
            .and_then(|bytes| self.runtime.reload(&bytes, Trust::FirstParty));
        let src = &mut self.sources[idx];
        match result {
            Ok(id) => {
                let verb = if src.id.is_some() {
                    "reloaded"
                } else {
                    "loaded"
                };
                say!(
                    "rekindle: {verb} `{id}` from {} (your own plugin, first-party)",
                    path.display()
                );
                src.id = Some(id.clone());
                src.error = None;
                self.host_log(
                    &id,
                    LogLevel::Info,
                    &format!("{verb} from {}", path.display()),
                );
            }
            Err(e) => {
                let msg = format!("{e:#}");
                say!("rekindle: failed to load {}: {msg}", path.display());
                let who = src.id.clone().unwrap_or_else(|| path.display().to_string());
                src.error = Some(msg.clone());
                self.host_log(&who, LogLevel::Error, &format!("load failed: {msg}"));
            }
        }
    }

    fn load_installed(&mut self, idx: usize) {
        let Some(id) = self.sources[idx].id.clone() else {
            return;
        };
        let result = self.try_load_installed(&id);
        self.sources[idx].error = result.as_ref().err().map(|e| format!("{e:#}"));
        match result {
            Ok(()) => self.host_log(&id, LogLevel::Info, "loaded (installed)"),
            Err(e) => self.host_log(&id, LogLevel::Error, &format!("not loaded: {e:#}")),
        }
    }

    fn try_load_installed(&mut self, id: &str) -> Result<()> {
        let inst = self.home.get(id)?.context("no longer installed")?;
        if inst.state != InstallState::Ready {
            bail!("{}", inst.state.describe());
        }
        let (bytes, trust) = inst.read_verified()?;
        self.runtime.load(&bytes, trust)?;
        Ok(())
    }

    /// Turn a plugin on or off for this session.
    fn set_enabled(&mut self, idx: usize, on: bool) -> Result<()> {
        let src = self.sources.get_mut(idx).context("no such plugin")?;
        src.enabled = on;
        let id = src.id.clone();
        if on {
            match src.origin {
                Origin::Dev => self.load_dev(idx),
                Origin::Installed => {
                    if let Some(id) = &id
                        && self.runtime.plugin(id).is_some()
                    {
                        self.runtime.unload(id)?;
                    }
                    self.load_installed(idx);
                }
            }
        } else if let Some(id) = id {
            if self.runtime.plugin(&id).is_some() {
                self.runtime.unload(&id)?;
            }
            self.host_log(&id, LogLevel::Info, "disabled for this session");
        }
        self.check_faults();
        self.show_manager();
        Ok(())
    }

    /// Take the work that finished off this thread: the file picker's
    /// choice, a store download, an update check.
    pub fn poll(&mut self) {
        for (plugin, message) in crate::keybinds::take_reports() {
            self.host_log(&plugin, LogLevel::Warn, &message);
        }
        self.runtime.follow_client_mode();
        self.watch();
        self.take_welcome();
        self.take_pick();
        self.take_download();
        self.take_link();
        self.take_self_update();
        self.take_import();
        self.take_inspected();
        self.take_previews();
        self.apply_updates();
        self.check_faults();
        if self.manager.console_open() {
            self.show_manager();
        }
    }

    /// Read the home's `themes` and `push` folders, each when it is due.
    /// [`Rekindle::poll`] does it too. Whether one had something new.
    pub fn watch(&mut self) -> bool {
        self.waiting.is_none() && (self.watch_themes() | self.take_pushed())
    }

    /// How long until [`Rekindle::watch`] has a folder to read.
    #[must_use]
    pub fn next_watch(&self) -> std::time::Duration {
        let due = |read: Option<std::time::Instant>, every: std::time::Duration| {
            read.map_or(std::time::Duration::ZERO, |t| {
                every.saturating_sub(t.elapsed())
            })
        };
        due(self.themes_read, THEMES_EVERY).min(due(self.push_read, PUSH_EVERY))
    }

    /// How long until the first timer of a running plugin is due.
    #[must_use]
    pub fn next_timer(&self) -> Option<std::time::Duration> {
        self.runtime.next_timer()
    }

    /// Load the theme files of the home's `themes` folder that are new or
    /// changed, and unload the ones that are gone, every half second. The
    /// quick theme and the user's own themes (`local.*.theme.json`, which
    /// an import or the theme editor wrote) always load; other files load
    /// only while developer mode is on. Whether any was.
    fn watch_themes(&mut self) -> bool {
        if !watch_due(self.themes_read, THEMES_EVERY) {
            return false;
        }
        self.themes_read = Some(std::time::Instant::now());
        let developer = self.home.developer_mode().unwrap_or(false);
        let quick = self.home.quick_theme_path();
        let mut now: std::collections::BTreeMap<PathBuf, std::time::SystemTime> =
            std::collections::BTreeMap::new();
        if let Ok(entries) = std::fs::read_dir(self.home.themes_dir()) {
            for e in entries.flatten() {
                let path = e.path();
                let name = e.file_name().to_string_lossy().into_owned();
                let own = name.starts_with("local.");
                if !theme::is_theme_file(&name) || (path != quick && !own && !developer) {
                    continue;
                }
                if let Ok(m) = e.metadata().and_then(|m| m.modified()) {
                    now.insert(path, m);
                }
            }
        }
        let gone: Vec<PathBuf> = self
            .theme_files
            .keys()
            .filter(|p| !now.contains_key(*p))
            .cloned()
            .collect();
        let unloaded = !gone.is_empty();
        for path in gone {
            if let Some((_, Some(id))) = self.theme_files.remove(&path)
                && self.runtime.unload(&id).is_ok()
            {
                self.host_log(&id, LogLevel::Info, "unloaded: its file is gone");
            }
        }
        let mut changed = false;
        for (path, modified) in now {
            if self
                .theme_files
                .get(&path)
                .is_some_and(|(m, _)| *m == modified)
            {
                continue;
            }
            let previous = self.theme_files.get(&path).and_then(|(_, id)| id.clone());
            let bytes = std::fs::read(&path).map(|b| {
                if path == quick {
                    theme::quick_theme(&String::from_utf8_lossy(&b)).unwrap_or_default()
                } else {
                    // The files it names are read from beside it.
                    let dir = path.parent().map(std::path::Path::to_path_buf);
                    theme::with_files(&b, |p| std::fs::read(dir.as_ref()?.join(p)).ok())
                        .unwrap_or(b)
                }
            });
            let id = match bytes {
                Ok(b) if b.is_empty() => {
                    if let Some(id) = &previous {
                        let _ = self.runtime.unload(id);
                    }
                    None
                }
                Ok(b) => match self.runtime.reload(&b, Trust::ThirdParty) {
                    Ok(id) => {
                        let verb = if previous.is_some() {
                            "reloaded"
                        } else {
                            "loaded"
                        };
                        self.host_log(
                            &id,
                            LogLevel::Info,
                            &format!("{verb} from {}", path.display()),
                        );
                        Some(id)
                    }
                    Err(e) => {
                        let who = previous
                            .clone()
                            .unwrap_or_else(|| path.display().to_string());
                        self.host_log(&who, LogLevel::Error, &format!("not loaded: {e:#}"));
                        previous
                    }
                },
                Err(_) => previous,
            };
            self.theme_files.insert(path, (modified, id));
            changed = true;
        }
        if changed {
            self.show_manager();
        }
        changed || unloaded
    }

    // ---- rekindle's own settings panel ----

    fn show_manager(&mut self) {
        let dev: Vec<DevPlugin> = self
            .sources
            .iter()
            .filter(|s| s.origin == Origin::Dev)
            .filter_map(|s| {
                let id = s.id.clone()?;
                let name = self
                    .runtime
                    .plugin(&id)
                    .map_or_else(|| id.clone(), |i| i.name);
                Some(DevPlugin {
                    id,
                    name,
                    path: s.path.display().to_string(),
                    on: s.enabled,
                })
            })
            .collect();
        let (missing, approximated) = self
            .runtime
            .plugins()
            .into_iter()
            .map(|p| ((p.id.clone(), p.missing_slots), (p.id, p.approximated)))
            .unzip();
        self.manager.set_missing(missing);
        self.manager.set_approximated(approximated);
        if self.manager.console_open() {
            let logs = self.runtime.logs().snapshot();
            let from = logs.len().saturating_sub(300);
            self.manager.set_logs(logs[from..].to_vec());
        }
        self.manager
            .set_inspect_supported(rekindle_ui_hook::pick::supported());
        if self.manager.editor_open() {
            let values = self.client_tokens();
            self.manager.set_client_tokens(values);
        }
        let panel = self.manager.panel(&dev);
        self.register_images();
        self.fetch_previews();
        // Only the plugin whose page is open has its panels drawn.
        rekindle_ui_hook::set_shown_plugin(self.manager.detail_of().map(String::from));
        self.backend
            .lock()
            .unwrap()
            .show_panel(manager::OWNER, panel);
    }

    /// Register the thumbnails rekindle's panel shows, each once for each
    /// picture it holds.
    fn register_images(&mut self) {
        use std::hash::{Hash, Hasher};
        for (id, png) in self.manager.images() {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            png.hash(&mut h);
            let hash = h.finish();
            if self.images.get(&id) != Some(&hash) {
                crate::trees::register_image(manager::OWNER, &id, &png);
                self.images.insert(id, hash);
            }
        }
    }

    /// Fetch the catalog's themes that have no thumbnail colours in the
    /// channel, each once, on a thread of their own.
    fn fetch_previews(&mut self) {
        let wanted: Vec<String> = self
            .manager
            .previews_wanted()
            .into_iter()
            .filter(|id| self.previews_asked.insert(id.clone()))
            .collect();
        if wanted.is_empty() {
            return;
        }
        let tx = self.previews.0.clone();
        let home = self.manager.home().clone();
        std::thread::spawn(move || {
            for id in wanted {
                let got = rekindle_plugin_host::store::download(&home, &id);
                if tx.send((id, got)).is_err() {
                    return;
                }
            }
        });
    }

    /// Keep the thumbnails of the themes fetched for them.
    fn take_previews(&mut self) {
        let mut any = false;
        while let Ok((id, got)) = self.previews.1.try_recv() {
            match got.and_then(|(bytes, _)| self.manager.theme_fetched(&id, &bytes)) {
                Ok(()) => any = true,
                Err(e) => say!("rekindle: no thumbnail for {id}: {e:#}"),
            }
        }
        if any {
            self.show_manager();
        }
    }

    /// The colour the client draws each of rekindle's colour tokens with
    /// now, for the theme editor's empty fields.
    fn client_tokens(&self) -> std::collections::BTreeMap<String, String> {
        use rekindle_plugin_host::backend::ClientBackend;
        let backend = self.backend.lock().unwrap();
        rekindle_plugin_host::tokens::default_tokens()
            .into_iter()
            .filter_map(|(info, _)| {
                let v = backend.get_value(&info.name)?;
                let text = match v {
                    rekindle_plugin_host::model::ThemeValue::Color(c) => c.to_hex(),
                    rekindle_plugin_host::model::ThemeValue::Length(n) => format!("{n}px"),
                    rekindle_plugin_host::model::ThemeValue::Font(f)
                    | rekindle_plugin_host::model::ThemeValue::Choice(f) => f,
                };
                Some((info.name, text))
            })
            .collect()
    }

    /// Fetch a theme to import, and the stylesheets it imports, on a
    /// thread of its own.
    fn start_import(&mut self, text: String) {
        if self.import.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let net = self.import_net.clone();
        std::thread::spawn(move || {
            let result = (|| -> Fetching {
                let css = match manager::import_link(&text) {
                    Some(url) => {
                        let req = HttpRequest {
                            method: rekindle_plugin_host::net::Method::Get,
                            url: url.to_string(),
                            headers: Vec::new(),
                            body: None,
                        };
                        let resp = net
                            .send(&req, &NetLimits::default())
                            .with_context(|| format!("fetching {url}"))?;
                        if resp.status != 200 {
                            bail!("{url} answered {}", resp.status);
                        }
                        String::from_utf8(resp.body).context("the theme isn't text")?
                    }
                    None => text,
                };
                let fetched = theme_import::fetch_all(&css, net.as_ref());
                Ok((css, fetched))
            })();
            // The receiver is gone only when rekindle is.
            let _ = tx.send(result);
        });
        self.import = Some(rx);
    }

    /// An import's files arrived: make the theme.
    fn take_import(&mut self) {
        let Some(rx) = &self.import else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("the import stopped")),
        };
        self.import = None;
        let effects = match result {
            Ok((css, fetched)) => self.manager.imported(&css, &fetched),
            Err(e) => {
                self.manager.set_notice(format!("{e:#}"));
                Vec::new()
            }
        };
        self.run_effects(effects);
        self.show_manager();
    }

    /// The platform found what drew the element the user clicked.
    fn take_inspected(&mut self) {
        let Some(p) = rekindle_ui_hook::pick::take() else {
            return;
        };
        self.manager.inspected(manager::Inspected {
            tokens: p.tokens,
            surface: p.surface,
            note: p.note,
        });
        self.show_manager();
    }

    /// The user used rekindle's panel.
    fn manager_event(&mut self, ev: &UiEvent) {
        let effects = self.manager.handle(ev);
        self.run_effects(effects);
        self.show_manager();
    }

    fn run_effects(&mut self, effects: Vec<Effect>) {
        for e in effects {
            match e {
                Effect::Sync { ids, reload } => {
                    for id in ids {
                        let r = manager::sync(self.manager.home(), &mut self.runtime, &id, reload);
                        self.synced(&id, &r);
                    }
                }
                Effect::SyncAll => {
                    let loaded: Vec<String> = self
                        .sources
                        .iter()
                        .filter(|s| s.origin == Origin::Installed)
                        .filter_map(|s| s.id.clone())
                        .collect();
                    let home = self.manager.home();
                    for (id, r) in manager::sync_all(home, &mut self.runtime, &loaded) {
                        self.synced(&id, &r);
                    }
                }
                Effect::UpdateRekindle if self.self_update.is_none() => {
                    let (tx, rx) = mpsc::channel();
                    std::thread::spawn(move || {
                        // The receiver is gone only when rekindle is.
                        let _ = tx.send(crate::self_update::check());
                    });
                    self.self_update = Some(rx);
                }
                Effect::PickFile if self.picker.is_none() => match Picker::open() {
                    Ok(p) => self.picker = Some(p),
                    Err(e) => self
                        .manager
                        .set_notice(format!("Couldn't open the file dialog: {e}")),
                },
                // Already open, or already checking.
                Effect::PickFile | Effect::UpdateRekindle => {}
                Effect::Dev { id, on } => {
                    let idx = self.sources.iter().position(|s| {
                        s.origin == Origin::Dev && s.id.as_deref() == Some(id.as_str())
                    });
                    if let Some(idx) = idx
                        && let Err(e) = self.set_enabled(idx, on)
                    {
                        self.manager.set_notice(format!("{e:#}"));
                    }
                }
                Effect::Download { id } => self.start_download(id),
                Effect::StartOnLogin { on } => self.start_on_login(on),
                Effect::FetchLink { url } => self.start_link(url),
                Effect::Reload { id } => {
                    let dev = self.sources.iter().position(|s| {
                        s.origin == Origin::Dev && s.id.as_deref() == Some(id.as_str())
                    });
                    if let Some(idx) = dev {
                        self.load_dev(idx);
                    } else {
                        let r = manager::sync(self.manager.home(), &mut self.runtime, &id, true);
                        self.synced(&id, &r);
                    }
                }
                Effect::Eval { command } => {
                    let result = manager::console::run(&mut self.runtime, &command);
                    self.manager.set_console_result(result);
                }
                Effect::Import { text } => self.start_import(text),
                Effect::ThemesChanged => {
                    self.themes_read = None;
                    self.watch_themes();
                }
                Effect::Inspect { on } => {
                    if on && !rekindle_ui_hook::pick::supported() {
                        self.manager
                            .set_notice("This client can't tell what drew an element.");
                    }
                    rekindle_ui_hook::pick::arm(on);
                }
                Effect::CheckUpdates => match &self.updater {
                    Some(u) => {
                        u.check_now();
                        self.check_asked = true;
                    }
                    None => self.manager.set_notice(
                        "This session isn't using your installed plugins, so there is nothing to update.",
                    ),
                },
            }
        }
        self.check_faults();
    }

    /// Download a plugin from the store on a thread of its own, unless a
    /// download is running.
    fn start_download(&mut self, id: String) {
        if self.download.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let home = self.manager.home().clone();
        let for_thread = id.clone();
        std::thread::spawn(move || {
            // The receiver is gone only when rekindle is, and then nothing
            // waits for the download.
            let _ = tx.send(rekindle_plugin_host::store::download(&home, &for_thread));
        });
        self.download = Some((id, rx));
    }

    /// Record what [`manager::sync`] did, and keep the installed sources
    /// in step with the home.
    fn synced(&mut self, id: &str, result: &Result<Synced>) {
        let installed = self.manager.home().get(id).ok().flatten().is_some();
        let idx = self
            .sources
            .iter()
            .position(|s| s.origin == Origin::Installed && s.id.as_deref() == Some(id));
        match (installed, idx) {
            (true, None) => self.sources.push(Source::new(
                Origin::Installed,
                self.manager.home().plugin_dir(id),
                Some(id.to_string()),
                None,
            )),
            (false, Some(i)) => {
                self.sources.remove(i);
            }
            _ => {}
        }
        let error = result.as_ref().err().map(|e| format!("{e:#}"));
        if let Some(src) = self
            .sources
            .iter_mut()
            .find(|s| s.origin == Origin::Installed && s.id.as_deref() == Some(id))
        {
            src.error.clone_from(&error);
        }
        match result {
            Ok(Synced::Started) => self.host_log(id, LogLevel::Info, "turned on"),
            Ok(Synced::Restarted) => {
                self.host_log(id, LogLevel::Info, "installed and restarted");
            }
            Ok(Synced::Stopped) => self.host_log(id, LogLevel::Info, "turned off"),
            Ok(Synced::Unchanged) => {}
            Err(_) => {
                let why = error.unwrap_or_default();
                self.host_log(id, LogLevel::Error, &format!("didn't start: {why}"));
                self.manager.set_notice(format!("{id} didn't start: {why}"));
            }
        }
    }

    /// Install and reload each build a developer put in the home's `push`
    /// folder (`Home::push_dir`), and write what came of it beside it as
    /// `<file>.result`: `ok <id> <version>`, or `error <why>`. Whether there
    /// was one.
    fn take_pushed(&mut self) -> bool {
        if !watch_due(self.push_read, PUSH_EVERY) {
            return false;
        }
        self.push_read = Some(std::time::Instant::now());
        let Ok(entries) = std::fs::read_dir(self.manager.home().push_dir()) else {
            return false;
        };
        let files: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                name.ends_with(".wasm") || theme::is_theme_file(&name)
            })
            .collect();
        let any = !files.is_empty();
        for path in files {
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let _ = std::fs::remove_file(&path);
            let line = match self.push(&bytes) {
                Ok((id, version)) => {
                    self.host_log(&id, LogLevel::Info, &format!("pushed {version}: reloaded"));
                    format!("ok {id} {version}")
                }
                Err(e) => format!("error {e:#}"),
            };
            let mut result = path.into_os_string();
            result.push(".result");
            let _ = std::fs::write(result, line);
        }
        any
    }

    /// Install a pushed build over the installed plugin of its id, turn it
    /// on and reload it. It installs as any file without a signature does:
    /// a third-party one needs developer mode.
    fn push(&mut self, bytes: &[u8]) -> Result<(String, String)> {
        let m = rekindle_plugin_host::manifest::extract(bytes)?
            .context("that file isn't a rekindle plugin or theme")?;
        let home = self.manager.home().clone();
        home.install(bytes, None)?;
        home.set_enabled(&m.id, true)?;
        let r = manager::sync(&home, &mut self.runtime, &m.id, true);
        self.synced(&m.id, &r);
        r?;
        self.show_manager();
        Ok((m.id, m.version))
    }

    /// What the platform asked of the first-run page
    /// (`crate::welcome`): show it, and that it drew.
    fn take_welcome(&mut self) {
        let (offer, drawn) = crate::welcome::take();
        if offer {
            // Only an installed launcher can start the client at sign-in,
            // and only on Windows.
            let launcher = cfg!(windows)
                && rekindle_install::Install::default_root()
                    .is_ok_and(|root| rekindle_install::Install::new(root).exe().is_file());
            if launcher {
                self.manager.offer_start_on_login();
            }
            if self.manager.first_run() {
                self.show_manager();
            }
        }
        if drawn {
            self.manager.welcome_drawn();
        }
    }

    /// Ask the installed launcher to start the client with rekindle at
    /// sign-in, or to stop. It writes a registry value and returns.
    fn start_on_login(&mut self, on: bool) {
        let Ok(root) = rekindle_install::Install::default_root() else {
            self.manager
                .set_notice("rekindle isn't installed, so it can't start with Windows.");
            return;
        };
        let exe = rekindle_install::Install::new(root).exe();
        let mut cmd = std::process::Command::new(&exe);
        cmd.args(["--start-on-login", if on { "on" } else { "off" }]);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            // CREATE_NO_WINDOW: no console over the client.
            cmd.creation_flags(0x0800_0000);
        }
        match cmd.status() {
            Ok(s) if s.success() => self.host_log(
                manager::OWNER,
                LogLevel::Info,
                &format!("start on login turned {}", if on { "on" } else { "off" }),
            ),
            Ok(s) => self
                .manager
                .set_notice(format!("{} --start-on-login answered {s}", exe.display())),
            Err(e) => self
                .manager
                .set_notice(format!("Couldn't run {}: {e}", exe.display())),
        }
    }

    /// Download a plugin or theme from a link on a thread of its own,
    /// unless one is downloading.
    fn start_link(&mut self, url: String) {
        if self.link.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let net = self.link_net.clone();
        let for_thread = url.clone();
        std::thread::spawn(move || {
            let result = rekindle_plugin_host::store::link(&for_thread)
                .and_then(|u| rekindle_plugin_host::store::fetch_link(net.as_ref(), &u));
            // The receiver is gone only when rekindle is.
            let _ = tx.send(result);
        });
        self.link = Some((url, rx));
    }

    /// A download from a link finished: show its review screen.
    fn take_link(&mut self) {
        let Some((url, rx)) = &self.link else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("the download stopped")),
        };
        let url = url.clone();
        self.link = None;
        let effects = self.manager.fetched_link(&url, result);
        self.run_effects(effects);
        self.show_manager();
    }

    /// A store download finished: show its review screen.
    fn take_download(&mut self) {
        let Some((id, rx)) = &self.download else {
            return;
        };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("the download stopped")),
        };
        let id = id.clone();
        self.download = None;
        let effects = self.manager.downloaded(&id, result);
        self.run_effects(effects);
        self.show_manager();
    }

    /// The check for a newer rekindle finished: show what it found.
    fn take_self_update(&mut self) {
        let Some(rx) = &self.self_update else { return };
        let result = match rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => return,
            Err(mpsc::TryRecvError::Disconnected) => Err(anyhow::anyhow!("the check stopped")),
        };
        self.self_update = None;
        self.manager.rekindle_checked(result);
        self.show_manager();
    }

    /// What the platform found of the client build, for rekindle's
    /// settings (`Manager::set_health`).
    pub fn set_health(&mut self, health: rekindle_plugin_host::health::Health) {
        self.manager.set_health(health);
        self.show_manager();
    }

    /// Whether rekindle's panel shows the page offering a newer rekindle,
    /// which the platform shows as a dialog.
    pub fn wants_attention(&self) -> bool {
        self.manager.wants_attention()
    }

    /// Whether rekindle's panel shows the first-run page.
    pub fn showing_welcome(&self) -> bool {
        self.manager.showing_welcome()
    }

    /// The file picker closed: review or install the choice.
    fn take_pick(&mut self) {
        let Some(choice) = self.picker.as_ref().and_then(Picker::try_take) else {
            return;
        };
        self.picker = None;
        if let Picked::File(path) = choice {
            let effects = self.manager.open_file(&path);
            self.run_effects(effects);
        }
        self.show_manager();
    }

    /// Take a finished background check, if any: swap updated plugins in
    /// and stop blocked ones, and tell the user in a toast.
    fn apply_updates(&mut self) {
        let Some(report) = self.updater.as_ref().and_then(Updater::try_recv) else {
            return;
        };
        // Offline or no channel reachable: try again next interval.
        for e in &report.errors {
            say!("rekindle: checking for updates: {e}");
        }
        for u in &report.reviews {
            if self.announced.insert((u.id.clone(), u.to.clone())) {
                let text = format!(
                    "{} {} is ready for review in rekindle's settings",
                    u.name, u.to
                );
                self.host_log(&u.id, LogLevel::Info, &text);
                self.backend
                    .lock()
                    .unwrap()
                    .show_toast(manager::OWNER, &text, ToastKind::Info);
            }
        }
        self.manager.refresh_reviews();
        if std::mem::take(&mut self.check_asked) {
            self.manager.set_notice(if !report.errors.is_empty() {
                "Couldn't check for updates. rekindle will try again later."
            } else if report.updated.is_empty()
                && report.reviews.is_empty()
                && report.available.is_empty()
            {
                "Everything is up to date."
            } else {
                "Checked for updates."
            });
        }
        for (id, why) in &report.failed {
            say!("rekindle: could not update `{id}`: {why}");
        }
        let outcomes = updates::apply(&self.home, &mut self.runtime, &report);
        for o in &outcomes {
            let (id, text, kind) = match o {
                Outcome::Updated { id, to } => (id, format!("updated to {to}"), ToastKind::Success),
                Outcome::RolledBack { id, to, why } => {
                    say!("rekindle: `{id}` {to} didn't start, back on the previous version: {why}");
                    (
                        id,
                        format!("{to} didn't start, so the previous version is back"),
                        ToastKind::Warning,
                    )
                }
                Outcome::Stopped { id, why } => (
                    id,
                    format!("turned off by rekindle: {why}"),
                    ToastKind::Error,
                ),
            };
            let name = self
                .home
                .get(id)
                .ok()
                .flatten()
                .and_then(|i| i.manifest)
                .map_or_else(|| id.clone(), |m| m.name);
            self.host_log(id, LogLevel::Info, &text);
            self.backend
                .lock()
                .unwrap()
                .show_toast(id, &format!("{name} {text}"), kind);
        }
        // A test of plugin updates from inside the client waits for this.
        if let Ok(path) = std::env::var("REKINDLE_HOST_PLUGINS_UPDATED") {
            let updated: Vec<String> = report
                .updated
                .iter()
                .map(|u| format!("{} {}->{}", u.id, u.from, u.to))
                .collect();
            if let Err(e) = std::fs::write(
                &path,
                format!(
                    "updated={updated:?} failed={:?} errors={:?} outcomes={outcomes:?}\n",
                    report.failed, report.errors
                ),
            ) {
                say!("rekindle: writing {path}: {e}");
            }
        }
        self.show_manager();
    }
    /// Raise a client toast for every plugin that newly faulted. The runtime
    /// has already dropped its contributions via `plugin_unloaded`.
    fn check_faults(&mut self) {
        let mut faults = Vec::new();
        for info in self.runtime.plugins() {
            let prev = self
                .last_status
                .insert(info.id.clone(), info.status.clone());
            if let Status::Faulted(why) = &info.status
                && prev.as_ref() != Some(&info.status)
            {
                say!("rekindle: plugin `{}` faulted: {why}", info.id);
                faults.push((info.id.clone(), info.name.clone(), why.clone()));
            }
        }
        for (id, name, why) in faults {
            self.backend.lock().unwrap().show_toast(
                &id,
                &format!("{name} stopped: {why}"),
                ToastKind::Error,
            );
        }
    }

    fn host_log(&self, plugin: &str, level: LogLevel, message: &str) {
        self.runtime.logs().push(LogRecord {
            plugin: plugin.to_string(),
            level,
            message: format!("[rekindle] {message}"),
            at_ms: 0,
        });
    }

    // ---- calls into plugins ----

    /// Fire due plugin timers.
    pub(crate) fn tick_timers(&mut self) {
        self.runtime.fire_due_timers();
        self.check_faults();
    }

    /// Deliver the cursor (client-relative logical pixels) to `pointer` plugins.
    pub(crate) fn pointer_moved(&mut self, x: f32, y: f32) {
        self.runtime.dispatch_pointer(x, y);
        self.check_faults();
    }

    /// Run the user's outgoing message through `compose` plugins.
    pub(crate) fn compose(
        &mut self,
        channel: u64,
        text: &str,
    ) -> rekindle_plugin_host::model::Composed {
        let out = self.runtime.compose_text(channel, text);
        for who in &out.rewritten_by {
            say!("rekindle: `{who}` rewrote a message you sent");
        }
        self.check_faults();
        out
    }

    /// Run one of `plugin`'s slash commands. A failure is logged for the
    /// plugin and replies nothing.
    pub fn slash_command(
        &mut self,
        plugin: &str,
        inv: &rekindle_plugin_host::api::Invocation,
    ) -> rekindle_plugin_host::api::CommandReply {
        let reply = self.runtime.slash_command(plugin, inv).unwrap_or_else(|e| {
            self.host_log(
                plugin,
                LogLevel::Warn,
                &format!("slash command `/{}` failed: {e:#}", inv.command),
            );
            rekindle_plugin_host::api::CommandReply::None
        });
        self.check_faults();
        reply
    }

    pub(crate) fn run_command(&mut self, plugin: &str, id: &str) {
        if let Err(e) = self.runtime.run_command(plugin, id) {
            self.host_log(
                plugin,
                LogLevel::Warn,
                &format!("command `{id}` failed: {e:#}"),
            );
        }
        self.check_faults();
    }

    pub(crate) fn slot_click(&mut self, plugin: &str, slot: &str, item: &str, target: Target) {
        if let Err(e) = self
            .runtime
            .slot_click(plugin, slot, item, target, Mods::default())
        {
            self.host_log(
                plugin,
                LogLevel::Warn,
                &format!("slot click `{item}` dropped: {e:#}"),
            );
        }
        self.check_faults();
    }

    pub(crate) fn keybind(&mut self, plugin: &str, id: &str) {
        if let Err(e) = self.runtime.keybind(plugin, id) {
            self.host_log(
                plugin,
                LogLevel::Warn,
                &format!("keybind `{id}` dropped: {e:#}"),
            );
        }
        self.check_faults();
    }

    pub(crate) fn open_profile(&mut self, user: &UserRef) {
        self.runtime.open_profile(user);
        self.check_faults();
    }

    pub(crate) fn ui_event(&mut self, plugin: &str, ev: &UiEvent) {
        if plugin == manager::OWNER {
            self.manager_event(ev);
            return;
        }
        if let Err(e) = self.runtime.ui_event(plugin, ev) {
            self.host_log(plugin, LogLevel::Warn, &format!("ui event dropped: {e:#}"));
        }
        self.check_faults();
    }

    /// Deliver what the user did to the trees the platform draws.
    pub(crate) fn tree_inputs(&mut self, inputs: Vec<crate::trees::Input>) {
        use crate::trees::Input;
        use rekindle_plugin_host::model::TreeEvent;
        for i in inputs {
            let (plugin, result) = match i {
                Input::Event {
                    plugin,
                    node,
                    kind,
                    value,
                    mods,
                } => {
                    let ev = TreeEvent {
                        node,
                        kind: kind.to_string(),
                        value,
                        mods,
                    };
                    let r = self.runtime.tree_events(&plugin, vec![ev]);
                    (plugin, r)
                }
                Input::Closed { plugin, surface } => {
                    let r = self.runtime.close_root(&plugin, &surface).map(|_| ());
                    (plugin, r)
                }
            };
            if let Err(e) = result {
                self.host_log(
                    &plugin,
                    LogLevel::Warn,
                    &format!("tree event dropped: {e:#}"),
                );
            }
        }
        self.check_faults();
    }

    // ---- gateway dispatches (`backend::gateway`) ----

    /// The event kinds some plugin's `event-filter` sees now. A dispatch of
    /// another kind needn't wait for [`Rekindle::gateway_filter`].
    pub fn intercepted_kinds(&self) -> Vec<rekindle_plugin_host::api::EventKind> {
        self.runtime.intercepted_kinds()
    }

    /// Run dispatch `t` past the plugins' event filters, before the client
    /// processes it. `None`: a plugin dropped it. Otherwise its `d`, with a
    /// message's content as a filter replaced it.
    pub fn gateway_filter(&mut self, t: &str, d: serde_json::Value) -> Option<serde_json::Value> {
        if let Some(verdict) = self.echoes.repeat(t, &d) {
            return verdict;
        }
        let before = d.clone();
        let dispatch = Dispatch::new(t, d, &self.reader).filter(&mut self.runtime, &self.reader);
        self.check_faults();
        let after = dispatch.as_ref().map(|x| x.d.clone());
        if let Some(x) = dispatch {
            if self.pending.len() == PENDING {
                self.pending.pop_front();
            }
            self.pending.push_back(x);
        }
        self.echoes.filtered(t, &before, after.as_ref());
        after
    }

    /// Deliver the events dispatch `t` caused, once the client has
    /// processed it. Returns how many there were. A message the client
    /// dispatched before ([`Echoes`]) causes none.
    pub fn gateway_events(&mut self, t: &str, d: serde_json::Value, now_ms: u64) -> usize {
        if !self.echoes.deliver(t, &d) {
            return 0;
        }
        // What the client held before comes from the filter's read, made
        // before the client processed the dispatch.
        let id = d.get("id").cloned();
        let dispatch = match self
            .pending
            .iter()
            .position(|p| p.t == t && p.d.get("id").cloned() == id)
        {
            Some(at) => {
                let mut p = self
                    .pending
                    .drain(..=at)
                    .next_back()
                    .expect("the position found");
                p.d = d;
                p
            }
            None => Dispatch::new(t, d, &self.reader),
        };
        let events = dispatch.events(&self.reader, now_ms);
        if !events.is_empty() {
            self.runtime.dispatch_events(&events);
            self.check_faults();
        }
        events.len()
    }

    /// Run a frame the client is about to send to the gateway past the
    /// plugins' event filters (`outgoing`). `None`: a plugin dropped it.
    /// Otherwise the frame to send, changed if a filter replaced its event.
    pub fn outgoing_filter(&mut self, frame: &str) -> Option<String> {
        let Some(ev) = outgoing::event(frame) else {
            return Some(frame.to_string());
        };
        let after = self.runtime.intercept(ev.clone());
        self.check_faults();
        match after {
            None => None,
            Some(new) if new == ev => Some(frame.to_string()),
            Some(new) => Some(outgoing::frame(frame, &new).unwrap_or_else(|| frame.to_string())),
        }
    }

    /// Deliver the event of a frame the client sent to the gateway. Returns
    /// how many events there were.
    pub fn outgoing_events(&mut self, frame: &str) -> usize {
        let Some(ev) = outgoing::event(frame) else {
            return 0;
        };
        self.runtime.dispatch_events(&[ev]);
        self.check_faults();
        1
    }

    // ---- REST requests (`runtime::http`) ----

    /// Whether some plugin's `http-filter` sees requests on routes of
    /// `kind`.
    pub fn filters_http(&self, kind: rekindle_plugin_host::api::EventKind) -> bool {
        self.runtime.filters_http(kind)
    }

    /// Run a request past the plugins' `http-filter`s, before the client
    /// sends it.
    pub fn http_request(
        &mut self,
        req: &rekindle_plugin_host::runtime::RestRequest,
    ) -> rekindle_plugin_host::runtime::RequestOutcome {
        let out = self.runtime.filter_request(req);
        self.check_faults();
        out
    }

    /// Run the response to `req` past the plugins' `http-filter`s, before
    /// the client reads it. Returns the body the client reads.
    pub fn http_response(
        &mut self,
        req: &rekindle_plugin_host::runtime::RestRequest,
        status: u16,
        body: Option<String>,
    ) -> Option<String> {
        let out = self.runtime.filter_response(req, status, body);
        self.check_faults();
        out
    }

    /// The user dismissed a plugin's modal: drop it from the client backend.
    pub(crate) fn close_modal(&mut self, plugin: &str) {
        self.backend.lock().unwrap().close_modal(plugin);
    }

    /// The plugins loaded now.
    pub fn infos(&self) -> Vec<PluginInfo> {
        self.runtime.plugins()
    }

    /// Where the last plugin load spent its time.
    pub fn last_load(&self) -> LoadTimes {
        self.runtime.last_load
    }

    /// The plugins' log records after cursor `since`, and the cursor to pass
    /// next time.
    pub fn logs_since(&self, since: u64) -> (Vec<LogRecord>, u64) {
        self.runtime.logs().since(since)
    }

    /// The plugins' renderers over `batch` (`Runtime::render`).
    pub(crate) fn render(
        &mut self,
        batch: &[rekindle_plugin_host::api::RenderInput],
    ) -> Vec<Vec<rekindle_plugin_host::runtime::Rendered>> {
        self.runtime.render(batch)
    }

    /// A loaded plugin's name, or its id.
    pub(crate) fn plugin_name(&self, id: &str) -> String {
        self.runtime
            .plugin(id)
            .map_or_else(|| id.to_string(), |p| p.name.clone())
    }

    /// The colour theme token `token` has now, as `0xRRGGBBAA`.
    pub(crate) fn token_rgba(&self, token: &str) -> Option<u32> {
        use rekindle_plugin_host::backend::ClientBackend;
        match self.backend.lock().unwrap().get_value(token)? {
            rekindle_plugin_host::model::ThemeValue::Color(c) => {
                Some(u32::from_be_bytes([c.r, c.g, c.b, c.a]))
            }
            _ => None,
        }
    }

    /// The plugin `id`, if it is loaded.
    pub fn info(&self, id: &str) -> Option<PluginInfo> {
        self.runtime.plugin(id)
    }

    /// The top of rekindle's panel as widgets, for a client that shows the
    /// panel a page at a time (`Manager::menu`). Its controls are the
    /// panel's, so a press on one goes to the panel like any other.
    pub fn menu(&self) -> Vec<rekindle_ui_hook::Widget> {
        crate::convert::widgets_of(&self.manager.menu().elements)
    }

    /// The plugin whose page rekindle's panel shows, if one is.
    pub fn detail_of(&self) -> Option<String> {
        self.manager.detail_of().map(String::from)
    }

    /// Keep the generated settings page of the plugin whose page is shown
    /// among the roots the platform draws, with its `settings-field` roots
    /// in it, for a platform that draws [`crate::trees::Kind::Settings`].
    pub(crate) fn publish_settings(&mut self) {
        use crate::trees;
        if !trees::draws_kind(trees::Kind::Settings) {
            return;
        }
        let now = self
            .detail_of()
            .and_then(|p| Some((p.clone(), self.runtime.settings_root(&p)?)));
        if let Some((was, root)) = &self.settings_shown
            && now.as_ref().is_none_or(|(p, _)| p != was)
        {
            trees::close(was, root);
        }
        if let Some((plugin, root)) = &now {
            trees::show(plugin, root);
        }
        self.settings_shown = now;
    }
}

/// Load the user's installed plugins into `runtime`, as sources. A plugin
/// that doesn't load is a source with its error.
fn installed_sources(home: &Home, runtime: &mut Runtime) -> Vec<Source> {
    let reports = match home.load_into(runtime) {
        Ok(reports) => reports,
        Err(e) => {
            say!(
                "rekindle: could not read installed plugins from {}: {e:#}",
                home.root().display()
            );
            return Vec::new();
        }
    };
    let third_party = reports
        .iter()
        .filter(|r| r.result.is_ok() && r.trust == Some(Trust::ThirdParty))
        .count();
    if third_party > 0 {
        say!(
            "rekindle: developer mode is on: {third_party} plugin(s) from outside rekindle are running"
        );
    }
    reports
        .into_iter()
        .map(|r| {
            if let Err(e) = &r.result {
                say!("rekindle: installed plugin `{}` not loaded: {e}", r.id);
            }
            Source::new(
                Origin::Installed,
                home.plugin_dir(&r.id),
                Some(r.id),
                r.result.err(),
            )
        })
        .collect()
}

/// The network of a session without one: every request fails.
struct OfflineNet;

impl NetClient for OfflineNet {
    fn send(&self, req: &HttpRequest, _limits: &NetLimits) -> Result<HttpResponse, HttpError> {
        Err(HttpError::Transport(format!(
            "this session has no network (refused {} {})",
            req.method.as_str(),
            req.url
        )))
    }
}

/// HTTPS to the hosts a plugin's manifest lists (the runtime checks them),
/// except Discord's own.
struct GuardedNet(UreqClient);

const BLOCKED_SUFFIXES: &[&str] = &[
    "discord.com",
    "discordapp.com",
    "discord.gg",
    "discordapp.net",
    "discord.media",
    "discord.new",
];

impl NetClient for GuardedNet {
    fn send(&self, req: &HttpRequest, limits: &NetLimits) -> Result<HttpResponse, HttpError> {
        let host = url::Url::parse(&req.url)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
            .ok_or_else(|| HttpError::InvalidUrl(req.url.clone()))?;
        if BLOCKED_SUFFIXES
            .iter()
            .any(|s| host == *s || host.ends_with(&format!(".{s}")))
        {
            return Err(HttpError::HostNotAllowed(format!(
                "{host}: plugins can't reach Discord's own hosts"
            )));
        }
        self.0.send(req, limits)
    }
}
