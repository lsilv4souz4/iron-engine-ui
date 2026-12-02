//! Browser tests only: waits for a condition without a fixed delay.
//!
//! Each turn yields to the browser's event loop (a `setTimeout` of zero), so
//! promise callbacks, animation frames and events run between two checks. The
//! wait ends as soon as the condition holds, or after [`LIMIT`] turns.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use wasm_bindgen::closure::Closure;
use wasm_bindgen::JsCast;

/// Turns allowed before a condition counts as never met.
const LIMIT: u32 = 500;

#[derive(Default)]
struct Turn {
    fired: bool,
    waker: Option<Waker>,
}

/// One turn of the event loop.
struct NextTurn {
    turn: Rc<RefCell<Turn>>,
    scheduled: bool,
}

impl Future for NextTurn {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if self.turn.borrow().fired {
            return Poll::Ready(());
        }
        let Some(window) = web_sys::window() else {
            return Poll::Ready(());
        };
        self.turn.borrow_mut().waker = Some(cx.waker().clone());
        if !self.scheduled {
            self.scheduled = true;
            let turn = self.turn.clone();
            // Frees itself after the browser calls it, outside this poll.
            let fire = Closure::once_into_js(move || {
                let waker = {
                    let mut turn = turn.borrow_mut();
                    turn.fired = true;
                    turn.waker.take()
                };
                if let Some(waker) = waker {
                    waker.wake();
                }
            });
            let _ = window
                .set_timeout_with_callback_and_timeout_and_arguments_0(fire.unchecked_ref(), 0);
        }
        Poll::Pending
    }
}

/// Waits, turn by turn, until `done` holds. `false` when it still does not
/// hold after [`LIMIT`] turns.
pub(crate) async fn until(mut done: impl FnMut() -> bool) -> bool {
    for _ in 0..LIMIT {
        if done() {
            return true;
        }
        NextTurn {
            turn: Rc::new(RefCell::new(Turn::default())),
            scheduled: false,
        }
        .await;
    }
    done()
}
