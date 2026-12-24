//! Sessions and resumable notification streams of the HTTP
//! transport, for the 2025 versions (`2025-11-25`, `2025-06-18`).
//!
//! - **Session.** The answer to `initialize` carries an `Mcp-Session-Id`
//!   (128 random bits). A request that names a session the server never
//!   issued or already ended is answered 404, so the client starts again
//!   with `initialize`. `DELETE /mcp` with the id ends the session: the
//!   server undoes what this client left on, as when stdio closes. A
//!   request without the header is still served (the token is what
//!   authorizes, and sessions are optional in the specification).
//! - **What a session turns on is its own.** Each session has its
//!   own push channel: its requests and its `GET` stream carry it, so a
//!   frozen clock, a recording, a subscription or a waiting call is marked
//!   with the session that made it, and ending the session undoes only
//!   those. Requests without a session share the server's channel.
//! - **Resume.** Each event of the `GET /mcp` stream has an id
//!   `<stream>-<n>`; the stream opens with a priming event (an id, a
//!   `retry` and no data). A `GET` with `Last-Event-ID` continues that
//!   stream: the events after `n` that the server still holds are sent
//!   again first, with their ids, and new events go on from there. The
//!   server holds the last [`EVENTS_PER_STREAM`] events (at most
//!   [`BYTES_PER_STREAM`]) of the last [`STREAMS`] streams; past that, the
//!   client reads the resources again, as after any missed update.
//!
//! `2026-07-28` has neither: a request of that version never gets a
//! session id, and its `Mcp-Session-Id` and `Last-Event-ID` are ignored.

use std::collections::VecDeque;
use std::sync::Mutex;

/// Sessions held at once; the oldest is ended to make room.
const LIVE_SESSIONS: usize = 32;
/// Ended sessions remembered (answered 404 rather than taken as unknown).
const ENDED_SESSIONS: usize = 256;
/// Streams whose recent events are kept for a resume.
pub(crate) const STREAMS: usize = 8;
/// Events kept per stream.
pub(crate) const EVENTS_PER_STREAM: usize = 64;
/// Bytes of event text kept per stream.
pub(crate) const BYTES_PER_STREAM: usize = 256 * 1024;
/// What the priming event asks a client to wait before reconnecting (ms).
pub(crate) const RETRY_MS: u32 = 1000;

/// What the server knows of a session id a request names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SessionState {
    /// Live, with its push channel.
    Live(u64),
    /// Ended (`DELETE`, or the oldest dropped) or never issued: 404.
    Gone,
}

/// A session [`Sessions::open`] issued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Opened {
    pub(crate) id: String,
    /// Its push channel.
    pub(crate) channel: u64,
    /// The channel of the oldest session, ended to make room.
    pub(crate) evicted: Option<u64>,
}

#[derive(Debug, Default)]
struct SessionBook {
    /// Live sessions and their push channels, oldest first.
    live: VecDeque<(String, u64)>,
    ended: VecDeque<String>,
}

/// The sessions of one HTTP server.
#[derive(Debug, Default)]
pub(crate) struct Sessions(Mutex<SessionBook>);

impl Sessions {
    /// A new session with push channel `channel`, or `None` without a
    /// secure random source (the answer then goes without one: the server
    /// stays sessionless).
    pub(crate) fn open(&self, channel: u64) -> Option<Opened> {
        let id = crate::server::new_token();
        if id.is_empty() {
            return None;
        }
        let mut book = self.0.lock().ok()?;
        let mut evicted = None;
        if book.live.len() >= LIVE_SESSIONS {
            if let Some((oldest, oldest_channel)) = book.live.pop_front() {
                remember_ended(&mut book.ended, oldest);
                evicted = Some(oldest_channel);
            }
        }
        book.live.push_back((id.clone(), channel));
        Some(Opened {
            id,
            channel,
            evicted,
        })
    }

    pub(crate) fn state(&self, id: &str) -> SessionState {
        let Ok(book) = self.0.lock() else {
            return SessionState::Gone;
        };
        match book.live.iter().find(|(live, _)| live == id) {
            Some((_, channel)) => SessionState::Live(*channel),
            None => SessionState::Gone,
        }
    }

    /// Ends session `id`; its push channel, or `None` when it was not live.
    pub(crate) fn end(&self, id: &str) -> Option<u64> {
        let mut book = self.0.lock().ok()?;
        let at = book.live.iter().position(|(live, _)| live == id)?;
        let (ended, channel) = book.live.remove(at)?;
        remember_ended(&mut book.ended, ended);
        Some(channel)
    }
}

fn remember_ended(ended: &mut VecDeque<String>, id: String) {
    if ended.len() >= ENDED_SESSIONS {
        ended.pop_front();
    }
    ended.push_back(id);
}

/// An event id `<stream>-<n>`.
pub(crate) fn event_id(stream: u64, n: u64) -> String {
    format!("{stream}-{n}")
}

fn parse_event_id(text: &str) -> Option<(u64, u64)> {
    let (stream, n) = text.trim().split_once('-')?;
    Some((stream.parse().ok()?, n.parse().ok()?))
}

#[derive(Debug)]
struct StreamLog {
    stream: u64,
    /// Number of the last event given an id.
    last: u64,
    events: VecDeque<(u64, String)>,
    bytes: usize,
}

/// Where a `GET` stream starts: its id, the number of the last event it
/// had, and the events to send again before new ones.
#[derive(Debug)]
pub(crate) struct Resumed {
    pub(crate) stream: u64,
    pub(crate) last: u64,
    pub(crate) replay: Vec<(u64, String)>,
}

#[derive(Debug, Default)]
struct LogBook {
    next_stream: u64,
    streams: VecDeque<StreamLog>,
}

/// The recent events of the `GET` streams of one HTTP server.
#[derive(Debug, Default)]
pub(crate) struct ResumeLog(Mutex<LogBook>);

impl ResumeLog {
    /// Opens a stream: the one `last_event_id` names, when the server still
    /// holds it, or a new one.
    pub(crate) fn open(&self, last_event_id: Option<&str>) -> Resumed {
        let Ok(mut book) = self.0.lock() else {
            return Resumed {
                stream: 0,
                last: 0,
                replay: Vec::new(),
            };
        };
        if let Some((stream, seen)) = last_event_id.and_then(parse_event_id) {
            if let Some(log) = book.streams.iter().find(|log| log.stream == stream) {
                return Resumed {
                    stream,
                    last: log.last,
                    replay: log
                        .events
                        .iter()
                        .filter(|(n, _)| *n > seen)
                        .cloned()
                        .collect(),
                };
            }
        }
        book.next_stream += 1;
        let stream = book.next_stream;
        if book.streams.len() >= STREAMS {
            book.streams.pop_front();
        }
        book.streams.push_back(StreamLog {
            stream,
            last: 0,
            events: VecDeque::new(),
            bytes: 0,
        });
        Resumed {
            stream,
            last: 0,
            replay: Vec::new(),
        }
    }

    /// Gives the next event of `stream` its number and keeps it for a
    /// resume. Returns the number.
    pub(crate) fn record(&self, stream: u64, text: &str) -> u64 {
        let Ok(mut book) = self.0.lock() else {
            return 0;
        };
        let Some(log) = book.streams.iter_mut().find(|log| log.stream == stream) else {
            return 0;
        };
        log.last += 1;
        let n = log.last;
        log.bytes += text.len();
        log.events.push_back((n, text.to_owned()));
        while log.events.len() > EVENTS_PER_STREAM
            || (log.bytes > BYTES_PER_STREAM && log.events.len() > 1)
        {
            if let Some((_, old)) = log.events.pop_front() {
                log.bytes -= old.len();
            }
        }
        n
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_resumes_after_the_last_event_seen() {
        let log = ResumeLog::default();
        let first = log.open(None);
        for k in 1..=5 {
            assert_eq!(log.record(first.stream, &format!("m{k}")), k);
        }
        let again = log.open(Some(&event_id(first.stream, 3)));
        assert_eq!(again.stream, first.stream, "the same stream goes on");
        assert_eq!(again.last, 5);
        let replay: Vec<&str> = again.replay.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(replay, ["m4", "m5"]);
        assert_eq!(log.record(again.stream, "m6"), 6, "numbers go on");
        // An id the server does not hold opens a new stream.
        for bad in ["99-1", "x", "1-", ""] {
            assert_ne!(log.open(Some(bad)).stream, first.stream, "{bad}");
        }
    }

    #[test]
    fn the_log_is_bounded() {
        let log = ResumeLog::default();
        let s = log.open(None).stream;
        for k in 0..(EVENTS_PER_STREAM as u64 * 2) {
            log.record(s, &format!("m{k}"));
        }
        let again = log.open(Some(&event_id(s, 0)));
        assert_eq!(again.replay.len(), EVENTS_PER_STREAM);
        let big = "x".repeat(BYTES_PER_STREAM / 2 + 1);
        for _ in 0..4 {
            log.record(s, &big);
        }
        let again = log.open(Some(&event_id(s, 0)));
        let bytes: usize = again.replay.iter().map(|(_, t)| t.len()).sum();
        assert!(bytes <= BYTES_PER_STREAM, "{bytes}");
        // Old streams are forgotten.
        for _ in 0..STREAMS {
            log.open(None);
        }
        assert_ne!(log.open(Some(&event_id(s, 0))).stream, s);
    }

    #[test]
    fn sessions_open_end_and_stay_gone() {
        let sessions = Sessions::default();
        let Some(opened) = sessions.open(7) else {
            eprintln!("SKIPPED (no secure random source): no session can be opened");
            return;
        };
        let id = opened.id;
        assert!(id.bytes().all(|b| (0x21..=0x7e).contains(&b)));
        assert_eq!(sessions.state(&id), SessionState::Live(7));
        assert_eq!(sessions.end(&id), Some(7));
        assert_eq!(sessions.end(&id), None, "ended once");
        assert_eq!(sessions.state(&id), SessionState::Gone);
        assert_eq!(sessions.state("never-issued"), SessionState::Gone);
        let first = sessions.open(100).unwrap();
        assert_eq!(first.evicted, None);
        let mut evicted = None;
        for channel in 0..LIVE_SESSIONS as u64 {
            evicted = evicted.or(sessions.open(101 + channel).unwrap().evicted);
        }
        assert_eq!(
            sessions.state(&first.id),
            SessionState::Gone,
            "oldest dropped"
        );
        assert_eq!(evicted, Some(100), "and its channel named, to end it");
    }
}
