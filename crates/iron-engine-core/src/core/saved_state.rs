//! Saved state that survives a process restart, in release builds too
//!.
//!
//! The app registers what to keep under a key and a version: a function that
//! produces the text and a function that takes it back. The host restores
//! once, when the app opens and before the first frame, and saves when the
//! app goes to the background, when the main window closes and when the
//! process exits. Nothing is saved on a timer: at rest there is no work.
//!
//! ```
//! use iron_engine_core::core::saved_state::{self, MemoryStore, SaveMode, SaveOutcome};
//! use std::sync::Arc;
//!
//! let store = MemoryStore::default();
//! let _entry = saved_state::register(
//!     "inbox.filter",
//!     1,
//!     || Some("unread".to_owned()),
//!     |saved| assert_eq!(saved, None), // first run: nothing saved yet
//! )
//! .unwrap();
//! saved_state::open(Some(Arc::new(store.clone())));
//! assert_eq!(saved_state::save(SaveMode::Blocking), SaveOutcome::Written);
//! ```
//!
//! Rules:
//!
//! * A key is restored at most once per run. An entry registered before the
//!   host opened the store is restored when it opens; one registered later
//!   is restored at once, inside [`register`].
//! * Text saved under another version, or a store that does not parse,
//!   restores nothing: the entry receives `None` and the discard is counted
//!   in [`stats`].
//! * State saved by an earlier run whose key was not registered in this run
//!   is kept in the next save (a screen not opened yet keeps its state),
//!   until [`clear`] erases everything.
//! * Each entry is limited to [`SavedStateLimits::max_entry_bytes`] and the
//!   whole store to [`SavedStateLimits::max_total_bytes`]. What does not fit
//!   is left out of the save and counted.
//! * [`SaveMode::Background`] writes on the conductor's I/O worker, so the
//!   frame never waits for the disk; [`SaveMode::Blocking`] writes before it
//!   returns (the final save at exit). A later save always wins over an
//!   earlier one still queued.
//!
//! This is separate from the debug-only hot reload state in
//! [`hot_state`](crate::core::hot_state), which keeps its own behavior.

use crate::core::graph::{batch, untrack, Signal, StateCodec};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};

/// Where the saved state lives: one blob per app. The host adapts the app's
/// storage (`iron_platform::KeyValueStorage`, `localStorage` on the web).
/// Calls block; the engine makes them on a worker, except the final save.
pub trait SavedStateStore: Send + Sync {
    /// The saved blob, `Ok(None)` when nothing was saved.
    fn read(&self) -> Result<Option<Vec<u8>>, String>;
    /// Replaces the blob as one unit (the old one or the new one, never half).
    fn write(&self, bytes: &[u8]) -> Result<(), String>;
    /// Removes the blob; removing nothing is a success.
    fn clear(&self) -> Result<(), String>;
}

/// A store in memory, for tests and for apps that keep nothing on disk.
/// Clones share the same blob.
#[derive(Debug, Clone, Default)]
pub struct MemoryStore {
    blob: Arc<Mutex<Option<Vec<u8>>>>,
}

impl MemoryStore {
    /// The blob saved now.
    pub fn contents(&self) -> Option<Vec<u8>> {
        lock(&self.blob).clone()
    }
}

impl SavedStateStore for MemoryStore {
    fn read(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.contents())
    }
    fn write(&self, bytes: &[u8]) -> Result<(), String> {
        *lock(&self.blob) = Some(bytes.to_vec());
        Ok(())
    }
    fn clear(&self) -> Result<(), String> {
        *lock(&self.blob) = None;
        Ok(())
    }
}

/// Size limits, in bytes of UTF-8 text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedStateLimits {
    /// Largest text of one entry. Default 16 KiB.
    pub max_entry_bytes: usize,
    /// Largest blob, with every entry and its framing. Default 256 KiB.
    pub max_total_bytes: usize,
}

impl Default for SavedStateLimits {
    fn default() -> Self {
        Self {
            max_entry_bytes: 16 * 1024,
            max_total_bytes: 256 * 1024,
        }
    }
}

/// Counters since the start of the run (this thread).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SavedStateStats {
    /// Entries restored with their saved text.
    pub restored: u64,
    /// Saved entries dropped because the registered version differs.
    pub discarded_version: u64,
    /// Saved blobs that did not parse, and saved texts that a typed entry
    /// ([`register_signal`]) could not decode.
    pub discarded_corrupt: u64,
    /// Entries left out of a save for exceeding `max_entry_bytes`.
    pub refused_entry_size: u64,
    /// Entries left out of a save because the blob would exceed `max_total_bytes`.
    pub refused_total_size: u64,
    /// Successful writes (and clears) of the store.
    pub writes: u64,
    /// Failed writes (and clears) of the store.
    pub write_failures: u64,
    /// Failed reads of the store at open.
    pub read_failures: u64,
}

/// How [`save`] writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveMode {
    /// On the conductor's I/O worker: the frame does not wait.
    Background,
    /// Before returning: the final save when the process exits.
    Blocking,
}

/// What [`save`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    /// No store is open (the host was not told where to save).
    NoStore,
    /// The blob is the same as the last one written: nothing to do.
    Unchanged,
    /// Handed to the I/O worker.
    Scheduled,
    /// Written before returning.
    Written,
    /// The blocking write failed; the next save tries again.
    Failed(String),
}

/// Why [`register`] refused an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SavedStateError {
    /// Empty, longer than [`MAX_KEY_BYTES`], or with control characters.
    InvalidKey,
    /// Another live entry has this key.
    DuplicateKey,
}

impl std::fmt::Display for SavedStateError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::InvalidKey => "invalid saved state key",
            Self::DuplicateKey => "saved state key already registered",
        })
    }
}

impl std::error::Error for SavedStateError {}

/// Longest key, in bytes.
pub const MAX_KEY_BYTES: usize = 128;

/// First line of the blob; another format restores nothing.
const HEADER: &str = "iron-saved-state/1\n";

/// Name of the I/O sequence of the writes (one at a time, in order).
const IO_NAME: &str = "iron-saved-state";

type SaveFn = Rc<dyn Fn() -> Option<String>>;
type RestoreFn = Box<dyn FnOnce(Option<&str>)>;

struct Entry {
    id: u64,
    version: u32,
    save: SaveFn,
}

#[derive(Default)]
struct Registry {
    entries: BTreeMap<String, Entry>,
    /// Entries registered before the open, waiting for their restore.
    waiting: Vec<(String, u32, RestoreFn)>,
    next_id: u64,
    opened: bool,
    /// Saved entries not claimed by a registration in this run.
    unclaimed: BTreeMap<String, (u32, String)>,
    store: Option<Arc<dyn SavedStateStore>>,
    limits: SavedStateLimits,
    stats: SavedStateStats,
    last_sent: Option<Vec<u8>>,
    writer: Arc<Writer>,
}

/// State shared with the I/O worker.
#[derive(Default)]
struct Writer {
    /// Sequence number of the newest job handed out.
    issued: AtomicU64,
    /// Sequence number of the newest job finished (or superseded).
    done: Mutex<u64>,
    finished: Condvar,
    writes: AtomicU64,
    failures: AtomicU64,
    /// A background write failed: the next save must not skip as unchanged.
    failed: AtomicBool,
}

enum Job {
    Write(Vec<u8>),
    Clear,
}

iron_thread_store::thread_store! {
    static REGISTRY: RefCell<Registry> = RefCell::new(Registry::default());
}

fn with<R>(f: impl FnOnce(&mut Registry) -> R) -> R {
    REGISTRY.with(|r| f(&mut r.borrow_mut()))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Keeps an entry registered; dropping it unregisters the key (its state is
/// then left out of the next save). [`detach`](Self::detach) keeps it for
/// the rest of the run.
#[must_use = "dropping the entry unregisters it"]
#[derive(Debug)]
pub struct SavedStateEntry {
    key: String,
    id: u64,
}

impl SavedStateEntry {
    /// The key of the entry.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Keeps the entry registered until the end of the run.
    pub fn detach(mut self) {
        self.id = 0;
    }
}

impl Drop for SavedStateEntry {
    fn drop(&mut self) {
        if self.id == 0 {
            return;
        }
        let _ = REGISTRY.try_with(|r| {
            if let Ok(mut r) = r.try_borrow_mut() {
                if r.entries.get(&self.key).is_some_and(|e| e.id == self.id) {
                    r.entries.remove(&self.key);
                }
                r.waiting.retain(|(key, _, _)| key != &self.key);
            }
        });
    }
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= MAX_KEY_BYTES && !key.chars().any(char::is_control)
}

/// Registers state to keep across runs under `key` and `version`.
///
/// * `save` gives the text to keep now, or `None` to keep nothing for this
///   key. It runs on the UI thread when the host saves.
/// * `restore` receives the text saved by an earlier run, once: `None` when
///   nothing was saved, the version differs or the store was corrupt.
///
/// Bump `version` whenever the text format changes: old text is then dropped
/// instead of being parsed as the new format. Keys must be unique among the
/// live entries.
pub fn register(
    key: &str,
    version: u32,
    save: impl Fn() -> Option<String> + 'static,
    restore: impl FnOnce(Option<&str>) + 'static,
) -> Result<SavedStateEntry, SavedStateError> {
    if !valid_key(key) {
        return Err(SavedStateError::InvalidKey);
    }
    let restore: RestoreFn = Box::new(restore);
    let (id, now) = with(|r| {
        if r.entries.contains_key(key) {
            return Err(SavedStateError::DuplicateKey);
        }
        r.next_id += 1;
        let id = r.next_id;
        r.entries.insert(
            key.to_owned(),
            Entry {
                id,
                version,
                save: Rc::new(save),
            },
        );
        if r.opened {
            let text = claim(r, key, version);
            Ok((id, Some((restore, text))))
        } else {
            r.waiting.push((key.to_owned(), version, restore));
            Ok((id, None))
        }
    })?;
    if let Some((restore, text)) = now {
        restore(text.as_deref());
    }
    Ok(SavedStateEntry {
        key: key.to_owned(),
        id,
    })
}

/// Registers a signal: its value is saved with [`StateCodec`] and set back
/// at the restore. Text that does not decode as `T` leaves the signal as it
/// is and counts as corrupt.
pub fn register_signal<T: StateCodec + 'static>(
    key: &str,
    version: u32,
    signal: &Signal<T>,
) -> Result<SavedStateEntry, SavedStateError> {
    let source = *signal;
    let target = *signal;
    register(
        key,
        version,
        move || untrack(|| source.try_with(StateCodec::encode)),
        move |text| {
            let Some(text) = text else {
                return;
            };
            match T::decode(text) {
                Some(value) => target.set(value),
                None => with(|r| {
                    r.stats.restored = r.stats.restored.saturating_sub(1);
                    r.stats.discarded_corrupt += 1;
                }),
            }
        },
    )
}

/// The saved text for `key` if its version matches, counting the outcome.
fn claim(r: &mut Registry, key: &str, version: u32) -> Option<String> {
    let (saved_version, text) = r.unclaimed.remove(key)?;
    if saved_version == version {
        r.stats.restored += 1;
        Some(text)
    } else {
        r.stats.discarded_version += 1;
        None
    }
}

/// Opens the store and, on the first call of the run, restores every entry
/// registered so far (later entries are restored as they register). `None`
/// means nothing can be saved: entries receive `None`. Later calls only
/// replace the store. The host calls this before the first frame.
pub fn open(store: Option<Arc<dyn SavedStateStore>>) {
    let first = with(|r| {
        r.store.clone_from(&store);
        !std::mem::replace(&mut r.opened, true)
    });
    if !first {
        return;
    }
    let saved = store.map(|store| store.read());
    let restores = with(|r| {
        match saved {
            Some(Ok(Some(bytes))) => match parse(&bytes, r.limits) {
                Some(entries) => r.unclaimed = entries,
                None => r.stats.discarded_corrupt += 1,
            },
            Some(Err(_)) => r.stats.read_failures += 1,
            Some(Ok(None)) | None => {}
        }
        std::mem::take(&mut r.waiting)
            .into_iter()
            .map(|(key, version, restore)| {
                let text = claim(r, &key, version);
                (restore, text)
            })
            .collect::<Vec<_>>()
    });
    batch(|| {
        for (restore, text) in restores {
            restore(text.as_deref());
        }
    });
}

/// Saves every registered entry plus the saved state not claimed in this
/// run. Skips the write when the blob did not change since the last one.
pub fn save(mode: SaveMode) -> SaveOutcome {
    let Some((store, sources, unclaimed, limits)) = with(|r| {
        let store = r.store.clone()?;
        let sources: Vec<(String, u32, SaveFn)> = r
            .entries
            .iter()
            .map(|(key, e)| (key.clone(), e.version, e.save.clone()))
            .collect();
        Some((store, sources, r.unclaimed.clone(), r.limits))
    }) else {
        return SaveOutcome::NoStore;
    };
    let mut entries: BTreeMap<String, (u32, String)> = unclaimed;
    let mut refused_entry = 0;
    for (key, version, source) in sources {
        match source() {
            Some(text) if text.len() > limits.max_entry_bytes => refused_entry += 1,
            Some(text) => {
                entries.insert(key, (version, text));
            }
            None => {
                entries.remove(&key);
            }
        }
    }
    let (blob, refused_total) = encode(&entries, limits);
    let writer = with(|r| {
        r.stats.refused_entry_size += refused_entry;
        r.stats.refused_total_size += refused_total;
        r.writer.clone()
    });
    if writer.failed.swap(false, Ordering::AcqRel) {
        with(|r| r.last_sent = None);
    }
    if with(|r| r.last_sent.as_ref() == Some(&blob)) {
        return SaveOutcome::Unchanged;
    }
    let job = if entries.is_empty() {
        Job::Clear
    } else {
        Job::Write(blob.clone())
    };
    with(|r| r.last_sent = Some(blob));
    match dispatch(&writer, store, job, mode) {
        Ok(outcome) => outcome,
        Err(error) => {
            with(|r| r.last_sent = None);
            SaveOutcome::Failed(error)
        }
    }
}

/// Erases the saved state, in the store and what this run had not claimed
/// (sign out, for example). Registered entries stay registered: their
/// current values are saved again at the next save unless their `save`
/// returns `None`. The removal runs on the I/O worker.
pub fn clear() {
    let Some(store) = with(|r| {
        r.unclaimed.clear();
        r.last_sent = None;
        r.store.clone()
    }) else {
        return;
    };
    let writer = with(|r| r.writer.clone());
    let _ = dispatch(&writer, store, Job::Clear, SaveMode::Background);
}

/// Waits until every write handed to the worker has finished. For tests and
/// for a host that must be sure before it exits (a blocking save already
/// supersedes the queued ones).
pub fn flush() {
    let writer = with(|r| r.writer.clone());
    let target = writer.issued.load(Ordering::Acquire);
    let done = lock(&writer.done);
    let _done = writer
        .finished
        .wait_while(done, |done| *done < target)
        .unwrap_or_else(std::sync::PoisonError::into_inner);
}

/// Replaces the size limits (for the next saves and for the open).
pub fn set_limits(limits: SavedStateLimits) {
    with(|r| r.limits = limits);
}

/// The size limits in force.
pub fn limits() -> SavedStateLimits {
    with(|r| r.limits)
}

/// Counters since the start of the run.
pub fn stats() -> SavedStateStats {
    with(|r| {
        let mut stats = r.stats;
        stats.writes = r.writer.writes.load(Ordering::Acquire);
        stats.write_failures = r.writer.failures.load(Ordering::Acquire);
        stats
    })
}

/// Whether the store was opened in this run.
pub fn is_open() -> bool {
    with(|r| r.opened)
}

fn dispatch(
    writer: &Arc<Writer>,
    store: Arc<dyn SavedStateStore>,
    job: Job,
    mode: SaveMode,
) -> Result<SaveOutcome, String> {
    let seq = writer.issued.fetch_add(1, Ordering::AcqRel) + 1;
    if mode == SaveMode::Background {
        let shared = writer.clone();
        let worker_store = store.clone();
        // The job is moved into the worker; a refused spawn drops it, so the
        // inline fallback below builds the same job again from `retry`.
        let retry = match &job {
            Job::Write(bytes) => Job::Write(bytes.clone()),
            Job::Clear => Job::Clear,
        };
        let spawned = iron_engine_runtime::conductor::spawn_blocking(
            IO_NAME,
            move || {
                if run(&shared, worker_store.as_ref(), job, seq).is_err() {
                    shared.failed.store(true, Ordering::Release);
                }
            },
            || {},
        );
        if spawned.is_ok() {
            return Ok(SaveOutcome::Scheduled);
        }
        return run(writer, store.as_ref(), retry, seq).map(|()| SaveOutcome::Written);
    }
    run(writer, store.as_ref(), job, seq).map(|()| SaveOutcome::Written)
}

/// Runs job `seq` unless a newer one already finished. Holds the lock while
/// writing, so writes never cross and the newest always lands last.
fn run(writer: &Writer, store: &dyn SavedStateStore, job: Job, seq: u64) -> Result<(), String> {
    let mut done = lock(&writer.done);
    if *done >= seq {
        return Ok(()); // superseded by a newer write
    }
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| match &job {
        Job::Write(bytes) => store.write(bytes),
        Job::Clear => store.clear(),
    }))
    .unwrap_or_else(|_| Err("the store panicked".to_owned()));
    *done = seq;
    drop(done);
    writer.finished.notify_all();
    match &result {
        Ok(()) => writer.writes.fetch_add(1, Ordering::AcqRel),
        Err(_) => writer.failures.fetch_add(1, Ordering::AcqRel),
    };
    result
}

/// Appends `<byte length>:<text>`.
fn push_field(out: &mut String, text: &str) {
    out.push_str(&text.len().to_string());
    out.push(':');
    out.push_str(text);
}

/// Splits one `<byte length>:<text>` field off the front of `text`.
fn take_field(text: &str) -> Option<(&str, &str)> {
    let (len, rest) = text.split_once(':')?;
    if len.is_empty() || !len.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let len: usize = len.parse().ok()?;
    Some((rest.get(..len)?, rest.get(len..)?))
}

/// The blob of `entries` within `limits`, and how many entries did not fit.
fn encode(entries: &BTreeMap<String, (u32, String)>, limits: SavedStateLimits) -> (Vec<u8>, u64) {
    let mut out = String::from(HEADER);
    let mut refused = 0;
    let mut record = String::new();
    for (key, (version, text)) in entries {
        record.clear();
        push_field(&mut record, key);
        push_field(&mut record, &version.to_string());
        push_field(&mut record, text);
        record.push('\n');
        if out.len() + record.len() > limits.max_total_bytes {
            refused += 1;
            continue;
        }
        out.push_str(&record);
    }
    (out.into_bytes(), refused)
}

/// Entries of a blob; `None` when any part of it is malformed or too large.
fn parse(bytes: &[u8], limits: SavedStateLimits) -> Option<BTreeMap<String, (u32, String)>> {
    if bytes.len() > limits.max_total_bytes {
        return None;
    }
    let mut text = std::str::from_utf8(bytes).ok()?.strip_prefix(HEADER)?;
    let mut entries = BTreeMap::new();
    while !text.is_empty() {
        let (key, rest) = take_field(text)?;
        let (version, rest) = take_field(rest)?;
        let (value, rest) = take_field(rest)?;
        if !valid_key(key) || value.len() > limits.max_entry_bytes {
            return None;
        }
        entries.insert(key.to_owned(), (version.parse().ok()?, value.to_owned()));
        text = rest.strip_prefix('\n')?;
    }
    Some(entries)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blob_round_trips_and_rejects_trailing_garbage() {
        let mut entries = BTreeMap::new();
        entries.insert("a:b".to_owned(), (3, "x\n1:2".to_owned()));
        entries.insert("é".to_owned(), (0, String::new()));
        let (blob, refused) = encode(&entries, SavedStateLimits::default());
        assert_eq!(refused, 0);
        assert_eq!(
            parse(&blob, SavedStateLimits::default()),
            Some(entries.clone())
        );
        let mut bad = blob.clone();
        bad.push(b'x');
        assert_eq!(parse(&bad, SavedStateLimits::default()), None);
        assert_eq!(parse(b"other/1\n", SavedStateLimits::default()), None);
        assert_eq!(
            parse(HEADER.as_bytes(), SavedStateLimits::default()),
            Some(BTreeMap::new())
        );
    }
}
