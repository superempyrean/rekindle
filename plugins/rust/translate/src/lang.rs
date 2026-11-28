//! The languages a message can be translated into, in the order of the
//! manifest's `target` options, and the names of the ones the endpoint
//! detects.

/// (code, name), in the manifest's order.
pub(crate) const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("es", "Spanish"),
    ("fr", "French"),
    ("de", "German"),
    ("it", "Italian"),
    ("pt", "Portuguese"),
    ("nl", "Dutch"),
    ("pl", "Polish"),
    ("ru", "Russian"),
    ("uk", "Ukrainian"),
    ("tr", "Turkish"),
    ("ar", "Arabic"),
    ("iw", "Hebrew"),
    ("hi", "Hindi"),
    ("id", "Indonesian"),
    ("vi", "Vietnamese"),
    ("th", "Thai"),
    ("ja", "Japanese"),
    ("ko", "Korean"),
    ("zh-CN", "Chinese (Simplified)"),
    ("zh-TW", "Chinese (Traditional)"),
    ("sv", "Swedish"),
    ("no", "Norwegian"),
    ("da", "Danish"),
    ("fi", "Finnish"),
    ("cs", "Czech"),
    ("el", "Greek"),
    ("hu", "Hungarian"),
    ("ro", "Romanian"),
];

/// Detected languages outside [`LANGUAGES`].
const OTHERS: &[(&str, &str)] = &[
    ("zh", "Chinese"),
    ("he", "Hebrew"),
    ("bg", "Bulgarian"),
    ("ca", "Catalan"),
    ("hr", "Croatian"),
    ("et", "Estonian"),
    ("fa", "Persian"),
    ("tl", "Filipino"),
    ("lv", "Latvian"),
    ("lt", "Lithuanian"),
    ("ms", "Malay"),
    ("sr", "Serbian"),
    ("sk", "Slovak"),
    ("sl", "Slovenian"),
    ("bn", "Bengali"),
    ("ta", "Tamil"),
    ("ur", "Urdu"),
    ("la", "Latin"),
    ("eo", "Esperanto"),
];

/// A detected language's name.
pub(crate) fn name(code: &str) -> Option<&'static str> {
    LANGUAGES
        .iter()
        .chain(OTHERS)
        .find(|(c, _)| c.eq_ignore_ascii_case(code))
        .map(|(_, n)| *n)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_manifest_lists_the_same_languages() {
        let manifest = include_str!("../Cargo.toml");
        for (_, name) in super::LANGUAGES {
            assert!(manifest.contains(&format!("\"{name}\"")), "{name}");
        }
    }
}
