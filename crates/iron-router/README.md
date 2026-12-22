# iron-router

Typed navigation for Iron Engine UI. The app declares its routes as an enum and the URL is derived from the route. The router is the place for route knowledge: URL patterns and matching, navigation state per tab, guards and navigation diffs. The core has no UI and no platform code.

**Depends on:** `iron-platform` (RFC 3986 URLs, percent-encoding and form-encoded queries from `iron_platform::uri`); with the `ui` feature, `iron-thread-store` (per-thread values) and `iron-engine-ui` (widgets, graph signals, telemetry, saved state; `mcp` adds its MCP hooks).

No third-party crate is used. `#![forbid(unsafe_code)]`.

**Guide:** runnable examples `guide` (`cargo run -p iron-router --example guide`) and `guide_ui` (`--features ui`).

**Size budget:** `tools/check-router-size.sh` (run by CI) fails when the core goes over 32 KiB with gzip, or the `web` part over 8 KiB with gzip, in a `release-wasm` build.

## Contents

| Area | Names |
|---|---|
| URLs and matcher | `Pattern`, `Segment`, `RoutePatternError`, `Matcher`, `RouteMatch`, `RouteUrl`, `Params`, `ParamValues`, `RouteParam`, `ParamError`, `from_str_param!`, `RouteError`, `TableError` |
| State and history | `Routable`, `NoTab`, `NavState`, `NavAction`, `ActionError`, `Stack`, `Entry`, `EntryId`, `Restored`, `RestoreError` |
| Navigator | `Navigator`, `NavigatorBuilder`, `Transition`, `Decision`, `Token`, `UnknownToken`, `NavOutcome`, `NavDiff`, `NavCause`, `BackGesture`, `NavHandle`, `NavCommand`, `NavEvent`, `NavEventKind`, `Subscription` |
| Declaring routes | `routes!`, `check` (`validate_pattern`, `same_shape`, `conflicts`, `check_route` and the error codes) |
| Desktop | `LinkAliases`, `NavigatorBuilder::link_aliases`, `Navigator::read_url`, `NavState::timeline_limit`; `ui::Router::{with_windows, open_window, windows, save_state_only}`, `ui::RouteWindow`, `ui::WindowError` |
| Web | `web::{WebUrls, BrowserRouting, BrowserSync, TitleFn}`, `NavState::{timeline_back, timeline_forward}`; `ui::Router::{with_browser_history, attach_browser_history, has_browser_history, href, open_in_new_tab}` |
| Web pages | `WebPolicy`, `Routable::web_policy`, `#[web("/p", Policy)]`, `NavigatorBuilder::hand_off`, `Navigator::set_hand_off`, `NavOutcome::Handoff`; `web::BrowserSync::{mark_leaving, arrived_leaving}`; `ui::{WebPages, EmbeddedPage, PageRequest, PageLinks, platform_web_policy, WEB_PAGES_STATE_KEY, WEB_PAGES_STATE_VERSION}`, `ui::Router::{set_web_pages, with_web_pages, web_page, page_back, page_can_go_back, page_forward}` |

## Declaring routes

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tab { Cameras, Plates }

iron_router::routes! {
    #[tabs(Tab)]
    pub enum Route {
        #[route("/login")] Login,
        #[shell(Tab::Cameras)] #[route("/cameras")] Cameras,
        #[shell(Tab::Cameras)] #[nest(Route::Cameras)] #[route("/cameras/:id")]
        Camera { id: u32 },
        #[shell(Tab::Plates)] #[route("/plates?:search&:page")]
        Plates { search: Option<String>, #[param(default = 1)] page: u32 },
        #[present] #[route("/plates/filter")] Filter,
        #[web("/help/*path")] Help { path: String },
        #[route("/*rest")] NotFound { rest: Vec<String> },
    }
}
```

`routes!` is a declarative macro, without dependencies. It writes the enum (deriving `Debug`, `Clone`, `PartialEq`), `Routable`, `Display` (the URL) and `FromStr` (from a URL). These do not compile, each with a message that names the variant:

- a malformed pattern;
- a pattern parameter without a field, or a field without a parameter;
- two routes that match the same URLs;
- an unknown attribute.

The checks are `const fn`s in `iron_router::check`. `Routable` can also be written by hand (see `tests/common/mod.rs`).

## Patterns

| Pattern | Matches |
|---|---|
| `/boards` | exactly `/boards` (a trailing `/` is ignored) |
| `/boards/:id` | one non-empty segment, decoded (`%2F` stays inside the value) |
| `/docs/*path` | every remaining segment, possibly none; last segment only |
| `/search?:q&:page` | the path `/search`; `q` and `page` are read from the query |

Static segments win over `:param`, and `*rest` comes last; a failed branch backtracks. Two patterns with the same path shape match the same URLs and are refused when the table is built. The query part never decides between routes.

For `app://boards/7` (a custom scheme with a host) the host is the first segment, read with ASCII letters in lowercase (hosts are case-insensitive); for `http`/`https` only the path counts.

`LinkAliases` keeps other link shapes working, declared once on the builder: `.link_aliases(LinkAliases::new().alias("/page/:id", "/:id")?)` opens `app://page/menus?tab=code` as `/menus?tab=code`. Routes win: an alias applies only to a URL no route reads, and the link's query goes along.

## State

`NavState<R>` keeps one stack per tab, the active tab and a modal layer above every stack. `NavAction` is `Push`, `Pop`, `PopToRoot`, `Replace`, `SwitchTab`, `Present`, `Dismiss` or `Reset`. Every change is recorded in a timeline (`history_back`, `history_forward`, limit 100 by default). Entries get an `EntryId` from a counter of the state, so two entries of the same route differ.

`save` writes a versioned text with routes as URLs; `restore` drops the entries whose URL no longer matches a route and counts them.

## Navigator

`Navigator<R, Ctx>` wraps the state with the app context:

- Enter guards (`guard`) and leave guards (`leave_guard`) are pure functions of the `Transition` and the context. They answer `Decision::Allow`, `Redirect(route)`, `Block` or `Pending(token)`; a pending transition waits for `resolve(token, decision)`. Chained redirects stop at a limit (8 by default). `update_ctx` checks the top route again: a redirect resets the stacks, a block closes the top. Leave guards run on every path that removes the top: `back`, `pop`, `dismiss`, `pop_with`, the back gesture, and the timeline (`history_back`/`history_forward`, which also run the enter guards of the entry they show).
- Every change returns a `NavOutcome`: `Changed(NavDiff)` with `cause`, `created`, `removed`, `shown` and `hidden`, or `Unchanged`, `Refused`, `Pending`, `Blocked`, `Rebuild` (restore), `Handoff` (a web page that opens outside the app) and `ExitApp` (back at the root).
- `begin_back` previews a back gesture without changing anything; `commit` or `cancel` ends it.
- `push_for(route, on_result)` and `pop_with(value)` return a typed value to the opener.
- `open_url` parses a link (with the link aliases, `read_url`), builds its stack with `stack_for` (the `nest` chain by default, or the app's own function) and goes through the guards.
- `NavHandle` (`Send + Clone`) queues commands from other threads; the UI thread runs them with `drain`, woken by the builder's `waker`.
- `NavEvent`s are kept in a ring buffer (64 by default) and sent to `subscribe` listeners.

## UI binding (feature `ui`)

- `ui::Router<R, Ctx>` shares the navigator on the UI thread (clones share it). Every change bumps a graph signal (a `Watch` or effect that read `current()` runs again), goes to `observe` (`router.*` instants) and, with `with_telemetry`, to the run telemetry as the path of the URL. `save_state(key, version)` keeps the navigation text with the engine's saved-state registry; `save_state_only` saves without restoring, for a launch that named its own destination. `mcp_hooks(pages)` (feature `mcp`) gives the MCP server the current URL, `open_url`, and the whole navigation as part of the app's state: `lifecycle` `save_state` keeps it under `@navigation`, `diff_state` shows a navigation as a change and `restore_state` goes back to it (the screens, what they held and the history).
- `ui::RouterView<R, Ctx>` is a widget built with `RouterView::new(router, |route| screen)`. It applies each `NavDiff`: created entries are mounted (inside `keyed` with the `EntryId`, so an entry the timeline brings back has the same widget ids), removed ones dropped, hidden ones kept alive off the tree (`with_hidden_limit(n)` caps them), shown ones put in the tree, and updated ones handed to `with_update`. With `with_motion(true)`, a screen that appears enters by cause: push from the end edge, pop and back from the start edge (mirrored right to left), tab switch and reset fade; reduced motion moves only the opacity.
- `ui::entry_scroll(name)`, called while a screen is built, gives the scroll state of that entry (`Scroll::with_state`). The view keeps it while Back or Forward can still show the entry, so a screen built a second time (Forward after Back, or a hidden screen dropped for the budget) opens where the user left it; two entries of the same route do not share it.
- The system back runs after the modals inside the screens: `predictive_back(Some(_))` starts `begin_back`, `None` cancels, `dismiss_active_modal` commits (or runs `back`; `false` at the root, so the platform leaves the app). Alt+Left and Alt+Right walk the timeline, and so do the browser Back and Forward keys (`KeyCode::BrowserBack`/`BrowserForward`), which the desktop host also sends for the side mouse buttons.
- `with_windows(build)` and `open_window(route, RouteWindow::new(title, w, h), |router| root)` open a route in a window of its own (`MainContext::open_window`), with its own navigator and history; the windows share the guard context, so `update_ctx` in one runs the guards of all.
- `with_browser_history(BrowserRouting::new(WebUrls::path()).with_title(|r| …))` joins the browser's session history (the `BrowserHistory` contract of `iron-platform`, picked by `iron-platform-detect`; nothing happens off the web): every change is an entry with the entry id in `history.state`, the browser's Back and Forward bring that entry back through the guards, the app's own back moves the browser, the first address is a deep link (a reload keeps the place) and the page title follows the route. `href(&route)` and `open_in_new_tab(&route)` give links their real address.
- `set_web_pages(WebPages::new(|route| page_url))` (feature `webview`) opens the `#[web]` routes by a `WebPolicy`, the route's own or the platform's (`platform_web_policy`: the browser on the web, embedded where the build has a web view, else the system browser). The guards run first in every policy. `Embedded`: the entry's screen is an `Md3WebView` (or `with_embedder`); back (system back, the two-step gesture, Alt+Left, the browser Back key, `Router::back`/`history_back`) walks the page's history first; a page link to an app route (`with_app_scheme`, `with_app_origin`) navigates natively. `BrowserNavigate`: the navigation is saved (`WEB_PAGES_STATE_KEY`), the history entry marked, and the browser leaves (`BrowserHistory::assign`); its Back loads the app on that entry and the stack comes back. `NewTab`: `open_in_new_tab`. `ExternalBrowser`: the platform's `UrlOpener`. A page outside `with_origins` (a `WebViewPolicy`) always goes to the system browser.
- Commands sent through `NavHandle` wake the host and run in the view's `layout` (or `Router::drain`). At rest nothing runs.

## Features

| Feature | What it adds |
|---|---|
| `ui` | The UI binding: `ui::Router` and `ui::RouterView`, below. With the feature off, the core has no UI dependency (`tests/core_boundary.rs`). |
| `web` | The browser's session history: `web::WebUrls` (path, base path, hash mode, page parameters kept apart) and `web::BrowserSync`, over the `BrowserHistory` contract; no dependency of its own and outside the core's size budget (`examples/wasm_size_web.rs`). `ui` turns it on. |
| `mcp` | `ui` plus `ui::Router::mcp_hooks`: the MCP server reads the current URL and opens links. |
| `webview` | `ui` plus web page routes: `ui::WebPages` and the `Md3WebView` of `iron-engine-ui/webview`. Outside the core's size budget; the core only has the hand-off hook. |

## Size in the browser

`examples/wasm_size.rs` and `examples/wasm_baseline.rs`, built with `--profile release-wasm --target wasm32-unknown-unknown`, measure the router's share of a `.wasm`.
