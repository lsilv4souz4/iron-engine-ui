//! Text of a panic payload.

use std::any::Any;

/// The message inside a panic payload: the `&'static str` of `panic!("text")`
/// or the `String` of `panic!("{x}")`. `None` for any other payload type, so
/// each caller keeps its own fallback text.
pub fn panic_text(payload: &(dyn Any + Send)) -> Option<&str> {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
}

#[cfg(test)]
mod tests {
    use super::panic_text;

    #[test]
    fn reads_str_and_string_payloads_and_nothing_else() {
        let literal: Box<dyn std::any::Any + Send> = Box::new("boom");
        let formatted: Box<dyn std::any::Any + Send> = Box::new(format!("boom {}", 1));
        let other: Box<dyn std::any::Any + Send> = Box::new(7_u32);
        assert_eq!(panic_text(literal.as_ref()), Some("boom"));
        assert_eq!(panic_text(formatted.as_ref()), Some("boom 1"));
        assert_eq!(panic_text(other.as_ref()), None);
    }
}
