#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]
//! The single-instance pipe never waits without a
//! deadline. Every scenario that used to hang runs on its own thread with a
//! deadline, so a regression fails the test instead of hanging the suite.

#![cfg(target_os = "windows")]

use iron_platform::incoming_url::{
    decode_forwarded_urls, encode_forwarded_urls, InstanceChannel, InstanceId, ListenOutcome,
    MAX_FORWARD_MESSAGE_BYTES,
};
use iron_platform::PlatformError;
use iron_platform_windows::PipeInstanceChannel;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The longest a scenario below may take. The old code needed 10 s or never
/// returned; the deadlines of the channel are a few seconds.
const LIMIT: Duration = Duration::from_secs(8);

fn unique_id(tag: &str) -> InstanceId {
    InstanceId::new(&format!(
        "iron-dl-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
            % 1_000_000_000
    ))
    .unwrap()
}

/// Runs `job` on its own thread; `None` when it does not finish in `limit`.
fn within<T: Send + 'static>(
    limit: Duration,
    job: impl FnOnce() -> T + Send + 'static,
) -> Option<(T, Duration)> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let start = Instant::now();
        let value = job();
        let _ = tx.send((value, start.elapsed()));
    });
    rx.recv_timeout(limit).ok()
}

/// A raw client end of the pipe, as a broken or hostile program would open it.
struct RawClient(std::fs::File);

impl RawClient {
    fn connect(id: &InstanceId) -> Self {
        let name = PipeInstanceChannel::pipe_name(id).unwrap();
        Self(
            std::fs::OpenOptions::new()
                .write(true)
                .open(name)
                .expect("open the pipe as a raw client"),
        )
    }

    fn write(&mut self, bytes: &[u8]) -> bool {
        use std::io::Write;
        self.0.write_all(bytes).is_ok()
    }
}

fn listen(
    channel: &PipeInstanceChannel,
    id: &InstanceId,
) -> (
    iron_platform::incoming_url::InstanceListener,
    mpsc::Receiver<Vec<u8>>,
) {
    let (tx, rx) = mpsc::channel();
    let sink = Arc::new(move |bytes: Vec<u8>| {
        let _ = tx.send(bytes);
    });
    match channel.listen(id, sink).unwrap() {
        ListenOutcome::Listening(listener) => (listener, rx),
        ListenOutcome::AlreadyRunning => panic!("the name was free"),
    }
}

/// A client that opens the pipe and never writes must not stall
/// the second run or the primary.
#[test]
fn a_silent_client_does_not_block_the_second_run_or_the_primary() {
    let channel = PipeInstanceChannel::new();
    let id = unique_id("silent");
    let (listener, rx) = listen(&channel, &id);
    let silent = RawClient::connect(&id);

    let urls = vec!["iron-gallery://page/1".to_owned()];
    let message = encode_forwarded_urls(&urls);
    let (result, took) = within(LIMIT, {
        let id = id.clone();
        let message = message.clone();
        move || PipeInstanceChannel::new().forward(&id, &message)
    })
    .expect("forward waited past its deadline");
    eprintln!("forward behind a silent client: {result:?} after {took:?}");
    assert!(took < LIMIT);

    // The primary keeps serving: the next run gets through, with the silent
    // client still holding its handle.
    let (result, _) = within(LIMIT, {
        let id = id.clone();
        let message = message.clone();
        move || PipeInstanceChannel::new().forward(&id, &message)
    })
    .expect("the second forward waited past its deadline");
    assert!(matches!(result, Ok(true)), "got {result:?}");
    let got = rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_eq!(decode_forwarded_urls(&got), Some(urls));
    drop(silent);
    drop(listener);
}

/// Dropping the listener while a client occupies the pipe must
/// not wait the old 10 s.
#[test]
fn dropping_the_listener_with_a_busy_pipe_is_quick() {
    let channel = PipeInstanceChannel::new();
    let id = unique_id("drop");
    let (listener, _rx) = listen(&channel, &id);
    let silent = RawClient::connect(&id);
    // Let the serving thread accept the connection and block reading it.
    std::thread::sleep(Duration::from_millis(300));
    let (_, took) = within(Duration::from_secs(8), move || drop(listener)).expect("drop hung");
    eprintln!("drop with a busy pipe took {took:?}");
    assert!(took < Duration::from_secs(3), "drop took {took:?}");
    drop(silent);
}

/// A message above the limit is an error on the sender's side,
/// and a raw oversized write is dropped by the primary without stopping it.
#[test]
fn an_oversized_message_is_an_error_and_the_primary_survives() {
    let channel = PipeInstanceChannel::new();
    let id = unique_id("huge");
    let (listener, rx) = listen(&channel, &id);

    let huge = vec![b'a'; MAX_FORWARD_MESSAGE_BYTES + 1];
    let (result, _) = within(LIMIT, {
        let id = id.clone();
        move || PipeInstanceChannel::new().forward(&id, &huge)
    })
    .expect("forward hung");
    assert!(
        matches!(result, Err(PlatformError::InvalidInput(_))),
        "{result:?}"
    );

    // A hostile client writes more than the limit: dropped, nothing delivered.
    let mut raw = RawClient::connect(&id);
    let flood = vec![b'b'; MAX_FORWARD_MESSAGE_BYTES + 4096];
    let writer = std::thread::spawn(move || {
        let _ = raw.write(&flood);
    });
    let _ = within(LIMIT, move || {
        let _ = writer.join();
    });
    assert!(rx.recv_timeout(Duration::from_millis(500)).is_err());

    // The largest valid message still goes through afterwards.
    let exact = vec![b'c'; MAX_FORWARD_MESSAGE_BYTES];
    let (result, _) = within(LIMIT, {
        let id = id.clone();
        let exact = exact.clone();
        move || PipeInstanceChannel::new().forward(&id, &exact)
    })
    .expect("forward of the largest message hung");
    assert!(matches!(result, Ok(true)), "{result:?}");
    assert_eq!(rx.recv_timeout(Duration::from_secs(5)).unwrap(), exact);
    drop(listener);
}
