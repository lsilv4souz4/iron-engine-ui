#![forbid(unsafe_code)]
//! # iron-router
//!
//! Typed navigation for Iron Engine UI. The app declares its routes as an
//! enum; the URL is derived from the route. The router owns everything that
//! is route knowledge: URL patterns and the matcher, the navigation state,
//! guards and diffs. The core has no UI and no platform code; the UI binding
//! lives behind the `ui` feature, and platform services arrive through
//! contracts of the engine, never through `cfg` here.
//!
//! The examples `guide` (the core) and `guide_ui` (feature `ui`)
//! show typical use.
//!
//! ## Naming
//!
//! Value types configured after `new` take `with_*` builders
//! (`WebPages::with_policy`, `BrowserRouting::with_title`,
//! `RouterView::with_motion`), as the rest of the engine does. The
//! navigator has a builder type of its own, [`NavigatorBuilder`], whose
//! methods add to it by name (`guard`, `leave_guard`, `link_aliases`) and
//! end with `build`.
//!
//! **Depends on:** `iron-platform` (RFC 3986 URLs, percent-encoding and
//! form-encoded queries from `iron_platform::uri`); with the `ui` feature,
//! `iron-thread-store` (per-thread values) and
//! `iron-engine-ui` (widgets, graph signals, telemetry, saved state; the
//! `mcp` feature adds its MCP server hooks).
//!
//! ## URLs and patterns
//!
//! * [`Pattern`]: `/boards/:id`, `/docs/*rest`, `/search?:q&:page`.
//! * [`Matcher`]: static segments before `:param`, `*rest` last; two
//!   patterns that match the same URLs are a [`TableError::Conflict`].
//! * [`RouteUrl`]: an incoming URL as decoded segments and query pairs.
//! * [`RouteParam`]: typed parameters (`FromStr` types, `Option<T>`,
//!   `Vec<T>`), see [`from_str_param!`].
//!
//! ## State and history
//!
//! * [`Routable`]: what the router needs from a route (URL both ways, tab,
//!   modal, parent); implementable by hand.
//! * [`NavState`]: one stack per tab, the active tab, a modal layer, and a
//!   timeline with back, forward and a size limit; [`NavAction`] changes it.
//! * [`EntryId`]: entry identity, counted per state.
//! * [`NavState::save`] / [`NavState::restore`]: versioned text, routes as
//!   URLs; entries whose route is gone are dropped and counted.
//!
//! ## Navigator
//!
//! * [`Navigator`]: the state plus enter and leave guards
//!   ([`Decision::Allow`], `Redirect`, `Block`, `Pending` answered with
//!   [`Navigator::resolve`]), a redirect limit and a recheck when the
//!   context changes ([`Navigator::update_ctx`]).
//! * [`NavOutcome`] and [`NavDiff`]: what to mount, unmount, show and hide,
//!   with the [`NavCause`].
//! * [`Navigator::begin_back`], then [`Navigator::commit`] or
//!   [`Navigator::cancel`]: the two-step back gesture.
//! * [`Navigator::push_for`] and [`Navigator::pop_with`]: typed results.
//! * [`Navigator::open_url`]: deep links through [`Navigator::stack_for`].
//! * [`LinkAliases`]: other link shapes (old links, a custom
//!   scheme's own layout) rewritten to route URLs, declared once with
//!   [`NavigatorBuilder::link_aliases`]; [`Navigator::read_url`].
//! * [`NavHandle`]: `Send + Clone` command queue, run by
//!   [`Navigator::drain`] on the UI thread.
//! * [`NavEvent`]: ring buffer and listeners.
//!
//! ## Declaring routes
//!
//! * [`routes!`]: a declarative macro (no dependency) that writes the enum,
//!   its [`Routable`], `Display` and `FromStr`, from `#[route]`, `#[shell]`,
//!   `#[present]`, `#[nest]`, `#[web]` and `#[param(default = ...)]`.
//! * [`check`]: the `const fn` checks the macro runs while the app
//!   compiles (malformed pattern, parameter without field or field without
//!   parameter, conflicting routes).
//!
//! ## UI binding (feature `ui`)
//!
//! * `ui::Router`: the navigator shared on the UI thread; changes bump a
//!   graph signal, go to `observe` and the run telemetry, and wake the host.
//! * `ui::RouterView`: the widget that applies each [`NavDiff`] (mount,
//!   unmount, keep hidden screens alive, show), with stable ids, motion by
//!   cause and the system back.
//!
//! ## Browser history (feature `web`)
//!
//! * `web::WebUrls`: the route in the page address (path, base path, hash
//!   mode, page parameters kept apart).
//! * `web::BrowserSync`: one history entry per change with the entry id in
//!   `history.state`, `popstate` walking the timeline back to that entry,
//!   the first address as a deep link and the title per route, over the
//!   `BrowserHistory` contract of `iron-platform`. The `ui` feature turns
//!   it on (`ui::Router::with_browser_history`).
//!
//! ## Web pages
//!
//! * `#[web("/pattern")]` routes ([`Routable::web`]) show a page of the
//!   app's own site; [`WebPolicy`] says how they open (embedded, the
//!   browser, a new tab, the system browser), per route
//!   ([`Routable::web_policy`]) or per platform ([`WebPolicy::for_family`]).
//! * [`NavigatorBuilder::hand_off`]: routes that open outside the app pass
//!   the guards and answer [`NavOutcome::Handoff`] without entering a stack.
//! * Feature `webview`: `ui::WebPages` and `ui::Router::set_web_pages` do
//!   the rest (the embedded `Md3WebView`, back through the page's history,
//!   page links to app routes, the navigation saved before the browser
//!   leaves and restored when it comes back).

pub mod check;
pub mod error;
pub mod link;
mod macros;
pub mod matcher;
pub mod navigator;
pub mod params;
pub mod pattern;
pub mod route;
pub mod state;
#[cfg(feature = "ui")]
pub mod ui;
pub mod url;
#[cfg(feature = "web")]
pub mod web;

pub use error::{RouteError, TableError};
pub use link::LinkAliases;
pub use matcher::{Matcher, RouteMatch};
pub use navigator::{
    BackGesture, Decision, NavCause, NavCommand, NavDiff, NavEvent, NavEventKind, NavHandle,
    NavOutcome, Navigator, NavigatorBuilder, Subscription, Token, Transition, UnknownToken,
};
pub use params::{ParamError, ParamValues, Params, RouteParam};
pub use pattern::{Pattern, RoutePatternError, Segment};
pub use route::{NoTab, Routable, WebPolicy};
pub use state::{
    ActionError, Entry, EntryId, NavAction, NavState, RestoreError, Restored, Stack,
    DEFAULT_STACK_LIMIT,
};
pub use url::RouteUrl;
