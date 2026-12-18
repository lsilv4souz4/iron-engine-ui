//! The event callback of a control (`with_on_change`, `with_on_complete`,
//! …), as a field that keeps the control's `Debug`, `Clone` and
//! `PartialEq`. One type for every shape of argument: a value
//! (`Callback<dyn Fn(bool)>`), a borrowed value or an unsized one
//! (`Callback<dyn Fn(&str)>`, `Callback<dyn Fn(&[usize])>`), or none
//! (`Callback<dyn Fn()>`).
//!
//! A control keeps its callbacks private and sets them only through its
//! `with_on_*` builders:
//!
//! ```compile_fail
//! let button = iron_controls::icon_button::Md3IconButton::new("star", "Star");
//! let _ = &button.on_change;
//! ```
//!
//! ```compile_fail
//! let chip = iron_controls::selection::Md3Chip::filter("Vegan");
//! let _ = &chip.on_change;
//! ```

use std::rc::Rc;

/// A callback kept by a control, unset by default. `F` is the closure's
/// trait object (`dyn Fn(bool)`, `dyn Fn(&str)`, `dyn Fn()`). Two callbacks
/// are equal when both are unset or both are the same closure.
pub struct Callback<F: ?Sized>(Option<Rc<F>>);

impl<F: ?Sized> Callback<F> {
    /// No callback.
    pub const fn none() -> Self {
        Self(None)
    }

    /// Sets the callback. The builder wraps the app's closure:
    /// `self.on_change.set(Rc::new(callback))`, which turns it into `F`.
    pub fn set(&mut self, callback: Rc<F>) {
        self.0 = Some(callback);
    }

    /// Removes the callback.
    pub fn clear(&mut self) {
        self.0 = None;
    }

    /// The callback, if any (to hand it to an inner widget or to call it
    /// with several arguments).
    pub fn get(&self) -> Option<&Rc<F>> {
        self.0.as_ref()
    }

    /// Calls the callback, if any, with `arg`: a value for `dyn Fn(T)`, a
    /// reference for `dyn Fn(&A)`.
    pub fn call<A>(&self, arg: A)
    where
        F: Fn(A),
    {
        if let Some(callback) = &self.0 {
            callback(arg);
        }
    }

    /// Calls a callback that takes no argument, if any.
    pub fn call0(&self)
    where
        F: Fn(),
    {
        if let Some(callback) = &self.0 {
            callback();
        }
    }

    /// Whether a callback is set.
    pub fn is_set(&self) -> bool {
        self.0.is_some()
    }
}

impl<F: ?Sized> Default for Callback<F> {
    fn default() -> Self {
        Self::none()
    }
}

impl<F: ?Sized> Clone for Callback<F> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<F: ?Sized> std::fmt::Debug for Callback<F> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_some() {
            "Callback(set)"
        } else {
            "Callback(none)"
        })
    }
}

impl<F: ?Sized> PartialEq for Callback<F> {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (None, None) => true,
            (Some(a), Some(b)) => Rc::ptr_eq(a, b),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    /// A callback over an unsized argument.
    type Indices = Callback<dyn Fn(&[usize])>;

    #[test]
    fn holds_value_borrowed_and_unsized_arguments() {
        let seen = Rc::new(RefCell::new(Vec::<String>::new()));

        let mut by_value: Callback<dyn Fn(bool)> = Callback::none();
        by_value.call(true);
        let s = Rc::clone(&seen);
        by_value.set(Rc::new(move |v| s.borrow_mut().push(format!("{v}"))));
        by_value.call(true);

        let mut text: Callback<dyn Fn(&str)> = Callback::none();
        let s = Rc::clone(&seen);
        text.set(Rc::new(move |v: &str| s.borrow_mut().push(v.to_owned())));
        let owned = String::from("abc");
        text.call(owned.as_str());

        let mut slice: Indices = Callback::none();
        let s = Rc::clone(&seen);
        slice.set(Rc::new(move |v: &[usize]| {
            s.borrow_mut().push(format!("{v:?}"))
        }));
        let indices = vec![1, 2];
        slice.call(indices.as_slice());

        let mut unit: Callback<dyn Fn()> = Callback::none();
        let s = Rc::clone(&seen);
        unit.set(Rc::new(move || s.borrow_mut().push("()".into())));
        unit.call0();

        assert_eq!(*seen.borrow(), ["true", "abc", "[1, 2]", "()"]);
    }

    #[test]
    fn equal_only_when_unset_or_same_closure() {
        let mut a: Callback<dyn Fn(&str)> = Callback::none();
        let b: Callback<dyn Fn(&str)> = Callback::none();
        assert_eq!(a, b);
        a.set(Rc::new(|_: &str| {}));
        assert_ne!(a, b);
        assert_eq!(a, a.clone());
        let mut c: Callback<dyn Fn(&str)> = Callback::none();
        c.set(Rc::new(|_: &str| {}));
        assert_ne!(a, c, "another closure");
        assert_eq!(format!("{a:?}"), "Callback(set)");
        assert_eq!(format!("{b:?}"), "Callback(none)");
    }
}
