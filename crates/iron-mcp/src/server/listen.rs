//! Resource subscriptions, so a client waits for a change instead of
//! polling `resources/read`.
//!
//! * **2026-07-28:** `subscriptions/listen` with
//!   `notifications.resourceSubscriptions`. The answer is a stream: first
//!   `notifications/subscriptions/acknowledged` with what the server agreed
//!   to, then `notifications/resources/updated`, each carrying
//!   `_meta["io.modelcontextprotocol/subscriptionId"]` (the `id` of the
//!   listen request). The client ends it by closing the stream (HTTP) or
//!   with `notifications/cancelled` (stdio); the server ends it at the end of
//!   the session with a result (`resultType: "complete"`).
//! * **2025-11-25 and 2025-06-18:** `resources/subscribe` and
//!   `resources/unsubscribe` per transport (the HTTP token is the session),
//!   with the updates on the transport's push channel: the `GET /mcp` SSE
//!   stream on HTTP, stdout on stdio.
//!
//! Zero work at rest: the server looks at the watched resources only after
//! a frame the app drew (the frame observer posts the pass), so a still app
//! with subscribers draws nothing and computes nothing. A frame changes a
//! resource when its content hash changes (the capture: every drawn frame).
//! Nothing here ever asks for a frame.

use super::*;
use crate::outbox::Outbox;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

/// Most listeners (streams) at once, over every transport.
pub(crate) const MAX_LISTENERS: usize = 16;
const META_SUBSCRIPTION: &str = "io.modelcontextprotocol/subscriptionId";

/// One open push stream.
pub(super) struct Listener {
    /// `id` of the `subscriptions/listen` request (2026-07-28); `None`: the
    /// push channel of a legacy transport, which follows that transport's
    /// `resources/subscribe` set.
    subscription: Option<Json>,
    /// Resources this listener watches (2026-07-28).
    uris: Vec<String>,
    /// The transport's push channel.
    channel: u64,
    /// The transport's handle on the stream (cancelled when the client goes).
    ticket: u64,
    outbox: Arc<Outbox>,
    /// The content hash of each watched resource as this stream
    /// was last told of it. A change is announced to every stream that has
    /// not seen it, so a stream opened later never swallows another's.
    seen: HashMap<String, u64>,
}

impl Drop for Listener {
    fn drop(&mut self) {
        // The stream ends with what is already queued.
        self.outbox.finish(None);
    }
}

/// The subscriptions of the server.
#[derive(Default)]
pub(super) struct Subscriptions {
    listeners: Vec<Listener>,
    /// Legacy `resources/subscribe`: (channel, uri).
    legacy: Vec<(u64, String)>,
    /// Content hash of each watched resource when last read. Kept
    /// when its streams close (one entry per resource the server offers),
    /// so a stream opened later starts from what the server last told.
    digests: HashMap<String, u64>,
    /// The outbox of the streaming request being handled (`handle_stream`).
    incoming: Option<Arc<Outbox>>,
    /// Push channel of the request being handled (0: none).
    channel: u64,
}

fn digest(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn updated(subscription: Option<&Json>, uri: &str) -> String {
    let mut params = vec![("uri", Json::str(uri))];
    if let Some(id) = subscription {
        params.push(("_meta", Json::object([(META_SUBSCRIPTION, id.clone())])));
    }
    Json::object([
        ("jsonrpc", Json::str("2.0")),
        ("method", Json::str("notifications/resources/updated")),
        ("params", Json::object(params)),
    ])
    .to_text()
}

impl McpServer {
    /// [`handle_text_with`](Self::handle_text_with) for a transport that can
    /// keep the answer open: a `subscriptions/listen` request then pushes its
    /// notifications into `outbox`, and `reply` gets the first message (the
    /// acknowledgement, or an error).
    pub(crate) fn handle_stream(
        &mut self,
        host: &mut dyn McpHost,
        text: &str,
        headers: &RequestHeaders,
        ticket: u64,
        outbox: Arc<Outbox>,
        reply: Reply,
    ) {
        self.subs.incoming = Some(outbox);
        self.handle_text_with(host, text, headers, ticket, reply);
        self.subs.incoming = None;
    }

    /// Opens the push channel of a legacy transport (`GET /mcp` on HTTP,
    /// stdout on stdio): the updates of the resources subscribed on
    /// `channel` go to `outbox`. `Err` when too many streams are open.
    // The transports with a push channel are native only.
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub(crate) fn open_push_channel(
        &mut self,
        host: &mut dyn McpHost,
        channel: u64,
        ticket: u64,
        outbox: Arc<Outbox>,
    ) -> Result<(), String> {
        self.drop_closed_listeners();
        if channel == 0 {
            return Err("a push channel needs a transport channel".to_owned());
        }
        if self.subs.listeners.len() >= MAX_LISTENERS {
            return Err(format!("too many open streams (at most {MAX_LISTENERS})"));
        }
        self.config
            .audit
            .record(AuditKind::McpCall, "notification stream opened");
        let uris: Vec<String> = self
            .subs
            .legacy
            .iter()
            .filter(|(c, _)| *c == channel)
            .map(|(_, u)| u.clone())
            .collect();
        let seen = self.seed(host, None, &uris, &outbox);
        self.subs.listeners.push(Listener {
            subscription: None,
            uris: Vec::new(),
            channel,
            ticket,
            outbox,
            seen,
        });
        Ok(())
    }

    /// `true` while a stream is open: the host then tells the server about
    /// every frame it draws (and only those).
    pub fn has_listeners(&self) -> bool {
        !self.subs.listeners.is_empty()
    }

    /// `true` while a listener watches the accessibility tree.
    pub(super) fn watches_tree(&self) -> bool {
        self.watched().iter().any(|uri| uri == URI_TREE)
    }

    pub(super) fn set_request_channel(&mut self, channel: u64) {
        self.subs.channel = channel;
    }

    /// Push channel of the request being handled (0: none).
    pub(super) fn request_channel(&self) -> u64 {
        self.subs.channel
    }

    /// Open streams and the notifications waiting in them.
    pub(super) fn listener_stats(&self) -> (usize, usize) {
        (
            self.subs.listeners.len(),
            self.subs.listeners.iter().map(|l| l.outbox.len()).sum(),
        )
    }

    /// Every resource some open stream watches, once each.
    fn watched(&self) -> Vec<String> {
        let mut uris: Vec<String> = Vec::new();
        for listener in &self.subs.listeners {
            let own = listener.uris.iter();
            let legacy = self
                .subs
                .legacy
                .iter()
                .filter(|(c, _)| listener.subscription.is_none() && *c == listener.channel)
                .map(|(_, uri)| uri);
            for uri in own.chain(legacy) {
                if !uris.contains(uri) {
                    uris.push(uri.clone());
                }
            }
        }
        uris
    }

    fn available_uris(&self) -> Vec<String> {
        self.resources_list()
            .get("resources")
            .and_then(Json::as_array)
            .unwrap_or_default()
            .iter()
            .filter_map(|r| r.get("uri").and_then(Json::as_str).map(str::to_owned))
            .collect()
    }

    /// The content hash of `uri` now (`None`: nothing to compare yet, or the
    /// capture and the metrics, which change all the time).
    fn current_digest(&mut self, host: &mut dyn McpHost, uri: &str) -> Option<u64> {
        match uri {
            // The metrics carry the time they were read.
            URI_CAPTURE | super::URI_METRICS => None,
            URI_TREE => self.tree.as_ref().map(|t| digest(&tree_json(t).to_text())),
            _ => {
                let read = self.read_resource(host, uri).ok()?;
                let text = read
                    .get("contents")
                    .and_then(Json::as_array)
                    .and_then(|c| c.first())
                    .and_then(|c| c.get("text"))
                    .and_then(Json::as_str)
                    .map(digest);
                text
            }
        }
    }

    fn remember(&mut self, host: &mut dyn McpHost, uri: &str) -> Option<u64> {
        let d = self.current_digest(host, uri)?;
        self.subs.digests.insert(uri.to_owned(), d);
        Some(d)
    }

    /// What a new stream has seen of `uris`: the content the server
    /// last read. A resource that changed since (the client reconnects
    /// after its stream closed) is announced on `outbox` at once, after the
    /// first message, so no change is lost between two streams; this is
    /// how the 2026-07-28 version, which has no resume, still loses nothing.
    fn seed(
        &mut self,
        host: &mut dyn McpHost,
        subscription: Option<&Json>,
        uris: &[String],
        outbox: &Outbox,
    ) -> HashMap<String, u64> {
        let mut seen = HashMap::new();
        for uri in uris {
            let before = self.subs.digests.get(uri).copied();
            let Some(now) = self.remember(host, uri) else {
                continue;
            };
            if before.is_some_and(|b| b != now) {
                let _ = outbox.push(Some(uri), updated(subscription, uri));
            }
            seen.insert(uri.clone(), now);
        }
        seen
    }

    /// `subscriptions/listen` (2026-07-28).
    pub(super) fn listen(
        &mut self,
        host: &mut dyn McpHost,
        id: &Json,
        params: &Json,
        ticket: u64,
        reply: Reply,
    ) {
        let Some(outbox) = self.subs.incoming.take() else {
            reply(rpc_error(
                id,
                -32601,
                "subscriptions/listen needs a transport that keeps the answer open (HTTP or stdio)",
            ));
            return;
        };
        let notifications = params.get("notifications");
        let asked: Vec<String> = match notifications {
            None | Some(Json::Null) => Vec::new(),
            Some(Json::Object(_)) => {
                match notifications.and_then(|n| n.get("resourceSubscriptions")) {
                    None | Some(Json::Null) => Vec::new(),
                    Some(Json::Array(items)) => {
                        let mut uris = Vec::new();
                        for item in items {
                            let Some(uri) = item.as_str() else {
                                reply(rpc_error(
                                id,
                                -32602,
                                "notifications.resourceSubscriptions must be an array of strings",
                            ));
                                return;
                            };
                            uris.push(uri.to_owned());
                        }
                        uris
                    }
                    Some(_) => {
                        reply(rpc_error(
                            id,
                            -32602,
                            "notifications.resourceSubscriptions must be an array of strings",
                        ));
                        return;
                    }
                }
            }
            Some(_) => {
                reply(rpc_error(id, -32602, "notifications must be an object"));
                return;
            }
        };
        if let Err(refusal) = self.admit("subscriptions/listen") {
            reply(rpc_error(id, -32000, refusal.message()));
            return;
        }
        self.drop_closed_listeners();
        if self.subs.listeners.len() >= MAX_LISTENERS {
            reply(rpc_error(
                id,
                -32000,
                &format!("too many open streams (at most {MAX_LISTENERS})"),
            ));
            return;
        }
        // What the server agrees to: the resources it offers this session.
        // The lists of tools, prompts and resources never change during a
        // run, so their list-changed notifications are not agreed to.
        let available = self.available_uris();
        let mut agreed: Vec<String> = Vec::new();
        for uri in asked {
            if available.contains(&uri) && !agreed.contains(&uri) {
                agreed.push(uri);
            }
        }
        let seen = self.seed(host, Some(id), &agreed, &outbox);
        self.config.audit.record(
            AuditKind::McpCall,
            &format!("subscriptions/listen {}", agreed.join(" ")),
        );
        let mut granted = Vec::new();
        if !agreed.is_empty() {
            granted.push((
                "resourceSubscriptions",
                Json::Array(agreed.iter().map(|u| Json::str(u.clone())).collect()),
            ));
        }
        let ack = Json::object([
            ("jsonrpc", Json::str("2.0")),
            (
                "method",
                Json::str("notifications/subscriptions/acknowledged"),
            ),
            (
                "params",
                Json::object([
                    ("_meta", Json::object([(META_SUBSCRIPTION, id.clone())])),
                    ("notifications", Json::object(granted)),
                ]),
            ),
        ])
        .to_text();
        self.subs.listeners.push(Listener {
            subscription: Some(id.clone()),
            uris: agreed,
            channel: self.subs.channel,
            ticket,
            outbox,
            seen,
        });
        reply(ack);
    }

    /// `resources/subscribe` and `resources/unsubscribe` (2025-11-25 and
    /// 2025-06-18), on the push channel of the request's transport.
    pub(super) fn subscribe(
        &mut self,
        host: &mut dyn McpHost,
        id: &Json,
        params: &Json,
        on: bool,
        reply: Reply,
    ) {
        let Some(uri) = params.get("uri").and_then(Json::as_str) else {
            reply(rpc_error(id, -32602, "params.uri must be a string"));
            return;
        };
        let channel = self.subs.channel;
        if channel == 0 {
            reply(rpc_error(
                id,
                -32601,
                "this transport cannot push notifications: use HTTP (GET /mcp with Accept: text/event-stream) or stdio",
            ));
            return;
        }
        if on {
            if let Err(refusal) = self.admit(&format!("subscribe {uri}")) {
                reply(rpc_error(id, -32000, refusal.message()));
                return;
            }
            if !self.available_uris().iter().any(|u| u == uri) {
                reply(rpc_error(
                    id,
                    -32002,
                    &format!("unknown or unavailable resource {uri}"),
                ));
                return;
            }
            if !self
                .subs
                .legacy
                .iter()
                .any(|(c, u)| *c == channel && u == uri)
            {
                self.subs.legacy.push((channel, uri.to_owned()));
                if let Some(now) = self.remember(host, uri) {
                    for listener in &mut self.subs.listeners {
                        if listener.subscription.is_none() && listener.channel == channel {
                            listener.seen.insert(uri.to_owned(), now);
                        }
                    }
                }
            }
            self.config
                .audit
                .record(AuditKind::McpCall, &format!("resources/subscribe {uri}"));
        } else {
            self.subs
                .legacy
                .retain(|(c, u)| !(*c == channel && u == uri));
        }
        reply(rpc_result(id, Json::object::<&str>([])));
    }

    fn drop_closed_listeners(&mut self) {
        // The digests stay. A subscription outlives its
        // stream (the client reconnects, resumes with `Last-Event-ID`, or
        // listens again): what changed meanwhile is announced on the next
        // stream instead of only recorded.
        self.subs.listeners.retain(|l| !l.outbox.is_closed());
    }

    /// After a frame the app drew: one `notifications/resources/updated` per
    /// changed resource to every stream that watches it.
    pub(super) fn notify_listeners(&mut self, host: &mut dyn McpHost) {
        self.drop_closed_listeners();
        if self.subs.listeners.is_empty() {
            return;
        }
        for uri in self.watched() {
            // The capture changes with every drawn frame.
            let now = if uri == URI_CAPTURE {
                None
            } else {
                match self.current_digest(host, &uri) {
                    Some(now) => {
                        self.subs.digests.insert(uri.clone(), now);
                        Some(now)
                    }
                    None => continue,
                }
            };
            let legacy = &self.subs.legacy;
            for listener in &mut self.subs.listeners {
                let watches = match &listener.subscription {
                    Some(_) => listener.uris.contains(&uri),
                    None => legacy
                        .iter()
                        .any(|(c, u)| *c == listener.channel && *u == uri),
                };
                if !watches {
                    continue;
                }
                let fresh = match now {
                    None => true,
                    // A stream with no record of it starts here.
                    Some(now) => listener
                        .seen
                        .insert(uri.clone(), now)
                        .is_some_and(|before| before != now),
                };
                if fresh {
                    // A full queue closes its stream; it goes on the next pass.
                    let _ = listener
                        .outbox
                        .push(Some(&uri), updated(listener.subscription.as_ref(), &uri));
                }
            }
        }
        self.drop_closed_listeners();
    }

    /// The transport gave up on `ticket`, or the client cancelled the listen
    /// request `request_id`: those streams end, with nothing more sent.
    pub(super) fn cancel_listeners(&mut self, ticket: u64, request_id: Option<&Json>) -> usize {
        let before = self.subs.listeners.len();
        self.subs.listeners.retain(|l| {
            let by_ticket = ticket != 0 && l.ticket == ticket;
            let by_id = request_id.is_some() && l.subscription.as_ref() == request_id;
            if by_ticket || by_id {
                l.outbox.abandon();
                false
            } else {
                true
            }
        });
        before - self.subs.listeners.len()
    }

    /// End of the session: its streams end (every stream: `only` is
    /// `None`); a listen stream gets its result first (`resultType:
    /// "complete"`), as the specification asks of a server that closes a
    /// subscription. The other clients' streams and subscriptions
    /// stay.
    pub(super) fn end_listeners(&mut self, only: Option<u64>) -> bool {
        let mine = |channel: u64| only.is_none_or(|c| c == channel);
        let (ending, kept): (Vec<Listener>, Vec<Listener>) =
            std::mem::take(&mut self.subs.listeners)
                .into_iter()
                .partition(|l| mine(l.channel));
        self.subs.listeners = kept;
        let had = !ending.is_empty() || self.subs.legacy.iter().any(|(c, _)| mine(*c));
        for listener in ending {
            let last = listener.subscription.as_ref().map(|id| {
                rpc_result(
                    id,
                    Json::object([
                        ("resultType", Json::str("complete")),
                        ("_meta", Json::object([(META_SUBSCRIPTION, id.clone())])),
                    ]),
                )
            });
            listener.outbox.finish(last);
        }
        self.subs.legacy.retain(|(c, _)| !mine(*c));
        let watched = self.watched();
        let legacy = &self.subs.legacy;
        self.subs
            .digests
            .retain(|uri, _| watched.contains(uri) || legacy.iter().any(|(_, u)| u == uri));
        had
    }
}
