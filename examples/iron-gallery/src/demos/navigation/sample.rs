//! Page "Navigation": the library router (`iron-router`) in a sample app:
//! a route with a parameter, a guard, a modal, tabs and back. The adaptive
//! scaffold follows as a separate sample. The app state is a store
//! (`store!`) given to the screens by context, and the message screen loads
//! its body off the UI thread with a `Resource`.

use std::rc::Rc;

use iron_engine_ui::core::conductor::{current_main_handle, Traits};
use iron_engine_ui::prelude::motion::{Md3Animated, MotionProps, SharedElement};
use iron_engine_ui::prelude::*;
use iron_router::ui::{Router, RouterView, ScreenTransition};
use iron_router::{Decision, NavEventKind, Navigator, Transition};

use crate::catalog::GallerySection;
use crate::demos::common::wrap_row;
use crate::i18n::{is_pt, tr};
use crate::page::{keys, Page};
use crate::presentation::Label;
use crate::template::{column, section};

/// The two tabs of the sample app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MailTab {
    Inbox,
    Archive,
}

iron_router::routes! {
    #[tabs(MailTab)]
    /// The routes of the sample mail app.
    pub enum MailRoute {
        /// The inbox, root of its tab.
        #[shell(MailTab::Inbox)]
        #[route("/caixa")]
        Inbox,
        /// One message: a route with a parameter.
        #[shell(MailTab::Inbox)]
        #[nest(MailRoute::Inbox)]
        #[route("/mensagem/:id")]
        Message { id: u32 },
        /// The archive, guarded by the access switch.
        #[shell(MailTab::Archive)]
        #[route("/arquivo")]
        Archive,
        /// The filter, shown as a modal over whatever is open.
        #[present]
        #[route("/filtro")]
        Filter,
    }
}

iron_engine_ui::store! {
    /// The sample app's state, shared by its screens through context.
    #[derive(Debug, Clone, PartialEq)]
    pub struct Mailbox => MailboxStore {
        /// Ids of the messages not opened yet.
        pub unread: Vec<u32>,
    }
}

impl MailboxStore {
    /// The sample's mailbox: messages 7 and 42 unread.
    pub fn sample() -> Self {
        MailboxStore::new(Mailbox {
            unread: vec![7, 42],
        })
    }
    /// Marks `id` read (only that field's readers wake).
    pub fn open(&self, id: u32) {
        self.unread.update(|list| list.retain(|m| *m != id));
    }
}

/// What the guards read.
#[derive(Debug, Clone, Default)]
pub struct MailCtx {
    archive_open: bool,
}

/// Enter guard: the archive needs the access chip on. Asked to go there,
/// it blocks; when the access closes with the archive open (a recheck), it
/// sends the user back to the inbox.
fn archive_needs_access(t: &Transition<'_, MailRoute>, ctx: &MailCtx) -> Decision<MailRoute> {
    match t.to {
        Some(MailRoute::Archive) if !ctx.archive_open && t.recheck => {
            Decision::Redirect(MailRoute::Inbox)
        }
        Some(MailRoute::Archive) if !ctx.archive_open => Decision::Block,
        _ => Decision::Allow,
    }
}

/// The sample app's router.
pub fn mail_router() -> Router<MailRoute, MailCtx> {
    Router::new(
        Navigator::builder(MailRoute::Inbox, MailCtx::default())
            .guard_named("archive_needs_access", archive_needs_access)
            .build(),
    )
}

fn screen_box() -> FlexContainer {
    let mut col = column(8.0);
    col.style.width = CssValue::Percent(100.0);
    col.style = col.style.clone().with_padding_all(16.0);
    col
}

/// The body of message `id`, loaded off the UI thread. Without a host (unit
/// tests) the text says so. The resource lives in the text's derived prop,
/// owned by the entry: leaving the message drops it and cancels the load.
fn message_body(id: u32) -> Md3Text {
    let Some(handle) = current_main_handle() else {
        return Md3Text::new(tr("No host: the body is not loaded."));
    };
    let body: Rc<Resource<String, String>> = Rc::new(Resource::new(&handle));
    let started = body.load(Traits::compute(), move |_| {
        Ok(if is_pt() {
            format!("Corpo da mensagem {id}, carregado num executor e entregue à thread da UI.")
        } else {
            format!("Body of message {id}, loaded on an executor and handed to the UI thread.")
        })
    });
    if started.is_err() {
        return Md3Text::new(tr("The executor is busy: the body was not loaded."));
    }
    Md3Text::new(Prop::derived(move || match body.state() {
        AsyncState::Idle | AsyncState::Loading => tr("Loading…").to_owned(),
        AsyncState::Data(text) => text,
        AsyncState::Error(error) => error,
    }))
}

/// The messages of the sample's inbox.
const MESSAGES: [u32; 2] = [7, 42];

/// How the sample changes screens: the choice on the page, and the button of
/// each message, which the zoom grows out of.
#[derive(Clone)]
pub struct Motion {
    choice: Signal<usize>,
    openers: [SharedElement; 2],
}

impl Motion {
    fn new() -> Self {
        Self {
            choice: Signal::new(0),
            openers: [SharedElement::new(), SharedElement::new()],
        }
    }

    fn opener(&self, id: u32) -> Option<&SharedElement> {
        let mut pairs = MESSAGES.iter().zip(&self.openers);
        pairs.find_map(|(message, from)| (*message == id).then_some(from))
    }

    /// Asked when a screen opens.
    fn of(&self, route: &MailRoute) -> ScreenTransition {
        match (untrack(|| self.choice.get()), route) {
            (1, _) => ScreenTransition::Fade,
            (2, _) => ScreenTransition::Sheet,
            (3, MailRoute::Message { id }) => {
                self.opener(*id).map_or(ScreenTransition::Fade, |from| {
                    ScreenTransition::Zoom(from.clone())
                })
            }
            _ => ScreenTransition::Slide,
        }
    }
}

/// The screen of each route. The mailbox comes by context from the view.
fn mail_screen(
    router: &Router<MailRoute, MailCtx>,
    motion: &Motion,
    route: &MailRoute,
) -> Box<dyn Widget> {
    let mut col = screen_box();
    let mailbox = use_context::<MailboxStore>();
    match route {
        MailRoute::Inbox => {
            col.add_child(Label::new(tr("Mail inbox")).with_role(TypeRole::TitleMedium));
            if let Some(mailbox) = mailbox {
                col.add_child(Md3Text::new(Prop::derived(move || {
                    match mailbox.unread.with(Vec::len) {
                        0 => tr("None unread.").to_owned(),
                        1 => tr("1 unread.").to_owned(),
                        n if is_pt() => format!("{n} não lidas."),
                        n => format!("{n} unread."),
                    }
                })));
            }
            let mut row = wrap_row(8.0);
            for (id, from) in MESSAGES.into_iter().zip(&motion.openers) {
                let r = router.clone();
                let open = Md3Button::new(
                    if is_pt() {
                        format!("Abrir mensagem {id}")
                    } else {
                        format!("Open message {id}")
                    },
                    ButtonVariant::Tonal,
                )
                .with_on_click(move || {
                    let _ = r.push(MailRoute::Message { id });
                });
                row.add_child(Md3Animated::new(MotionProps::new(), open).with_shared_element(from));
            }
            col.add_child(row);
        }
        MailRoute::Message { id } => {
            if let Some(mailbox) = mailbox {
                mailbox.open(*id);
            }
            col.add_child(
                Label::new(if is_pt() {
                    format!("Mensagem {id}")
                } else {
                    format!("Message {id}")
                })
                .with_role(TypeRole::TitleMedium),
            );
            col.add_child(Label::new(if is_pt() {
                format!("O id veio da URL /mensagem/{id}.")
            } else {
                format!("The id came from the URL /mensagem/{id}.")
            }));
            col.add_child(message_body(*id));
            let r = router.clone();
            col.add_child(
                Md3Button::new(tr("Back"), ButtonVariant::Outlined).with_on_click(move || {
                    let _ = r.back();
                }),
            );
        }
        MailRoute::Archive => {
            col.add_child(Label::new(tr("Archived")).with_role(TypeRole::TitleMedium));
            col.add_child(Label::new(
                tr("This tab has its own stack. Turning off access sends you back to the inbox, through the guard."),
            ));
        }
        MailRoute::Filter => {
            let r = router.clone();
            let card = Md3Card::new(CardVariant::Elevated)
                .with_child(Label::new(tr("Filter")).with_role(TypeRole::TitleMedium))
                .with_child(Label::new(tr("Modal route: back closes it first.")))
                .with_child(
                    Md3Button::new(tr("Close filter"), ButtonVariant::Filled).with_on_click(
                        move || {
                            let _ = r.dismiss();
                        },
                    ),
                );
            let mut overlay = FlexContainer::new(
                FlexDivStyle::col()
                    .with_position(LayoutPosition::Absolute)
                    .with_inset(
                        CssValue::Dp(0.0),
                        CssValue::Dp(0.0),
                        CssValue::Dp(0.0),
                        CssValue::Dp(0.0),
                    )
                    .with_padding_all(16.0),
            );
            overlay.style.align_items = Some(iron_engine_ui::layout::AlignItems::Center);
            overlay.add_child(card);
            return Box::new(overlay);
        }
    }
    Box::new(col)
}

/// Keeps `status` on the route on top and says which guard blocked. The
/// text comes from the event itself: while it reports, the navigator is
/// busy and cannot be read.
fn attach_status(router: &Router<MailRoute, MailCtx>, status: &Label) {
    let shown = status.signal();
    // The listener lives as long as the router (dropped with the page).
    let _ = router.subscribe(move |event| {
        let (route, note) = match (event.kind, event.guard) {
            (NavEventKind::Committed, _) => (&event.to, String::new()),
            (NavEventKind::Blocked, Some(guard)) => (
                &event.from,
                if is_pt() {
                    format!(" · bloqueado pela guarda {guard}")
                } else {
                    format!(" · blocked by guard {guard}")
                },
            ),
            (NavEventKind::ExitApp, _) => (
                &event.from,
                tr(" · root: back would belong to the system").to_owned(),
            ),
            _ => return,
        };
        let url = route.as_ref().map(ToString::to_string).unwrap_or_default();
        shown.set(format!("{url}{note}"));
    });
}

/// The sample's view: screens built by `mail_screen`, the mailbox given to
/// all of them by context.
fn mail_view(
    router: Router<MailRoute, MailCtx>,
    mailbox: MailboxStore,
    motion: Motion,
) -> RouterView<MailRoute, MailCtx> {
    let screens = router.clone();
    let shown = motion.clone();
    RouterView::new(router, move |route| mail_screen(&screens, &shown, route))
        .with_key("gallery-navigation-sample")
        .with_transition_for(move |route| motion.of(route))
        .with_context(mailbox)
}

fn build_router_sample() -> FlexContainer {
    let router = mail_router();
    let status = Label::new("/caixa");
    attach_status(&router, &status);

    let mut controls = wrap_row(8.0);
    let tab = |label: &str, tab: MailTab, router: &Router<MailRoute, MailCtx>| {
        let r = router.clone();
        Md3Button::new(label, ButtonVariant::Outlined).with_on_click(move || {
            let _ = r.switch_tab(tab);
        })
    };
    controls.add_child(tab(tr("Mailbox"), MailTab::Inbox, &router));
    controls.add_child(tab(tr("Archived"), MailTab::Archive, &router));
    let r = router.clone();
    controls.add_child(
        Md3Button::new(tr("Filter (modal)"), ButtonVariant::Outlined).with_on_click(move || {
            let _ = r.present(MailRoute::Filter);
        }),
    );
    let r = router.clone();
    controls.add_child(
        Md3Button::new(tr("Back"), ButtonVariant::Text).with_on_click(move || {
            let _ = r.back();
        }),
    );
    let r = router.clone();
    controls.add_child(
        Md3Button::new(tr("Forward"), ButtonVariant::Text).with_on_click(move || {
            let _ = r.history_forward();
        }),
    );
    let r = router.clone();
    // A filter chip toggles: the guard context follows it.
    let access = Md3Chip::new(tr("Archive access")).with_on_change(move |on| {
        let _ = r.update_ctx(move |ctx| ctx.archive_open = on);
    });

    let motion = Motion::new();
    let choice = motion.choice;
    let transitions = Md3SegmentedButton::new(
        tr("Screen transition"),
        [tr("Slide"), tr("Fade"), tr("Sheet"), tr("Zoom")]
            .map(SegmentedButtonSegment::new)
            .into(),
        SegmentedButtonMode::Single,
    );
    let view = mail_view(router, MailboxStore::sample(), motion);
    let mut frame = FlexContainer::new(
        FlexDivStyle::col()
            .with_width(CssValue::Percent(100.0))
            .with_height(CssValue::Dp(240.0))
            .with_position(LayoutPosition::Relative),
    );
    frame.style.flex_shrink = 0.0;
    frame.add_child(Md3Card::new(CardVariant::Outlined).with_child(view));

    let mut app = column(12.0);
    if let Ok(transitions) = transitions {
        app.add_child(
            transitions
                .with_selected_indices(vec![0])
                .with_on_change(move |picked| {
                    if let Some(index) = picked.first() {
                        choice.set(*index);
                    }
                }),
        );
    }
    app.add_child(controls);
    app.add_child(access);
    app.add_child(status);
    app.add_child(frame);
    section(
        tr("Router"),
        tr("Routes declared with routes!: tabs with their own stack, a URL parameter, a guard and a modal. The screens get the mailbox (store!) by context, and the message loads its body with a Resource."),
        app,
    )
}

pub fn build_navigation_demo() -> Box<dyn Widget> {
    let mut root = column(24.0);
    root.style.width = CssValue::Percent(100.0);
    root.add_child(build_router_sample());
    root.add_child_box(crate::demos::containment::layouts::build_navigation_sample());
    Box::new(root)
}

pub const PAGE: Page = Page::new("navigation", build_navigation_demo, GallerySection::Components,"Navigation","Router and scaffold","Typed routes with a parameter, a guard and a modal through iron-router, and the adaptive scaffold.","iron_router::routes! {\n    #[tabs(MailTab)]\n    pub enum MailRoute {\n        #[shell(MailTab::Inbox)] #[route(\"/caixa\")] Inbox,\n        #[shell(MailTab::Inbox)] #[nest(MailRoute::Inbox)]\n        #[route(\"/mensagem/:id\")] Message { id: u32 },\n        #[shell(MailTab::Archive)] #[route(\"/arquivo\")] Archive,\n        #[present] #[route(\"/filtro\")] Filter,\n    }\n}\nlet router = Router::new(\n    Navigator::builder(MailRoute::Inbox, MailCtx::default())\n        .guard_named(\"archive_needs_access\", archive_needs_access)\n        .build(),\n);\nlet view = RouterView::new(router.clone(), |route| screen(route))\n    .with_transition_for(move |route| match route {\n        MailRoute::Message { .. } => ScreenTransition::Zoom(button.clone()),\n        _ => ScreenTransition::Slide, // or Fade, Sheet, None\n    });\nrouter.push(MailRoute::Message { id: 7 });").with_a11y(keys::NAVIGATION);

#[cfg(test)]
mod tests {
    use super::*;
    use iron_engine_ui::core::conductor::{install_current_main_handle, HeadlessHost};
    use iron_engine_ui::css::values::CssContext;
    use iron_engine_ui::layout::LayoutEngine;
    use iron_router::NavOutcome;

    /// The screens get the mailbox by context; opening a message marks
    /// it read and its body arrives from a worker; leaving the message frees
    /// what its screen created.
    #[test]
    fn screens_share_the_mailbox_and_load_the_body() {
        let mut host = HeadlessHost::new();
        install_current_main_handle(host.handle());
        let router = mail_router();
        let mailbox = MailboxStore::sample();
        let mut view = mail_view(router.clone(), mailbox, Motion::new());
        // Without the entry motion, whose owner would count as a new node.
        view.set_motion(false);
        let mut engine = LayoutEngine::new();
        view.layout(&mut engine, &CssContext::new(800.0, 600.0));
        let base = iron_engine_ui::core::graph::live_node_count();

        router.push(MailRoute::Message { id: 7 });
        view.sync();
        assert_eq!(mailbox.unread.get(), vec![42], "message 7 was read");
        let texts = |view: &RouterView<MailRoute, MailCtx>| {
            let mut found = Vec::new();
            fn walk(w: &dyn Widget, out: &mut Vec<String>) {
                if let Some(node) = w.accessibility_node(LayoutRect::default()) {
                    out.push(node.label.unwrap_or_default());
                }
                for child in w.children() {
                    walk(child.as_ref(), out);
                }
            }
            walk(view, &mut found);
            found.join(" | ")
        };
        let deadline = std::time::Duration::from_secs(5);
        let start = iron_engine_ui::time::Instant::now();
        while !texts(&view).contains("Body of message 7") {
            assert!(
                start.elapsed() < deadline,
                "body never arrived: {}",
                texts(&view)
            );
            let _ = host.drain();
            view.layout(&mut engine, &CssContext::new(800.0, 600.0));
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(iron_engine_ui::core::graph::live_node_count() > base);
        router.back();
        view.sync();
        assert_eq!(
            iron_engine_ui::core::graph::live_node_count(),
            base,
            "the message screen's state went with its entry"
        );
    }

    /// The choice on the page decides how the next screen arrives, and a zoom
    /// starts from the button of its message.
    #[test]
    fn the_choice_picks_the_transition_and_zoom_knows_its_button() {
        let motion = Motion::new();
        let message = MailRoute::Message { id: 42 };
        assert_eq!(motion.of(&message), ScreenTransition::Slide);
        motion.choice.set(1);
        assert_eq!(motion.of(&message), ScreenTransition::Fade);
        motion.choice.set(2);
        assert_eq!(motion.of(&message), ScreenTransition::Sheet);
        motion.choice.set(3);
        assert_eq!(
            motion.of(&message),
            ScreenTransition::Zoom(motion.openers[1].clone())
        );
        assert_eq!(motion.of(&MailRoute::Archive), ScreenTransition::Slide);
    }

    /// The status line shows where the router is and which guard blocked;
    /// read from the event (the navigator is busy while it reports).
    #[test]
    fn the_status_line_follows_the_events() {
        let router = mail_router();
        let status = Label::new("/caixa");
        attach_status(&router, &status);
        router.push(MailRoute::Message { id: 7 });
        assert_eq!(status.text(), "/mensagem/7");
        router.switch_tab(MailTab::Archive);
        assert_eq!(
            status.text(),
            "/mensagem/7 · blocked by guard archive_needs_access"
        );
        router.present(MailRoute::Filter);
        assert_eq!(status.text(), "/filtro");
        router.back();
        assert_eq!(status.text(), "/mensagem/7");
    }

    #[test]
    fn the_sample_router_has_a_parameter_a_guard_and_a_modal() {
        let router = mail_router();
        assert_eq!(
            "/mensagem/7".parse::<MailRoute>().ok(),
            Some(MailRoute::Message { id: 7 })
        );
        assert!(matches!(
            router.push(MailRoute::Message { id: 7 }),
            NavOutcome::Changed(_)
        ));
        assert_eq!(router.current_url().as_deref(), Some("/mensagem/7"));
        // The guard blocks the archive until the switch opens it.
        assert!(matches!(
            router.switch_tab(MailTab::Archive),
            NavOutcome::Blocked { .. }
        ));
        router.update_ctx(|ctx| ctx.archive_open = true);
        assert!(matches!(
            router.switch_tab(MailTab::Archive),
            NavOutcome::Changed(_)
        ));
        // The modal comes over the tab, and back closes it first.
        router.present(MailRoute::Filter);
        assert_eq!(router.current(), Some(MailRoute::Filter));
        router.back();
        assert_eq!(router.current(), Some(MailRoute::Archive));
        // Closing the access again closes the archive (the guard rechecks).
        router.update_ctx(|ctx| ctx.archive_open = false);
        assert_eq!(router.current(), Some(MailRoute::Inbox));
    }
}
