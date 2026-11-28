//! Click-to-inspect for rekindle's theme editor. The manager asks for it
//! ([`arm`]); a platform that can find what drew the element under a
//! click says so at start ([`set_supported`]), watches [`armed`], and
//! hands back what it found ([`report`]), which the manager takes
//! ([`take`]).

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// What drew the element the user clicked.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Picked {
    /// Theme tokens, each with what it drew there (`fill`, `text`,
    /// `border`), the most of the element first.
    pub tokens: Vec<(String, String)>,
    /// The named surface the element is in, if the platform knows one.
    pub surface: Option<String>,
    /// What the platform couldn't tell, for the user.
    pub note: Option<String>,
}

static SUPPORTED: AtomicBool = AtomicBool::new(false);
static ARMED: AtomicBool = AtomicBool::new(false);
static PICKED: Mutex<Option<Picked>> = Mutex::new(None);

/// The platform finds what drew an element the user clicks.
pub fn set_supported(on: bool) {
    SUPPORTED.store(on, Ordering::SeqCst);
}

pub fn supported() -> bool {
    SUPPORTED.load(Ordering::SeqCst)
}

/// Look at the next click, or stop looking.
pub fn arm(on: bool) {
    ARMED.store(on, Ordering::SeqCst);
}

/// Whether the next click is the user's pick.
pub fn armed() -> bool {
    ARMED.load(Ordering::SeqCst)
}

/// What the platform found. Looking stops.
pub fn report(p: Picked) {
    ARMED.store(false, Ordering::SeqCst);
    *PICKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(p);
}

/// The last pick, once.
pub fn take() -> Option<Picked> {
    PICKED
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .take()
}
