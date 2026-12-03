//! Gallery review, item 8: field validation by regular expression.

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_components::widgets::Md3TextField;

#[test]
fn pattern_revalidates_while_typing() -> Result<(), iron_engine_core::html5::pattern::PatternError>
{
    let mut cpf = Md3TextField::new("CPF")
        .with_pattern(r"\d{3}\.\d{3}\.\d{3}-\d{2}", "Use 000.000.000-00")?;
    assert!(cpf.paste_text("123.456"));
    assert!(cpf.validity().pattern_mismatch);
    assert_eq!(cpf.error_text(), Some("Use 000.000.000-00"));
    assert!(cpf.paste_text(".789-09"));
    assert!(cpf.validity().valid());
    assert_eq!(cpf.error_text(), None);
    Ok(())
}

#[test]
fn invalid_pattern_is_reported() {
    assert!(Md3TextField::new("x").with_pattern("[a-", "erro").is_err());
}
