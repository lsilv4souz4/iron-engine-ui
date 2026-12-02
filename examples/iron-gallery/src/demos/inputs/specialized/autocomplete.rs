//! Autocomplete with a synchronous source (a list of countries) and a
//! simulated asynchronous source (the answer comes 300 ms later, through
//! `MainHandle::run_after`).

use crate::demos::common::page;
use crate::i18n::tr;
use std::time::Duration;

use iron_engine_ui::prelude::*;
use iron_engine_ui::widgets::{
    match_range, Md3Autocomplete, Suggestion, SuggestionSource, TextFieldVariant,
};

const COUNTRIES: [&str; 20] = [
    "Angola",
    "Argentina",
    "Belgium",
    "Bolivia",
    "Brazil",
    "Canada",
    "Chile",
    "China",
    "Colombia",
    "Ecuador",
    "France",
    "Germany",
    "Italy",
    "Japan",
    "Mexico",
    "Paraguay",
    "Portugal",
    "Spain",
    "United States",
    "Uruguay",
];

fn filter(query: &str) -> Vec<Suggestion> {
    COUNTRIES
        .iter()
        .filter(|c| match_range(c, query).is_some())
        .map(|c| Suggestion::new(*c))
        .collect()
}

/// Demo page for `Md3Autocomplete`.
pub fn autocomplete_demo() -> Box<dyn Widget> {
    let mut root = page();
    root.style.flex_shrink = 0.0;
    root.add_child(Md3Text::new(
        tr("Autocomplete: the query waits for 1 character and 150 ms without typing (conductor timer). Arrows walk the list, Enter accepts, Esc closes and then clears."),
    ));
    root.add_child(
        Md3Autocomplete::new(tr("Country"))
            .with_delay_ms(150)
            .with_supporting_text(tr("Synchronous source"))
            .with_source(SuggestionSource::from_list(COUNTRIES)),
    );
    root.add_child(
        Md3Autocomplete::new(tr("Country (simulated server)"))
            .with_variant(TextFieldVariant::Filled)
            .with_min_length(2)
            .with_delay_ms(250)
            .with_supporting_text(tr(
                "Asynchronous source: answer 300 ms later, at least 2 letters",
            ))
            .with_source(SuggestionSource::callback(
                |query, responder| match current_main_handle() {
                    Some(handle) => {
                        let job = handle.run_after(Duration::from_millis(300), move |_| {
                            responder.respond(filter(&query))
                        });
                        if let Ok(timer) = job {
                            timer.detach();
                        }
                    }
                    None => responder.respond(filter(&query)),
                },
            )),
    );
    Box::new(root)
}
