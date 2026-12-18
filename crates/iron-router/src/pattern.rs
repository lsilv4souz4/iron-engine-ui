//! Route patterns: `/boards/:id`, `/docs/*rest`, `/boards?:search&:page`.
//!
//! A pattern is a path of `/`-separated segments followed by an optional
//! query part. A path segment is
//!
//! * static text (`boards`), compared with the decoded URL segment;
//! * `:name`, one non-empty segment;
//! * `*name`, the rest of the path (zero or more segments), last only.
//!
//! The query part lists the names read from the query string:
//! `?:search&:page`. Names are ASCII identifiers (`[A-Za-z_][A-Za-z0-9_]*`)
//! and appear once per pattern.

use std::fmt;

use iron_platform::uri::{form_encode, percent_encode, EncodeSet};

/// One path segment of a [`Pattern`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// Text that must be equal to the decoded URL segment.
    Static(String),
    /// `:name`: one non-empty segment.
    Param(String),
    /// `*name`: every remaining segment, possibly none. Always last.
    Rest(String),
}

/// Why a pattern text is not a valid pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RoutePatternError {
    /// The pattern does not start with `/`.
    MissingLeadingSlash,
    /// `//`, or a `/` at the end of a pattern other than `/`.
    EmptySegment,
    /// A `:` or `*` without a name, or a name that is not an identifier.
    InvalidName(String),
    /// A `*rest` segment that is not the last one.
    RestNotLast,
    /// The same name twice in one pattern.
    DuplicateName(String),
    /// A query piece that is not `:name`.
    InvalidQuery(String),
}

impl fmt::Display for RoutePatternError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingLeadingSlash => f.write_str("route pattern must start with '/'"),
            Self::EmptySegment => f.write_str("route pattern has an empty segment"),
            Self::InvalidName(name) => write!(f, "invalid parameter name {name:?}"),
            Self::RestNotLast => f.write_str("'*rest' must be the last segment"),
            Self::DuplicateName(name) => write!(f, "parameter {name:?} appears twice"),
            Self::InvalidQuery(piece) if piece.is_empty() => f.write_str(
                "empty query part: a path parameter cannot be optional ('/a/:id?'); \
                 declare two routes, or read the value from the query ('/a?:id')",
            ),
            Self::InvalidQuery(piece) => write!(f, "query piece {piece:?} is not ':name'"),
        }
    }
}

impl std::error::Error for RoutePatternError {}

/// A parsed route pattern.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pattern {
    text: String,
    segments: Vec<Segment>,
    query: Vec<String>,
}

/// Writes `/`-less `text` as one encoded path segment. `.` and `..` would
/// be resolved by browsers and servers as dot segments, so they are written
/// as `%2E` and `%2E%2E`; reading decodes them back to the same value.
fn push_segment(out: &mut String, text: &str) {
    match text {
        "." => out.push_str("%2E"),
        ".." => out.push_str("%2E%2E"),
        _ => out.push_str(&percent_encode(text, EncodeSet::Segment)),
    }
}

/// Whether `name` is `[A-Za-z_][A-Za-z0-9_]*`.
pub(crate) fn is_identifier(name: &str) -> bool {
    let mut chars = name.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

impl Pattern {
    /// Parses a pattern text.
    pub fn parse(text: &str) -> Result<Self, RoutePatternError> {
        let (path, query) = match text.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (text, None),
        };
        let body = path
            .strip_prefix('/')
            .ok_or(RoutePatternError::MissingLeadingSlash)?;
        let mut segments = Vec::new();
        let mut names: Vec<String> = Vec::new();
        let mut add_name = |name: &str| -> Result<String, RoutePatternError> {
            if !is_identifier(name) {
                return Err(RoutePatternError::InvalidName(name.to_owned()));
            }
            if names.iter().any(|known| known == name) {
                return Err(RoutePatternError::DuplicateName(name.to_owned()));
            }
            names.push(name.to_owned());
            Ok(name.to_owned())
        };
        if !body.is_empty() {
            for piece in body.split('/') {
                if matches!(segments.last(), Some(Segment::Rest(_))) {
                    return Err(RoutePatternError::RestNotLast);
                }
                let segment = if piece.is_empty() {
                    return Err(RoutePatternError::EmptySegment);
                } else if let Some(name) = piece.strip_prefix(':') {
                    Segment::Param(add_name(name)?)
                } else if let Some(name) = piece.strip_prefix('*') {
                    Segment::Rest(add_name(name)?)
                } else {
                    Segment::Static(piece.to_owned())
                };
                segments.push(segment);
            }
        }
        let mut query_names = Vec::new();
        if let Some(query) = query {
            for piece in query.split('&') {
                let name = piece
                    .strip_prefix(':')
                    .ok_or_else(|| RoutePatternError::InvalidQuery(piece.to_owned()))?;
                query_names.push(add_name(name)?);
            }
        }
        Ok(Self {
            text: text.to_owned(),
            segments,
            query: query_names,
        })
    }

    /// The pattern as written.
    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// The path segments.
    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// The names read from the query string, in pattern order.
    pub fn query_names(&self) -> &[String] {
        &self.query
    }

    /// Every parameter name: path parameters, the rest, then the query.
    pub fn names(&self) -> impl Iterator<Item = &str> + '_ {
        self.segments
            .iter()
            .filter_map(|segment| match segment {
                Segment::Param(name) | Segment::Rest(name) => Some(name.as_str()),
                Segment::Static(_) => None,
            })
            .chain(self.query.iter().map(String::as_str))
    }

    /// Whether `name` is a `*rest` parameter of this pattern.
    pub fn is_rest(&self, name: &str) -> bool {
        self.segments
            .iter()
            .any(|segment| matches!(segment, Segment::Rest(rest) if rest == name))
    }

    /// Writes a URL (path and query) for this pattern. `values(name, out)`
    /// pushes the decoded values of each parameter:
    ///
    /// * `:name` uses the first value (an empty segment when there is none;
    ///   such a URL does not match again, path parameters are non-empty);
    /// * `*name` writes one segment per value;
    /// * a query name writes one `name=value` pair per value, none when
    ///   there is no value.
    ///
    /// Values are percent-encoded per component, so `/`, `?`, `#`, spaces
    /// and non-ASCII text survive the round trip.
    pub fn format(&self, values: &mut dyn FnMut(&str, &mut Vec<String>)) -> String {
        let mut out = String::new();
        let mut scratch = Vec::new();
        for segment in &self.segments {
            match segment {
                Segment::Static(text) => {
                    out.push('/');
                    push_segment(&mut out, text);
                }
                Segment::Param(name) => {
                    scratch.clear();
                    values(name, &mut scratch);
                    out.push('/');
                    if let Some(first) = scratch.first() {
                        push_segment(&mut out, first);
                    }
                }
                Segment::Rest(name) => {
                    scratch.clear();
                    values(name, &mut scratch);
                    for value in &scratch {
                        out.push('/');
                        push_segment(&mut out, value);
                    }
                }
            }
        }
        if out.is_empty() {
            out.push('/');
        } else if out.ends_with('/') {
            // Reading drops one trailing `/`, so a last empty
            // segment (`*rest` with `""` in it) needs one more to survive
            // the round trip: `/docs//` reads back as `[""]`.
            out.push('/');
        }
        let mut pairs: Vec<(&str, String)> = Vec::new();
        for name in &self.query {
            scratch.clear();
            values(name, &mut scratch);
            pairs.extend(scratch.drain(..).map(|value| (name.as_str(), value)));
        }
        if !pairs.is_empty() {
            out.push('?');
            out.push_str(&form_encode(
                pairs.iter().map(|(name, value)| (*name, value.as_str())),
            ));
        }
        out
    }
}

impl fmt::Display for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}
