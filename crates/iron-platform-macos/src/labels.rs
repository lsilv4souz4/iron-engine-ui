//! Message button labels in the user's language. AppKit does not expose
//! the system's default titles, so the table covers the most common languages
//! and falls back to English.

use iron_platform::MessageButtons;

/// Labels of one language: OK, Cancel, Yes, No.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Labels {
    pub(crate) ok: &'static str,
    pub(crate) cancel: &'static str,
    pub(crate) yes: &'static str,
    pub(crate) no: &'static str,
}

const EN: Labels = Labels {
    ok: "OK",
    cancel: "Cancel",
    yes: "Yes",
    no: "No",
};

/// Table by preferred language code (`pt-BR`, `es_ES`, `fr`...).
pub(crate) fn labels_for(language: &str) -> Labels {
    let code = language
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match code.as_str() {
        "pt" => Labels {
            ok: "OK",
            cancel: "Cancelar",
            yes: "Sim",
            no: "Não",
        },
        "es" => Labels {
            ok: "Aceptar",
            cancel: "Cancelar",
            yes: "Sí",
            no: "No",
        },
        "fr" => Labels {
            ok: "OK",
            cancel: "Annuler",
            yes: "Oui",
            no: "Non",
        },
        "de" => Labels {
            ok: "OK",
            cancel: "Abbrechen",
            yes: "Ja",
            no: "Nein",
        },
        "it" => Labels {
            ok: "OK",
            cancel: "Annulla",
            yes: "Sì",
            no: "No",
        },
        _ => EN,
    }
}

/// Labels of the Window menu: the menu, Minimize, Zoom, Close.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct WindowMenuLabels {
    pub(crate) menu: &'static str,
    pub(crate) minimize: &'static str,
    pub(crate) zoom: &'static str,
    pub(crate) close: &'static str,
}

const WINDOW_EN: WindowMenuLabels = WindowMenuLabels {
    menu: "Window",
    minimize: "Minimize",
    zoom: "Zoom",
    close: "Close",
};

/// Window menu by preferred language code, with English as the fallback.
pub(crate) fn window_menu_labels_for(language: &str) -> WindowMenuLabels {
    let code = language
        .split(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    match code.as_str() {
        "pt" => WindowMenuLabels {
            menu: "Janela",
            minimize: "Minimizar",
            zoom: "Zoom",
            close: "Fechar",
        },
        "es" => WindowMenuLabels {
            menu: "Ventana",
            minimize: "Minimizar",
            zoom: "Zoom",
            close: "Cerrar",
        },
        "fr" => WindowMenuLabels {
            menu: "Fenêtre",
            minimize: "Placer dans le Dock",
            zoom: "Réduire/agrandir",
            close: "Fermer",
        },
        "de" => WindowMenuLabels {
            menu: "Fenster",
            minimize: "Im Dock ablegen",
            zoom: "Zoomen",
            close: "Schließen",
        },
        "it" => WindowMenuLabels {
            menu: "Finestra",
            minimize: "Contrai",
            zoom: "Zoom",
            close: "Chiudi",
        },
        _ => WINDOW_EN,
    }
}

/// Buttons in `NSAlert` order (the first is the default, on the right).
pub(crate) fn button_titles(buttons: MessageButtons, labels: Labels) -> Vec<&'static str> {
    match buttons {
        MessageButtons::Ok => vec![labels.ok],
        MessageButtons::OkCancel => vec![labels.ok, labels.cancel],
        MessageButtons::YesNo => vec![labels.yes, labels.no],
    }
}

/// Answer by the index of the chosen button (0 = first).
pub(crate) fn response_for(
    buttons: MessageButtons,
    index: usize,
) -> iron_platform::MessageResponse {
    use iron_platform::MessageResponse as R;
    match (buttons, index) {
        (MessageButtons::Ok, _) => R::Ok,
        (MessageButtons::OkCancel, 0) => R::Ok,
        (MessageButtons::OkCancel, _) => R::Cancel,
        (MessageButtons::YesNo, 0) => R::Yes,
        (MessageButtons::YesNo, _) => R::No,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use iron_platform::MessageResponse;

    #[test]
    fn languages_pick_their_labels_and_unknown_falls_back_to_english() {
        assert_eq!(labels_for("pt-BR").cancel, "Cancelar");
        assert_eq!(labels_for("es_ES").ok, "Aceptar");
        assert_eq!(labels_for("de").no, "Nein");
        assert_eq!(labels_for("ja-JP"), EN);
        assert_eq!(labels_for(""), EN);
    }

    #[test]
    fn window_menu_follows_the_language_and_falls_back_to_english() {
        assert_eq!(window_menu_labels_for("pt-BR").menu, "Janela");
        assert_eq!(window_menu_labels_for("pt_PT").minimize, "Minimizar");
        assert_eq!(window_menu_labels_for("de").close, "Schließen");
        assert_eq!(window_menu_labels_for("ja"), WINDOW_EN);
    }

    #[test]
    fn button_order_puts_the_default_first() {
        let pt = labels_for("pt-BR");
        assert_eq!(button_titles(MessageButtons::YesNo, pt), ["Sim", "Não"]);
        assert_eq!(
            button_titles(MessageButtons::OkCancel, pt),
            ["OK", "Cancelar"]
        );
        assert_eq!(
            button_titles(MessageButtons::OkCancel, labels_for("es")),
            ["Aceptar", "Cancelar"]
        );
        assert_eq!(button_titles(MessageButtons::Ok, EN), ["OK"]);
    }

    #[test]
    fn button_index_maps_back_to_the_response() {
        assert_eq!(response_for(MessageButtons::YesNo, 0), MessageResponse::Yes);
        assert_eq!(response_for(MessageButtons::YesNo, 1), MessageResponse::No);
        assert_eq!(
            response_for(MessageButtons::OkCancel, 1),
            MessageResponse::Cancel
        );
        assert_eq!(response_for(MessageButtons::Ok, 5), MessageResponse::Ok);
    }
}
