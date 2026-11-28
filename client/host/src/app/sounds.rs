//! A theme's sound pack: the guest's requests to play one of the client's
//! sounds, answered with the pack's file.
//!
//! The guest asks the platform for a sound by name with a host call
//! (`Voice.playSound`, `Voice.playBundledSound`): a record with the sound's
//! name in a string field (`message1`, `call_ringing`). Method ids differ
//! between builds, so the call is found by what it carries: a CALL whose
//! record holds, as a whole string field, a name the pack replaces. That
//! call is dropped and the platform plays the pack's file instead. A sound
//! the pack leaves out plays as the client's own.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Mutex;

use rekindle_wire::Value;
use rekindle_wire::frame::{CALL, Frame, HEADER_LEN};

/// The pack: a sound's name to the file that replaces it.
static PACK: Mutex<BTreeMap<String, PathBuf>> = Mutex::new(BTreeMap::new());
/// Methods already logged by [`census`], and how many.
static SEEN: Mutex<Vec<(u16, u16)>> = Mutex::new(Vec::new());
const CENSUS: usize = 256;

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Replace the pack. True if it changed.
pub(crate) fn set_pack(pack: BTreeMap<String, PathBuf>) -> bool {
    let mut p = lock(&PACK);
    if *p == pack {
        return false;
    }
    super::log(&format!("sounds: a pack of {} sound(s)", pack.len()));
    *p = pack;
    true
}

/// The pack's entry a string names: the sound's name itself, or a path or
/// file name ending in it (`sounds/message1.mp3`).
fn sound_name<'a>(s: &str, pack: &'a BTreeMap<String, PathBuf>) -> Option<(&'a str, &'a PathBuf)> {
    let file = s
        .rsplit(|c| c == '/' || c == char::from(92))
        .next()
        .unwrap_or(s);
    let stem = file.split('.').next().unwrap_or(file);
    pack.get_key_value(stem).map(|(k, v)| (k.as_str(), v))
}

/// The record's whole string fields, at the top level.
fn strings(record: &Value) -> Vec<&str> {
    match record {
        Value::Object(f) => f
            .iter()
            .filter_map(|(_, v)| match v {
                Value::Str(s) => Some(s.as_str()),
                _ => None,
            })
            .collect(),
        Value::Str(s) => vec![s.as_str()],
        _ => Vec::new(),
    }
}

/// A host call the guest made: true if it asked for a sound the pack
/// replaces, which the platform then plays. On the guest's thread.
pub(crate) fn drops(buf: &[u8], play: Option<fn(&std::path::Path) -> bool>) -> bool {
    if buf.len() < HEADER_LEN || buf[0] != CALL {
        return false;
    }
    let Ok(frame) = Frame::from_bytes(buf) else {
        return false;
    };
    let Ok(record) = frame.record_value() else {
        return false;
    };
    census(&frame, &record);
    let file = {
        let pack = lock(&PACK);
        if pack.is_empty() {
            return false;
        }
        strings(&record)
            .into_iter()
            .find_map(|s| sound_name(s, &pack).map(|(n, f)| (n.to_string(), f.clone())))
    };
    let Some((name, file)) = file else {
        return false;
    };
    let Some(play) = play else {
        return false;
    };
    let played = play(&file);
    super::log(&format!(
        "sounds: {name} (method {}.{}) -> {} played={played}",
        frame.module,
        frame.method,
        file.display()
    ));
    played
}

/// Log each method the guest calls once, with how many strings its record
/// holds.
fn census(frame: &Frame, record: &Value) {
    let key = (frame.module, frame.method);
    let mut seen = lock(&SEEN);
    if seen.len() >= CENSUS || seen.contains(&key) {
        return;
    }
    seen.push(key);
    // How many strings, never what they are: a record can carry the
    // user's details.
    let n = strings(record).len();
    let packed = {
        let pack = lock(&PACK);
        strings(record)
            .into_iter()
            .filter_map(|s| sound_name(s, &pack).map(|(k, _)| k.to_string()))
            .collect::<Vec<_>>()
    };
    super::log(&format!(
        "census: call {}.{} strings={n} packed={packed:?}",
        frame.module, frame.method
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_call_naming_a_packed_sound_is_played_and_dropped() {
        fn play(_: &std::path::Path) -> bool {
            true
        }
        let name = rekindle_wire::PropId::from_name("name").expect("`name` is a PropId");
        let call = |s: &str| {
            Frame::call(
                0,
                900,
                1,
                &Value::Object(vec![(name, Value::Str(s.into()))]),
            )
            .to_bytes()
        };
        set_pack(BTreeMap::from([(
            "message1".to_string(),
            PathBuf::from("pop.mp3"),
        )]));
        assert!(drops(&call("message1"), Some(play)));
        assert!(!drops(&call("call_ringing"), Some(play)));
        assert!(!drops(&call("message1"), None));
        set_pack(BTreeMap::new());
        assert!(!drops(&call("message1"), Some(play)));
    }
}
