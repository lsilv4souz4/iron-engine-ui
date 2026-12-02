//! "MCP" page: server state, allowed tools, confirmations and audit.
//!
//! The security state comes from `crate::security_state`, shared with `--mcp`.

use crate::catalog::GallerySection;
use crate::demos::common::page;
use crate::i18n::{is_pt, tr};
use crate::page::{Page, PagePlatform};
use crate::security_state;
use crate::template::section;
use iron_engine_ui::core::conductor::current_main_handle;
use iron_engine_ui::prelude::*;

pub const PAGE: Page = Page::new("mcp",mcp_demo,GallerySection::Components,"Integration","MCP","MCP server state, allowed tools, pending confirmations and recent audit.","let status = iron_engine_ui::mcp::status();\nlet policy = iron_engine_ui::mcp::policy();\nif let Some(stats) = status {\n    println!(\"{} calls\", stats.calls);\n}").with_platform(PagePlatform::Desktop);

/// Height of the box that shows the text of a confirmation (it scrolls if longer).
const CONFIRMATION_HEIGHT: f32 = 240.0;

/// Text of the MCP page, recomputed on each "Refresh".
fn mcp_summary() -> String {
    let Some((tools, confirm, capture)) = iron_engine_ui::mcp::runtime::policy() else {
        return String::from(
            tr("MCP is off. Start the gallery with --mcp (stdio) or --mcp-http[=port], or open the web version with ?mcp=1."),
        );
    };
    let mut out = String::new();
    let tools_text = if tools.is_empty() {
        String::from(tr("none"))
    } else {
        tools.join(", ")
    };
    out.push_str(&format!("{}: {tools_text}\n", tr("Allowed tools")));
    out.push_str(&format!(
        "{}: {}\n",
        tr("Confirmation for actions that change things"),
        if confirm { tr("yes") } else { tr("no") }
    ));
    out.push_str(&format!(
        "{}: {}\n",
        tr("Screen capture"),
        if capture {
            tr("allowed")
        } else {
            tr("blocked")
        }
    ));
    match iron_engine_ui::mcp::status() {
        Some(stats) => out.push_str(&if is_pt() {
            format!(
                "Chamadas: {} | negadas: {} | quadros vistos: {} | pendentes: {} | inicializado: {}\n",
                stats.calls,
                stats.denied,
                stats.frames_seen,
                stats.pending,
                if stats.initialized { "sim" } else { "não" }
            )
        } else {
            format!(
                "Calls: {} | denied: {} | frames seen: {} | pending: {} | initialized: {}\n",
                stats.calls,
                stats.denied,
                stats.frames_seen,
                stats.pending,
                if stats.initialized { "yes" } else { "no" }
            )
        }),
        None => out.push_str(tr("Server state unavailable at the moment.\n")),
    }
    out.push_str(tr("\nLatest audit events:\n"));
    let entries = security_state::audit().entries();
    if entries.is_empty() {
        out.push_str(tr("(no events)"));
    }
    let skip = entries.len().saturating_sub(20);
    for entry in entries.iter().skip(skip) {
        out.push_str(&format!(
            "{} {} {}\n",
            entry.seq,
            entry.kind.code(),
            entry.subject
        ));
    }
    out
}

fn resolve(id: u64, allow: bool) {
    if let Some(handle) = current_main_handle() {
        let _ = iron_engine_ui::mcp::resolve_confirmation(&handle, id, allow);
    }
}

/// "MCP" page: server state, allowed tools, pending confirmations and the
/// latest audit events.
pub fn mcp_demo() -> Box<dyn Widget> {
    let mut col = page();
    let summary = Signal::new(mcp_summary());
    let refresh = summary;
    let mut state = FlexContainer::col();
    state.add_child(Md3Text::from_signal(summary));
    state.add_child(
        Md3Button::new(tr("Refresh"), ButtonVariant::Outlined)
            .with_on_click(move || refresh.set(mcp_summary())),
    );
    col.add_child(section(tr("Server state"), "", state));

    // The confirmation buttons are the ones pending when the page is built;
    // "Refresh" rebuilds the state text.
    if let Some(stats) = iron_engine_ui::mcp::status() {
        let has_pending = !stats.confirmations.is_empty();
        let mut pending = FlexContainer::col();
        for (id, subject) in stats.confirmations {
            // The whole request is shown (a script of hundreds of steps too),
            // in a box of fixed height that scrolls.
            let mut text = FlexContainer::col();
            text.add_child(Md3Text::new(subject));
            let mut details = Md3ScrollView::new(text);
            details.style = FlexDivStyle::col().with_height(CssValue::Dp(CONFIRMATION_HEIGHT));
            details.style.max_width = CssValue::Percent(100.0);
            details.style.flex_shrink = 0.0;
            pending.add_child(Md3Text::new(if is_pt() {
                format!("Pedido {id}")
            } else {
                format!("Request {id}")
            }));
            pending.add_child(details);
            let mut row = FlexContainer::row();
            row.add_child(
                Md3Button::new(tr("Allow"), ButtonVariant::Filled)
                    .with_on_click(move || resolve(id, true)),
            );
            row.add_child(
                Md3Button::new(tr("Deny"), ButtonVariant::Outlined)
                    .with_on_click(move || resolve(id, false)),
            );
            pending.add_child(row);
        }
        if has_pending {
            col.add_child(section(tr("Pending confirmations"), "", pending));
        }
    }
    Box::new(col)
}
