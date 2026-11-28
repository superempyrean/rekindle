//! `rekindle-conformance`: the suite's steps for a driver, and the check of
//! a run's record.
//!
//! ```text
//! rekindle-conformance steps <platform>            the roots and steps, as JSON
//! rekindle-conformance components <platform>       what the platform should report
//! rekindle-conformance check <platform> <log>...   the report; exit 1 on a failure
//! ```

use std::process::ExitCode;

use rekindle_conformance as suite;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let usage =
        "usage: rekindle-conformance steps|components <platform>, or check <platform> <log>...";
    let (Some(command), Some(platform)) = (args.first(), args.get(1)) else {
        eprintln!("{usage}");
        return ExitCode::from(2);
    };
    if !suite::platforms().contains(&platform.as_str()) {
        eprintln!(
            "no platform {platform:?} in components.toml; it has {}",
            suite::platforms().join(", ")
        );
        return ExitCode::from(2);
    }
    match command.as_str() {
        "steps" => {
            let out = serde_json::json!({
                "roots": suite::platform_roots(platform),
                "steps": suite::steps(platform),
            });
            println!("{out:#}");
        }
        "components" => {
            let out = serde_json::to_string_pretty(&suite::expected_components(platform))
                .expect("components serialize");
            println!("{out}");
        }
        "check" => {
            let mut lines = Vec::new();
            for path in &args[2..] {
                match std::fs::read(path) {
                    Ok(bytes) => lines.extend(suite::parse_log(&String::from_utf8_lossy(&bytes))),
                    Err(e) => {
                        eprintln!("{path}: {e}");
                        return ExitCode::from(2);
                    }
                }
            }
            let report = suite::check(platform, &lines);
            print!("{report}");
            if !report.ok() {
                return ExitCode::FAILURE;
            }
        }
        _ => {
            eprintln!("{usage}");
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
