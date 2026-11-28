//! The client's icons for the contract's, as the phones' guests name them.

/// The client's icon for each of the contract's, by its asset name.
const ICONS: &[(&str, &str)] = &[
    ("star", "star"),
    ("bookmark", "bookmark"),
    ("note", "file"),
    ("palette", "paint_palette"),
    ("bolt", "flash"),
    ("heart", "heart"),
    ("bell", "bell"),
    ("gear", "settings"),
    ("link", "link"),
    ("search", "magnifying_glass"),
    ("sparkle", "sparkles"),
    ("eye", "eye"),
    ("eye-off", "eye_slash"),
    ("clock", "clock"),
    ("pin", "pin"),
    ("puzzle", "puzzle_piece"),
    ("translate", "language"),
    ("microphone", "microphone"),
    ("headphones", "headphones"),
    ("camera", "camera"),
    ("shield", "shield"),
    ("lock", "lock"),
    ("user", "user"),
    ("users", "group"),
    ("chat", "chat"),
    ("reply", "arrow_angle_left_up"),
    ("copy", "copy"),
    ("trash", "trash"),
    ("edit", "pencil"),
    ("check", "checkmark_large"),
    ("cross", "x_small"),
    ("info", "circle_information"),
    ("warning", "warning"),
    ("download", "download"),
    ("upload", "upload"),
    ("globe", "globe_earth"),
    ("code", "angle_brackets"),
    ("hash", "hashmark"),
    ("at", "at"),
    ("smile", "reaction"),
    ("image", "image"),
    ("music", "music"),
    ("play", "play"),
    ("pause", "pause"),
    ("screen", "screen"),
    ("mobile", "mobile_phone"),
    ("browser", "browser"),
    ("controller", "game_controller"),
];

/// The `uri` of a contract icon.
pub(crate) fn icon_uri(name: &str) -> Option<String> {
    ICONS
        .iter()
        .find(|(c, _)| *c == name)
        .map(|(_, client)| format!("res://ic_mana_{client}"))
}
