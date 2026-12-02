//! Declarative screens loaded at run time from JSON or a TOML subset
//! (feature `declarative`).
//!
//! A screen describes pages of components with props, bindings to named state
//! and actions (see [`schema`](crate::declarative::schema) for the format).
//! [`load`](crate::declarative::load) reads a file,
//! [`load_str`](crate::declarative::load_str) text; both validate the whole document and report every error
//! with its path. [`Session`](crate::declarative::Session) turns a [`Screen`](crate::declarative::Screen) into widgets, owns the state
//! signals, delivers [`Event`](crate::declarative::Event)s and handles theme and navigation; the C ABI
//! (`iron-ffi`), the Python bindings and the browser exports sit on top of it.
//!
//! ```
//! use iron_engine_ui::declarative::{load_str, Format, Session};
//! let screen = load_str(r#"{"state":{"n":"Ana"},
//!     "root":{"type":"text","text":"Hello, {n}!"}}"#, Format::Json).unwrap();
//! let session = Session::new(screen);
//! session.set_text("n", "Bia").unwrap();
//! assert_eq!(session.get_text("n").unwrap(), "Bia");
//! let _root = session.root_widget();
//! ```

#[cfg(test)]
mod hot_reload_tests;
pub mod json;
pub mod layout_spec;
mod locate;
#[cfg(test)]
mod r64_tests;
pub mod schema;
mod session;
pub mod toml;
#[cfg(not(target_arch = "wasm32"))]
mod watch;

pub use layout_spec::{LayoutSpec, SidesSpec, LAYOUT_KEYS};
pub use schema::{
    color_from_text, variant_from_index, variant_from_name, Node, NodeKind, Page, SchemaError,
    Screen, StateValue, ThemeSpec, SCHEMA_VERSION,
};
pub use session::{
    theme_config, Event, EventKind, ReloadReport, Session, SessionError, WeakSession,
};
#[cfg(not(target_arch = "wasm32"))]
pub use watch::{watch, watch_theme, HotReload};

/// Source format.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    /// JSON format (`.json`).
    Json,
    /// TOML format (supported subset, `.toml`).
    Toml,
}

impl Format {
    /// From a file extension (`json`, `toml`).
    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "json" => Some(Self::Json),
            "toml" => Some(Self::Toml),
            _ => None,
        }
    }
}

/// Why a screen could not be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ScreenLoadError {
    /// The file could not be read.
    Io(String),
    /// Unknown file extension.
    UnknownFormat(String),
    /// Syntax error, with the 1-based line when known.
    Parse {
        /// Line (1-based) of the error.
        line: usize,
        /// Error description.
        message: String,
    },
    /// Valid syntax, invalid screen: every problem found.
    Schema(Vec<SchemaError>),
}

impl std::fmt::Display for ScreenLoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "cannot read screen: {e}"),
            Self::UnknownFormat(p) => write!(f, "unknown screen format: {p} (use .json or .toml)"),
            Self::Parse { line, message } => write!(f, "line {line}: {message}"),
            Self::Schema(errors) => {
                for (i, e) in errors.iter().enumerate() {
                    if i > 0 {
                        f.write_str("\n")?;
                    }
                    write!(f, "{e}")?;
                }
                Ok(())
            }
        }
    }
}

impl std::error::Error for ScreenLoadError {}

/// Syntax of `text` as a value; the error says line and column.
fn parse_document(text: &str, format: Format) -> Result<json::Json, ScreenLoadError> {
    match format {
        Format::Json => json::Json::parse_located(text).map_err(|e| ScreenLoadError::Parse {
            line: e.line,
            message: format!("{} (column {})", e.message, e.column),
        }),
        Format::Toml => toml::parse(text).map_err(|e| ScreenLoadError::Parse {
            line: e.line,
            message: format!("{} (column {})", e.message, e.column),
        }),
    }
}

/// Parses and validates `text`. Every error carries its line and column in
/// `text` (schema errors through [`SchemaError::line`] and
/// [`SchemaError::column`]).
pub fn load_str(text: &str, format: Format) -> Result<Screen, ScreenLoadError> {
    let doc = parse_document(text, format)?;
    Screen::from_value(&doc).map_err(|mut errors| {
        locate::locate_errors(text, format, &mut errors);
        ScreenLoadError::Schema(errors)
    })
}

/// Parses a theme file: the same keys as a screen's `theme` table
/// (`preset`, `seed`, `variant`, `dark`, `contrast`) at the top level. Hot
/// reload of theme tokens ([`watch_theme`]). Errors point into `text`.
pub fn load_theme_str(text: &str, format: Format) -> Result<ThemeSpec, ScreenLoadError> {
    let doc = parse_document(text, format)?;
    ThemeSpec::from_value(&doc).map_err(|mut errors| {
        locate::locate_errors(text, format, &mut errors);
        ScreenLoadError::Schema(errors)
    })
}

/// Reads a screen or theme file, refusing one over [`json::MAX_INPUT`] bytes
/// by its size, before reading it (and never reading more than the limit if
/// the file grows meanwhile).
pub(crate) fn read_limited(path: &std::path::Path) -> Result<String, String> {
    use std::io::Read as _;
    let limit = json::MAX_INPUT as u64;
    let too_large = |size: String| {
        format!("the file is {size}larger than the {limit} byte limit for screen files")
    };
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    if let Ok(meta) = file.metadata() {
        if meta.len() > limit {
            return Err(too_large(format!("{} bytes, ", meta.len())));
        }
    }
    let mut text = String::new();
    file.take(limit + 1)
        .read_to_string(&mut text)
        .map_err(|e| e.to_string())?;
    if text.len() as u64 > limit {
        return Err(too_large(String::new()));
    }
    Ok(text)
}

/// Reads, parses and validates a `.json` or `.toml` file. A file larger than
/// [`json::MAX_INPUT`] bytes is refused by its size, without reading it.
pub fn load(path: impl AsRef<std::path::Path>) -> Result<Screen, ScreenLoadError> {
    let path = path.as_ref();
    let format = Format::from_path(path)
        .ok_or_else(|| ScreenLoadError::UnknownFormat(path.display().to_string()))?;
    let text = read_limited(path).map_err(ScreenLoadError::Io)?;
    load_str(&text, format)
}

/// Loads `path` and runs it in a native window (blocking). In debug builds
/// the file is watched and reloaded on save (see [`watch`]).
#[cfg(all(not(target_arch = "wasm32"), feature = "native-host"))]
pub fn run_file(
    path: impl AsRef<std::path::Path>,
    width: u32,
    height: u32,
) -> Result<(), Box<dyn std::error::Error>> {
    let session = Session::new(load(path.as_ref())?);
    let app = session.app(width, height);
    let _reload = watch(&session, path.as_ref());
    app.run()
}
