//! Brazilian Portuguese translations of the gallery texts, one table per
//! area: (English, Portuguese).
mod actions;
mod animation;
mod app;
mod containment;
mod data;
mod foundations;
mod inputs;
mod media;
mod navigation;
mod overlays;
mod root;
mod text;

/// Every table, in no particular order.
pub(super) const TABLES: &[&[(&str, &str)]] = &[
    app::ENTRIES,
    root::ENTRIES,
    containment::ENTRIES,
    inputs::ENTRIES,
    animation::ENTRIES,
    media::ENTRIES,
    overlays::ENTRIES,
    foundations::ENTRIES,
    actions::ENTRIES,
    data::ENTRIES,
    text::ENTRIES,
    navigation::ENTRIES,
];
