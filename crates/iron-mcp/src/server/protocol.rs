//! Protocol versions and per-request negotiation.
//!
//! Two eras are served on one endpoint:
//!
//! * **Modern** (`2026-07-28`): no session and no `initialize`. Every request
//!   carries its version and capabilities in `params._meta`, and on HTTP the
//!   `MCP-Protocol-Version`, `Mcp-Method` and `Mcp-Name` headers, which must
//!   match the body. Results carry `resultType`.
//! * **Legacy** (`2025-11-25`, `2025-06-18`): the `initialize` handshake. On
//!   HTTP the version comes from the `MCP-Protocol-Version` header, and a
//!   request without it is a legacy request (an `initialize` has none yet).
//!
//! The same [`negotiate`] decides for stdio (the version is the `_meta` one)
//! and for HTTP (the transport calls it before the UI thread is involved, to
//! pick the HTTP status; the server calls it again, so a transport cannot
//! forget a check).

use super::{Json, PROTOCOL_VERSIONS};

/// The version without sessions.
pub const MODERN_VERSION: &str = "2026-07-28";
/// The newest version that opens with `initialize`.
pub const LEGACY_LATEST: &str = "2025-11-25";

const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";
const META_CAPABILITIES: &str = "io.modelcontextprotocol/clientCapabilities";
/// Key of the server's identity in a modern result's `_meta`.
pub(super) const META_SERVER_INFO: &str = "io.modelcontextprotocol/serverInfo";

/// Which protocol family a request speaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Era {
    /// `initialize` handshake (`2025-11-25` and `2025-06-18`).
    Legacy,
    /// Per-request metadata, no session (`2026-07-28`).
    Modern,
}

/// What the transport saw around the JSON-RPC body.
#[derive(Clone, Debug, Default)]
pub struct RequestHeaders {
    /// `MCP-Protocol-Version` header, when sent.
    pub protocol_version: Option<String>,
    /// `Mcp-Method` header, when sent.
    pub method: Option<String>,
    /// `Mcp-Name` header, when sent (may be the Base64 sentinel form).
    pub name: Option<String>,
    /// The request came over HTTP (the headers are then mandatory in the
    /// modern era).
    pub http: bool,
    /// The push channel of the transport that carried the request
    /// (0: the transport cannot push, as the web host). `resources/subscribe`
    /// sends its updates on it.
    pub channel: u64,
}

/// A request refused before it runs: the HTTP status the transport uses and
/// the JSON-RPC error.
#[derive(Debug)]
pub struct Rejection {
    /// HTTP status (stdio and the web host ignore it).
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub http_status: u16,
    /// JSON-RPC error code.
    pub code: i64,
    /// Error message.
    pub message: String,
    /// Optional `data` of the error.
    pub data: Option<Json>,
}

impl Rejection {
    fn new(http_status: u16, code: i64, message: impl Into<String>) -> Self {
        Self {
            http_status,
            code,
            message: message.into(),
            data: None,
        }
    }

    /// The JSON-RPC error response for a request with this `id`.
    pub fn reply(&self, id: &Json) -> String {
        let mut error = vec![
            ("code", Json::Number(self.code as f64)),
            ("message", Json::str(self.message.clone())),
        ];
        if let Some(data) = &self.data {
            error.push(("data", data.clone()));
        }
        Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", id.clone()),
            ("error", Json::object(error)),
        ])
        .to_text()
    }
}

fn supported_list() -> Json {
    Json::Array(PROTOCOL_VERSIONS.iter().map(|v| Json::str(*v)).collect())
}

fn unsupported(requested: &str) -> Rejection {
    let mut rejection = Rejection::new(400, -32022, "Unsupported protocol version");
    rejection.data = Some(Json::object([
        ("supported", supported_list()),
        ("requested", Json::str(requested)),
    ]));
    rejection
}

fn header_mismatch(message: impl Into<String>) -> Rejection {
    Rejection::new(400, -32020, format!("Header mismatch: {}", message.into()))
}

fn invalid_params(message: impl Into<String>) -> Rejection {
    Rejection::new(400, -32602, message)
}

/// The methods each era answers (notifications are not listed).
pub fn method_known(era: Era, method: &str) -> bool {
    const SHARED: [&str; 6] = [
        "tools/list",
        "tools/call",
        "resources/list",
        "resources/read",
        "prompts/list",
        "prompts/get",
    ];
    if SHARED.contains(&method) {
        return true;
    }
    // 2026-07-28 replaced `resources/subscribe` (and the GET
    // stream) with `subscriptions/listen`.
    match era {
        Era::Modern => matches!(method, "server/discover" | "subscriptions/listen"),
        Era::Legacy => matches!(
            method,
            "initialize" | "ping" | "resources/subscribe" | "resources/unsubscribe"
        ),
    }
}

/// A request for a method the era does not have: HTTP 404 with -32601, as the
/// modern transport requires (legacy keeps the plain JSON-RPC answer).
#[cfg(not(target_arch = "wasm32"))]
pub fn unknown_method(era: Era, request: &Json) -> Option<Rejection> {
    if era != Era::Modern || request.get("id").is_none() {
        return None;
    }
    let method = request.get("method").and_then(Json::as_str)?;
    if method_known(era, method) {
        return None;
    }
    Some(Rejection::new(404, -32601, unknown_method_text(method)))
}

/// The -32601 message; an `initialize` also learns the versions spoken.
pub(super) fn unknown_method_text(method: &str) -> String {
    if method == "initialize" {
        format!(
            "method not found: initialize. This server speaks {}: send MCP-Protocol-Version and _meta on each request (no initialize), or omit the header to use the initialize handshake of {LEGACY_LATEST}",
            PROTOCOL_VERSIONS.join(", ")
        )
    } else {
        format!("method not found: {method}")
    }
}

/// The era of `request`, or why it is refused. Checks, in order: the version
/// is one this server speaks (400 -32022 with `data.supported`), and for the
/// modern era the `_meta` fields and, on HTTP, the headers against the body
/// (400 -32602 and -32020).
pub fn negotiate(headers: &RequestHeaders, request: &Json) -> Result<Era, Rejection> {
    let is_request = request.get("id").is_some();
    let params = request.get("params");
    let meta = params.and_then(|p| p.get("_meta"));
    let meta_version = meta.and_then(|m| m.get(META_VERSION));
    let header = headers.protocol_version.as_deref().map(str::trim);
    let version = match (header, meta_version) {
        (Some(h), _) => Some(h),
        (None, Some(Json::String(v))) => Some(v.as_str()),
        (None, Some(_)) => {
            return Err(invalid_params(format!(
                "_meta[\"{META_VERSION}\"] must be a string"
            )))
        }
        (None, None) => None,
    };
    let Some(version) = version else {
        return Ok(Era::Legacy);
    };
    if !PROTOCOL_VERSIONS.contains(&version) {
        return Err(unsupported(version));
    }
    if version != MODERN_VERSION {
        return Ok(Era::Legacy);
    }
    // Notifications: the header rules of this revision are undefined.
    if !is_request {
        return Ok(Era::Modern);
    }
    if headers.http {
        if header.is_none() {
            return Err(header_mismatch(
                "the MCP-Protocol-Version header is required",
            ));
        }
        match meta_version {
            None => {
                return Err(invalid_params(format!(
                    "params._meta[\"{META_VERSION}\"] is required"
                )))
            }
            Some(v) if v.as_str() != Some(version) => {
                return Err(header_mismatch(format!(
                    "MCP-Protocol-Version {version} does not match _meta {}",
                    v.to_text()
                )))
            }
            Some(_) => {}
        }
    }
    if !matches!(
        meta.and_then(|m| m.get(META_CAPABILITIES)),
        Some(Json::Object(_))
    ) {
        return Err(invalid_params(format!(
            "params._meta[\"{META_CAPABILITIES}\"] is required (an object)"
        )));
    }
    if headers.http {
        let method = request
            .get("method")
            .and_then(Json::as_str)
            .unwrap_or_default();
        match headers.method.as_deref() {
            None => return Err(header_mismatch("the Mcp-Method header is required")),
            Some(m) if m.trim() != method => {
                return Err(header_mismatch(format!(
                    "Mcp-Method {m:?} does not match the body method {method:?}"
                )))
            }
            Some(_) => {}
        }
        let source = match method {
            "tools/call" | "prompts/get" => Some("name"),
            "resources/read" => Some("uri"),
            _ => None,
        };
        if let Some(field) = source {
            let Some(header_name) = headers.name.as_deref() else {
                return Err(header_mismatch("the Mcp-Name header is required"));
            };
            let body = params.and_then(|p| p.get(field)).and_then(Json::as_str);
            if let Some(body) = body {
                if decode_name(header_name.trim()).as_deref() != Some(body) {
                    return Err(header_mismatch(format!(
                        "Mcp-Name does not match params.{field}"
                    )));
                }
            }
        }
    }
    Ok(Era::Modern)
}

/// `Mcp-Name` value: plain, or the `=?base64?...?=` sentinel form.
fn decode_name(value: &str) -> Option<String> {
    match value
        .strip_prefix("=?base64?")
        .and_then(|v| v.strip_suffix("?="))
    {
        Some(encoded) => {
            iron_runtime::common::base64::decode(encoded).and_then(|b| String::from_utf8(b).ok())
        }
        None => Some(value.to_owned()),
    }
}

/// The result of a modern request: `resultType`, the server identity, and the
/// caching hints the listed operations must carry (nothing is cached: the
/// answer follows the live app).
pub(super) fn decorate_modern(text: &str, method: &str, server_info: &Json) -> String {
    let Ok(Json::Object(mut reply)) = Json::parse(text) else {
        return text.to_owned();
    };
    let Some(Json::Object(result)) = reply.get_mut("result") else {
        return text.to_owned();
    };
    result.insert("resultType".to_owned(), Json::str("complete"));
    let meta = result
        .entry("_meta".to_owned())
        .or_insert_with(|| Json::object::<&str>([]));
    if let Json::Object(meta) = meta {
        meta.insert(META_SERVER_INFO.to_owned(), server_info.clone());
    }
    if matches!(
        method,
        "server/discover" | "tools/list" | "prompts/list" | "resources/list" | "resources/read"
    ) {
        result.insert("ttlMs".to_owned(), Json::Number(0.0));
        result.insert("cacheScope".to_owned(), Json::str("private"));
    }
    Json::Object(reply).to_text()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rejection of a request that must be refused (code 0: it was not).
    fn refused(outcome: Result<Era, Rejection>) -> Rejection {
        outcome.err().unwrap_or(Rejection {
            http_status: 0,
            code: 0,
            message: "accepted".to_owned(),
            data: None,
        })
    }

    fn modern_request(method: &str, extra_meta: bool) -> Json {
        let mut meta = vec![(META_VERSION, Json::str(MODERN_VERSION))];
        if extra_meta {
            meta.push((META_CAPABILITIES, Json::object::<&str>([])));
        }
        Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::Number(1.0)),
            ("method", Json::str(method)),
            ("params", Json::object([("_meta", Json::object(meta))])),
        ])
    }

    #[test]
    fn a_request_without_any_version_is_legacy() {
        let plain = Json::object([
            ("jsonrpc", Json::str("2.0")),
            ("id", Json::Number(1.0)),
            ("method", Json::str("ping")),
        ]);
        assert_eq!(
            negotiate(&RequestHeaders::default(), &plain).ok(),
            Some(Era::Legacy)
        );
    }

    #[test]
    fn an_unsupported_header_version_lists_what_is_supported() {
        let headers = RequestHeaders {
            protocol_version: Some("1900-01-01".into()),
            http: true,
            ..Default::default()
        };
        let rejection = refused(negotiate(&headers, &modern_request("tools/list", true)));
        assert_eq!((rejection.http_status, rejection.code), (400, -32022));
        let data = rejection.data.unwrap_or(Json::Null);
        assert_eq!(
            data.get("requested").and_then(Json::as_str),
            Some("1900-01-01")
        );
        assert!(data.get("supported").is_some());
    }

    #[test]
    fn the_modern_request_needs_capabilities_and_matching_headers() {
        let headers = RequestHeaders {
            protocol_version: Some(MODERN_VERSION.into()),
            method: Some("tools/list".into()),
            http: true,
            ..Default::default()
        };
        assert_eq!(
            negotiate(&headers, &modern_request("tools/list", true)).ok(),
            Some(Era::Modern)
        );
        let missing = refused(negotiate(&headers, &modern_request("tools/list", false)));
        assert_eq!((missing.http_status, missing.code), (400, -32602));
        let wrong = RequestHeaders {
            method: Some("tools/call".into()),
            ..headers
        };
        let mismatch = refused(negotiate(&wrong, &modern_request("tools/list", true)));
        assert_eq!(mismatch.code, -32020);
    }

    #[test]
    fn mcp_name_may_travel_as_base64() {
        assert_eq!(decode_name("click").as_deref(), Some("click"));
        assert_eq!(decode_name("=?base64?Y2xpY2s=?=").as_deref(), Some("click"));
    }
}
