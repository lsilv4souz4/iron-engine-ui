//! The component catalog for agents: every public widget of the component
//! crates with its constructors, properties, events, accepted values,
//! accessibility roles and the gallery page that shows it.
//!
//! `catalog.json` is generated from the source by `tests/catalog.rs` and
//! checked against it there; it is served as `iron://ui/catalog` (the index)
//! and `iron://ui/catalog/<Name>` (one component).

use crate::json::Json;

const CATALOG: &str = include_str!("catalog.json");

/// Resource URI of the catalog index.
pub const URI_CATALOG: &str = "iron://ui/catalog";

fn components() -> Vec<Json> {
    Json::parse(CATALOG)
        .ok()
        .and_then(|catalog| {
            catalog
                .get("components")
                .and_then(Json::as_array)
                .map(<[Json]>::to_vec)
        })
        .unwrap_or_default()
}

/// The index: name, crate, summary and roles of each component, and how to
/// read one in full.
pub(crate) fn index() -> String {
    let list = components()
        .into_iter()
        .map(|c| {
            let field = |key: &str| c.get(key).cloned().unwrap_or(Json::Null);
            Json::object([
                ("name", field("name")),
                ("crate", field("crate")),
                ("summary", field("summary")),
                ("roles", field("roles")),
            ])
        })
        .collect();
    Json::object([
        (
            "read",
            Json::str("iron://ui/catalog/<name> gives one component in full: constructors, properties, events, accepted values, pages and an example"),
        ),
        ("components", Json::Array(list)),
    ])
    .to_text()
}

/// One component in full, by its type name.
pub(crate) fn entry(name: &str) -> Option<String> {
    components()
        .into_iter()
        .find(|c| c.get("name").and_then(Json::as_str) == Some(name))
        .map(|c| c.to_text())
}
