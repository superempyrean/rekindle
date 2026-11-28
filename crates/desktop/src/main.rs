//! `rekindle-desktop`: resolve a desktop client build, or check one.

use std::path::PathBuf;
use std::process::ExitCode;

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use rekindle_desktop::{Image, Symbols};

#[derive(Parser)]
#[command(
    name = "rekindle-desktop",
    about = "Resolve desktop Phoenix's own GPUI types and offsets"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Resolve a build and print what was found.
    Resolve {
        /// The client image (`Discord.exe`).
        #[arg(long)]
        exe: PathBuf,
        /// Write the report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Resolve a build and fail if a required shape is missing or changed.
    Check {
        /// The client image (`Discord.exe`).
        #[arg(long)]
        exe: PathBuf,
        /// Write the report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Resolve the client's `div()` constructor and its layout.
    Div {
        /// The client image (`Discord.exe`).
        #[arg(long)]
        exe: PathBuf,
        /// Write the report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Resolve the client's `SharedString` text element and its
    /// `AnyElement` conversion.
    Text {
        /// The client image (`Discord.exe`).
        #[arg(long)]
        exe: PathBuf,
        /// Write the report as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Print what a function does with its registers, as the resolvers
    /// read it on any platform: its calls and their arguments, its loads,
    /// stores, comparisons and returns. For porting a resolver to a build.
    Flow {
        /// The client image: a PE, an ELF or a Mach-O.
        #[arg(long)]
        exe: PathBuf,
        /// An address in the function, as a virtual address (`0x...`).
        #[arg(long, value_parser = parse_address)]
        at: u64,
    },
    /// Print the functions that pass a string literal as a `&str`.
    Uses {
        /// The client image.
        #[arg(long)]
        exe: PathBuf,
        /// The literal.
        text: String,
    },
    /// Resolve the message context menu's `MenuItem` layout.
    Menu {
        /// The client image (`Discord.exe`).
        #[arg(long)]
        exe: PathBuf,
        /// Write the report as JSON.
        #[arg(long)]
        json: bool,
    },
}

fn parse_address(text: &str) -> Result<u64, String> {
    let digits = text.trim_start_matches("0x");
    u64::from_str_radix(digits, 16).map_err(|e| format!("{text}: {e}"))
}

/// A value as `flow` names it, with image addresses in hex.
fn value(v: rekindle_desktop::Value) -> String {
    match v {
        rekindle_desktop::Value::Addr(a) => format!("Addr({a:#x})"),
        other => format!("{other:?}"),
    }
}

fn signed(d: i64) -> String {
    if d < 0 {
        format!("- {:#x}", d.unsigned_abs())
    } else {
        format!("+ {d:#x}")
    }
}

fn print_flow(flow: &rekindle_desktop::Flow, start: u64, end: u64) {
    println!("{start:#x}..{end:#x}, {:?}", flow.abi);
    let mut lines: Vec<(u64, String)> = Vec::new();
    for c in &flow.calls {
        let args: Vec<String> = c
            .args
            .iter()
            .take_while(|a| **a != rekindle_desktop::Value::Unknown)
            .map(|a| value(*a))
            .collect();
        let callee = match c.target {
            Some(t) => format!("{t:#x}"),
            None => value(c.callee),
        };
        let tail = if c.tail { " (tail)" } else { "" };
        lines.push((c.at, format!("call {callee}{tail} ({})", args.join(", "))));
    }
    for (i, l) in flow.loads.iter().enumerate() {
        lines.push((
            l.at,
            format!(
                "load #{i} [{} {}] ({} bytes)",
                value(l.base),
                signed(l.disp),
                l.width
            ),
        ));
    }
    for s in &flow.stores {
        lines.push((
            s.at,
            format!(
                "store [{} {}] = {} ({} bytes)",
                value(s.base),
                signed(s.disp),
                value(s.value),
                s.width
            ),
        ));
    }
    for c in &flow.cmps {
        lines.push((c.at, format!("cmp {}, {:#x}", value(c.value), c.imm)));
    }
    for (at, v) in &flow.returns {
        lines.push((*at, format!("ret {}", value(*v))));
    }
    lines.sort_by_key(|(at, _)| *at);
    for (at, line) in lines {
        println!("  {at:#x}  {line}");
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("rekindle-desktop: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Resolve { exe, json } => {
            let symbols = resolve(&exe)?;
            print(&symbols, json);
            Ok(())
        }
        Command::Div { exe, json } => {
            let bytes = std::fs::read(&exe).with_context(|| format!("read {}", exe.display()))?;
            let image = Image::parse(&bytes).context("parse the client image")?;
            let div = rekindle_desktop::div::resolve(&image)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&div)?);
            } else {
                print_div(&div, image.base());
            }
            Ok(())
        }
        Command::Text { exe, json } => {
            let bytes = std::fs::read(&exe).with_context(|| format!("read {}", exe.display()))?;
            let image = Image::parse(&bytes).context("parse the client image")?;
            let text = rekindle_desktop::text::resolve(&image)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&text)?);
            } else {
                print_text(&text, image.base());
            }
            Ok(())
        }
        Command::Flow { exe, at } => {
            let bytes = std::fs::read(&exe).with_context(|| format!("read {}", exe.display()))?;
            let image = Image::parse(&bytes).context("parse the client image")?;
            let (start, end) = image.function_named("the address", at)?;
            let flow = image
                .flow(start)
                .context("the function's code isn't mapped")?;
            print_flow(&flow, start, end);
            Ok(())
        }
        Command::Uses { exe, text } => {
            let bytes = std::fs::read(&exe).with_context(|| format!("read {}", exe.display()))?;
            let image = Image::parse(&bytes).context("parse the client image")?;
            for f in image.str_users(text.as_bytes()) {
                println!("{f:#x} (RVA {:#x})", f - image.base());
            }
            Ok(())
        }
        Command::Menu { exe, json } => {
            let bytes = std::fs::read(&exe).with_context(|| format!("read {}", exe.display()))?;
            let image = Image::parse(&bytes).context("parse the client image")?;
            let menu = rekindle_desktop::Menu::resolve(&image)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&menu)?);
            } else {
                print_menu(&menu, image.base());
                for t in [
                    rekindle_desktop::Target::User,
                    rekindle_desktop::Target::Channel,
                    rekindle_desktop::Target::Guild,
                ] {
                    match rekindle_desktop::Builder::resolve(&image, t, menu.item_size) {
                        Ok(b) => println!(
                            "{t:?} menu {:#x} (RVA {:#x}), push {:#x}",
                            b.build_fn,
                            b.build_fn - image.base(),
                            b.vec_push
                        ),
                        Err(e) => println!("{t:?} menu: {e:#}"),
                    }
                }
            }
            Ok(())
        }
        Command::Check { exe, json } => {
            let bytes = std::fs::read(&exe).with_context(|| format!("read {}", exe.display()))?;
            let image = Image::parse(&bytes).context("parse the client image")?;
            let symbols = Symbols::resolve(&image)?;
            let menu = rekindle_desktop::Menu::resolve(&image)?;
            let div = rekindle_desktop::div::resolve(&image)?;
            let text = rekindle_desktop::text::resolve(&image)?;
            let report = symbols.report();
            if json {
                let out = serde_json::json!({ "symbols": report, "menu": menu, "div": div, "text": text });
                println!("{}", serde_json::to_string_pretty(&out)?);
            } else {
                print(&symbols, false);
                print_menu(&menu, image.base());
                print_div(&div, image.base());
                print_text(&text, image.base());
            }
            let failed: Vec<_> = report.checks.iter().filter(|c| !c.ok).collect();
            if failed.is_empty() {
                if !json {
                    println!(
                        "check: ok ({} fields, StyleRefinement {} bytes)",
                        report.style.len(),
                        report.style_size
                    );
                }
                Ok(())
            } else {
                for check in failed {
                    eprintln!("check: {} failed: {}", check.name, check.detail);
                }
                anyhow::bail!(
                    "{} check(s) failed",
                    report.checks.iter().filter(|c| !c.ok).count()
                )
            }
        }
    }
}

fn print_text(text: &rekindle_desktop::Text, base: u64) {
    println!(
        "SharedString into_any {:#x} (RVA {:#x}); Drawable<SharedString> vtable {:#x}, {:#x} bytes, element at +{:#x}",
        text.into_any,
        text.into_any - base,
        text.vtable,
        text.drawable_size,
        text.element_at
    );
}

fn print_div(div: &rekindle_desktop::Div, base: u64) {
    println!(
        "div() {:#x} (RVA {:#x}) via init {:#x}; Div {:#x} bytes, Interactivity at +{:#x}, style at +{:#x} (accessor {:#x}), into_any {:#x}, paint {:#x}, Drawable element +{:#x}",
        div.new,
        div.new - base,
        div.initialize,
        div.size,
        div.interactivity,
        div.style_at,
        div.style_fn,
        div.into_any,
        div.paint,
        div.drawable_element
    );
    println!(
        "children SmallVec at +{:#x}, {:#x}-byte elements, {:#x} inline, length/capacity at +{:#x}",
        div.children.at, div.children.element, div.children.inline, div.children.capacity_at
    );
}

fn print_menu(menu: &rekindle_desktop::Menu, base: u64) {
    println!(
        "MessageContextMenu {:#x} (RVA {:#x})",
        menu.build_fn,
        menu.build_fn - base
    );
    println!(
        "Vec<MenuItem>::push {:#x} (RVA {:#x})",
        menu.vec_push,
        menu.vec_push - base
    );
    println!(
        "builders: props_new {:#x}, with_id {:#x}, with_icon {:#x}, with_color {:#x}",
        menu.props_new, menu.with_id, menu.with_icon, menu.with_color
    );
    println!(
        "item {:#x} bytes, props at {:#x} ({:#x} bytes)",
        menu.item_size, menu.props, menu.props_size
    );
    println!(
        "label at +{:#x} (tag), +{:#x} (ptr), +{:#x} (len); Action tag {}",
        menu.label.tag, menu.label.ptr, menu.label.len, menu.action_tag
    );
}

fn resolve(exe: &PathBuf) -> Result<Symbols> {
    let bytes = std::fs::read(exe).with_context(|| format!("read {}", exe.display()))?;
    let image = Image::parse(&bytes).context("parse the client image")?;
    Symbols::resolve(&image)
}

fn print(symbols: &Symbols, json: bool) {
    let report = symbols.report();
    if json {
        println!("{}", serde_json::to_string_pretty(&report).unwrap());
        return;
    }
    println!("image base {:#x}", report.image_base);
    for row in &report.message_row_renders {
        println!("MessageRow::render {:#x} (RVA {:#x})", row.va, row.rva);
    }
    println!(
        "Drawable<Div> {:#x} (RVA {:#x}); {} candidate(s)",
        report.div_vtable.va,
        report.div_vtable.rva,
        report.div_vtables.len()
    );
    println!("StyleRefinement {} bytes", report.style_size);
    for (name, offset) in &report.style {
        println!("  {name:24} +{offset:#x}");
    }
}
