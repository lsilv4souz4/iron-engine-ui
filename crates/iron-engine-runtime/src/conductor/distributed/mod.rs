//! Distributed conductors (feature `distributed`): the same message model as
//! the rest of the crate, between processes or machines. Equivalent to
//! Swift's `distributed actor`. No third-party dependencies; the binary
//! encoding is in-house ([`Wire`]).
//! It sits behind a feature because only the benchmarks
//! use it.
//!
//! - [`Node`]: one end of the link. Registers local conductors by address
//!   (`register`) and creates handles for the ones on the other side
//!   (`remote`).
//! - [`RemoteHandle`]: `tell` (no reply) and `ask` (with a `Reply`, a
//!   deadline and explicit errors).
//! - [`Transport`]: the frame transport trait. [`LocalTransport`] is an
//!   in-memory pair for tests and for conductors that will later move to
//!   another process; [`TcpTransport`] (not on the web) links two
//!   processes over TCP with length-prefixed frames, a reader thread and a
//!   shared-key handshake (in-house HMAC-SHA256, [`auth`]), listening on
//!   loopback unless [`TcpListenerTransport::bind_exposed`] is asked for.
//!   WebSocket stays out.
//! - Input safety: frames above 1 MiB are refused, declared lengths are never
//!   pre-allocated, malformed input is dropped without a panic and another
//!   protocol version gets an explicit error.
//! - No hidden threads: [`Node::pump`] handles the received frames and expires
//!   late questions. Call it from a conductor or the event loop; it works on
//!   the web without threads too.
//!
//! ```
//! use iron_engine_runtime::conductor::distributed::{LocalTransport, Node, Wire};
//! use std::time::Duration;
//!
//! let (a, b) = LocalTransport::pair(16);
//! let (client, server) = (Node::new(a), Node::new(b));
//! server.register("soma", |_, payload| {
//!     let (x, y) = <(u32, u32)>::from_bytes(payload).map_err(|e| e.to_string())?;
//!     Ok((x + y).to_bytes())
//! });
//! let reply = client.remote("soma").ask(0, &(2u32, 3u32), Duration::from_secs(1));
//! server.pump();
//! client.pump();
//! let bytes = reply.try_take().and_then(|r| r.ok()).and_then(|r| r.ok());
//! assert_eq!(bytes.and_then(|b| u32::from_bytes(&b).ok()), Some(5));
//! ```
//!
//! State: the in-memory transport (MVP) and TCP with
//! a shared key between processes. Frames after the handshake are not
//! encrypted or authenticated one by one: between machines, keep it inside
//! a trusted network or a tunnel. The deadlines use the crate clock
//! (`clock_now`), so they work on the web too.

pub mod auth;
mod node;
#[cfg(not(target_arch = "wasm32"))]
mod tcp;
mod transport;
pub mod wire;

pub use node::{Envelope, FrameKind, Node, RemoteError, RemoteHandle, PROTOCOL_VERSION};
#[cfg(not(target_arch = "wasm32"))]
pub use tcp::{BindPolicy, SharedKey, TcpListenerTransport, TcpTransport};
pub use transport::{LocalTransport, Transport, TransportError, MAX_FRAME_BYTES};
pub use wire::{encode_str, Reader, Wire, WireCodecError};
