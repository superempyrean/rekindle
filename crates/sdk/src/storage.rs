//! Per-plugin key/value storage (requires `storage`).
//!
//! Values are strings; [`get_or`] and [`set`] convert. Only this plugin sees
//! its keys, and they belong to the account the user is logged in with. The
//! limits are 256 bytes per key, 64 KiB per value, and 1024 keys and 1 MiB
//! in all.

use std::str::FromStr;

use crate::raw::rekindle::plugin::storage;
pub use storage::StorageError;

/// The stored value of `key`, if any.
pub fn get(key: &str) -> Option<String> {
    storage::get(key)
}

/// The stored value of `key` parsed as `T`, or `default` if it's missing or
/// doesn't parse.
pub fn get_or<T: FromStr>(key: &str, default: T) -> T {
    get(key).and_then(|v| v.parse().ok()).unwrap_or(default)
}

/// Stores `value` as text (`true`, `42`, `#ff00aa`, ...). Fails with the
/// limit it would break: [`StorageError::KeyTooLong`],
/// [`StorageError::ValueTooLarge`] or [`StorageError::QuotaExceeded`].
#[expect(
    clippy::needless_pass_by_value,
    reason = "callers pass values as they are: `set(\"count\", 3)`"
)]
pub fn set(key: &str, value: impl ToString) -> Result<(), StorageError> {
    storage::set(key, &value.to_string())
}

/// Removes `key`; nothing happens if it isn't there.
pub fn delete(key: &str) {
    storage::delete(key);
}

/// Every key the plugin has stored, sorted.
pub fn keys() -> Vec<String> {
    storage::keys(None)
}

/// The keys starting with `prefix`, sorted.
pub fn keys_with_prefix(prefix: &str) -> Vec<String> {
    storage::keys(Some(prefix))
}

/// The values of several keys at once, in the same order.
pub fn get_many(keys: &[&str]) -> Vec<Option<String>> {
    let keys: Vec<String> = keys.iter().map(|k| (*k).to_string()).collect();
    storage::get_many(&keys)
}

/// The bytes used and the bytes allowed.
pub fn usage() -> (u64, u64) {
    storage::usage()
}

/// A type [`Persisted`] can keep: how it is written as a stored string, and
/// read back.
pub trait Persist: Sized {
    /// The stored form.
    fn encode(&self) -> String;
    /// The value from its stored form, or `None` if it isn't one.
    fn decode(s: &str) -> Option<Self>;
}

macro_rules! persist_by_text {
    ($($t:ty),*) => {$(
        impl Persist for $t {
            fn encode(&self) -> String {
                self.to_string()
            }
            fn decode(s: &str) -> Option<Self> {
                s.parse().ok()
            }
        }
    )*};
}
persist_by_text!(String, bool, i32, i64, u32, u64, f64);

/// One item per line, so an item can't hold a line break.
impl Persist for Vec<String> {
    fn encode(&self) -> String {
        self.join("\n")
    }
    fn decode(s: &str) -> Option<Self> {
        Some(
            s.lines()
                .filter(|l| !l.is_empty())
                .map(String::from)
                .collect(),
        )
    }
}

/// A value kept in storage under a key, for state that isn't a setting
/// (pins, recently used items). It is read on first use. With `read-client`,
/// it is read again after the user switches account, which swaps the
/// plugin's storage.
///
/// ```no_run
/// # use rekindle_sdk::prelude::*;
/// let mut recent: Persisted<Vec<String>> = Persisted::new("recent");
/// let first = recent.get().first().cloned();
/// recent.update(|r| r.insert(0, "(^_^)".into()))?;
/// # Ok::<(), rekindle_sdk::storage::StorageError>(())
/// ```
pub struct Persisted<T: Persist + Clone> {
    key: String,
    fallback: T,
    /// The value, and the account count it was read under.
    cell: std::cell::RefCell<Option<(u64, T)>>,
}

impl<T: Persist + Clone + Default> Persisted<T> {
    /// The value under `key`, or `T::default()` while there is none.
    pub fn new(key: &str) -> Self {
        Self::with_default(key, T::default())
    }
}

impl<T: Persist + Clone> Persisted<T> {
    /// The value under `key`, or `fallback` while there is none or it
    /// doesn't decode.
    pub fn with_default(key: &str, fallback: T) -> Self {
        Self {
            key: key.into(),
            fallback,
            cell: std::cell::RefCell::new(None),
        }
    }

    /// The current value.
    pub fn get(&self) -> std::cell::Ref<'_, T> {
        let account = crate::__private::account();
        let fresh = matches!(&*self.cell.borrow(), Some((a, _)) if *a == account);
        if !fresh {
            let v = get(&self.key)
                .and_then(|s| T::decode(&s))
                .unwrap_or_else(|| self.fallback.clone());
            *self.cell.borrow_mut() = Some((account, v));
        }
        std::cell::Ref::map(self.cell.borrow(), |c| {
            &c.as_ref().expect("read just above").1
        })
    }

    /// Stores `value`. Fails as [`set`] does, and keeps the old value then.
    pub fn set(&mut self, value: T) -> Result<(), StorageError> {
        storage::set(&self.key, &value.encode())?;
        *self.cell.get_mut() = Some((crate::__private::account(), value));
        Ok(())
    }

    /// Changes the value with `f` and stores it.
    pub fn update(&mut self, f: impl FnOnce(&mut T)) -> Result<(), StorageError> {
        let mut v = self.get().clone();
        f(&mut v);
        self.set(v)
    }
}

impl<T: Persist + Clone + std::fmt::Debug> std::fmt::Debug for Persisted<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Persisted")
            .field("key", &self.key)
            .field("value", &self.cell.borrow().as_ref().map(|(_, v)| v))
            .finish_non_exhaustive()
    }
}
