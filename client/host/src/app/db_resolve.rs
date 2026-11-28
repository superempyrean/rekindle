//! The Database module's method and field numbers, learned from the guest's
//! own calls by shape so a build that renumbers them doesn't break the
//! reads.
//!
//! The guest opens its store (`Database.open`) and loads its cache with
//! `get` and `scan` at startup. Each call's record has a fixed shape:
//!
//! - open: a string (the store name), an array (its tables) and no handle;
//!   its reply carries the handle.
//! - get: the handle, the table and the key; its reply has a bool (found)
//!   and the value as the body.
//! - scan: the handle, the table, a prefix and a `keysOnly` bool; its reply
//!   body is the rows.
//!
//! The numbers are committed only once one module shows all three shapes,
//! so no other module's traffic is mistaken for the store's. The table is
//! the string field get and scan share; the key is get's other string, the
//! prefix is scan's. Until the signature is seen the recovered numbers of
//! build 357201 stand, which the current phone builds match. `getMany` and
//! `close` aren't exercised by the guest at startup, so they keep their
//! recovered numbers.

use std::sync::Mutex;

use rekindle_wire::{PropId, Value};

/// Build 357201's numbers, the fallback until the signature reveals them.
pub(super) mod default {
    pub(crate) const MODULE: u16 = 22;
    pub(crate) const OPEN: u16 = 379;
    pub(crate) const GET: u16 = 380;
    pub(crate) const SCAN: u16 = 381;
    pub(crate) const CLOSE: u16 = 387;
    pub(crate) const DESTROY: u16 = 388;
    pub(crate) const GET_MANY: u16 = 2838;
    pub(crate) const HANDLE: u16 = 400;
    pub(crate) const TABLE: u16 = 404;
    pub(crate) const KEY: u16 = 405;
    pub(crate) const FOUND: u16 = 406;
    pub(crate) const ERROR: u16 = 403;
    pub(crate) const PREFIX: u16 = 407;
    pub(crate) const KEYS_ONLY: u16 = 408;
    pub(crate) const KEYS: u16 = 2796;
}

/// A module's observed Database shapes, before the signature is complete.
#[derive(Default)]
struct Candidate {
    /// The open method, once a `{string, array}` call there got an int
    /// reply.
    open: Option<u16>,
    /// The open reply's int fields, to read the handle from once the handle
    /// field is known.
    open_ints: Vec<(u16, i64)>,
    /// The get method and its string field keys.
    get: Option<(u16, Vec<u16>)>,
    /// The scan method, its string field keys, and its `keysOnly` field.
    scan: Option<(u16, Vec<u16>, u16)>,
    /// The handle field, the int get and scan carry.
    handle: Option<u16>,
    /// An open call there waiting for its reply, by call id.
    pending: Option<u32>,
}

/// The committed numbers of the store's module.
#[derive(Clone, Copy)]
struct Committed {
    module: u16,
    get: u16,
    scan: u16,
    handle: u16,
    table: u16,
    key: u16,
    prefix: u16,
    keys_only: u16,
}

struct State {
    /// Per module, until one completes the signature. One store, so this
    /// holds at most a few.
    cands: Vec<(u16, Candidate)>,
    done: Option<Committed>,
    /// The handle the open reply returned, recomputed on commit if the
    /// handle field turned out to differ from the recovered one.
    reopen: Option<i32>,
}

impl State {
    const fn new() -> Self {
        State {
            cands: Vec::new(),
            done: None,
            reopen: None,
        }
    }

    fn cand(&mut self, module: u16) -> &mut Candidate {
        if !self.cands.iter().any(|(m, _)| *m == module) {
            self.cands.push((module, Candidate::default()));
        }
        &mut self.cands.iter_mut().find(|(m, _)| *m == module).unwrap().1
    }

    /// Commit `module` once its candidate has open, get and scan.
    fn try_commit(&mut self, module: u16) {
        if self.done.is_some() {
            return;
        }
        let Some((_, c)) = self.cands.iter().find(|(m, _)| *m == module) else {
            return;
        };
        let (Some(get), Some(scan), Some(handle)) = (c.get.as_ref(), c.scan.as_ref(), c.handle)
        else {
            return;
        };
        // The table is the string field get and scan share.
        let Some(&table) = get.1.iter().find(|k| scan.1.contains(k)) else {
            return;
        };
        let Some(&key) = get.1.iter().find(|k| **k != table) else {
            return;
        };
        let Some(&prefix) = scan.1.iter().find(|k| **k != table) else {
            return;
        };
        let committed = Committed {
            module,
            get: get.0,
            scan: scan.0,
            handle,
            table,
            key,
            prefix,
            keys_only: scan.2,
        };
        // Recompute the store handle from the open reply, now that the
        // handle field is known.
        self.reopen = self
            .cands
            .iter()
            .find(|(m, _)| *m == module)
            .and_then(|(_, c)| c.open_ints.iter().find(|(k, _)| *k == handle))
            .and_then(|(_, v)| i32::try_from(*v).ok());
        super::log(&format!(
            "db: resolved module {module} get {} scan {} handle {handle} table {table} key {key} prefix {prefix}",
            committed.get, committed.scan
        ));
        self.done = Some(committed);
        self.cands.clear();
    }
}

static S: Mutex<State> = Mutex::new(State::new());

fn lock() -> std::sync::MutexGuard<'static, State> {
    S.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The fields of `record` by value kind: ints (key, value), strings, bools,
/// arrays.
fn kinds(record: &Value) -> (Vec<(u16, i64)>, Vec<u16>, Vec<u16>, Vec<u16>) {
    let mut ints = Vec::new();
    let mut strs = Vec::new();
    let mut bools = Vec::new();
    let mut arrs = Vec::new();
    if let Value::Object(pairs) = record {
        for (k, v) in pairs {
            match v {
                Value::I32(_) | Value::I64(_) => {
                    if let Some(n) = v.as_int() {
                        ints.push((k.0, n));
                    }
                }
                Value::Str(_) => strs.push(k.0),
                Value::Bool(_) => bools.push(k.0),
                Value::Array(_) | Value::U32Array(_) => arrs.push(k.0),
                _ => {}
            }
        }
    }
    (ints, strs, bools, arrs)
}

/// Learn from a Database-shaped call.
pub(super) fn on_call(module: u16, method: u16, call: u32, record: &Value) {
    let (ints, strs, bools, arrs) = kinds(record);
    let mut s = lock();
    if s.done.is_some() {
        return;
    }
    // open: a string and an array, no handle. Confirmed by its reply.
    if ints.is_empty() && !arrs.is_empty() && !strs.is_empty() {
        s.cand(module).pending = Some(call);
        return;
    }
    if ints.len() == 1 && strs.len() == 2 && arrs.is_empty() {
        let handle = ints[0].0;
        if bools.is_empty() {
            let c = s.cand(module);
            c.get = Some((method, strs));
            c.handle.get_or_insert(handle);
        } else if bools.len() == 1 {
            let c = s.cand(module);
            c.scan = Some((method, strs, bools[0]));
            c.handle.get_or_insert(handle);
        }
        s.try_commit(module);
    }
}

/// An open reply confirms its module's open method and the handle. Returns
/// the handle to open the store with when this reply is an open's.
pub(super) fn on_reply(module: u16, method: u16, call: u32, record: &Value) -> Option<i32> {
    let (ints, ..) = kinds(record);
    let mut s = lock();
    let pending = s
        .cands
        .iter()
        .find(|(m, c)| *m == module && c.pending == Some(call));
    if pending.is_none() || ints.is_empty() {
        return None;
    }
    let c = s.cand(module);
    c.pending = None;
    c.open = Some(method);
    c.open_ints = ints.clone();
    s.try_commit(module);
    // The handle: at the resolved field once known, else the recovered one,
    // else the first int.
    let handle_key = s.done.map(|d| d.handle).unwrap_or(default::HANDLE);
    ints.iter()
        .find(|(k, _)| *k == handle_key)
        .or_else(|| ints.first())
        .and_then(|(_, v)| i32::try_from(*v).ok())
}

/// If the handle field turned out to differ from the recovered one, the
/// store handle recomputed from the open reply. Taken once.
pub(super) fn reopen_handle() -> Option<i32> {
    lock().reopen.take()
}

pub(super) fn module() -> u16 {
    lock().done.map_or(default::MODULE, |d| d.module)
}
pub(super) fn get() -> u16 {
    lock().done.map_or(default::GET, |d| d.get)
}
pub(super) fn scan() -> u16 {
    lock().done.map_or(default::SCAN, |d| d.scan)
}
pub(super) fn handle_id() -> PropId {
    PropId(lock().done.map_or(default::HANDLE, |d| d.handle))
}
pub(super) fn table_id() -> PropId {
    PropId(lock().done.map_or(default::TABLE, |d| d.table))
}
pub(super) fn key_id() -> PropId {
    PropId(lock().done.map_or(default::KEY, |d| d.key))
}
pub(super) fn prefix_id() -> PropId {
    PropId(lock().done.map_or(default::PREFIX, |d| d.prefix))
}
pub(super) fn keys_only_id() -> PropId {
    PropId(lock().done.map_or(default::KEYS_ONLY, |d| d.keys_only))
}
