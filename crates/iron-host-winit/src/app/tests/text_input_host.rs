//! The text input traits of the focused text widget reach the host's
//! `ImeState` on every path: through wrappers, with the password fallback
//! for widgets that report no traits, and without a page bridge.

use super::*;
use iron_components::widgets::Md3TextField;
use iron_engine_core::core::accessibility::SemanticAction;
use iron_engine_core::core::text_input::{
    AutofillHint, EnterAction, KeyboardKind, TextInputTraits,
};
use iron_engine_core::core::widget::FlexContainer;
use std::cell::RefCell;
use std::rc::Rc;

/// A text field that reports traits, as the components will.
#[derive(Debug)]
struct Traited {
    inner: Md3TextField,
    traits: TextInputTraits,
}

impl Widget for Traited {
    iron_engine_core::delegate_widget! {
        inner;
        fn text_input_traits(&self) -> Option<TextInputTraits> {
            Some(self.traits)
        }
    }
}

/// A transparent wrapper that knows nothing of text input.
#[derive(Debug)]
struct Around {
    inner: Box<dyn Widget>,
}

impl Widget for Around {
    iron_engine_core::delegate_widget!(inner);
}

fn email_traits() -> TextInputTraits {
    TextInputTraits::new()
        .with_keyboard(KeyboardKind::Email)
        .with_autofill(AutofillHint::Email)
        .with_enter(EnterAction::Next)
}

struct Form {
    app: WinitApp,
    seen: Rc<RefCell<Vec<Option<crate::web_bridge::ImeState>>>>,
    plain: WidgetId,
    password: WidgetId,
    email: WidgetId,
    now: crate::HostInstant,
}

impl Form {
    fn new() -> Self {
        let plain = Md3TextField::new("Name");
        let password = Md3TextField::new("Password").with_password(true);
        let email = Md3TextField::new("E-mail");
        let ids = (plain.id(), password.id(), email.id());
        let wrapped = Around {
            inner: Box::new(Around {
                inner: Box::new(Traited {
                    inner: email,
                    traits: email_traits(),
                }),
            }),
        };
        let seen = Rc::new(RefCell::new(Vec::new()));
        let sink = seen.clone();
        let mut app = WinitApp::new("Traits", 400, 400)
            .with_root(
                FlexContainer::col()
                    .with_child(plain)
                    .with_child(password)
                    .with_child(wrapped),
            )
            .with_ime_observer(Box::new(move |state| sink.borrow_mut().push(state)));
        app.scale_factor = 1.0;
        let mut form = Self {
            app,
            seen,
            plain: ids.0,
            password: ids.1,
            email: ids.2,
            now: crate::HostInstant::now(),
        };
        form.frames(3);
        form
    }

    fn frames(&mut self, n: usize) {
        for _ in 0..n {
            self.now += std::time::Duration::from_millis(16);
            self.app.step_frame_with_now(self.now);
            assert!(self.app.build_main_scene(400, 400));
        }
    }

    fn focus(&mut self, id: WidgetId) -> Option<crate::web_bridge::ImeState> {
        assert!(self
            .app
            .dispatch_semantic_action(&SemanticAction::Focus(id)));
        self.frames(1);
        self.app.text_input_state()
    }
}

#[test]
fn traits_reach_the_host_through_wrappers() {
    let mut form = Form::new();
    assert_eq!(form.app.text_input_state(), None, "no text focus yet");
    let state = form.focus(form.email);
    assert_eq!(state.map(|s| s.widget), Some(form.email));
    assert_eq!(state.map(|s| s.traits), Some(email_traits()));
    assert_eq!(state.map(|s| s.is_secret()), Some(false));
    assert_eq!(
        form.seen
            .borrow()
            .last()
            .copied()
            .flatten()
            .map(|s| s.traits),
        Some(email_traits()),
        "the observer hears the same state"
    );
}

#[test]
fn a_field_with_no_traits_is_plain_text_and_a_password_stays_secret() {
    let mut form = Form::new();
    let plain = form.focus(form.plain);
    assert_eq!(plain.map(|s| s.traits), Some(TextInputTraits::new()));
    let password = form.focus(form.password);
    assert_eq!(password.map(|s| s.widget), Some(form.password));
    assert_eq!(
        password.map(|s| s.traits),
        Some(TextInputTraits::password()),
        "the accessible node says password"
    );
    assert_eq!(password.map(|s| s.is_secret()), Some(true));
    assert_eq!(
        password.map(|s| ime_purpose(&s.traits)),
        Some(winit::window::ImePurpose::Password)
    );
    assert_eq!(
        plain.map(|s| ime_purpose(&s.traits)),
        Some(winit::window::ImePurpose::Normal)
    );
}

#[test]
fn a_change_of_traits_alone_is_reported() {
    let mut form = Form::new();
    form.focus(form.email);
    let before = form.seen.borrow().len();
    form.frames(2);
    assert_eq!(form.seen.borrow().len(), before, "nothing changed");
    // The same field starts asking for another keyboard.
    let root = form.app.root_widget.as_mut().map(|root| root.as_mut());
    let mut changed = false;
    if let Some(root) = root {
        visit_traited(root, &mut |traited| {
            traited.traits = traited.traits.with_keyboard(KeyboardKind::Url);
            changed = true;
        });
    }
    assert!(changed, "the field was found");
    form.frames(1);
    assert_eq!(form.seen.borrow().len(), before + 1);
    assert_eq!(
        form.app.text_input_state().map(|s| s.traits.keyboard),
        Some(KeyboardKind::Url)
    );
}

fn visit_traited(widget: &mut dyn Widget, f: &mut dyn FnMut(&mut Traited)) {
    if let Some(traited) = widget.as_any_mut().downcast_mut::<Traited>() {
        f(traited);
        return;
    }
    if let Some(around) = widget.as_any_mut().downcast_mut::<Around>() {
        visit_traited(around.inner.as_mut(), f);
        return;
    }
    for child in widget.children_mut() {
        visit_traited(child.as_mut(), f);
    }
}

#[test]
fn the_path_without_a_page_bridge_carries_the_traits_too() {
    let mut form = Form::new();
    form.focus(form.password);
    let root = form.app.root_widget.as_deref();
    let state = root.and_then(|root| {
        ime_state(
            root,
            Some(form.password),
            &form.app.box_map,
            &form.app.hit_boxes,
            false,
        )
    });
    assert_eq!(state.map(|s| s.is_secret()), Some(true));
    assert_eq!(
        state.map(|s| (s.tab_next, s.tab_prev)),
        Some((false, false))
    );
    form.focus(form.email);
    let root = form.app.root_widget.as_deref();
    let state = root.and_then(|root| {
        ime_state(
            root,
            Some(form.email),
            &form.app.box_map,
            &form.app.hit_boxes,
            false,
        )
    });
    assert_eq!(state.map(|s| s.traits), Some(email_traits()));
}

/// What the platform's keyboard service receives: nothing with no field, the
/// same meaning in the platform's words for every focused field.
#[test]
fn the_platform_hints_say_what_the_traits_say() {
    use crate::app::input::platform_text_hints;
    use crate::platform::{TextAutofill, TextEnterKey, TextKeyboard};
    assert_eq!(platform_text_hints(None), None);
    let plain = platform_text_hints(Some(&TextInputTraits::new()));
    assert!(
        plain.is_some_and(|h| h.keyboard == TextKeyboard::Text && !h.autocorrect && !h.secret),
        "a plain field sends its plain traits: the same on every host"
    );
    let email = TextInputTraits::new()
        .with_keyboard(KeyboardKind::Email)
        .with_autofill(AutofillHint::Email)
        .with_enter(EnterAction::Next);
    let hints = platform_text_hints(Some(&email));
    assert_eq!(hints.map(|h| h.keyboard), Some(TextKeyboard::Email));
    assert_eq!(hints.map(|h| h.autofill), Some(Some(TextAutofill::Email)));
    assert_eq!(hints.map(|h| h.enter), Some(TextEnterKey::Next));
    assert_eq!(hints.map(|h| h.secret), Some(false));

    let secret = platform_text_hints(Some(&TextInputTraits::password().with_autocorrect(true)));
    assert_eq!(secret.map(|h| h.secret), Some(true));
    assert_eq!(
        secret.map(|h| h.autocorrect),
        Some(false),
        "a secret is never corrected"
    );
    assert_eq!(secret.map(|h| h.keyboard), Some(TextKeyboard::Password));

    let prose = platform_text_hints(Some(&TextInputTraits::prose()));
    assert_eq!(prose.map(|h| h.enter), Some(TextEnterKey::NewLine));
    assert_eq!(prose.map(|h| h.autocorrect), Some(true));
}
