//! XDG portal data (`org.freedesktop.portal.*`) in pure form, without
//! D-Bus: configuration values, request to the file picker and the
//! conversion of the response into paths. The conversation with the bus lives in
//! `dbus.rs`; here everything is testable on any system.

use iron_platform::{PlatformError, PlatformResult};
use std::path::{Path, PathBuf};

/// Value of a portal setting, already without the variant layers.
/// Outside Linux the bus does not exist and only tests build values.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Setting {
    /// Unsigned integer (`u`), such as `color-scheme` and `contrast`.
    Uint(u32),
    /// Real number (`d`), such as `text-scaling-factor`.
    Double(f64),
    /// Boolean (`b`), such as `enable-animations`.
    Bool(bool),
    /// Text (`s`), such as GNOME's `color-scheme`.
    Text(String),
    /// Structure of only reals, such as `accent-color` (`(ddd)`).
    Doubles(Vec<f64>),
    /// List of strings (`as`), such as the picker response's `uris`.
    Texts(Vec<String>),
    /// Any other type; treated as "unknown".
    Other,
}

/// Settings read, as `(namespace, key, value)`.
pub(crate) type Settings = Vec<(String, String, Setting)>;

/// Value of `namespace`/`key` in a portal read.
pub(crate) fn lookup<'a>(
    settings: &'a Settings,
    namespace: &str,
    key: &str,
) -> Option<&'a Setting> {
    settings
        .iter()
        .find(|(ns, k, _)| ns == namespace && k == key)
        .map(|(_, _, value)| value)
}

/// Request to `org.freedesktop.portal.FileChooser`, as plain data.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChooserRequest {
    /// `SaveFile` instead of `OpenFile`.
    pub(crate) save: bool,
    /// Window title.
    pub(crate) title: String,
    /// `multiple` option (`OpenFile` only).
    pub(crate) multiple: bool,
    /// `directory` option (`OpenFile` only, portal version 3 or later).
    pub(crate) directory: bool,
    /// `current_folder` option: path bytes terminated by NUL (`ay`).
    pub(crate) folder: Vec<u8>,
    /// `current_name` option (`SaveFile` only).
    pub(crate) name: Option<String>,
    /// `filters` option (`a(sa(us))`): label and patterns; `0` is the glob pattern.
    pub(crate) filters: Vec<(String, Vec<(u32, String)>)>,
}

/// Result of an attempt to use the portal picker.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ChooserOutcome {
    /// Portal absent or without the requested feature: use `zenity`/`kdialog`.
    Unavailable,
    /// `Request.Response` signal answer: code and `uris`.
    Answered(u32, Vec<String>),
    /// The portal accepted the request, but the response did not arrive.
    Broken(String),
}

/// Bytes of `path` (on Unix, the exact bytes of the name).
pub(crate) fn path_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        path.as_os_str().as_bytes().to_vec()
    }
    #[cfg(not(unix))]
    {
        path.to_string_lossy().into_owned().into_bytes()
    }
}

fn path_from_bytes(bytes: Vec<u8>) -> Option<PathBuf> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(bytes).ok().map(PathBuf::from)
    }
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

/// Path of a `file://` URI (with `%XX` decoded). Only accepts an
/// empty host or `localhost`; another scheme, another host or malformed `%`: `None`.
pub(crate) fn path_from_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let path = match rest.find('/') {
        Some(0) => rest,
        Some(at) if &rest[..at] == "localhost" => &rest[at..],
        _ => return None,
    };
    let mut raw = path.bytes();
    let mut bytes = Vec::with_capacity(path.len());
    while let Some(byte) = raw.next() {
        if byte == b'%' {
            let high = hex(raw.next()?)?;
            let low = hex(raw.next()?)?;
            bytes.push(high << 4 | low);
        } else {
            bytes.push(byte);
        }
    }
    path_from_bytes(bytes)
}

/// Paths of a picker response: `0` chose, `1` cancelled (empty
/// list), any other code is a failure. A URI that is not a local file is a failure.
pub(crate) fn paths_from_response(code: u32, uris: &[String]) -> PlatformResult<Vec<PathBuf>> {
    match code {
        0 => uris
            .iter()
            .map(|uri| {
                path_from_file_uri(uri).ok_or_else(|| {
                    PlatformError::Failed(format!(
                        "the portal returned a URI outside file://: {uri}"
                    ))
                })
            })
            .collect(),
        1 => Ok(Vec::new()),
        _ => Err(PlatformError::Failed(
            "the portal file chooser ended with an error".into(),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_uris_decode_to_local_paths() {
        assert_eq!(
            path_from_file_uri("file:///home/u/a%20b/%27x%27.txt"),
            Some(PathBuf::from("/home/u/a b/'x'.txt"))
        );
        assert_eq!(
            path_from_file_uri("file://localhost/tmp/%C3%A7"),
            Some(PathBuf::from("/tmp/ç"))
        );
        assert_eq!(path_from_file_uri("file://outro/tmp/a"), None);
        assert_eq!(path_from_file_uri("https://x/a"), None);
        assert_eq!(path_from_file_uri("file:///a%2"), None);
        assert_eq!(path_from_file_uri("file:///a%zz"), None);
    }

    #[test]
    fn responses_map_to_paths_cancellation_and_failure() {
        let uris = vec![
            "file:///a/x.png".to_owned(),
            "file:///a/y%20z.png".to_owned(),
        ];
        assert_eq!(
            paths_from_response(0, &uris).ok(),
            Some(vec![PathBuf::from("/a/x.png"), PathBuf::from("/a/y z.png")])
        );
        assert_eq!(paths_from_response(1, &uris).ok(), Some(Vec::new()));
        assert!(paths_from_response(2, &[]).is_err());
        assert!(paths_from_response(0, &["sftp://h/a".to_owned()]).is_err());
    }

    #[test]
    fn lookup_finds_namespace_and_key() {
        let settings: Settings = vec![
            ("a".into(), "k".into(), Setting::Uint(1)),
            ("b".into(), "k".into(), Setting::Bool(true)),
        ];
        assert_eq!(lookup(&settings, "b", "k"), Some(&Setting::Bool(true)));
        assert_eq!(lookup(&settings, "a", "x"), None);
    }
}
