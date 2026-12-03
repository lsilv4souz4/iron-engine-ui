//! `store!`, a plain struct of state and its reactive twin with one
//! signal per field, so a change to one field wakes only who reads it.

/// Declares a data struct and a reactive store with one
/// [`Signal`](crate::core::graph::Signal) per field. Changing a field
/// notifies only the readers of that field; reading the whole store with
/// `snapshot` depends on every field.
///
/// The store is `Copy` (signal handles). Its signals belong to the owner
/// current when `new` runs, or to `owner` with `new_in`. Every field type
/// must be `Clone + PartialEq + 'static`.
///
/// ```
/// use iron_engine_core::core::graph::{Effect, Signal};
/// use std::{cell::Cell, rc::Rc};
///
/// iron_engine_core::store! {
///     #[derive(Clone, Debug, PartialEq)]
///     pub struct User => UserStore {
///         pub name: String,
///         pub age: u32,
///     }
/// }
///
/// let user = UserStore::new(User { name: "Ana".into(), age: 30 });
/// let runs = Rc::new(Cell::new(0));
/// let r = runs.clone();
/// let _e = Effect::new(move || {
///     let _ = user.name.get();
///     r.set(r.get() + 1);
/// });
/// user.age.set(31); // the effect reads only `name`: it does not run
/// assert_eq!(runs.get(), 1);
/// user.replace(User { name: "Bia".into(), age: 40 });
/// assert_eq!(runs.get(), 2);
/// assert_eq!(user.snapshot(), Some(User { name: "Bia".into(), age: 40 }));
/// ```
#[macro_export]
macro_rules! store {
    (
        $(#[$meta:meta])*
        $vis:vis struct $data:ident => $store:ident {
            $( $(#[$fmeta:meta])* $fvis:vis $field:ident : $ty:ty ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        $vis struct $data {
            $( $(#[$fmeta])* $fvis $field : $ty ),*
        }

        #[doc = concat!("Reactive store of [`", stringify!($data), "`]: one signal per field.")]
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        $vis struct $store {
            $(
                #[doc = concat!("Signal of `", stringify!($field), "`.")]
                $fvis $field : $crate::core::graph::Signal<$ty>
            ),*
        }

        #[allow(dead_code)]
        impl $store {
            /// The signals, created in the current owner.
            #[track_caller]
            $vis fn new(data: $data) -> Self {
                Self { $( $field : $crate::core::graph::Signal::new(data.$field) ),* }
            }

            /// The signals, created in `owner`.
            #[track_caller]
            $vis fn new_in(owner: &$crate::core::graph::Owner, data: $data) -> Self {
                owner.run(|| Self::new(data))
            }

            /// A copy of every field (tracked: depends on all of them).
            /// `None` once the signals were disposed.
            $vis fn snapshot(&self) -> ::core::option::Option<$data> {
                ::core::option::Option::Some($data {
                    $( $field : self.$field.try_get()? ),*
                })
            }

            /// Writes every field in one batch; only fields whose value
            /// changed notify.
            $vis fn replace(&self, data: $data) {
                $crate::core::graph::batch(|| {
                    $( self.$field.set_if_changed(data.$field); )*
                });
            }
        }
    };
}
