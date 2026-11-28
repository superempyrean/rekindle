//! `theme import`, `theme export`, `theme preview`.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use rekindle_plugin_host::net::{HttpRequest, Method, NetClient, NetLimits, UreqClient};
use rekindle_plugin_host::theme;
use rekindle_plugin_host::theme_export;
use rekindle_plugin_host::theme_import;
use rekindle_plugin_host::theme_preview::{self, Preview};

#[derive(Subcommand)]
pub(crate) enum Commands {
    /// Theme files: import a BetterDiscord or Vencord theme, write one out
    /// in either form, or draw its thumbnail.
    #[command(subcommand)]
    Theme(Theme),
}

#[derive(Subcommand)]
pub(crate) enum Theme {
    /// Read a Discord theme's CSS, from a file or an https link, as a
    /// rekindle theme file, and say what didn't carry over. The
    /// stylesheets it imports and its background picture are fetched.
    Import {
        /// A `.css` or `.theme.css` file, or an https URL of one.
        from: String,
        /// Where to write the theme (`.theme.json`, or `.theme.css`);
        /// default: `<id>.theme.json` here.
        #[arg(long)]
        out: Option<PathBuf>,
        /// Don't fetch the stylesheets it imports.
        #[arg(long)]
        offline: bool,
    },
    /// Write a theme file as `.theme.json` or `.theme.css`, by the name of
    /// `--out`.
    Export {
        file: PathBuf,
        #[arg(long)]
        out: PathBuf,
    },
    /// Draw a theme's thumbnail as a PNG.
    Preview {
        file: PathBuf,
        #[arg(long)]
        out: PathBuf,
        /// The light theme's thumbnail.
        #[arg(long)]
        light: bool,
    },
}

pub(crate) fn run(c: Commands) -> Result<()> {
    let Commands::Theme(t) = c;
    match t {
        Theme::Import { from, out, offline } => import(&from, out, offline),
        Theme::Export { file, out } => export(&file, &out),
        Theme::Preview { file, out, light } => preview(&file, &out, light),
    }
}

fn fetch(url: &str) -> Result<String> {
    let req = HttpRequest {
        method: Method::Get,
        url: url.to_string(),
        headers: Vec::new(),
        body: None,
    };
    let resp = UreqClient
        .send(&req, &NetLimits::default())
        .with_context(|| format!("fetching {url}"))?;
    if resp.status != 200 {
        bail!("{url} answered {}", resp.status);
    }
    String::from_utf8(resp.body).with_context(|| format!("{url} isn't text"))
}

fn import(from: &str, out: Option<PathBuf>, offline: bool) -> Result<()> {
    let text = if from.starts_with("https://") {
        fetch(from)?
    } else {
        std::fs::read_to_string(from).with_context(|| format!("reading {from}"))?
    };
    let fetched = if offline {
        theme_import::Fetches::default()
    } else {
        theme_import::fetch_all(&text, &UreqClient)
    };
    let imported = theme_import::import_with(&text, &fetched)?;
    let out = out.unwrap_or_else(|| PathBuf::from(format!("{}.theme.json", imported.id())));
    let bytes = if out.to_string_lossy().ends_with(".theme.css") {
        let t = theme::parse(&imported.bytes())?;
        theme_export::to_css(&t).text.into_bytes()
    } else {
        imported.bytes()
    };
    std::fs::write(&out, bytes).with_context(|| format!("writing {}", out.display()))?;
    println!("{} -> {}", imported.report.name, out.display());
    for line in imported.report.lines() {
        println!("  {line}");
    }
    Ok(())
}

fn read_theme(file: &Path) -> Result<theme::Theme> {
    let bytes = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    theme::parse(&bytes).with_context(|| format!("{}", file.display()))
}

fn export(file: &Path, out: &Path) -> Result<()> {
    let t = read_theme(file)?;
    let e = if out.to_string_lossy().ends_with(".css") {
        theme_export::to_css(&t)
    } else {
        theme_export::to_json(&std::fs::read(file)?)?
    };
    std::fs::write(out, &e.text).with_context(|| format!("writing {}", out.display()))?;
    println!("{} -> {}", t.name, out.display());
    for d in e.dropped {
        println!("  {d}");
    }
    Ok(())
}

fn preview(file: &Path, out: &Path, light: bool) -> Result<()> {
    let t = read_theme(file)?;
    let p = Preview::of_theme(&t);
    let palette = if light {
        p.light.as_ref().unwrap_or(&p.dark)
    } else {
        &p.dark
    };
    let png = theme_preview::png(&theme_preview::render(palette));
    std::fs::write(out, png).with_context(|| format!("writing {}", out.display()))?;
    println!("{} -> {}", t.name, out.display());
    Ok(())
}
