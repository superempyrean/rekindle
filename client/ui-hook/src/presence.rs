//! The presence dots' statuses, and the theme tokens that colour them, for
//! every platform that draws the dots.

/// Each status a presence dot shows, with the theme tokens that colour it.
/// The first token a theme sets wins.
pub const STATUS_DOTS: [(&str, &[&str]); 5] = [
    ("online", &["status-online", "text-status-online"]),
    ("idle", &["text-status-idle", "status-idle"]),
    ("dnd", &["text-status-dnd", "status-danger"]),
    ("offline", &["text-status-offline"]),
    ("streaming", &["status-streaming"]),
];

/// The colour a theme gives the dots of `status`, given what it sets each
/// token to. `None` when it sets none of the status's tokens, or the status
/// isn't one of [`STATUS_DOTS`].
pub fn dot_colour(status: &str, set: impl Fn(&str) -> Option<u32>) -> Option<u32> {
    let (_, tokens) = STATUS_DOTS.iter().find(|(s, _)| *s == status)?;
    tokens.iter().find_map(|t| set(t))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_token_set_wins() {
        let set = |t: &str| match t {
            "status-danger" => Some(1),
            "text-status-dnd" => Some(2),
            _ => None,
        };
        assert_eq!(dot_colour("dnd", set), Some(2));
        assert_eq!(
            dot_colour("dnd", |t| (t == "status-danger").then_some(1)),
            Some(1)
        );
        assert_eq!(dot_colour("online", set), None);
        assert_eq!(dot_colour("away", set), None);
    }
}
