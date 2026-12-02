//! The [`Routable`] trait: what the router needs to know about a route.

use std::fmt;

use crate::error::RouteError;
use crate::url::RouteUrl;

/// A route of the app, usually an enum with one variant per screen.
///
/// The URL is derived from the route: [`Routable::to_url`] writes it and
/// [`Routable::from_url`] reads it back, and the two must round-trip. The
/// `routes!` macro writes the whole implementation; it can also be
/// written by hand with a [`Matcher`](crate::Matcher) and
/// [`Pattern::format`](crate::Pattern::format).
pub trait Routable: Clone + PartialEq + fmt::Debug + 'static {
    /// The tabs of the app shell. Apps without tabs use [`NoTab`].
    type Tab: Copy + Eq + fmt::Debug + 'static;

    /// Reads a route from a parsed URL.
    fn from_url(url: &RouteUrl) -> Result<Self, RouteError>;

    /// The URL of this route: path and query, starting with `/`, without
    /// line breaks.
    fn to_url(&self) -> String;

    /// The tab whose stack shows this route, if it belongs to one.
    fn shell(&self) -> Option<Self::Tab> {
        None
    }

    /// Whether this route opens in the modal layer instead of a stack.
    fn present(&self) -> bool {
        false
    }

    /// The route this one is nested under in its stack. A deep link to a
    /// route builds the stack by following `nest` up to a route without one
    /// (see `Navigator::stack_for`).
    fn nest(&self) -> Option<Self> {
        None
    }

    /// Whether the route shows a web page of the app's own site (
    /// `#[web("/pattern")]`). How it opens is a [`WebPolicy`]: the route's
    /// own ([`Routable::web_policy`]) or the router's, per platform.
    fn web(&self) -> bool {
        false
    }

    /// The policy this web route always opens with, over the router's
    /// (`#[web("/pattern", NewTab)]`); `None` follows the router.
    fn web_policy(&self) -> Option<WebPolicy> {
        None
    }

    /// The first route of `tab`, used when the app switches to a tab that
    /// has no stack yet.
    fn tab_root(tab: Self::Tab) -> Option<Self> {
        let _ = tab;
        None
    }

    /// Parses a URL text and reads the route.
    fn parse_url(text: &str) -> Result<Self, RouteError> {
        Self::from_url(&RouteUrl::parse(text)?)
    }
}

/// How a web page route opens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WebPolicy {
    /// An entry on the stack, the page shown in a web view inside the shell
    /// (desktop and mobile with a web view).
    Embedded,
    /// The router saves the navigation and the browser leaves for the page;
    /// its Back brings the app back (the web).
    BrowserNavigate,
    /// A new browser tab; the app stays where it is.
    NewTab,
    /// The system browser (the platform's URL opener).
    ExternalBrowser,
}

impl WebPolicy {
    /// The usual policy of a platform family: the page leaves for the
    /// browser on the web, is embedded where the platform has a web view,
    /// and opens in the system browser otherwise.
    pub fn for_family(family: iron_platform::OsFamily, has_web_view: bool) -> Self {
        use iron_platform::OsFamily;
        match family {
            OsFamily::Web => Self::BrowserNavigate,
            OsFamily::Other => Self::ExternalBrowser,
            _ if has_web_view => Self::Embedded,
            _ => Self::ExternalBrowser,
        }
    }
}

/// The tab type of an app without tabs: it has no value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NoTab {}
