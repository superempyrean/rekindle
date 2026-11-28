//! Which of a Discord theme's variables set which of rekindle's tokens.
//!
//! A variable named like one of rekindle's canonical tokens sets that
//! token: rekindle's names are Discord's current ones. [`DISCORD`] maps
//! Discord's older names, and a few current ones rekindle files under
//! another, onto rekindle's. [`VOCABULARIES`] are the variables of widely
//! used themes that keep their palette in names of their own and apply it
//! in a stylesheet they `@import`; each maps those names onto rekindle's
//! tokens, so a theme imported without its stylesheet still gets its
//! colours. A later entry wins over an earlier one for the same token, a
//! variable named like a token wins over both, and [`CURRENT`] wins over
//! that.

/// What a variable sets: rekindle tokens, or `surface:<name>` for the
/// background of a style rule on that surface.
pub(crate) type Mapping = (&'static str, &'static [&'static str]);

/// Discord's variables, from the oldest names to the newest.
pub(crate) const DISCORD: &[Mapping] = &[
    // The colours of 2019-2023, which most themes still set.
    (
        "background-primary",
        &["background-base-low", "chat-background"],
    ),
    ("background-secondary", &["background-base-lower"]),
    ("background-secondary-alt", &["surface:user-area"]),
    (
        "background-tertiary",
        &["background-base-lowest", "app-frame-background"],
    ),
    ("background-floating", &["background-surface-higher"]),
    (
        "background-nested-floating",
        &["background-surface-highest"],
    ),
    (
        "background-modifier-hover",
        &["interactive-background-hover", "background-mod-subtle"],
    ),
    (
        "background-modifier-active",
        &["interactive-background-active"],
    ),
    (
        "background-modifier-selected",
        &["interactive-background-selected", "background-mod-normal"],
    ),
    ("background-modifier-accent", &["border-subtle"]),
    ("background-message-hover", &["message-background-hover"]),
    (
        "background-mentioned",
        &["message-mentioned-background-default"],
    ),
    (
        "background-message-highlight",
        &["message-highlight-background-default"],
    ),
    ("deprecated-card-bg", &["card-background-default"]),
    ("deprecated-text-input-bg", &["input-background-default"]),
    ("deprecated-text-input-border", &["input-border-default"]),
    ("input-background", &["input-background-default"]),
    (
        "text-normal",
        &["text-default", "input-text-default", "text-code"],
    ),
    (
        "text-muted",
        &["text-muted", "input-placeholder-text-default"],
    ),
    ("text-positive", &["text-feedback-positive"]),
    ("text-warning", &["text-feedback-warning"]),
    ("text-danger", &["text-feedback-critical"]),
    ("header-primary", &["text-strong"]),
    ("header-secondary", &["text-subtle"]),
    (
        "interactive-normal",
        &["interactive-text-default", "interactive-icon-default"],
    ),
    (
        "interactive-hover",
        &["interactive-text-hover", "interactive-icon-hover"],
    ),
    (
        "interactive-active",
        &["interactive-text-active", "interactive-icon-active"],
    ),
    ("channel-icon", &["channels-default"]),
    ("info-positive-foreground", &["text-feedback-positive"]),
    ("info-warning-foreground", &["text-feedback-warning"]),
    ("info-danger-foreground", &["text-feedback-critical"]),
    ("info-help-foreground", &["text-feedback-info"]),
    (
        "button-danger-background",
        &["control-critical-primary-background-default"],
    ),
    (
        "button-danger-background-hover",
        &["control-critical-primary-background-hover"],
    ),
    (
        "button-secondary-background",
        &["control-secondary-background-default"],
    ),
    (
        "button-secondary-background-hover",
        &["control-secondary-background-hover"],
    ),
    (
        "button-secondary-background-active",
        &["control-secondary-background-active"],
    ),
    (
        "scrollbar-auto-scrollbar-color-thumb",
        &["scrollbar-auto-thumb"],
    ),
    (
        "scrollbar-auto-scrollbar-color-track",
        &["scrollbar-auto-track"],
    ),
    ("status-idle", &["text-status-idle"]),
    // The brand colour: `brand-experiment` until 2023, then `brand-500`.
    (
        "brand-experiment",
        &[
            "background-brand",
            "control-primary-background-default",
            "border-focus",
        ],
    ),
    (
        "brand-experiment-560",
        &["control-primary-background-hover"],
    ),
    (
        "brand-experiment-600",
        &["control-primary-background-active"],
    ),
    ("brand-experiment-360", &["text-brand", "icon-brand"]),
    (
        "brand-500",
        &[
            "background-brand",
            "control-primary-background-default",
            "border-focus",
        ],
    ),
    ("brand-560", &["control-primary-background-hover"]),
    ("brand-600", &["control-primary-background-active"]),
    ("brand-360", &["text-brand", "icon-brand"]),
    // The 2023 refresh's short names.
    ("bg-base-primary", &["background-base-low"]),
    ("bg-base-secondary", &["background-base-lower"]),
    ("bg-base-tertiary", &["background-base-lowest"]),
    ("bg-surface-raised", &["background-surface-high"]),
    ("bg-surface-overlay", &["background-surface-higher"]),
    ("bg-mod-faint", &["background-mod-muted"]),
    ("bg-mod-subtle", &["background-mod-subtle"]),
    ("bg-mod-strong", &["background-mod-strong"]),
    ("bg-brand", &["background-brand"]),
    ("font-display", &["font-headline"]),
];

/// Discord's current names for tokens rekindle keeps under a name Discord
/// used before. Each wins over the older name, which some themes still set
/// to a colour meant never to show.
pub(crate) const CURRENT: &[Mapping] = &[("chat-background-default", &["chat-background"])];

/// A theme's own names for its palette, and how to tell it uses them.
pub(crate) struct Vocabulary {
    /// The themes that use it, for the import's report.
    pub themes: &'static str,
    /// Variables every theme using it sets.
    pub signature: &'static [&'static str],
    pub map: &'static [Mapping],
}

/// The palettes of widely used themes that apply their colours from a
/// stylesheet they `@import`.
pub(crate) const VOCABULARIES: &[Vocabulary] = &[
    Vocabulary {
        // `--bg-1` (darkest buttons) to `--bg-4` (the main background),
        // `--text-0` (on accent) to `--text-5` (muted), `--accent-1` to
        // `--accent-5`.
        themes: "midnight, system24 and their flavours",
        signature: &["bg-4", "text-3", "accent-2"],
        map: &[
            (
                "bg-4",
                &[
                    "background-base-lowest",
                    "background-base-lower",
                    "background-base-low",
                    "chat-background",
                    "modal-background",
                ],
            ),
            (
                "bg-3",
                &[
                    "app-frame-background",
                    "background-surface-high",
                    "background-surface-higher",
                    "background-surface-highest",
                    "background-code",
                    "card-background-default",
                    "embed-background",
                    "input-background-default",
                    "channeltextarea-background",
                    "toast-background",
                ],
            ),
            (
                "bg-2",
                &[
                    "background-accent",
                    "background-mod-normal",
                    "control-secondary-background-default",
                ],
            ),
            (
                "bg-1",
                &[
                    "background-mod-strong",
                    "control-secondary-background-hover",
                ],
            ),
            ("text-0", &["control-primary-text-default", "text-invert"]),
            ("text-1", &["interactive-text-active"]),
            ("text-2", &["text-strong", "icon-strong"]),
            (
                "text-3",
                &[
                    "text-default",
                    "text-code",
                    "input-text-default",
                    "interactive-text-hover",
                    "interactive-icon-hover",
                    "interactive-icon-active",
                ],
            ),
            (
                "text-4",
                &[
                    "text-subtle",
                    "icon-default",
                    "icon-subtle",
                    "interactive-text-default",
                    "interactive-icon-default",
                    "channels-default",
                ],
            ),
            (
                "text-5",
                &[
                    "text-muted",
                    "icon-muted",
                    "interactive-muted",
                    "input-placeholder-text-default",
                ],
            ),
            (
                "accent-1",
                &["text-link", "text-brand", "mention-foreground"],
            ),
            (
                "accent-2",
                &[
                    "background-brand",
                    "icon-brand",
                    "border-focus",
                    "switch-background-active",
                ],
            ),
            ("accent-3", &["control-primary-background-default"]),
            ("accent-4", &["control-primary-background-hover"]),
            ("accent-5", &["control-primary-background-active"]),
            (
                "hover",
                &["interactive-background-hover", "background-mod-subtle"],
            ),
            (
                "active",
                &[
                    "interactive-background-active",
                    "interactive-background-selected",
                ],
            ),
            ("message-hover", &["message-background-hover"]),
            ("mention", &["message-mentioned-background-default"]),
            ("border-light", &["border-subtle", "border-muted"]),
            ("border", &["border-normal", "input-border-default"]),
            ("border-hover", &["border-strong"]),
            ("online", &["text-status-online", "status-online"]),
            ("idle", &["text-status-idle", "status-warning"]),
            ("dnd", &["text-status-dnd", "status-danger"]),
            ("offline", &["text-status-offline"]),
            ("font", &["font-primary", "font-headline"]),
            ("code-font", &["font-code"]),
        ],
    },
    Vocabulary {
        // An accent and its hover colour, status colours, and text colours
        // per theme over a background image.
        themes: "ClearVision",
        signature: &["main-color", "hover-color"],
        map: &[
            (
                "main-color",
                &[
                    "background-brand",
                    "control-primary-background-default",
                    "text-link",
                    "border-focus",
                    "switch-background-active",
                ],
            ),
            ("hover-color", &["control-primary-background-hover"]),
            (
                "success-color",
                &["text-feedback-positive", "status-positive"],
            ),
            (
                "danger-color",
                &[
                    "text-feedback-critical",
                    "status-danger",
                    "control-critical-primary-background-default",
                ],
            ),
            ("online-color", &["text-status-online", "status-online"]),
            ("idle-color", &["text-status-idle"]),
            ("dnd-color", &["text-status-dnd"]),
            ("offline-color", &["text-status-offline"]),
            ("normal-text", &["text-default", "input-text-default"]),
            (
                "muted-text",
                &["text-muted", "input-placeholder-text-default"],
            ),
            ("main-font", &["font-primary", "font-headline"]),
            ("code-font", &["font-code"]),
        ],
    },
    Vocabulary {
        // `--accent` and `--link-colour` as bare `r, g, b` channels.
        themes: "Slate and DiscordRecolor",
        signature: &["accent"],
        map: &[
            (
                "accent",
                &[
                    "background-brand",
                    "control-primary-background-default",
                    "border-focus",
                ],
            ),
            ("link-colour", &["text-link"]),
            ("link-color", &["text-link"]),
        ],
    },
];

/// Variables that hold a background image.
pub(crate) const IMAGES: &[&str] = &[
    "background-image",
    "background-image-url",
    "bg-image",
    "background-url",
    "user-popout-image",
    "user-modal-image",
    "dms-background-image-url",
];

/// Prefixes of Discord's own token names.
const DISCORD_PREFIXES: &[&str] = &[
    "background-",
    "text-",
    "icon-",
    "control-",
    "interactive-",
    "border-",
    "input-",
    "button-",
    "card-",
    "chat-",
    "modal-",
    "status-",
    "info-",
    "brand-",
    "mention-",
    "message-",
    "scrollbar-",
    "channel",
    "header-",
    "badge-",
    "checkbox-",
    "switch-",
    "notice-",
    "app-",
    "home-",
    "redesign-",
    "spoiler-",
    "elevation-",
    "shadow-",
    "radius-",
    "font-",
    "bg-",
];

/// The last word of Discord's token names.
const DISCORD_SUFFIXES: &[&str] = &[
    "default",
    "hover",
    "active",
    "selected",
    "pressed",
    "disabled",
    "strong",
    "subtle",
    "muted",
    "normal",
    "primary",
    "secondary",
    "tertiary",
    "high",
    "higher",
    "highest",
    "low",
    "lower",
    "lowest",
    "focus",
    "critical",
    "positive",
    "warning",
    "danger",
    "info",
    "brand",
    "link",
    "thumb",
    "track",
    "background",
    "foreground",
    "text",
    "icon",
    "border",
    "alt",
    "accent",
    "mentioned",
    "highlight",
];

/// Whether `name` looks like one of Discord's own tokens rather than a
/// theme's own variable: one of Discord's families, ending in one of the
/// words its names end in.
pub(crate) fn is_discords(name: &str) -> bool {
    DISCORD_PREFIXES.iter().any(|p| name.starts_with(p))
        && name
            .rsplit('-')
            .next()
            .is_some_and(|last| DISCORD_SUFFIXES.contains(&last))
}
