//! `rekindle dev --client <pid>`: build a plugin, push it into a running
//! desktop client, and push it again each time its source changes.
//!
//! A push goes over the host's pipe, `\\.\pipe\rekindle-desktop-<pid>`, as
//! `{"type":"plugin","wasm":"<base64>"}`. The client installs the build
//! over the plugin of its id, turns it on and reloads it, keeping its
//! storage, and answers once it has. A plugin that isn't signed by rekindle
//! installs as third-party, so the client's developer mode has to be on.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use rekindle_plugin_host::builder::{self, BuildOptions};
use serde_json::Value;

use super::session::compile;
use super::term;
use super::watch::Watcher;

pub(super) fn run(path: PathBuf, pid: u32, debug: bool) -> Result<()> {
    let project = builder::read_project(&path)
        .with_context(|| format!("reading the plugin project at {}", path.display()))?;
    let m = &project.manifest;
    term::heading(&format!(
        "rekindle dev: {} {} ({}) into client {pid}",
        m.name, m.version, m.id
    ));
    term::dim("  each build replaces the installed plugin and reloads it; its storage is kept");
    let opts = BuildOptions {
        path,
        release: !debug,
        quiet: true,
        typecheck: true,
    };
    let mut watcher = Watcher::new(&project.dir, Duration::from_millis(300));
    build_and_push(&opts, pid);
    loop {
        std::thread::sleep(Duration::from_millis(250));
        if let Some(changed) = watcher.poll(Instant::now()) {
            let names: Vec<String> = changed.iter().map(|p| p.display().to_string()).collect();
            term::note(&format!("changed: {}", names.join(", ")));
            build_and_push(&opts, pid);
        }
    }
}

fn build_and_push(opts: &BuildOptions, pid: u32) {
    let started = Instant::now();
    let built = match compile(opts) {
        Ok(b) => b,
        Err(e) => {
            term::error("the build failed. Fix it and save to push again.");
            term::block(&e);
            return;
        }
    };
    let built_ms = started.elapsed().as_millis();
    match push(pid, &built.bytes) {
        Ok(reply) if reply["type"] == "plugin" => term::note(&format!(
            "pushed {}: built in {built_ms} ms, reloaded in the client in {} ms",
            reply["ok"].as_str().unwrap_or("?"),
            reply["ms"]
        )),
        Ok(reply) => term::error(&format!(
            "the client didn't take it: {}",
            reply["error"].as_str().unwrap_or("no reason given")
        )),
        Err(e) => term::error(&format!("{e:#}")),
    }
}

#[cfg(windows)]
fn push(pid: u32, bytes: &[u8]) -> Result<Value> {
    use base64::Engine as _;
    use std::io::{BufRead, BufReader, Write};
    let name = format!(r"\\.\pipe\rekindle-desktop-{pid}");
    let mut pipe = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(&name)
        .with_context(|| {
            format!("opening {name}: is client {pid} running with rekindle's host?")
        })?;
    let request = serde_json::json!({
        "type": "plugin",
        "wasm": base64::engine::general_purpose::STANDARD.encode(bytes),
    });
    pipe.write_all(format!("{request}\n").as_bytes())?;
    let mut reply = String::new();
    BufReader::new(pipe).read_line(&mut reply)?;
    serde_json::from_str(&reply).with_context(|| format!("the client's reply {reply:?}"))
}

#[cfg(not(windows))]
fn push(_pid: u32, _bytes: &[u8]) -> Result<Value> {
    anyhow::bail!(
        "--client reaches a desktop client on Windows. On Linux, macOS or a phone, copy the build into the plugin home's `push` folder instead"
    )
}
