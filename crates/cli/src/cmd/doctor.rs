//! `rekindle doctor`: whether this machine has what building plugins needs.

use std::path::Path;
use std::process::Command;

use anyhow::{Result, bail};
use rekindle_plugin_host::builder::js;

/// The target Rust plugins compile to.
const WASM_TARGET: &str = "wasm32-unknown-unknown";

/// One line of the report: what was checked, and how to fix it if it failed.
struct Check {
    what: String,
    fix: Option<String>,
}

impl Check {
    fn ok(what: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            fix: None,
        }
    }

    fn fail(what: impl Into<String>, fix: impl Into<String>) -> Self {
        Self {
            what: what.into(),
            fix: Some(fix.into()),
        }
    }
}

pub(crate) fn run() -> Result<()> {
    let checks = [rust(), node(), toolchain()];
    let mut failed = 0;
    for c in checks.iter().flatten() {
        match &c.fix {
            None => println!("ok    {}", c.what),
            Some(fix) => {
                failed += 1;
                println!("fix   {}\n      {fix}", c.what);
            }
        }
    }
    if failed > 0 {
        bail!(
            "{failed} problem{} found",
            if failed == 1 { "" } else { "s" }
        );
    }
    Ok(())
}

/// The output of `program args`, if it ran and succeeded.
fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Rust and its wasm target, for Rust plugins.
fn rust() -> Vec<Check> {
    let Some(version) = output("rustc", &["--version"]) else {
        return vec![Check::fail(
            "Rust isn't installed (Rust plugins need it)",
            "install it from https://rustup.rs",
        )];
    };
    let has_target = output("rustc", &["--print", "sysroot"]).is_some_and(|sysroot| {
        Path::new(&sysroot)
            .join("lib/rustlib")
            .join(WASM_TARGET)
            .is_dir()
    });
    vec![
        Check::ok(version),
        if has_target {
            Check::ok(format!("the {WASM_TARGET} target is installed"))
        } else {
            Check::fail(
                format!("the {WASM_TARGET} target isn't installed (Rust plugins compile to it)"),
                format!("rustup target add {WASM_TARGET}"),
            )
        },
    ]
}

/// Node.js, for TypeScript and JavaScript plugins and their tests.
fn node() -> Vec<Check> {
    let Some(v) = output("node", &["--version"]) else {
        return vec![Check::fail(
            "Node.js isn't installed (TypeScript and JavaScript plugins need it)",
            "install Node.js 22.6 or later from https://nodejs.org",
        )];
    };
    let mut parts = v
        .trim_start_matches('v')
        .split('.')
        .map(|p| p.parse::<u32>().unwrap_or(0));
    let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
    vec![if (major, minor) >= (22, 6) {
        Check::ok(format!("Node.js {v}"))
    } else {
        Check::fail(
            format!("Node.js {v} builds plugins, but TypeScript tests need 22.6 or later"),
            "update Node.js from https://nodejs.org",
        )
    }]
}

/// The JavaScript toolchain shared by projects without their own
/// `node_modules`.
fn toolchain() -> Vec<Check> {
    let Ok(dir) = js::shared_toolchain_dir() else {
        return Vec::new();
    };
    vec![if dir.join(".installed").is_file() {
        Check::ok(format!(
            "jco {}, TypeScript {} and Solid {} are installed in {}",
            js::JCO_VERSION,
            js::TYPESCRIPT_VERSION,
            js::SOLID_VERSION,
            dir.display()
        ))
    } else {
        Check::ok(format!(
            "jco {}, TypeScript {} and Solid {} aren't installed yet; the first TypeScript build installs them in {}",
            js::JCO_VERSION,
            js::TYPESCRIPT_VERSION,
            js::SOLID_VERSION,
            dir.display()
        ))
    }]
}
