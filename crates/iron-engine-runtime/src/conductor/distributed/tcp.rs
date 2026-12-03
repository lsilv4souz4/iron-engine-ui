//! TCP transport between nodes (`std::net`, no `unsafe`, no
//! dependencies). Frames carry a `u32` little-endian length prefix; a length
//! above [`MAX_FRAME_BYTES`] closes the link before any allocation. A reader
//! thread feeds a bounded [`Mailbox`] that [`Transport::try_recv`] drains,
//! so the node layer stays non-blocking. The connection opens with a
//! shared-key handshake: both ends exchange fresh nonces and prove the key
//! with HMAC-SHA256 over both nonces and their role, so a recorded
//! transcript cannot be replayed and a peer without the key never gets a
//! frame through. Frames after the handshake are not authenticated
//! individually: use the transport inside a trusted network or a tunnel.
//!
//! Listening is loopback-only unless asked otherwise:
//! [`TcpListenerTransport::bind_loopback`] is the default,
//! [`TcpListenerTransport::bind_exposed`] is the explicit opt-in.

use super::auth::{constant_time_eq, hmac_sha256, DIGEST_BYTES};
use super::transport::{Transport, TransportError, MAX_FRAME_BYTES};
use crate::conductor::{Mailbox, MailboxError, Overflow};
use std::io::{self, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// First bytes of a hello: protocol name and handshake version.
const MAGIC: &[u8; 8] = b"IRONC/1\0";
const NONCE_BYTES: usize = 16;
/// Read timeout while the handshake runs (then none).
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
/// Frames the reader thread may hold before the node pumps them.
const INCOMING_CAPACITY: usize = 256;

/// The key both ends share. Any bytes; 16 or more are recommended.
#[derive(Clone)]
pub struct SharedKey(Arc<Vec<u8>>);

impl SharedKey {
    /// A key from its bytes.
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(Arc::new(bytes.into()))
    }
    fn bytes(&self) -> &[u8] {
        &self.0
    }
}

impl std::fmt::Debug for SharedKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SharedKey")
            .field("bytes", &self.0.len())
            .finish()
    }
}

static NONCE_COUNTER: AtomicU64 = AtomicU64::new(0);

/// A fresh nonce: unique per connection of this process (clock, counter and
/// the peer address mixed by SplitMix64). It need not be secret; the key is.
fn nonce(peer: SocketAddr) -> [u8; NONCE_BYTES] {
    let count = NONCE_COUNTER.fetch_add(1, Ordering::Relaxed);
    let clock = crate::conductor::clock::now().as_nanos() as u64;
    let wall = crate::observe::now_ms().to_bits();
    let mut seed = clock ^ count.rotate_left(17) ^ wall.rotate_left(29);
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    std::hash::Hash::hash(&peer, &mut hasher);
    std::hash::Hash::hash(&std::process::id(), &mut hasher);
    seed ^= std::hash::Hasher::finish(&hasher);
    let a = crate::conductor::timer::splitmix64(seed);
    let b = crate::conductor::timer::splitmix64(a ^ 0x5bd1_e995);
    let mut out = [0u8; NONCE_BYTES];
    out[..8].copy_from_slice(&a.to_le_bytes());
    out[8..].copy_from_slice(&b.to_le_bytes());
    out
}

fn tag(key: &SharedKey, role: &[u8], mine: &[u8], theirs: &[u8]) -> [u8; DIGEST_BYTES] {
    let mut message = Vec::with_capacity(role.len() + 2 * NONCE_BYTES + MAGIC.len());
    message.extend_from_slice(MAGIC);
    message.extend_from_slice(role);
    message.extend_from_slice(mine);
    message.extend_from_slice(theirs);
    hmac_sha256(key.bytes(), &message)
}

fn denied(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, what.to_owned())
}

/// Runs the handshake on `stream`; `server` picks the side.
fn handshake(stream: &mut TcpStream, key: &SharedKey, server: bool) -> io::Result<()> {
    let peer = stream.peer_addr()?;
    stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
    stream.set_write_timeout(Some(HANDSHAKE_TIMEOUT))?;
    let mine = nonce(peer);
    let mut hello = Vec::with_capacity(MAGIC.len() + NONCE_BYTES);
    hello.extend_from_slice(MAGIC);
    hello.extend_from_slice(&mine);
    stream.write_all(&hello)?;
    let mut theirs_hello = [0u8; MAGIC.len() + NONCE_BYTES];
    stream.read_exact(&mut theirs_hello)?;
    let (magic, theirs) = theirs_hello.split_at(MAGIC.len());
    if magic != MAGIC {
        return Err(denied("peer is not an iron conductor (bad magic)"));
    }
    let (my_role, their_role): (&[u8], &[u8]) = if server {
        (b"server", b"client")
    } else {
        (b"client", b"server")
    };
    // The client proves first; the server answers only to a valid proof.
    if server {
        let mut proof = [0u8; DIGEST_BYTES];
        stream.read_exact(&mut proof)?;
        let expected = tag(key, their_role, theirs, &mine);
        if !constant_time_eq(&proof, &expected) {
            return Err(denied("peer failed the shared-key proof"));
        }
        stream.write_all(&tag(key, my_role, &mine, theirs))?;
    } else {
        stream.write_all(&tag(key, my_role, &mine, theirs))?;
        let mut proof = [0u8; DIGEST_BYTES];
        // A server that rejects the proof just closes the link.
        stream.read_exact(&mut proof).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                denied("peer closed the link during the shared-key proof")
            } else {
                e
            }
        })?;
        let expected = tag(key, their_role, theirs, &mine);
        if !constant_time_eq(&proof, &expected) {
            return Err(denied("peer failed the shared-key proof"));
        }
    }
    stream.set_read_timeout(None)?;
    stream.set_write_timeout(None)?;
    Ok(())
}

pub use crate::common::bind_policy::BindPolicy;

/// Listens for peers; each accepted connection is a [`TcpTransport`].
#[derive(Debug)]
pub struct TcpListenerTransport {
    listener: TcpListener,
    key: SharedKey,
}

impl TcpListenerTransport {
    /// Listens on `127.0.0.1:port` (`0` picks a free port). The default:
    /// only processes on this machine can connect.
    pub fn bind_loopback(port: u16, key: &SharedKey) -> io::Result<Self> {
        let listener = TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, port))?;
        Ok(Self {
            listener,
            key: key.clone(),
        })
    }

    /// Listens on `addr`, which may be reachable from other machines. The
    /// explicit opt-in: the caller takes on exposing the service (and the
    /// frames after the handshake travel in the clear).
    pub fn bind_exposed(addr: impl ToSocketAddrs, key: &SharedKey) -> io::Result<Self> {
        let listener = TcpListener::bind(addr)?;
        Ok(Self {
            listener,
            key: key.clone(),
        })
    }

    /// Listens on `addr` under `policy`: with [`BindPolicy::LoopbackOnly`]
    /// an address that is not loopback is refused (`PermissionDenied`)
    /// before anything listens.
    pub fn bind(addr: impl ToSocketAddrs, key: &SharedKey, policy: BindPolicy) -> io::Result<Self> {
        let addrs: Vec<SocketAddr> = addr.to_socket_addrs()?.collect();
        if policy == BindPolicy::LoopbackOnly {
            if let Some(open) = addrs.iter().find(|a| !a.ip().is_loopback()) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    format!("{open} is not loopback; the project allows only loopback (BindPolicy::Exposed opens it)"),
                ));
            }
        }
        let listener = TcpListener::bind(&addrs[..])?;
        Ok(Self {
            listener,
            key: key.clone(),
        })
    }

    /// The address the listener got (useful after port `0`).
    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Waits for one peer, runs the handshake and returns its transport. A
    /// peer that fails the proof is dropped and the error returned; call
    /// again for the next one.
    pub fn accept(&self) -> io::Result<TcpTransport> {
        let (mut stream, _) = self.listener.accept()?;
        if let Err(error) = handshake(&mut stream, &self.key, true) {
            let _ = stream.shutdown(Shutdown::Both);
            return Err(error);
        }
        TcpTransport::from_stream(stream)
    }
}

/// One authenticated TCP connection to a peer node.
pub struct TcpTransport {
    writer: Mutex<Option<TcpStream>>,
    incoming: Mailbox<Vec<u8>>,
    closed: Arc<AtomicBool>,
    peer: SocketAddr,
}

impl std::fmt::Debug for TcpTransport {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TcpTransport")
            .field("peer", &self.peer)
            .field("closed", &self.closed.load(Ordering::Relaxed))
            .finish()
    }
}

impl TcpTransport {
    /// Connects to `addr` and proves `key`. Fails with `PermissionDenied`
    /// when the peer does not know the key (or is not a conductor).
    pub fn connect(addr: impl ToSocketAddrs, key: &SharedKey) -> io::Result<Self> {
        let mut stream = TcpStream::connect(addr)?;
        if let Err(error) = handshake(&mut stream, key, false) {
            let _ = stream.shutdown(Shutdown::Both);
            return Err(error);
        }
        Self::from_stream(stream)
    }

    /// The peer's address.
    pub fn peer_addr(&self) -> SocketAddr {
        self.peer
    }

    /// The link closed (the peer went away or `close` was called).
    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    fn from_stream(stream: TcpStream) -> io::Result<Self> {
        let peer = stream.peer_addr()?;
        stream.set_nodelay(true)?;
        let reader = stream.try_clone()?;
        let incoming = Mailbox::bounded(INCOMING_CAPACITY, Overflow::Fail);
        let closed = Arc::new(AtomicBool::new(false));
        let (mailbox, flag) = (incoming.clone(), closed.clone());
        std::thread::Builder::new()
            .name("iron-tcp-reader".to_owned())
            .spawn(move || read_loop(reader, &mailbox, &flag))?;
        Ok(Self {
            writer: Mutex::new(Some(stream)),
            incoming,
            closed,
            peer,
        })
    }
}

/// Reads length-prefixed frames until the socket ends or a frame is too
/// large; then closes the mailbox so `try_recv` reports the end.
fn read_loop(mut stream: TcpStream, incoming: &Mailbox<Vec<u8>>, closed: &AtomicBool) {
    let mut length = [0u8; 4];
    while !closed.load(Ordering::SeqCst) {
        if stream.read_exact(&mut length).is_err() {
            break;
        }
        let len = u32::from_le_bytes(length) as usize;
        if len > MAX_FRAME_BYTES {
            break;
        }
        let mut frame = vec![0u8; len];
        if stream.read_exact(&mut frame).is_err() {
            break;
        }
        // A full mailbox drops the frame: the node pumps too rarely; the
        // peer's deadline will tell it.
        let _ = incoming.send(frame);
    }
    closed.store(true, Ordering::SeqCst);
    incoming.close();
    let _ = stream.shutdown(Shutdown::Both);
}

impl Transport for TcpTransport {
    fn send(&self, frame: Vec<u8>) -> Result<(), TransportError> {
        if frame.len() > MAX_FRAME_BYTES {
            return Err(TransportError::FrameTooLarge(frame.len()));
        }
        if self.is_closed() {
            return Err(TransportError::Disconnected);
        }
        let mut guard = self
            .writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let Some(stream) = guard.as_mut() else {
            return Err(TransportError::Disconnected);
        };
        let len =
            u32::try_from(frame.len()).map_err(|_| TransportError::FrameTooLarge(frame.len()))?;
        let written = stream
            .write_all(&len.to_le_bytes())
            .and_then(|()| stream.write_all(&frame));
        if written.is_err() {
            self.closed.store(true, Ordering::SeqCst);
            let _ = stream.shutdown(Shutdown::Both);
            *guard = None;
            return Err(TransportError::Disconnected);
        }
        Ok(())
    }
    fn try_recv(&self) -> Option<Vec<u8>> {
        self.incoming.try_recv()
    }
    fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        if let Some(stream) = self
            .writer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            let _ = stream.shutdown(Shutdown::Both);
        }
        self.incoming.close();
    }
}

impl Drop for TcpTransport {
    fn drop(&mut self) {
        self.close();
    }
}

impl From<MailboxError> for TransportError {
    fn from(e: MailboxError) -> Self {
        match e {
            MailboxError::Full => Self::Busy,
            MailboxError::Closed => Self::Disconnected,
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
mod tests {
    use super::*;
    use crate::conductor::distributed::{Node, RemoteError, Wire};

    fn key() -> SharedKey {
        SharedKey::new(*b"a-shared-key-of-32-bytes-long!!!")
    }

    /// The default policy refuses an address other machines can
    /// reach, before anything listens; loopback binds; Exposed takes any.
    #[test]
    fn the_bind_policy_keeps_the_listener_on_this_machine_by_default() {
        let refused = TcpListenerTransport::bind("0.0.0.0:0", &key(), BindPolicy::default());
        assert_eq!(
            refused.err().map(|e| e.kind()),
            Some(io::ErrorKind::PermissionDenied)
        );
        let local = TcpListenerTransport::bind("127.0.0.1:0", &key(), BindPolicy::LoopbackOnly);
        assert!(local.is_ok_and(|l| l.local_addr().is_ok_and(|a| a.ip().is_loopback())));
        // Loopback here: an open address would ask the firewall in a test run.
        let open = TcpListenerTransport::bind("[::1]:0", &key(), BindPolicy::Exposed)
            .or_else(|_| TcpListenerTransport::bind("127.0.0.1:0", &key(), BindPolicy::Exposed));
        assert!(open.is_ok());
    }

    fn pump_until<T>(mut poll: impl FnMut() -> Option<T>, what: &str) -> T {
        for _ in 0..2000 {
            if let Some(v) = poll() {
                return v;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        panic!("{what}: nothing after 2 s");
    }

    #[test]
    fn two_nodes_ask_and_answer_over_loopback_tcp() {
        let listener = TcpListenerTransport::bind_loopback(0, &key()).unwrap();
        let addr = listener.local_addr().unwrap();
        assert!(addr.ip().is_loopback());
        let server_thread = std::thread::spawn(move || listener.accept().unwrap());
        let client = Node::new(TcpTransport::connect(addr, &key()).unwrap());
        let server = Node::new(server_thread.join().unwrap());
        server.register("soma", |_, payload| {
            let (x, y) = <(u32, u32)>::from_bytes(payload).map_err(|e| e.to_string())?;
            Ok((x + y).to_bytes())
        });
        let reply = client
            .remote("soma")
            .ask(0, &(20u32, 22u32), Duration::from_secs(5));
        let answer = pump_until(
            || {
                server.pump();
                client.pump();
                reply.try_take()
            },
            "answer",
        );
        let bytes = answer.unwrap().unwrap();
        assert_eq!(u32::from_bytes(&bytes).unwrap(), 42);
        // A tell reaches the other side too.
        let seen = Arc::new(AtomicU64::new(0));
        let s = seen.clone();
        server.register("conta", move |_, _| {
            s.fetch_add(1, Ordering::SeqCst);
            Ok(Vec::new())
        });
        client.remote("conta").tell(1, &7u8).unwrap();
        pump_until(
            || (server.pump() > 0 || seen.load(Ordering::SeqCst) > 0).then_some(()),
            "tell",
        );
        assert_eq!(seen.load(Ordering::SeqCst), 1);
        client.close();
    }

    #[test]
    fn a_peer_without_the_key_is_refused_on_both_ends() {
        let listener = TcpListenerTransport::bind_loopback(0, &key()).unwrap();
        let addr = listener.local_addr().unwrap();
        let server_thread = std::thread::spawn(move || listener.accept().map(|_| ()));
        let client = TcpTransport::connect(addr, &SharedKey::new(b"wrong".to_vec()));
        assert_eq!(
            client.err().map(|e| e.kind()),
            Some(io::ErrorKind::PermissionDenied)
        );
        let server = server_thread.join().unwrap();
        assert_eq!(
            server.err().map(|e| e.kind()),
            Some(io::ErrorKind::PermissionDenied)
        );
    }

    #[test]
    fn frames_over_the_limit_never_reach_the_socket() {
        let listener = TcpListenerTransport::bind_loopback(0, &key()).unwrap();
        let addr = listener.local_addr().unwrap();
        let server_thread = std::thread::spawn(move || listener.accept().unwrap());
        let client = TcpTransport::connect(addr, &key()).unwrap();
        let server = server_thread.join().unwrap();
        assert_eq!(
            client.send(vec![0; MAX_FRAME_BYTES + 1]),
            Err(TransportError::FrameTooLarge(MAX_FRAME_BYTES + 1))
        );
        client.send(vec![1, 2, 3]).unwrap();
        let frame = pump_until(|| server.try_recv(), "frame");
        assert_eq!(frame, vec![1, 2, 3]);
        // Closing one end ends the other.
        client.close();
        pump_until(|| server.is_closed().then_some(()), "close");
        assert_eq!(server.send(vec![9]), Err(TransportError::Disconnected));
    }

    #[test]
    fn a_dropped_question_to_a_closed_peer_fails_cleanly() {
        let listener = TcpListenerTransport::bind_loopback(0, &key()).unwrap();
        let addr = listener.local_addr().unwrap();
        let server_thread = std::thread::spawn(move || listener.accept().unwrap());
        let client = Node::new(TcpTransport::connect(addr, &key()).unwrap());
        let server = server_thread.join().unwrap();
        server.close();
        let reply = client.remote("x").ask(0, &1u8, Duration::from_millis(50));
        let outcome = pump_until(
            || {
                client.pump();
                reply.try_take()
            },
            "outcome",
        );
        let error = outcome.unwrap().unwrap_err();
        assert!(
            matches!(
                error,
                RemoteError::Transport(TransportError::Disconnected) | RemoteError::Timeout
            ),
            "{error:?}"
        );
    }
}
