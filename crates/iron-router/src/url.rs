//! Incoming URLs, split into decoded path segments and query pairs.

use iron_platform::uri::Uri;

use crate::error::RouteError;

/// Most path segments a [`RouteUrl`] keeps; longer paths are refused.
pub const MAX_SEGMENTS: usize = 128;

/// A URL as the router reads it: decoded path segments and decoded query
/// pairs. The fragment is ignored.
///
/// * A relative reference (`/boards/7?page=2`) gives its path.
/// * `http`/`https` URLs give their path; the host is not part of the route.
/// * Any other scheme with a host (`app://boards/7`) reads the host as the
///   first segment, the usual shape of custom-scheme links. The host is
///   case-insensitive and read with ASCII letters in lowercase
///   (`app://Boards/7` too).
///
/// A trailing `/` is ignored (`/boards/` is `/boards`); other empty segments
/// are kept. A reference that starts with `//` and has no scheme
/// (`//login`) is an authority, not a path: [`RouteError::NotFound`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RouteUrl {
    segments: Vec<String>,
    query: Vec<(String, String)>,
    /// Whether the first segment is the host of a custom-scheme URL, which
    /// the matcher compares without case.
    host_first: bool,
}

impl RouteUrl {
    /// Parses `text` (see the type docs).
    pub fn parse(text: &str) -> Result<Self, RouteError> {
        let uri = Uri::parse(text).map_err(RouteError::InvalidUrl)?;
        let mut segments = Vec::new();
        let mut host_first = false;
        // `//login` is a network-path reference (an authority), not
        // the path `/login`: no route lives there.
        if uri.scheme().is_none() && uri.authority().is_some() {
            return Err(RouteError::NotFound);
        }
        let web = matches!(uri.scheme(), Some("http" | "https"));
        if let (Some(_), Some(host), false) = (uri.scheme(), uri.host(), web) {
            if !host.is_empty() {
                host_first = true;
                // A host is case-insensitive (RFC 3986, 3.2.2):
                // `app://Page/x` reads like `app://page/x`.
                let host = iron_platform::uri::percent_decode(host)
                    .unwrap_or_else(|_| host.to_owned())
                    .to_ascii_lowercase();
                segments.push(host);
            }
        }
        segments.extend(uri.path_segments());
        if segments.last().is_some_and(String::is_empty) {
            segments.pop();
        }
        if segments.len() > MAX_SEGMENTS {
            return Err(RouteError::TooManySegments);
        }
        Ok(Self {
            segments,
            query: uri.query_pairs(),
            host_first,
        })
    }

    /// Builds a URL from decoded parts (tests, hosts that already split).
    pub fn from_parts(segments: Vec<String>, query: Vec<(String, String)>) -> Self {
        Self {
            segments,
            query,
            host_first: false,
        }
    }

    /// Whether the first segment is the host of a custom-scheme URL (read
    /// in lowercase; static route text matches it without case).
    pub fn host_first(&self) -> bool {
        self.host_first
    }

    /// The decoded path segments.
    pub fn segments(&self) -> &[String] {
        &self.segments
    }

    /// The decoded query pairs, in URL order.
    pub fn query(&self) -> &[(String, String)] {
        &self.query
    }
}
