//! CLI subcommands, grouped by area.

/// `new`, `build`, `sdk`, `inspect`, `doctor`.
pub(crate) mod author;
/// `browse`, `get`, `check`, `submit`, `index`.
pub(crate) mod community;
/// `dev` (live preview + hot reload), `run`.
pub(crate) mod dev;
/// What `doctor` checks.
pub(crate) mod doctor;
/// `install`, `enable`, `disable`, `developer-mode`, `list`, `uninstall`;
/// `keygen`, `sign`, `verify`, `channel`.
pub(crate) mod plugins;
/// `theme import`, `theme export`, `theme preview`.
pub(crate) mod theme;
/// `pick`.
pub(crate) mod wire;
