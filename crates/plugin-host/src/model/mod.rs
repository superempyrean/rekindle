//! Host-side mirrors of the WIT data types.
//!
//! Backends (the mock client, the dev preview and the extension inside the
//! client) work with these plain, serde-friendly types instead of the
//! generated bindings, so they don't depend on wasmtime's codegen.

mod actions;
pub mod assets;
mod color;
pub mod components;
pub mod effects;
mod elements;
pub mod motion;
mod named;
mod raw;
mod services;
mod slots;
pub mod style;
mod tree;
mod ui;
pub mod window;

pub use actions::*;
pub use color::*;
pub use effects::Effect;
pub use elements::*;
pub use named::*;
pub use raw::*;
pub use services::*;
pub use slots::*;
pub use style::{Platform, StyleRule};
pub use tree::*;
pub use ui::*;
pub use window::Window;

use serde::{Deserialize, Serialize};

/// A log record's severity, lowest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

/// One record of a plugin's log. `at_ms` counts from the runtime's start.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogRecord {
    pub plugin: String,
    pub level: LogLevel,
    pub message: String,
    pub at_ms: u64,
}
