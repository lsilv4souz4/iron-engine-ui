//! The core of the iron-router guide (`docs/guia/63-router.md`), without
//! UI: routes declared with `routes!`, a navigator with guards (one of them
//! answering later, `Pending`), tabs, a modal, back, a deep link, a typed
//! result, a handle from another thread and saved state.
//!
//! Run with `cargo run -p iron-router --example guide`; every step checks
//! what it shows.

use iron_router::{Decision, NavOutcome, Navigator, Transition};

/// The app's tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Tab {
    Cameras,
    Plates,
}

iron_router::routes! {
    #[tabs(Tab)]
    /// Every screen of the app.
    enum Route {
        #[route("/login")]
        Login,
        #[shell(Tab::Cameras)]
        #[route("/cameras")]
        Cameras,
        /// A route with a parameter; its parent is the camera list.
        #[shell(Tab::Cameras)]
        #[nest(Route::Cameras)]
        #[route("/cameras/:id")]
        Camera { id: u32 },
        /// Optional query parameters, one with a default.
        #[shell(Tab::Plates)]
        #[route("/plates?:search&:page")]
        Plates { search: Option<String>, #[param(default = 1)] page: u32 },
        /// A modal: it opens over whatever is on screen.
        #[present]
        #[route("/plates/filter")]
        PlateFilter,
    }
}

/// What the guards read.
#[derive(Debug, Default)]
struct Ctx {
    logged_in: bool,
    unsaved: bool,
}

/// Enter guard: everything but the login needs a session.
fn requires_login(t: &Transition<'_, Route>, ctx: &Ctx) -> Decision<Route> {
    match t.to {
        Some(Route::Login) => Decision::Allow,
        Some(_) if !ctx.logged_in => Decision::Redirect(Route::Login),
        _ => Decision::Allow,
    }
}

/// Leave guard: with unsaved changes the answer comes later (a dialog).
fn confirm_discard(t: &Transition<'_, Route>, ctx: &Ctx) -> Decision<Route> {
    if ctx.unsaved {
        t.pending()
    } else {
        Decision::Allow
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // URLs both ways: the route is the source of truth.
    assert_eq!(Route::Camera { id: 7 }.to_string(), "/cameras/7");
    assert_eq!(
        "/plates?search=a+b".parse::<Route>()?,
        Route::Plates {
            search: Some("a b".into()),
            page: 1
        }
    );

    let mut nav = Navigator::builder(Route::Cameras, Ctx::default())
        .guard_named("requires_login", requires_login)
        .leave_guard_named("confirm_discard", confirm_discard)
        .build();

    // A deep link while logged out goes to the login.
    nav.open_url("/cameras/12")?;
    assert_eq!(nav.current(), Some(&Route::Login));

    // Log in; the same link now opens [Cameras, Camera 12] in its tab.
    nav.update_ctx(|ctx| ctx.logged_in = true);
    nav.open_url("/cameras/12")?;
    assert_eq!(nav.current(), Some(&Route::Camera { id: 12 }));

    // Tabs keep their own stacks; a modal opens over the active tab.
    nav.switch_tab(Tab::Plates);
    nav.present(Route::PlateFilter);
    assert_eq!(nav.current(), Some(&Route::PlateFilter));
    nav.back(); // the modal closes first
    nav.switch_tab(Tab::Cameras);
    assert_eq!(nav.current(), Some(&Route::Camera { id: 12 }));

    // Unsaved changes: back waits for the answer.
    nav.update_ctx(|ctx| ctx.unsaved = true);
    let NavOutcome::Pending(token) = nav.back() else {
        return Err("back should wait for the leave guard".into());
    };
    nav.resolve(token, Decision::Allow)?; // the user chose "discard"
    assert_eq!(nav.current(), Some(&Route::Cameras));
    nav.update_ctx(|ctx| ctx.unsaved = false);

    // Back at the root: the app hands it to the platform.
    assert_eq!(nav.back(), NavOutcome::ExitApp);

    // A typed result: a picker gives the value back to whoever opened it.
    let chosen = std::rc::Rc::new(std::cell::Cell::new(None));
    let seen = chosen.clone();
    nav.push_for(Route::Camera { id: 3 }, move |id: Option<u32>| seen.set(id));
    nav.pop_with(3u32);
    assert_eq!(chosen.get(), Some(3));

    // Other threads ask; the UI thread runs the queue.
    let handle = nav.handle();
    // (the conductor makes the thread: it is named and counted)
    if let Ok(thread) = iron_engine_runtime::conductor::spawn_dedicated("router-guide", move || {
        handle.push(Route::Camera { id: 9 })
    }) {
        thread.join().ok();
    }
    nav.drain();
    assert_eq!(nav.current(), Some(&Route::Camera { id: 9 }));

    // Saved state is versioned text; restoring rebuilds the stacks.
    let saved = nav.save();
    let mut next = Navigator::builder(Route::Cameras, Ctx::default())
        .guard_named("requires_login", requires_login)
        .build();
    let (_rebuild, dropped) = next.restore(&saved)?;
    assert_eq!(dropped, 0);
    assert_eq!(next.current(), Some(&Route::Camera { id: 9 }));

    println!("guide: every step behaved as the guide says");
    Ok(())
}
