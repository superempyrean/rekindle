//! Macros for `rekindle-sdk`. Use them through the SDK:
//! `rekindle_sdk::settings!();`.

use std::fmt::Write as _;
use std::path::PathBuf;

use proc_macro::TokenStream;

/// Generates `struct Settings` from the settings in the plugin's
/// `Cargo.toml` (`[[package.metadata.rekindle.settings]]`): a field per
/// setting, typed by its kind, with `Settings::get()` to read them all and
/// a `set_<key>` function per setting.
///
/// A `toggle` is a `bool`, a `select` the chosen option's `String`, a
/// `slider` or `number` an `f64`, `text`, `secret` and `keybind` a
/// `String`, `color` a `Color`, `string-list` a `Vec<String>`, `table` a
/// `Vec<Vec<String>>`, and `users`, `channels` and `guilds` a `Vec<u64>`.
/// A key's dashes become underscores in the field's name.
#[proc_macro]
pub fn settings(input: TokenStream) -> TokenStream {
    if !input.is_empty() {
        return error("`settings!()` takes no arguments");
    }
    match generate() {
        Ok(code) => code.parse().expect("the generated code parses"),
        Err(e) => error(&e),
    }
}

fn error(message: &str) -> TokenStream {
    format!("::core::compile_error!({message:?});")
        .parse()
        .expect("compile_error! parses")
}

struct Setting {
    key: String,
    kind: String,
    label: String,
    options: Vec<String>,
}

fn generate() -> Result<String, String> {
    let dir = std::env::var("CARGO_MANIFEST_DIR").map_err(|_| "CARGO_MANIFEST_DIR isn't set")?;
    let path = PathBuf::from(dir).join("Cargo.toml");
    let text =
        std::fs::read_to_string(&path).map_err(|e| format!("reading {}: {e}", path.display()))?;
    let settings = read(&text)?;
    let mut fields = String::new();
    let mut reads = String::new();
    let mut sets = String::new();
    // A custom setting has no value: the plugin keeps its own.
    for s in settings.iter().filter(|s| s.kind != "custom") {
        let field = field_name(&s.key);
        let key = format!("{:?}", s.key);
        let options = format!("{:?}", s.options);
        let (ty, read, value) = match s.kind.as_str() {
            "toggle" => (
                "bool",
                format!("::rekindle_sdk::settings::bool({key})"),
                "V::Boolean(value)".to_string(),
            ),
            "select" => (
                "::std::string::String",
                format!(
                    "{options}.get(::rekindle_sdk::settings::selected({key}) as usize)\
                     .map(|o: &&str| (*o).to_string()).unwrap_or_default()"
                ),
                format!(
                    "V::Selected({options}.iter().position(|o: &&str| *o == value)\
                     .ok_or_else(|| ::std::format!(\"`{{}}` has no option {{:?}}\", {key}, value))? as u32)"
                ),
            ),
            "slider" | "number" => (
                "f64",
                format!("::rekindle_sdk::settings::number({key}).unwrap_or_default()"),
                "V::Number(value)".to_string(),
            ),
            "text" | "secret" => (
                "::std::string::String",
                format!("::rekindle_sdk::settings::text({key})"),
                "V::Text(value)".to_string(),
            ),
            "keybind" => (
                "::std::string::String",
                format!("::rekindle_sdk::settings::text({key})"),
                "V::Keybind(value)".to_string(),
            ),
            "color" => (
                "::rekindle_sdk::Color",
                format!(
                    "::rekindle_sdk::settings::color({key})\
                     .unwrap_or(::rekindle_sdk::Color {{ r: 0, g: 0, b: 0, a: 255 }})"
                ),
                "V::Color(value)".to_string(),
            ),
            "string-list" => (
                "::std::vec::Vec<::std::string::String>",
                format!("::rekindle_sdk::settings::items({key})"),
                "V::Items(value)".to_string(),
            ),
            "table" => (
                "::std::vec::Vec<::std::vec::Vec<::std::string::String>>",
                format!("::rekindle_sdk::settings::rows({key})"),
                "V::Rows(value)".to_string(),
            ),
            "users" | "channels" | "guilds" => (
                "::std::vec::Vec<u64>",
                format!("::rekindle_sdk::settings::ids({key})"),
                "V::Ids(value)".to_string(),
            ),
            other => return Err(format!("setting `{}` has an unknown type `{other}`", s.key)),
        };
        let label = s.label.replace('\n', " ");
        let _ = writeln!(fields, "    /// {label}\n    pub {field}: {ty},");
        let _ = writeln!(reads, "            {field}: {read},");
        let set_ty = if s.kind == "select" { "&str" } else { ty };
        let _ = writeln!(
            sets,
            "    /// Sets {label:?}, validated against the schema.\n    \
             pub fn set_{}(value: {set_ty}) -> ::std::result::Result<(), ::std::string::String> {{\n        \
             use ::rekindle_sdk::settings::SettingValue as V;\n        \
             ::rekindle_sdk::settings::set({key}, {value})\n    }}",
            field.trim_start_matches("r#")
        );
    }
    let path = format!("{:?}", path.display().to_string());
    Ok(format!(
        "/// The plugin's settings, from `[package.metadata.rekindle.settings]` in Cargo.toml.\n\
         #[derive(Debug, Clone)]\n\
         pub struct Settings {{\n{fields}}}\n\n\
         impl Settings {{\n    \
         /// Every setting's current value.\n    \
         pub fn get() -> Self {{\n        \
         // Rebuilds the crate when Cargo.toml changes.\n        \
         const _: &str = ::core::include_str!({path});\n        \
         Self {{\n{reads}        }}\n    }}\n\n{sets}}}\n"
    ))
}

/// The settings in a `Cargo.toml`: an array of tables, or a table keyed by
/// setting key (sorted by key, as the host does).
fn read(text: &str) -> Result<Vec<Setting>, String> {
    let doc: toml::Table = text.parse().map_err(|e| format!("Cargo.toml: {e}"))?;
    let settings = doc
        .get("package")
        .and_then(|p| p.get("metadata"))
        .and_then(|m| m.get("rekindle"))
        .and_then(|r| r.get("settings"));
    let entries: Vec<(Option<String>, &toml::Table)> = match settings {
        None => Vec::new(),
        Some(toml::Value::Array(a)) => a
            .iter()
            .map(|v| v.as_table().map(|t| (None, t)))
            .collect::<Option<_>>()
            .ok_or("each entry of `package.metadata.rekindle.settings` must be a table")?,
        Some(toml::Value::Table(t)) => t
            .iter()
            .map(|(k, v)| v.as_table().map(|t| (Some(k.clone()), t)))
            .collect::<Option<_>>()
            .ok_or("each entry of `package.metadata.rekindle.settings` must be a table")?,
        Some(_) => {
            return Err("`package.metadata.rekindle.settings` must be an array of tables".into());
        }
    };
    let text = |t: &toml::Table, k: &str| t.get(k).and_then(|v| v.as_str()).map(String::from);
    entries
        .into_iter()
        .map(|(key, t)| {
            let key = key
                .or_else(|| text(t, "key"))
                .ok_or("a setting has no `key`")?;
            Ok(Setting {
                kind: text(t, "type").ok_or_else(|| format!("setting `{key}` has no `type`"))?,
                label: text(t, "label").unwrap_or_default(),
                options: t
                    .get("options")
                    .and_then(|o| o.as_array())
                    .map(|a| {
                        a.iter()
                            .filter_map(|v| v.as_str().map(String::from))
                            .collect()
                    })
                    .unwrap_or_default(),
                key,
            })
        })
        .collect()
}

/// A setting key as a field name: `log-deletes` -> `log_deletes`, and
/// `type` -> `r#type`.
fn field_name(key: &str) -> String {
    const KEYWORDS: [&str; 38] = [
        "as", "async", "await", "break", "const", "continue", "dyn", "else", "enum", "extern",
        "false", "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut",
        "pub", "ref", "return", "static", "struct", "trait", "true", "type", "unsafe", "use",
        "where", "while", "abstract", "become", "box", "gen",
    ];
    let name: String = key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '_'
            }
        })
        .collect();
    let name = if name.starts_with(|c: char| c.is_ascii_digit()) {
        format!("_{name}")
    } else {
        name
    };
    if KEYWORDS.contains(&name.as_str()) {
        format!("r#{name}")
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_both_shapes_of_the_schema() {
        let a = read(
            r#"
[[package.metadata.rekindle.settings]]
key = "log-deletes"
type = "toggle"
label = "Keep deleted messages"

[[package.metadata.rekindle.settings]]
key = "style"
type = "select"
label = "Style"
options = ["plain", "fancy"]
"#,
        )
        .unwrap();
        assert_eq!(a.len(), 2);
        assert_eq!(
            (a[0].key.as_str(), a[0].kind.as_str()),
            ("log-deletes", "toggle")
        );
        assert_eq!(a[1].options, ["plain", "fancy"]);

        let b =
            read("[package.metadata.rekindle.settings.dim]\ntype = \"toggle\"\nlabel = \"Dim\"\n")
                .unwrap();
        assert_eq!(b[0].key, "dim");
        assert!(read("[package]\nname = \"x\"\n").unwrap().is_empty());
    }

    #[test]
    fn field_names() {
        assert_eq!(field_name("log-deletes"), "log_deletes");
        assert_eq!(field_name("type"), "r#type");
        assert_eq!(field_name("2fa"), "_2fa");
    }
}
