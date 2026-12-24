//! Byte transports between nodes. Frames are opaque byte vectors here; the
//! node layer encodes envelopes into them.
use crate::conductor::{Mailbox, MailboxError, Overflow};

/// Largest frame a transport accepts or delivers (1 MiB). Larger messages are
/// refused before any allocation on the receiving side.
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// Why a transport refused or lost a frame.
#[non_exhaustive]
pub enum TransportError {
    /// The peer is gone.
    Disconnected,
    /// The outgoing queue is full.
    Busy,
    /// Frame above [`MAX_FRAME_BYTES`].
    FrameTooLarge(usize),
}

impl std::fmt::Display for TransportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Disconnected => write!(f, "peer disconnected"),
            Self::Busy => write!(f, "transport busy"),
            Self::FrameTooLarge(n) => write!(f, "frame of {n} bytes exceeds the limit"),
        }
    }
}
impl std::error::Error for TransportError {}

/// Moves frames to one peer. Implementations: [`LocalTransport`] today; TCP
/// and WebSocket transports implement the same trait later.
pub trait Transport: Send + Sync {
    /// Queues one frame for the peer.
    fn send(&self, frame: Vec<u8>) -> Result<(), TransportError>;
    /// Next received frame without blocking.
    fn try_recv(&self) -> Option<Vec<u8>>;
    /// Closes the connection.
    fn close(&self);
}

/// In-memory transport for one process: two endpoints joined by mailboxes.
/// Used for tests and for conductors that may later move to another process.
#[derive(Debug, Clone)]
pub struct LocalTransport {
    outgoing: Mailbox<Vec<u8>>,
    incoming: Mailbox<Vec<u8>>,
}

impl LocalTransport {
    /// Two connected endpoints, each with room for `capacity` frames.
    pub fn pair(capacity: usize) -> (Self, Self) {
        let a_to_b = Mailbox::bounded(capacity, Overflow::Fail);
        let b_to_a = Mailbox::bounded(capacity, Overflow::Fail);
        (
            Self {
                outgoing: a_to_b.clone(),
                incoming: b_to_a.clone(),
            },
            Self {
                outgoing: b_to_a,
                incoming: a_to_b,
            },
        )
    }
}

impl Transport for LocalTransport {
    fn send(&self, frame: Vec<u8>) -> Result<(), TransportError> {
        if frame.len() > MAX_FRAME_BYTES {
            return Err(TransportError::FrameTooLarge(frame.len()));
        }
        self.outgoing.send(frame).map_err(|e| match e {
            MailboxError::Full => TransportError::Busy,
            MailboxError::Closed => TransportError::Disconnected,
        })
    }
    fn try_recv(&self) -> Option<Vec<u8>> {
        self.incoming.try_recv()
    }
    fn close(&self) {
        self.outgoing.close();
        self.incoming.close();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_end_receives_what_the_other_sent_in_order() {
        let (a, b) = LocalTransport::pair(4);
        assert_eq!(a.try_recv(), None);
        assert_eq!(a.send(vec![1]), Ok(()));
        assert_eq!(a.send(vec![2, 2]), Ok(()));
        assert_eq!(b.send(vec![3]), Ok(()));
        assert_eq!(b.try_recv(), Some(vec![1]));
        assert_eq!(b.try_recv(), Some(vec![2, 2]));
        assert_eq!(b.try_recv(), None);
        assert_eq!(a.try_recv(), Some(vec![3]));
    }

    #[test]
    fn a_frame_of_one_mebibyte_passes_and_a_byte_more_is_refused() {
        let (a, b) = LocalTransport::pair(2);
        assert_eq!(
            a.send(vec![0; 1_048_577]),
            Err(TransportError::FrameTooLarge(1_048_577))
        );
        assert_eq!(b.try_recv(), None);
        assert_eq!(a.send(vec![0; 1_048_576]), Ok(()));
        assert_eq!(b.try_recv().map(|frame| frame.len()), Some(1_048_576));
    }

    #[test]
    fn a_full_queue_is_busy_in_that_direction_only() {
        let (a, b) = LocalTransport::pair(2);
        assert_eq!((a.send(vec![1]), a.send(vec![2])), (Ok(()), Ok(())));
        assert_eq!(a.send(vec![3]), Err(TransportError::Busy));
        assert_eq!(b.send(vec![4]), Ok(()));
        assert_eq!(b.try_recv(), Some(vec![1]));
        assert_eq!(a.send(vec![3]), Ok(()), "room again");
    }

    #[test]
    fn closing_one_end_disconnects_both_but_keeps_what_arrived() {
        let (a, b) = LocalTransport::pair(2);
        assert_eq!(a.send(vec![1]), Ok(()));
        b.close();
        assert_eq!(a.send(vec![2]), Err(TransportError::Disconnected));
        assert_eq!(b.send(vec![2]), Err(TransportError::Disconnected));
        assert_eq!(b.try_recv(), Some(vec![1]));
        assert_eq!(b.try_recv(), None);
    }

    #[test]
    fn a_transport_error_says_what_happened() {
        assert_eq!(
            TransportError::FrameTooLarge(7).to_string(),
            "frame of 7 bytes exceeds the limit"
        );
        assert_eq!(TransportError::Busy.to_string(), "transport busy");
        assert_eq!(
            TransportError::Disconnected.to_string(),
            "peer disconnected"
        );
    }
}
