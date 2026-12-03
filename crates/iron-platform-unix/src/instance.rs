//! The single-instance channel over a Unix domain socket, for Linux
//! and macOS (only `std`, no FFI).
//!
//! The socket is `<runtime dir>/iron-instance-<id>.sock`, where the runtime
//! dir is `$XDG_RUNTIME_DIR` (Linux) or `$TMPDIR` (macOS, a per-user folder).
//! The folder must be closed to group and others (mode `0700`-like), which is
//! what keeps other users out; the socket itself is set to `0600`. `std` has
//! no stable way to read the peer's credentials (`SO_PEERCRED`,
//! `getpeereid`), so the check is the folder's mode, not the peer's uid.
//!
//! Who is the primary is decided by a lock, not by the socket: next to the
//! socket there is `iron-instance-<id>.lock`, and the run that holds an
//! exclusive `flock` on it (`File::try_lock`) is the primary. The descriptor
//! stays open as long as the instance lives (it sits in the listener's guard);
//! the kernel drops the lock when the process dies, however it dies, so a
//! crash never leaves the name taken. The file is never deleted (deleting it
//! would let two runs lock two different inodes). The abstract socket
//! namespace is not an option: macOS has no such thing.
//!
//! The listening thread is blocked in `accept` while nobody connects.

use iron_platform::incoming_url::{
    InstanceChannel, InstanceId, InstanceListener, InstanceMessageSink, ListenOutcome,
    MAX_FORWARD_MESSAGE_BYTES,
};
use iron_platform::{PlatformError, PlatformResult};
use std::fs::{File, OpenOptions, TryLockError};
use std::io::{ErrorKind, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long one connection may take to send its message.
const READ_TIMEOUT: Duration = Duration::from_secs(2);
/// How long a run that lost the lock waits for the winner to start accepting
/// connections (the winner is between taking the lock and `listen`).
const STARTUP_GRACE: Duration = Duration::from_secs(1);

/// [`InstanceChannel`] over a Unix socket in the user's runtime folder.
#[derive(Debug, Clone, Default)]
pub struct UnixSocketInstanceChannel {
    dir: Option<PathBuf>,
}

impl UnixSocketInstanceChannel {
    /// The channel in `$XDG_RUNTIME_DIR`, or `$TMPDIR` without it.
    pub fn new() -> Self {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        Self {
            dir: var("XDG_RUNTIME_DIR").or_else(|| var("TMPDIR")),
        }
    }

    /// The channel in `dir` (tests). The folder must be closed to group
    /// and others.
    pub fn with_dir(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: Some(dir.into()),
        }
    }

    /// `<runtime dir>/iron-instance-<id>.sock`. Fails when there is no
    /// runtime folder or it is open to other users.
    pub fn socket_path(&self, id: &InstanceId) -> PlatformResult<PathBuf> {
        self.file_in_runtime_dir(id, "sock")
    }

    /// `<runtime dir>/iron-instance-<id>.lock`: the file whose `flock` says
    /// who the primary is. Same checks as [`Self::socket_path`].
    pub fn lock_path(&self, id: &InstanceId) -> PlatformResult<PathBuf> {
        self.file_in_runtime_dir(id, "lock")
    }

    fn file_in_runtime_dir(&self, id: &InstanceId, extension: &str) -> PlatformResult<PathBuf> {
        let dir = self
            .dir
            .as_deref()
            .ok_or_else(|| PlatformError::unsupported("single instance", "unix"))?;
        let mode = std::fs::metadata(dir)
            .map_err(|error| PlatformError::Failed(format!("runtime folder: {error}")))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(PlatformError::Failed(
                "the runtime folder is open to other users".into(),
            ));
        }
        Ok(dir.join(format!("iron-instance-{id}.{extension}")))
    }
}

fn read_message(stream: &mut UnixStream) -> Option<Vec<u8>> {
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let mut out = Vec::new();
    let limit = u64::try_from(MAX_FORWARD_MESSAGE_BYTES + 1).unwrap_or(u64::MAX);
    stream.take(limit).read_to_end(&mut out).ok()?;
    (out.len() <= MAX_FORWARD_MESSAGE_BYTES).then_some(out)
}

/// What keeps the primary instance alive. Drop order matters and is the
/// reverse of the start: first `drop` stops the thread and removes the socket
/// file, and only then the fields are dropped, so `_lock` (the open `flock`
/// descriptor) is released last. A run that takes the lock afterwards finds
/// no socket of ours left to be confused by.
struct SocketGuard {
    stop: Arc<AtomicBool>,
    path: PathBuf,
    thread: Option<std::thread::JoinHandle<()>>,
    _lock: File,
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        // Wake `accept` with a connection of our own.
        if UnixStream::connect(&self.path).is_ok() {
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
        }
        let _ = std::fs::remove_file(&self.path);
    }
}

/// Takes the instance lock. `Ok(None)` when another run holds it.
///
/// The holder is the primary; a run that loses does not answer at once: the
/// winner may be between the lock and `listen`, so the loser waits (at most
/// [`STARTUP_GRACE`]) until the winner accepts connections, which lets the
/// caller's next `forward` succeed. If the holder vanishes meanwhile, the
/// lock frees and this run takes it on the next turn. Every attempt is a
/// non-blocking `flock` on the same open description, so nothing here can
/// hang.
fn take_lock(lock_path: &Path, socket_path: &Path) -> std::io::Result<Option<File>> {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(lock_path)?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(Some(file)),
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(error)) => return Err(error),
        }
        if UnixStream::connect(socket_path).is_ok() || start.elapsed() >= STARTUP_GRACE {
            return Ok(None);
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Binds the socket. Called only while holding the lock, so a file already
/// there belongs to nobody (a crashed run) and is replaced. Returns `None`
/// when something still answers on it: a primary of a version that did not
/// use the lock yet.
fn bind(path: &Path) -> std::io::Result<Option<UnixListener>> {
    if UnixStream::connect(path).is_ok() {
        return Ok(None);
    }
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    UnixListener::bind(path).map(Some)
}

impl InstanceChannel for UnixSocketInstanceChannel {
    fn forward(&self, id: &InstanceId, message: &[u8]) -> PlatformResult<bool> {
        if message.len() > MAX_FORWARD_MESSAGE_BYTES {
            return Err(PlatformError::InvalidInput("message too long".into()));
        }
        let path = self.socket_path(id)?;
        let mut stream = match UnixStream::connect(&path) {
            Ok(stream) => stream,
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::NotFound | ErrorKind::ConnectionRefused
                ) =>
            {
                return Ok(false)
            }
            Err(error) => return Err(PlatformError::Failed(error.to_string())),
        };
        stream
            .write_all(message)
            .and_then(|()| stream.shutdown(std::net::Shutdown::Write))
            .map_err(|error| PlatformError::Failed(error.to_string()))?;
        // The primary closes after reading everything: wait for it.
        let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
        let _ = stream.read(&mut [0u8; 1]);
        Ok(true)
    }

    fn listen(&self, id: &InstanceId, sink: InstanceMessageSink) -> PlatformResult<ListenOutcome> {
        let path = self.socket_path(id)?;
        let failed = |error: std::io::Error| PlatformError::Failed(error.to_string());
        // 1. The lock decides who is the primary: at most one run holds it.
        let Some(lock) = take_lock(&self.lock_path(id)?, &path).map_err(failed)? else {
            return Ok(ListenOutcome::AlreadyRunning);
        };
        // 2. Holding the lock, the socket is ours to create.
        let Some(listener) = bind(&path).map_err(failed)? else {
            return Ok(ListenOutcome::AlreadyRunning);
        };
        if let Err(error) = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
        {
            let _ = std::fs::remove_file(&path);
            return Err(failed(error));
        }
        let stop = Arc::new(AtomicBool::new(false));
        let thread = {
            let stop = stop.clone();
            // A counted thread of the conductor.
            iron_engine_runtime::conductor::spawn_dedicated("iron-instance-socket", move || {
                for stream in listener.incoming() {
                    if stop.load(Ordering::Acquire) {
                        break;
                    }
                    if let Ok(mut stream) = stream {
                        // An empty message is not a forwarded one (those
                        // always carry a header): it is a readiness probe
                        // of a run that lost the lock, or the wake-up of
                        // the guard.
                        if let Some(message) = read_message(&mut stream) {
                            if !message.is_empty() {
                                sink(message);
                            }
                        }
                    }
                }
            })
            .map_err(|error| {
                let _ = std::fs::remove_file(&path);
                PlatformError::Failed(error.to_string())
            })?
        };
        Ok(ListenOutcome::Listening(InstanceListener::new(
            SocketGuard {
                stop,
                path,
                thread: Some(thread),
                _lock: lock,
            },
        )))
    }
}

#[cfg(test)]
mod tests {
    #![allow(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::indexing_slicing
    )]
    use super::*;
    use iron_platform::incoming_url::{decode_forwarded_urls, hand_off_or_listen, InstanceRole};
    use std::sync::mpsc;

    fn private_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("iron-instance-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        dir
    }

    #[test]
    fn a_second_run_hands_its_urls_to_the_first() {
        let dir = private_dir("handoff");
        let channel = UnixSocketInstanceChannel::with_dir(&dir);
        let id = InstanceId::new("app").unwrap();
        assert!(!channel.forward(&id, b"x").unwrap());
        let (tx, rx) = mpsc::channel();
        let sink: InstanceMessageSink = Arc::new(move |bytes| {
            let _ = tx.send(bytes);
        });
        let ListenOutcome::Listening(listener) = channel.listen(&id, sink.clone()).unwrap() else {
            panic!("the name was free");
        };
        let mode = std::fs::metadata(channel.socket_path(&id).unwrap())
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);
        let urls = vec!["app://page/x".to_owned()];
        assert!(matches!(
            hand_off_or_listen(&channel, &id, &urls, sink.clone()),
            InstanceRole::Forwarded
        ));
        let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(decode_forwarded_urls(&got), Some(urls));
        drop(listener);
        assert!(!channel.forward(&id, b"x").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn counted_sink() -> (InstanceMessageSink, mpsc::Receiver<Vec<u8>>) {
        let (tx, rx) = mpsc::channel();
        let sink: InstanceMessageSink = Arc::new(move |bytes| {
            let _ = tx.send(bytes);
        });
        (sink, rx)
    }

    /// Two runs starting together, many times over: exactly one is
    /// the primary, the other hands its URLs over and the primary receives
    /// them. Before the lock, the loser of a `bind`/`listen` window could
    /// delete the winner's socket and both became primary.
    #[test]
    fn two_runs_starting_together_leave_one_primary() {
        for round in 0..40 {
            let dir = private_dir(&format!("race{round}"));
            let id = InstanceId::new("app").unwrap();
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let (sink, rx) = counted_sink();
            let runs: Vec<_> = (0..2)
                .map(|n| {
                    let (dir, id, barrier, sink) =
                        (dir.clone(), id.clone(), barrier.clone(), sink.clone());
                    std::thread::spawn(move || {
                        let channel = UnixSocketInstanceChannel::with_dir(dir);
                        let urls = vec![format!("app://page/{n}")];
                        barrier.wait();
                        hand_off_or_listen(&channel, &id, &urls, sink)
                    })
                })
                .collect();
            let roles: Vec<_> = runs.into_iter().map(|run| run.join().unwrap()).collect();
            let primaries = roles
                .iter()
                .filter(|role| matches!(role, InstanceRole::Primary(_)))
                .count();
            let forwarded = roles
                .iter()
                .filter(|role| matches!(role, InstanceRole::Forwarded))
                .count();
            assert_eq!((primaries, forwarded), (1, 1), "round {round}: {roles:?}");
            let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(decode_forwarded_urls(&got).map(|urls| urls.len()), Some(1));
            drop(roles);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    /// Plain launches (no URL) racing: still exactly one `Listening`.
    #[test]
    fn two_plain_listens_at_once_give_one_listening() {
        for round in 0..40 {
            let dir = private_dir(&format!("plain{round}"));
            let id = InstanceId::new("app").unwrap();
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let (sink, _rx) = counted_sink();
            let runs: Vec<_> = (0..2)
                .map(|_| {
                    let (dir, id, barrier, sink) =
                        (dir.clone(), id.clone(), barrier.clone(), sink.clone());
                    std::thread::spawn(move || {
                        let channel = UnixSocketInstanceChannel::with_dir(dir);
                        barrier.wait();
                        channel.listen(&id, sink).unwrap()
                    })
                })
                .collect();
            let outcomes: Vec<_> = runs.into_iter().map(|run| run.join().unwrap()).collect();
            let listening = outcomes
                .iter()
                .filter(|outcome| matches!(outcome, ListenOutcome::Listening(_)))
                .count();
            assert_eq!(listening, 1, "round {round}: {outcomes:?}");
            drop(outcomes);
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn the_lock_lives_as_long_as_the_instance() {
        let dir = private_dir("lifetime");
        let channel = UnixSocketInstanceChannel::with_dir(&dir);
        let id = InstanceId::new("app").unwrap();
        let (sink, _rx) = counted_sink();
        let ListenOutcome::Listening(listener) = channel.listen(&id, sink.clone()).unwrap() else {
            panic!("the name was free");
        };
        let lock_path = channel.lock_path(&id).unwrap();
        let probe = || File::open(&lock_path).unwrap().try_lock();
        assert!(matches!(probe(), Err(TryLockError::WouldBlock)));
        drop(listener);
        assert!(probe().is_ok(), "the lock stayed after the instance ended");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A crashed primary leaves its socket file behind but no lock: the next
    /// run takes over instead of refusing.
    #[test]
    fn a_stale_socket_of_a_dead_run_is_replaced() {
        let dir = private_dir("stale");
        let channel = UnixSocketInstanceChannel::with_dir(&dir);
        let id = InstanceId::new("app").unwrap();
        let path = channel.socket_path(&id).unwrap();
        drop(UnixListener::bind(&path).unwrap());
        assert!(path.exists());
        let (sink, _rx) = counted_sink();
        assert!(matches!(
            channel.listen(&id, sink).unwrap(),
            ListenOutcome::Listening(_)
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_folder_open_to_others_is_refused() {
        let dir = private_dir("open");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        let channel = UnixSocketInstanceChannel::with_dir(&dir);
        let id = InstanceId::new("app").unwrap();
        assert!(channel.socket_path(&id).is_err());
        assert!(UnixSocketInstanceChannel::default()
            .socket_path(&id)
            .unwrap_err()
            .is_unsupported());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
