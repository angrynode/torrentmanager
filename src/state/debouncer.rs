use jiff::{Span, ToSpan, ZonedDateTime};
pub use snafu::ErrorCompat;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::hash::Hash;

pub enum DebouncedResult<T, E> {
    Success(T),
    NewSuccess(T),
    Err(E),
    Dropped,
}

/// An error logger than will only log recurring errors every `duration`.
///
/// If a frequent background request which should not fail is likely to fail until
/// manual intervention, it is useless to pollute the logs with the same error
/// message repeated over and over again. It may still be useful to log it once
/// every minute or every hour to raise attention to the issue.
///
/// Use [`DebouncedError::new`] to use a custom [`jiff::Span`] duration, or
/// [`DebouncedError::hours`] to set a duration in hours.
///
/// You can use the [`debounce_error`] macro to make common [`DebouncedResult`] workflows
/// easier:
///
/// ```rust
/// use snafu::{Whatever, whatever};
/// use torrentmanager::state::debouncer::*;
/// let mut prev_error = DebouncedError::hours(1);
///
/// fn result_fail(fail: bool) -> Result<(), Whatever> {
///     if fail {
///         whatever!("Fail")
///     }
///
///    Ok(())
/// }
///
/// // The macro turns `Result<T, E>` into `Option<T>`, printing te error and its sources
/// // if the configured duration has passed.
/// assert_eq!(None, debounce_error!(&mut prev_error, result_fail(true)));
/// // You can add an optional `&'static str` message to print when a known previous error
/// // is replaced by a successful result.
/// assert_eq!(Some(()), debounce_error!(&mut prev_error, result_fail(false), "Now successful"));
/// ```
pub struct DebouncedError {
    duration: Span,
    last_error: Option<ZonedDateTime>,
}

impl DebouncedError {
    pub fn new(duration: Span) -> Self {
        Self {
            duration,
            last_error: None,
        }
    }

    pub fn hours(hours: i64) -> Self {
        Self {
            duration: hours.hours(),
            last_error: None,
        }
    }

    pub fn debounce<T, E>(&mut self, res: Result<T, E>) -> DebouncedResult<T, E> {
        match res {
            Ok(res) => {
                if self.last_error.is_some() {
                    self.last_error = None;
                    DebouncedResult::NewSuccess(res)
                } else {
                    DebouncedResult::Success(res)
                }
            }
            Err(e) => {
                if self.save_error() {
                    DebouncedResult::Err(e)
                } else {
                    DebouncedResult::Dropped
                }
            }
        }
    }

    fn save_error(&mut self) -> bool {
        let now = ZonedDateTime::now();

        let Some(prev) = &self.last_error else {
            self.last_error = Some(now);
            return true;
        };

        // This should not error
        // https://docs.rs/jiff/latest/jiff/struct.Span.html#errors-12
        if Ordering::Greater == (&now - prev).compare(self.duration).unwrap() {
            self.last_error = Some(now);
            return true;
        }

        false
    }
}

/// A variant of `DebouncedError` where each key in the map can be successful or failed.
///
/// The key used in the map must implement `Clone`, `Debug`, `Eq` and `Hash`.
///
/// Individual errors can also be processed with the `debounce_error` macro, with an additional
/// argument for the related key. For example:
///
/// ```rust
/// use snafu::{Whatever, whatever};
/// use torrentmanager::state::debouncer::*;
/// let mut prev_error = DebouncedErrorMap::<u8>::hours(1);
///
/// fn result_fail(fail: bool) -> Result<(), Whatever> {
///     if fail {
///         whatever!("Fail")
///     }
///
///    Ok(())
/// }
///
/// // The macro turns `Result<T, E>` into `Option<T>`, printing te error and its sources
/// // if the configured duration has passed.
/// assert_eq!(None, debounce_error!(&mut prev_error, 1, result_fail(true)));
/// // You can add an optional `&'static str` message to print when a known previous error
/// // is replaced by a successful result.
/// assert_eq!(Some(()), debounce_error!(&mut prev_error, 1, result_fail(false), "Now successful"));
/// ```
///
/// In addition, [`DebouncedErrorMap::debounce_many_manual`] allows filtering entries which can be mapped
/// to a key (via the [`AsDebounceKey`] trait) for manual processing.
pub struct DebouncedErrorMap<K: DebounceKey> {
    duration: Span,
    last_error: HashMap<K, ZonedDateTime>,
}

impl<K: DebounceKey> DebouncedErrorMap<K> {
    pub fn new(duration: Span) -> Self {
        Self {
            duration,
            last_error: HashMap::new(),
        }
    }

    pub fn hours(hours: i64) -> Self {
        Self {
            duration: hours.hours(),
            last_error: HashMap::new(),
        }
    }

    pub fn debounce<T, E>(&mut self, key: K, res: Result<T, E>) -> DebouncedResult<T, E> {
        match res {
            Ok(res) => {
                if self.last_error.contains_key(&key) {
                    self.last_error.remove(&key);
                    DebouncedResult::NewSuccess(res)
                } else {
                    DebouncedResult::Success(res)
                }
            }
            Err(e) => {
                if self.save_error(key) {
                    DebouncedResult::Err(e)
                } else {
                    DebouncedResult::Dropped
                }
            }
        }
    }

    /// Manually debounce some structs which can be mapped to an error key.
    ///
    /// No message is automatically printed, simply returning the list of entries that should
    /// produce an error.
    pub fn debounce_many_manual<'a, L: AsDebounceKey<Key = K>>(
        &mut self,
        entries: &'a [L],
    ) -> Vec<&'a L> {
        let mut map = HashMap::new();
        let now = ZonedDateTime::now();

        let debounced = entries
            .iter()
            .filter(|item| {
                let key = item.as_debounce_key();

                let Some(prev) = self.last_error.remove(&key) else {
                    map.insert(key, ZonedDateTime::now());
                    return true;
                };

                // This should not error
                // https://docs.rs/jiff/latest/jiff/struct.Span.html#errors-12
                if Ordering::Greater == (&now - &prev).compare(self.duration).unwrap() {
                    map.insert(key, now.clone());
                    true
                } else {
                    // Reinsert the previous timestamp
                    map.insert(key, prev);
                    false
                }
            })
            .collect();

        self.last_error = map;
        debounced
    }

    fn save_error(&mut self, key: K) -> bool {
        let now = ZonedDateTime::now();

        let Some(prev) = &self.last_error.get(&key) else {
            self.last_error.insert(key, now);
            return true;
        };

        // This should not error
        // https://docs.rs/jiff/latest/jiff/struct.Span.html#errors-12
        if Ordering::Greater == (&now - *prev).compare(self.duration).unwrap() {
            self.last_error.insert(key, now);
            return true;
        }

        false
    }
}

#[macro_export]
macro_rules! log_error {
    ($e:expr) => {
        let mut msg = String::new();
        for source in ErrorCompat::iter_chain(&$e) {
            msg.push_str(&format!("\n  -> {source}"));
        }
        tracing::error!("{msg}");
    };
}
pub use log_error;

#[macro_export]
macro_rules! debounce_error {
    ($debouncer:expr, $res:expr) => {
        match $debouncer.debounce($res) {
            DebouncedResult::Success(res) | DebouncedResult::NewSuccess(res) => Some(res),
            DebouncedResult::Err(e) => {
                log_error!(e);
                None
            }
            DebouncedResult::Dropped => None,
        }
    };
    ($debouncer:expr, $res:expr, $success_message:literal) => {
        match $debouncer.debounce($res) {
            DebouncedResult::Success(res) => Some(res),
            DebouncedResult::NewSuccess(res) => {
                tracing::info!($success_message);
                Some(res)
            }
            DebouncedResult::Err(e) => {
                log_error!(e);
                None
            }
            DebouncedResult::Dropped => None,
        }
    };
    ($debouncer:expr, $k:expr, $res:expr) => {
        match $debouncer.debounce($k, $res) {
            DebouncedResult::Success(res) | DebouncedResult::NewSuccess(res) => Some(res),
            DebouncedResult::Err(e) => {
                log_error!(e);
                None
            }
            DebouncedResult::Dropped => None,
        }
    };
    ($debouncer:expr, $k:expr, $res:expr, $success_message:literal) => {
        match $debouncer.debounce($k, $res) {
            DebouncedResult::Success(res) => Some(res),
            DebouncedResult::NewSuccess(res) => {
                tracing::info!($success_message);
                Some(res)
            }
            DebouncedResult::Err(e) => {
                log_error!(e);
                None
            }
            DebouncedResult::Dropped => None,
        }
    };
}
pub use debounce_error;

pub trait DebounceKey: Clone + std::fmt::Debug + Eq + Hash {}
impl<T: Clone + std::fmt::Debug + Eq + Hash> DebounceKey for T {}

pub trait AsDebounceKey {
    type Key: DebounceKey;

    fn as_debounce_key(&self) -> Self::Key;
}

impl AsDebounceKey for crate::database::torrent::Torrent {
    type Key = hightorrent_api::hightorrent::TorrentID;

    fn as_debounce_key(&self) -> Self::Key {
        self.torrent_id()
    }
}

impl AsDebounceKey for hightorrent_api::hightorrent::Torrent {
    type Key = hightorrent_api::hightorrent::TorrentID;

    fn as_debounce_key(&self) -> Self::Key {
        self.id.clone()
    }
}

#[cfg(test)]
mod tests {
    use jiff::{ToSpan, ZonedDateTime};
    use std::assert_matches;
    use std::cmp::Ordering;

    #[test]
    fn friendly_jiff_reminder() {
        // Just a friendly reminder of how comparisons work with jiff
        let now = ZonedDateTime::now();
        let in_two_hours = &now + 2.hours();

        assert_matches!(
            (&in_two_hours - &now).compare(1.hours()),
            Ok(Ordering::Greater)
        );
    }
}
