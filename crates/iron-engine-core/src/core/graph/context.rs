//! Typed context. A value provided on an [`Owner`] is visible to code
//! running in that owner and in every owner below it (child owners, effects
//! created there), looked up by type. It replaces passing shared handles
//! (a store, a service, the current route) through every constructor.

use super::{with_rt, OwnerRef, Scope, RUNTIME};
use std::any::{Any, TypeId};
use std::rc::Rc;

/// Stores `value` in `owner`, replacing a value of the same type. The old
/// value is dropped after the owner's borrow ends.
fn provide_in<T: 'static>(owner: &OwnerRef, value: T) {
    let value: Rc<dyn Any> = Rc::new(value);
    let old = {
        let mut data = owner.borrow_mut();
        match data
            .contexts
            .iter_mut()
            .find(|(id, _)| *id == TypeId::of::<T>())
        {
            Some((_, slot)) => Some(std::mem::replace(slot, value)),
            None => {
                data.contexts.push((TypeId::of::<T>(), value));
                None
            }
        }
    };
    drop(old);
}

/// The nearest value of type `T`, from the current owner up.
fn lookup<T: 'static>() -> Option<Rc<dyn Any>> {
    let start = RUNTIME
        .try_with(|rt| rt.try_borrow().ok().and_then(|r| r.lookup_start()))
        .ok()
        .flatten()?;
    let mut current = Some(start);
    while let Some(owner) = current {
        let data = owner.borrow();
        if let Some((_, value)) = data
            .contexts
            .iter()
            .find(|(id, _)| *id == TypeId::of::<T>())
        {
            return Some(value.clone());
        }
        current = data.parent.as_ref().and_then(std::rc::Weak::upgrade);
    }
    None
}

impl Scope {
    /// Provides `value` to this owner and everything below it (child owners,
    /// effects and widgets built while one of them is current). A second value
    /// of the same type replaces the first; a child providing the same type
    /// shadows it for its own subtree.
    /// ```
    /// use iron_engine_core::core::graph::{use_context, Owner};
    ///
    /// #[derive(Clone, Debug, PartialEq)]
    /// struct Theme(&'static str);
    ///
    /// let app = Owner::new();
    /// app.provide(Theme("light"));
    /// let screen = app.child();
    /// assert_eq!(screen.run(use_context::<Theme>), Some(Theme("light")));
    /// screen.provide(Theme("dark"));
    /// assert_eq!(screen.run(use_context::<Theme>), Some(Theme("dark")));
    /// assert_eq!(app.run(use_context::<Theme>), Some(Theme("light")));
    /// ```
    pub fn provide<T: 'static>(&self, value: T) {
        provide_in(&self.data, value);
    }
}

/// [`Owner::provide`](super::Scope::provide) on the current owner (inside [`Owner::run`](super::Scope::run) or an
/// effect). False, and nothing stored, when no owner is current.
pub fn provide_context<T: 'static>(value: T) -> bool {
    let current = with_rt(super::Runtime::current_owner);
    match current {
        Some(owner) => {
            provide_in(&owner, value);
            true
        }
        None => false,
    }
}

/// A clone of the nearest context value of type `T`, from the current owner
/// up; `None` when no owner on the way provides one (or none is current).
/// Shared state is usually `Copy` handles or an `Rc`, so the clone is cheap.
pub fn use_context<T: Clone + 'static>() -> Option<T> {
    lookup::<T>().and_then(|value| value.downcast_ref::<T>().cloned())
}

/// Runs `f` on the nearest context value of type `T` without cloning it.
pub fn with_context<T: 'static, R>(f: impl FnOnce(&T) -> R) -> Option<R> {
    let value = lookup::<T>()?;
    value.downcast_ref::<T>().map(f)
}
