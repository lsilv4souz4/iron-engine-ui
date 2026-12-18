//! Errors of URL parsing, matching and route tables.

use std::fmt;

use iron_platform::uri::UriError;

use crate::params::ParamError;
use crate::pattern::RoutePatternError;

/// Why a route table could not be built.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum TableError {
    /// A pattern text is malformed.
    Pattern {
        /// The pattern as written.
        pattern: String,
        /// What is wrong with it.
        error: RoutePatternError,
    },
    /// Two patterns match the same URLs (same path shape).
    Conflict {
        /// The pattern added first.
        first: String,
        /// The pattern that conflicts with it.
        second: String,
    },
}

impl fmt::Display for TableError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pattern { pattern, error } => write!(f, "route {pattern:?}: {error}"),
            Self::Conflict { first, second } => {
                write!(f, "routes {first:?} and {second:?} match the same URLs")
            }
        }
    }
}

impl std::error::Error for TableError {}

/// Why a URL did not become a route.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum RouteError {
    /// The text is not a URL.
    InvalidUrl(UriError),
    /// More path segments than [`MAX_SEGMENTS`](crate::url::MAX_SEGMENTS).
    TooManySegments,
    /// No route matches the URL.
    NotFound,
    /// A route matches, but a parameter does not fit its field.
    Param {
        /// The parameter name.
        name: String,
        /// What is wrong with the value.
        error: ParamError,
    },
    /// The route table itself is invalid.
    Table(TableError),
}

impl fmt::Display for RouteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidUrl(error) => write!(f, "invalid URL: {error}"),
            Self::TooManySegments => f.write_str("URL has too many path segments"),
            Self::NotFound => f.write_str("no route matches the URL"),
            Self::Param { name, error } => write!(f, "parameter {name:?}: {error}"),
            Self::Table(error) => write!(f, "route table: {error}"),
        }
    }
}

impl std::error::Error for RouteError {}
