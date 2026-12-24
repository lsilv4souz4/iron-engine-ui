# Iron Gallery

The showcase of [Iron Engine UI](https://github.com/lsilv4souz4/iron-engine-ui): one live page per component, built with the public API only. Each page has the example, the code, the keyboard notes and, on many, a Playground that generates the code as the properties change.

Pages worth a first look: **Visual profiles** (one app, four characters, and any mixture), **Glass**, **Deferred loading**, **Data grid** and the screen transitions.

## Try it

Without installing anything, in a recent Chrome or Edge: <https://lsilv4souz4.github.io/iron-engine-ui/>.

On your machine (Rust 1.90 or later; Windows is the tested desktop system):

```powershell
cargo install iron-gallery --locked
iron-gallery
```

## Run from the repository

What follows needs a clone of the [repository](https://github.com/lsilv4souz4/iron-engine-ui). On the desktop, from the workspace root:

```powershell
cargo run -p iron-gallery
```

In the browser:

```bash
sh tools/build-web.sh
node tools/serve-web.mjs
```

Then open `http://localhost:8080/`. A link can go straight to a page: `?page=<id>` on the web and `--page=<id>` on the desktop. The ids are in [`src/registry.rs`](https://github.com/lsilv4souz4/iron-engine-ui/blob/main/examples/iron-gallery/src/registry.rs).

The published copy runs at <https://lsilv4souz4.github.io/iron-engine-ui/>. `sh tools/build-pages.sh` assembles it in `target/pages` after `tools/build-web.sh`: the page declares its subfolder in `<meta name="iron-router-base">` (as `?router-base=` does), and `404.html` repeats the page so a direct link to a route opens the gallery. To check it locally: `node tools/serve-web.mjs 8773 target/pages --base=/iron-engine-ui`.

Two Desktop shortcuts (**Iron Gallery - Tests** and **Iron Gallery Web**) are created by `setup_shortcut.ps1`, in the root, after building with `cargo build --release -p iron-gallery` and `sh tools/build-web.sh`. Close the open window before rebuilding: Windows locks the executable while it is in use.

## Navigating

- **Ctrl+K** searches pages and commands.
- **Alt+←** and **Alt+→** go back and forward; the arrow in the top bar also goes back. On the web, the browser buttons work.
- The rail switches section: Home, Components, Animations and Foundations. Below 600 dp it becomes a bottom bar.
- The drawer lists the pages by category. Below 840 dp the list and the page alternate, and the page-list button goes back to the list.
- The chosen tab (Example, Code...) is kept when changing page.
- The gear adjusts text, density and contrast; "More settings" has font, preset theme, direction, language, motion and glass.

## Adding a page

1. Write the demo in `src/demos/<area>/`, with a `pub const PAGE: Page = Page::new(...)`.
2. Register the constant in `src/registry.rs` and the id in the test that freezes the list.
3. Use an existing category in `src/catalog.rs`, or create another with at least two pages. The title cannot repeat the category name and the description is one sentence of up to 100 characters; `taxonomy_tests` checks both rules.

## Scripts and probes

- `scripts/`: `iron test` scripts. The eight visitor tasks are in `scripts/tasks/`.
  A fault raised by the app fails the script; one that is expected goes in `"allow_faults"`.
  A missing reference picture fails too: `--record-baselines` records it.
- `--idle-probe=N --page=<id>`: measures the idle work of a page.
- `--mcp-http`: exposes the local MCP server the scripts use.
- Telemetry: `target/telemetry/`, summarized by `node tools/telemetry-report.mjs`. An installed copy keeps it in the user data folder. It is a local file: nothing is sent anywhere, and `--no-telemetry` turns it off.
