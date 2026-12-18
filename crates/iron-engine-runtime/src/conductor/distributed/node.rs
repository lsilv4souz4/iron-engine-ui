//! Addressed conductors over a transport.
use super::transport::{Transport, TransportError, MAX_FRAME_BYTES};
use super::wire::{encode_str, Reader, Wire, WireCodecError};
use crate::conductor::queue::DeadlineQueue;
use crate::conductor::{clock_now, Reply, ReplySender};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Bumped on any incompatible change of [`Envelope`] or of the payload of an
/// `Error` frame (v2: typed `(code, text)` error payload instead of a text prefix).
pub const PROTOCOL_VERSION: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Kind of a frame on the wire.
pub enum FrameKind {
    /// One-way message; no answer expected.
    Tell = 0,
    /// Question that expects a `Reply` or an `Error`.
    Ask = 1,
    /// Successful answer to an `Ask`.
    Reply = 2,
    /// Failed answer to an `Ask` (typed `(code, text)` payload).
    Error = 3,
}

/// Header plus payload of every frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    /// Protocol version of the sender ([`PROTOCOL_VERSION`]).
    pub version: u8,
    /// What the frame is.
    pub kind: FrameKind,
    /// Matches an answer with its question; 0 for `Tell`.
    pub correlation: u64,
    /// Target conductor address on the receiving node.
    pub to: String,
    /// Method number inside the target's protocol.
    pub method: u32,
    /// Encoded message body.
    pub payload: Vec<u8>,
}

impl Wire for Envelope {
    fn encode(&self, out: &mut Vec<u8>) {
        self.version.encode(out);
        (self.kind as u8).encode(out);
        self.correlation.encode(out);
        self.to.encode(out);
        self.method.encode(out);
        self.payload.encode(out);
    }
    fn decode(input: &mut Reader<'_>) -> Result<Self, WireCodecError> {
        let version = u8::decode(input)?;
        let kind = match u8::decode(input)? {
            0 => FrameKind::Tell,
            1 => FrameKind::Ask,
            2 => FrameKind::Reply,
            3 => FrameKind::Error,
            t => return Err(WireCodecError::InvalidTag(t)),
        };
        Ok(Self {
            version,
            kind,
            correlation: u64::decode(input)?,
            to: String::decode(input)?,
            method: u32::decode(input)?,
            payload: Vec::<u8>::decode(input)?,
        })
    }
}

/// A received frame read in place: the address and the payload borrow the
/// frame bytes. Same checks and errors as [`Envelope::from_bytes`],
/// without allocating the address or decoding the payload byte by byte.
struct FrameRef<'a> {
    version: u8,
    kind: FrameKind,
    correlation: u64,
    to: &'a str,
    method: u32,
    payload: &'a [u8],
}

impl<'a> FrameRef<'a> {
    fn read(bytes: &'a [u8]) -> Result<Self, WireCodecError> {
        let mut input = Reader::new(bytes);
        let version = u8::decode(&mut input)?;
        let kind = match u8::decode(&mut input)? {
            0 => FrameKind::Tell,
            1 => FrameKind::Ask,
            2 => FrameKind::Reply,
            3 => FrameKind::Error,
            t => return Err(WireCodecError::InvalidTag(t)),
        };
        let correlation = u64::decode(&mut input)?;
        let len = u32::decode(&mut input)? as usize;
        let to = std::str::from_utf8(input.take(len)?).map_err(|_| WireCodecError::InvalidUtf8)?;
        let method = u32::decode(&mut input)?;
        let len = u32::decode(&mut input)? as usize;
        if len > input.remaining() {
            return Err(WireCodecError::Truncated);
        }
        let payload = input.take(len)?;
        input.finish()?;
        Ok(Self {
            version,
            kind,
            correlation,
            to,
            method,
            payload,
        })
    }
}

/// Encodes one frame straight into a buffer, byte for byte what
/// [`Envelope::encode`] produces, without building an `Envelope`: the
/// address is borrowed and the message body is encoded in place after its
/// length prefix instead of into a temporary `Vec` that is copied again.
fn encode_frame(
    kind: FrameKind,
    correlation: u64,
    to: &str,
    method: u32,
    body: impl FnOnce(&mut Vec<u8>),
) -> Vec<u8> {
    let mut frame = Vec::new();
    PROTOCOL_VERSION.encode(&mut frame);
    (kind as u8).encode(&mut frame);
    correlation.encode(&mut frame);
    encode_str(to, &mut frame);
    method.encode(&mut frame);
    let length_at = frame.len();
    0u32.encode(&mut frame);
    body(&mut frame);
    let payload_len = frame.len() - length_at - 4;
    // Same cap as `Vec<u8>::encode`; such a frame is refused as too large.
    let length = u32::try_from(payload_len).unwrap_or(u32::MAX).to_le_bytes();
    if let Some(dst) = frame.get_mut(length_at..length_at + 4) {
        dst.copy_from_slice(&length);
    }
    frame
}

#[derive(Debug, Clone, PartialEq, Eq)]
/// Why a remote call failed.
#[non_exhaustive]
pub enum RemoteError {
    /// The transport failed.
    Transport(TransportError),
    /// A frame could not be encoded or decoded.
    Codec(WireCodecError),
    /// No conductor registered under that address on the peer.
    UnknownAddress(String),
    /// The peer speaks another protocol version.
    VersionMismatch {
        /// Protocol version of this node.
        local: u8,
        /// Protocol version of the peer.
        remote: u8,
    },
    /// The handler reported a failure.
    Handler(String),
    /// No answer before the deadline.
    Timeout,
    /// The local node dropped the pending question.
    Dropped,
}

impl std::fmt::Display for RemoteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Transport(e) => write!(f, "transport: {e}"),
            Self::Codec(e) => write!(f, "codec: {e}"),
            Self::UnknownAddress(a) => write!(f, "unknown address {a}"),
            Self::VersionMismatch { local, remote } => {
                write!(f, "protocol {remote} not compatible with {local}")
            }
            Self::Handler(m) => write!(f, "handler failed: {m}"),
            Self::Timeout => write!(f, "timed out"),
            Self::Dropped => write!(f, "question dropped"),
        }
    }
}
impl std::error::Error for RemoteError {}

impl From<TransportError> for RemoteError {
    fn from(e: TransportError) -> Self {
        Self::Transport(e)
    }
}
impl From<WireCodecError> for RemoteError {
    fn from(e: WireCodecError) -> Self {
        Self::Codec(e)
    }
}

/// Frames handled by one [`Node::pump`] call.
pub const MAX_FRAMES_PER_PUMP: usize = 1024;

// Codes of the typed `Error` frame payload `(code, text)`.
const ERROR_HANDLER: u8 = 0;
const ERROR_UNKNOWN_ADDRESS: u8 = 1;
const ERROR_VERSION: u8 = 2;

fn error_payload(code: u8, text: &str) -> Vec<u8> {
    (code, text.to_owned()).to_bytes()
}

/// Shared so a call can run without holding the `handlers` map lock (a
/// handler may register or replace handlers, or call back into the node).
type Handler = Arc<Mutex<dyn FnMut(u32, &[u8]) -> Result<Vec<u8>, String> + Send>>;
type Answer = ReplySender<Result<Vec<u8>, RemoteError>>;

/// Questions waiting for an answer, by correlation, with their deadlines
/// ordered so [`Node::pump`] expires the late ones in `O(log n)` instead of
/// scanning. The deadline queue uses the correlation as its id; a question
/// without a deadline is only in the map.
#[derive(Default)]
struct PendingQuestions {
    senders: HashMap<u64, Answer>,
    /// Deadlines as readings of the portable conductor clock.
    deadlines: DeadlineQueue<()>,
}

impl PendingQuestions {
    fn insert(&mut self, correlation: u64, sender: Answer, deadline: Option<Duration>) {
        self.senders.insert(correlation, sender);
        if let Some(at) = deadline {
            self.deadlines.insert_with_id(correlation, at, ());
        }
    }
    fn remove(&mut self, correlation: u64) -> Option<Answer> {
        self.deadlines.remove(correlation);
        self.senders.remove(&correlation)
    }
    /// Removes and returns the senders whose deadline passed at `now`.
    fn expire(&mut self, now: Duration) -> Vec<Answer> {
        let mut expired = Vec::new();
        while let Some((correlation, _, ())) = self.deadlines.pop_due(now) {
            if let Some(sender) = self.senders.remove(&correlation) {
                expired.push(sender);
            }
        }
        expired
    }
    fn take_all(&mut self) -> Vec<Answer> {
        drop(self.deadlines.drain_all());
        self.senders.drain().map(|(_, sender)| sender).collect()
    }
}

struct Inner {
    transport: Box<dyn Transport>,
    handlers: Mutex<HashMap<String, Handler>>,
    pending: Mutex<PendingQuestions>,
    next_correlation: Mutex<u64>,
}

/// One end of a link: hosts local conductors and talks to the peer's.
/// Call [`pump`](Self::pump) from a conductor or event loop to process
/// incoming frames; nothing runs on hidden threads, so it also works on a
/// single-threaded web target.
#[derive(Clone)]
pub struct Node {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Node {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Node").finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Node {
    /// Creates a node on top of a transport.
    pub fn new(transport: impl Transport + 'static) -> Self {
        Self {
            inner: Arc::new(Inner {
                transport: Box::new(transport),
                handlers: Mutex::new(HashMap::new()),
                pending: Mutex::new(PendingQuestions::default()),
                next_correlation: Mutex::new(1),
            }),
        }
    }

    /// Exposes a conductor under `address`. The handler receives the method
    /// number and payload and returns the encoded answer (ignored for tells).
    /// Typically it forwards into a local `ConductorHandle`.
    pub fn register(
        &self,
        address: &str,
        handler: impl FnMut(u32, &[u8]) -> Result<Vec<u8>, String> + Send + 'static,
    ) {
        let handler: Handler = Arc::new(Mutex::new(handler));
        lock(&self.inner.handlers).insert(address.to_owned(), handler);
    }

    /// Typed handle to a conductor on the peer.
    pub fn remote(&self, address: &str) -> RemoteHandle {
        RemoteHandle {
            node: self.clone(),
            address: Arc::from(address),
        }
    }

    /// Questions sent and not yet answered, expired or dropped.
    pub fn pending_questions(&self) -> usize {
        lock(&self.inner.pending).senders.len()
    }

    /// Sends one frame whose payload `body` writes in place (an encoded
    /// message, or answer bytes copied as they are).
    fn send(
        &self,
        kind: FrameKind,
        correlation: u64,
        to: &str,
        method: u32,
        body: impl FnOnce(&mut Vec<u8>),
    ) -> Result<(), RemoteError> {
        let frame = encode_frame(kind, correlation, to, method, body);
        if frame.len() > MAX_FRAME_BYTES {
            return Err(TransportError::FrameTooLarge(frame.len()).into());
        }
        Ok(self.inner.transport.send(frame)?)
    }

    /// Processes the frames received so far, at most `MAX_FRAMES_PER_PUMP` (1024)
    /// per call so a flooding peer cannot keep one call busy forever (call
    /// again while it returns that cap), and expires late questions.
    /// Returns how many frames were handled.
    pub fn pump(&self) -> usize {
        let mut handled = 0;
        while handled < MAX_FRAMES_PER_PUMP {
            let Some(frame) = self.inner.transport.try_recv() else {
                break;
            };
            handled += 1;
            self.handle_frame(&frame);
        }
        let expired = lock(&self.inner.pending).expire(clock_now());
        for sender in expired {
            sender.send(Err(RemoteError::Timeout));
        }
        handled
    }

    fn handle_frame(&self, frame: &[u8]) {
        let Ok(envelope) = FrameRef::read(frame) else {
            // Undecodable input is dropped; there is no correlation to answer.
            return;
        };
        if envelope.version != PROTOCOL_VERSION {
            if envelope.kind == FrameKind::Ask {
                let _ = self.send(FrameKind::Error, envelope.correlation, "", 0, |out| {
                    out.extend_from_slice(&error_payload(
                        ERROR_VERSION,
                        &envelope.version.to_string(),
                    ))
                });
            }
            return;
        }
        match envelope.kind {
            FrameKind::Tell | FrameKind::Ask => {
                // Clone the handler out and release the map lock before
                // calling it: the handler may register or replace handlers.
                let handler = lock(&self.inner.handlers).get(envelope.to).cloned();
                let result = match handler {
                    Some(handler) => match handler.try_lock() {
                        Ok(mut call) => call(envelope.method, envelope.payload),
                        Err(std::sync::TryLockError::Poisoned(poisoned)) => {
                            (poisoned.into_inner())(envelope.method, envelope.payload)
                        }
                        // The same handler is already running (a nested pump).
                        Err(std::sync::TryLockError::WouldBlock) => Err("handler busy".to_owned()),
                    }
                    .map_err(|message| error_payload(ERROR_HANDLER, &message)),
                    None => Err(error_payload(ERROR_UNKNOWN_ADDRESS, envelope.to)),
                };
                if envelope.kind == FrameKind::Ask {
                    let (kind, payload) = match result {
                        Ok(bytes) => (FrameKind::Reply, bytes),
                        Err(payload) => (FrameKind::Error, payload),
                    };
                    let _ = self.send(kind, envelope.correlation, "", envelope.method, |out| {
                        out.extend_from_slice(&payload)
                    });
                }
            }
            FrameKind::Reply | FrameKind::Error => {
                let waiting = lock(&self.inner.pending).remove(envelope.correlation);
                if let Some(sender) = waiting {
                    let answer = if envelope.kind == FrameKind::Reply {
                        Ok(envelope.payload.to_vec())
                    } else {
                        // Typed by an explicit code, never by sniffing the
                        // text: a handler message such as "unknown address x"
                        // stays a `Handler` error.
                        let (code, message) = <(u8, String)>::from_bytes(envelope.payload)
                            .unwrap_or((ERROR_HANDLER, String::new()));
                        Err(match code {
                            ERROR_UNKNOWN_ADDRESS => RemoteError::UnknownAddress(message),
                            ERROR_VERSION => RemoteError::VersionMismatch {
                                local: PROTOCOL_VERSION,
                                remote: message.parse().unwrap_or(0),
                            },
                            _ => RemoteError::Handler(message),
                        })
                    };
                    sender.send(answer);
                }
            }
        }
    }

    /// Closes the transport and fails every pending question with `Disconnected`.
    pub fn close(&self) {
        self.inner.transport.close();
        let pending = lock(&self.inner.pending).take_all();
        for sender in pending {
            sender.send(Err(RemoteError::Transport(TransportError::Disconnected)));
        }
    }
}

/// Address of a conductor on the peer node. Cloning it shares the address
/// (no string copy per clone, tell or ask).
#[derive(Debug, Clone)]
pub struct RemoteHandle {
    node: Node,
    address: Arc<str>,
}

impl RemoteHandle {
    /// The address on the peer.
    pub fn address(&self) -> &str {
        &self.address
    }
    /// Sends a one-way message to the remote conductor.
    pub fn tell<T: Wire>(&self, method: u32, message: &T) -> Result<(), RemoteError> {
        self.node
            .send(FrameKind::Tell, 0, &self.address, method, |out| {
                message.encode(out)
            })
    }
    /// Sends a question; the answer arrives when either node is pumped. The
    /// reply resolves with [`RemoteError::Timeout`] after `timeout`.
    pub fn ask<T: Wire>(
        &self,
        method: u32,
        message: &T,
        timeout: Duration,
    ) -> Reply<Result<Vec<u8>, RemoteError>> {
        let (sender, reply) = Reply::channel();
        let correlation = {
            let mut next = lock(&self.node.inner.next_correlation);
            let id = *next;
            *next = next.wrapping_add(1).max(1);
            id
        };
        // Portable clock; a timeout too large to represent never expires.
        let deadline = clock_now().checked_add(timeout);
        lock(&self.node.inner.pending).insert(correlation, sender, deadline);
        let sent = self
            .node
            .send(FrameKind::Ask, correlation, &self.address, method, |out| {
                message.encode(out)
            });
        if let Err(error) = sent {
            if let Some(sender) = lock(&self.node.inner.pending).remove(correlation) {
                sender.send(Err(error));
            }
        }
        reply
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::conductor::distributed::LocalTransport;

    #[test]
    fn borrowed_frames_read_like_envelopes_and_refuse_the_same_input() {
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            kind: FrameKind::Ask,
            correlation: 42,
            to: "conta{e7}{e3}o".into(),
            method: 7,
            payload: vec![1, 2, 3, 250],
        };
        let bytes = envelope.to_bytes();
        let read = FrameRef::read(&bytes).map_err(|e| format!("{e:?}"));
        assert!(read.as_ref().is_ok_and(|r| r.version == envelope.version
            && r.kind == envelope.kind
            && r.correlation == envelope.correlation
            && r.to == envelope.to
            && r.method == envelope.method
            && r.payload == envelope.payload.as_slice()));
        // Every malformed variant is refused by both, with the same error.
        let mut bad_tag = bytes.clone();
        if let Some(b) = bad_tag.get_mut(1) {
            *b = 9;
        }
        let mut bad_utf8 = bytes.clone();
        if let Some(b) = bad_utf8.get_mut(14) {
            *b = 0xff;
        }
        let mut trailing = bytes.clone();
        trailing.push(0);
        let mut cases = vec![bad_tag, bad_utf8, trailing];
        for cut in [0, 1, 5, 12, bytes.len() - 1] {
            cases.push(bytes.get(..cut).map(<[u8]>::to_vec).unwrap_or_default());
        }
        for case in cases {
            let ours = FrameRef::read(&case).err();
            let theirs = Envelope::from_bytes(&case).err();
            assert!(ours.is_some(), "{case:?}");
            assert_eq!(ours, theirs, "{case:?}");
        }
    }

    fn answer(reply: &Reply<Result<Vec<u8>, RemoteError>>) -> Option<Result<Vec<u8>, RemoteError>> {
        reply
            .try_take()
            .map(|r| r.unwrap_or(Err(RemoteError::Dropped)))
    }

    #[test]
    fn ask_tell_unknown_address_and_timeout_over_local_transport() {
        let (a, b) = LocalTransport::pair(16);
        let client = Node::new(a);
        let server = Node::new(b);
        let mut total = 0u64;
        server.register("counter", move |method, payload| {
            let amount = u64::from_bytes(payload).map_err(|e| e.to_string())?;
            match method {
                1 => {
                    total += amount;
                    Ok(total.to_bytes())
                }
                _ => Err("unknown method".into()),
            }
        });
        let counter = client.remote("counter");
        assert!(counter.tell(1, &5u64).is_ok());
        let reply = counter.ask(1, &2u64, Duration::from_secs(5));
        server.pump();
        client.pump();
        assert_eq!(answer(&reply), Some(Ok(7u64.to_bytes())));

        let missing = client
            .remote("nobody")
            .ask(1, &0u64, Duration::from_secs(5));
        server.pump();
        client.pump();
        assert_eq!(
            answer(&missing),
            Some(Err(RemoteError::UnknownAddress("nobody".into())))
        );

        let bad = counter.ask(9, &0u64, Duration::from_secs(5));
        server.pump();
        client.pump();
        assert_eq!(
            answer(&bad),
            Some(Err(RemoteError::Handler("unknown method".into())))
        );

        let late = counter.ask(1, &1u64, Duration::from_millis(0));
        client.pump(); // server never pumped: the question expires locally
        assert_eq!(answer(&late), Some(Err(RemoteError::Timeout)));
    }

    #[test]
    fn malformed_oversized_and_wrong_version_frames_are_contained() {
        let (a, b) = LocalTransport::pair(16);
        let client = Node::new(a.clone());
        let server = Node::new(b);
        server.register("echo", |_, payload| Ok(payload.to_vec()));
        // Garbage is dropped without panicking or answering.
        assert!(a.send(vec![0xFF; 7]).is_ok());
        assert_eq!(server.pump(), 1);
        // Oversized payloads never leave the sender.
        let huge = vec![0u8; MAX_FRAME_BYTES + 1];
        let reply = client.remote("echo").ask(0, &huge, Duration::from_secs(5));
        assert!(matches!(
            answer(&reply),
            Some(Err(RemoteError::Transport(TransportError::FrameTooLarge(
                _
            ))))
        ));
        // A peer on another protocol version gets an explicit error.
        let foreign = Envelope {
            version: PROTOCOL_VERSION + 1,
            kind: FrameKind::Ask,
            correlation: 77,
            to: "echo".into(),
            method: 0,
            payload: Vec::new(),
        };
        assert!(a.send(foreign.to_bytes()).is_ok());
        server.pump();
        let back = Envelope::from_bytes(&a.try_recv().unwrap_or_default());
        assert!(matches!(
            back,
            Ok(Envelope {
                kind: FrameKind::Error,
                correlation: 77,
                ..
            })
        ));
        client.close();
    }

    #[test]
    fn a_handler_may_register_another_handler_without_deadlocking() {
        let (a, b) = LocalTransport::pair(16);
        let client = Node::new(a);
        let server = Node::new(b);
        let inner = server.clone();
        server.register("factory", move |_, _| {
            inner.register("made", |_, _| Ok(b"ok".to_vec()));
            Ok(Vec::new())
        });
        let first = client.remote("factory").ask(0, &(), Duration::from_secs(5));
        // Deadlocked (self-lock of the handlers mutex) before the fix.
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let pumping = server.clone();
        std::thread::spawn(move || {
            pumping.pump();
            let _ = done_tx.send(());
        });
        assert!(done_rx.recv_timeout(Duration::from_secs(5)).is_ok());
        client.pump();
        assert_eq!(answer(&first), Some(Ok(Vec::new())));
        let second = client.remote("made").ask(0, &(), Duration::from_secs(5));
        server.pump();
        client.pump();
        assert_eq!(answer(&second), Some(Ok(b"ok".to_vec())));
    }

    #[test]
    fn huge_timeouts_do_not_panic_and_never_expire() {
        let (a, b) = LocalTransport::pair(16);
        let client = Node::new(a);
        let server = Node::new(b);
        server.register("echo", |_, payload| Ok(payload.to_vec()));
        let reply = client.remote("echo").ask(0, &1u8, Duration::MAX);
        client.pump();
        assert!(answer(&reply).is_none(), "still waiting, not timed out");
        server.pump();
        client.pump();
        assert_eq!(answer(&reply), Some(Ok(1u8.to_bytes())));
    }

    #[test]
    fn errors_are_classified_by_code_not_by_message_text() {
        let (a, b) = LocalTransport::pair(16);
        let client = Node::new(a);
        let server = Node::new(b);
        server.register("odd", |_, _| Err("unknown address elsewhere".into()));
        let reply = client.remote("odd").ask(0, &(), Duration::from_secs(5));
        server.pump();
        client.pump();
        assert_eq!(
            answer(&reply),
            Some(Err(RemoteError::Handler(
                "unknown address elsewhere".into()
            )))
        );
        // A genuinely unknown address is still typed as such.
        let missing = client.remote("nobody").ask(0, &(), Duration::from_secs(5));
        server.pump();
        client.pump();
        assert_eq!(
            answer(&missing),
            Some(Err(RemoteError::UnknownAddress("nobody".into())))
        );
    }

    #[test]
    fn borrowed_frame_encoding_matches_the_envelope_byte_for_byte() {
        let (a, b) = LocalTransport::pair(16);
        let client = Node::new(a);
        let message = (7u64, String::from("olá"));
        assert!(client.remote("soma").tell(3, &message).is_ok());
        let frame = b.try_recv().unwrap_or_default();
        let expected = Envelope {
            version: PROTOCOL_VERSION,
            kind: FrameKind::Tell,
            correlation: 0,
            to: "soma".into(),
            method: 3,
            payload: message.to_bytes(),
        };
        assert_eq!(frame, expected.to_bytes());
        assert_eq!(Envelope::from_bytes(&frame), Ok(expected));
        // An empty address and an empty payload (the shape of answers).
        assert_eq!(
            encode_frame(FrameKind::Reply, 9, "", 0, |_| {}),
            Envelope {
                version: PROTOCOL_VERSION,
                kind: FrameKind::Reply,
                correlation: 9,
                to: String::new(),
                method: 0,
                payload: Vec::new(),
            }
            .to_bytes()
        );
        assert_eq!(client.remote("x").address(), "x");
    }

    #[test]
    fn questions_expire_in_deadline_order_on_the_virtual_clock_and_answers_leave_the_queue() {
        let rt = crate::conductor::TestRuntime::new();
        let (a, b) = LocalTransport::pair(16);
        let client = Node::new(a);
        let server = Node::new(b);
        server.register("echo", |_, payload| Ok(payload.to_vec()));
        let echo = client.remote("echo");
        let late = echo.ask(0, &3u8, Duration::from_millis(30));
        let early = echo.ask(0, &1u8, Duration::from_millis(10));
        let middle = echo.ask(0, &2u8, Duration::from_millis(20));
        let forever = echo.ask(0, &4u8, Duration::MAX);
        assert_eq!(client.pending_questions(), 4);
        rt.advance(Duration::from_millis(10));
        client.pump();
        assert_eq!(answer(&early), Some(Err(RemoteError::Timeout)));
        assert_eq!(answer(&middle), None);
        assert_eq!(client.pending_questions(), 3);
        // Answered before its deadline: removed from both structures.
        server.pump();
        client.pump();
        assert_eq!(answer(&middle), Some(Ok(2u8.to_bytes())));
        assert_eq!(answer(&late), Some(Ok(3u8.to_bytes())));
        assert_eq!(answer(&forever), Some(Ok(4u8.to_bytes())));
        assert_eq!(client.pending_questions(), 0);
        rt.advance(Duration::from_secs(60));
        assert_eq!(client.pump(), 0, "nothing left to expire");
        // Closing fails what is still pending, deadline or not.
        let pending = echo.ask(0, &5u8, Duration::MAX);
        client.close();
        assert_eq!(
            answer(&pending),
            Some(Err(RemoteError::Transport(TransportError::Disconnected)))
        );
        assert_eq!(client.pending_questions(), 0);
    }

    #[test]
    fn one_pump_call_handles_a_bounded_number_of_frames() {
        let (a, b) = LocalTransport::pair(MAX_FRAMES_PER_PUMP * 2);
        let client = Node::new(a);
        let server = Node::new(b);
        server.register("sink", |_, _| Ok(Vec::new()));
        let sink = client.remote("sink");
        for _ in 0..MAX_FRAMES_PER_PUMP + 10 {
            assert!(sink.tell(0, &()).is_ok());
        }
        assert_eq!(server.pump(), MAX_FRAMES_PER_PUMP);
        assert_eq!(server.pump(), 10);
    }
}
