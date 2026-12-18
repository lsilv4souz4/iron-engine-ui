//! Small JSON value and writer: [`Json`] lives in
//! `iron_engine_runtime::common::json`, next to the reader (strict RFC 8259,
//! line and column in errors). Limits: 1 MiB input, nesting depth 64.
//! Numbers are `f64`.

pub use iron_engine_runtime::common::json::{Json, JsonParseError};

#[cfg(test)]
mod tests {
    #[test]
    fn r64_load_str_reports_the_real_line() {
        use crate::declarative::{load_str, Format, ScreenLoadError};
        let result = load_str("{\n\"a\": 1,\n\"b\": \"abc", Format::Json);
        assert!(
            matches!(result, Err(ScreenLoadError::Json(_))),
            "{result:?}"
        );
        if let Err(ScreenLoadError::Json(error)) = result {
            assert_eq!(error.line, 3, "{error}");
        }
    }

    /// Audit 84, finding 3: the loader kept the line in a field and the
    /// column inside the text, with no offset and no `source()`. It now
    /// carries the reader's own error, whole.
    #[test]
    fn load_errors_keep_the_reader_error_with_line_column_and_offset() -> Result<(), String> {
        use crate::declarative::{load_str, Format, ScreenLoadError};
        use std::error::Error as _;
        let text = "{\n  \"a\": 1,\n  \"b\": }";
        let direct = super::Json::parse(text).err();
        let error = load_str(text, Format::Json).err().ok_or("must fail")?;
        assert_eq!(Some(error.clone()), direct.map(ScreenLoadError::Json));
        let parse = error
            .source()
            .and_then(|s| s.downcast_ref::<super::JsonParseError>())
            .ok_or_else(|| format!("source() is the JsonParseError: {error:?}"))?;
        assert_eq!((parse.line, parse.column), (3, 8));
        assert_eq!(Some(parse.offset), text.find('}'));
        assert_eq!(error.position(), Some((3, 8)));

        let toml = load_str("a = 1\nb = \n", Format::Toml)
            .err()
            .ok_or("must fail")?;
        assert!(matches!(toml, ScreenLoadError::Toml(_)), "{toml:?}");
        assert_eq!(toml.position(), Some((2, 5)));
        assert!(toml.source().is_some());
        Ok(())
    }
}
