//! # iron_engine JavaScript / Web APIs module
//!
//! W3C events with propagation phases, Observers (Resize/Intersection),
//! Storage and History Router.

pub mod events;
#[doc(hidden)]
pub mod observers;
/// In-memory key/value and history models, kept for experiments; nothing in
/// the library uses or persists them.
#[doc(hidden)]
pub mod storage_and_router;

pub use events::{DomEvent, DomEventKind, EventPhase};
#[doc(hidden)]
pub use observers::{IntersectionObserverEntry, ResizeObserverEntry};
#[doc(hidden)]
pub use storage_and_router::{HistoryRouter, WebStorage};
