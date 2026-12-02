//! Registers an app's own URL scheme (`myapp://`) for the current
//! user, the way Windows expects ("Registering an Application to a URI
//! Scheme"): a key under `HKEY_CURRENT_USER\Software\Classes\<scheme>` with
//! an empty `URL Protocol` value, a `DefaultIcon` and a
//! `shell\open\command` that starts the executable with the URL as `"%1"`.
//! Per user, so no administrator rights; nothing else in the system changes.
//!
//! The keys and values are plain data ([`UrlSchemeRegistration::registry_values`]),
//! tested on every target. Only [`register_url_scheme`] and
//! [`unregister_url_scheme`] touch the registry, and only when the app or its
//! installer calls them; the engine never does.

use iron_platform::incoming_url::UrlSchemes;
use iron_platform::{PlatformError, PlatformResult};
use std::path::{Path, PathBuf};

/// One registry value to write under `HKEY_CURRENT_USER`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegistryValue {
    /// Key path relative to `HKEY_CURRENT_USER`.
    pub key: String,
    /// Value name; `None` is the key's default value.
    pub name: Option<String>,
    /// String data (`REG_SZ`).
    pub data: String,
}

/// What [`register_url_scheme`] writes for one scheme.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UrlSchemeRegistration {
    scheme: String,
    executable: PathBuf,
    description: Option<String>,
    icon: Option<(PathBuf, i32)>,
}

/// An absolute path that can sit between double quotes on a command line.
fn quotable(path: &Path) -> Option<String> {
    let text = path.to_str()?;
    let absolute = path.is_absolute() || looks_absolute(text);
    let clean = !text.chars().any(|c| c == '"' || c.is_control());
    (absolute && clean).then(|| text.to_owned())
}

/// `C:\...` or `\\server\...`, also when the tests run off Windows.
fn looks_absolute(text: &str) -> bool {
    let bytes = text.as_bytes();
    text.starts_with(r"\\")
        || (bytes.len() > 2
            && bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(1) == Some(&b':')
            && bytes.get(2) == Some(&b'\\'))
}

impl UrlSchemeRegistration {
    /// `scheme` (checked as [`UrlSchemes`] does: never `http`, `file`...)
    /// opened by `executable`, an absolute path without `"`.
    pub fn new(scheme: &str, executable: PathBuf) -> PlatformResult<Self> {
        let schemes = UrlSchemes::new([scheme])
            .map_err(|error| PlatformError::InvalidInput(error.to_string()))?;
        let scheme = schemes
            .iter()
            .next()
            .ok_or_else(|| PlatformError::InvalidInput("empty scheme".into()))?
            .to_owned();
        if quotable(&executable).is_none() {
            return Err(PlatformError::InvalidInput(
                "the executable must be an absolute path without quotes".into(),
            ));
        }
        Ok(Self {
            scheme,
            executable,
            description: None,
            icon: None,
        })
    }

    /// The name Windows shows for the scheme (`URL:<description>`); the
    /// scheme itself by default.
    pub fn with_description(mut self, description: impl Into<String>) -> Self {
        let description: String = description.into();
        self.description = Some(description.chars().filter(|c| !c.is_control()).collect());
        self
    }

    /// The icon resource (`path,index`); the executable's first icon by
    /// default. A path that is not absolute or has a quote is ignored.
    pub fn with_icon(mut self, path: PathBuf, index: i32) -> Self {
        if quotable(&path).is_some() {
            self.icon = Some((path, index));
        }
        self
    }

    /// The scheme, in lowercase.
    pub fn scheme(&self) -> &str {
        &self.scheme
    }

    /// `Software\Classes\<scheme>`, relative to `HKEY_CURRENT_USER`.
    pub fn registry_key(&self) -> String {
        format!(r"Software\Classes\{}", self.scheme)
    }

    /// Every value [`register_url_scheme`] writes.
    pub fn registry_values(&self) -> Vec<RegistryValue> {
        let root = self.registry_key();
        let exe = quotable(&self.executable).unwrap_or_default();
        let (icon_path, icon_index) = match &self.icon {
            Some((path, index)) => (quotable(path).unwrap_or_else(|| exe.clone()), *index),
            None => (exe.clone(), 0),
        };
        let value = |key: String, name: Option<&str>, data: String| RegistryValue {
            key,
            name: name.map(str::to_owned),
            data,
        };
        vec![
            value(
                root.clone(),
                None,
                format!(
                    "URL:{}",
                    self.description.as_deref().unwrap_or(&self.scheme)
                ),
            ),
            value(root.clone(), Some("URL Protocol"), String::new()),
            value(
                format!(r"{root}\DefaultIcon"),
                None,
                format!("\"{icon_path}\",{icon_index}"),
            ),
            value(
                format!(r"{root}\shell\open\command"),
                None,
                format!("\"{exe}\" \"%1\""),
            ),
        ]
    }
}

/// Writes `registration` under `HKEY_CURRENT_USER` (no administrator
/// rights). Call it from the app's first run or its installer, never from
/// tests. Existing values of the scheme are overwritten.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub fn register_url_scheme(registration: &UrlSchemeRegistration) -> PlatformResult<()> {
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{
        RegCloseKey, RegCreateKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
        REG_OPTION_NON_VOLATILE, REG_SZ,
    };
    for value in registration.registry_values() {
        let key = wide(&value.key);
        let mut handle: HKEY = std::ptr::null_mut();
        // SAFETY: `key` is a NUL-terminated UTF-16 buffer that outlives the
        // call; `handle` is written by the call and closed below.
        let status = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                0,
                std::ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                std::ptr::null(),
                &mut handle,
                std::ptr::null_mut(),
            )
        };
        if status != ERROR_SUCCESS {
            return Err(PlatformError::Failed(format!(
                "RegCreateKeyExW({}) failed: {status}",
                value.key
            )));
        }
        let name = value.name.as_deref().map(wide);
        let data = wide(&value.data);
        let bytes = u32::try_from(data.len() * 2).unwrap_or(u32::MAX);
        // SAFETY: `handle` is the open key above; the name (or null for the
        // default value) and the data are NUL-terminated UTF-16 buffers, and
        // `bytes` is the data size including its terminator.
        let status = unsafe {
            RegSetValueExW(
                handle,
                name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()),
                0,
                REG_SZ,
                data.as_ptr().cast(),
                bytes,
            )
        };
        // SAFETY: closes the key opened above, once.
        unsafe { RegCloseKey(handle) };
        if status != ERROR_SUCCESS {
            return Err(PlatformError::Failed(format!(
                "RegSetValueExW({}) failed: {status}",
                value.key
            )));
        }
    }
    Ok(())
}

/// Removes `HKEY_CURRENT_USER\Software\Classes\<scheme>` and everything under
/// it (uninstall). A scheme that was never registered is not an error. The
/// scheme is checked first, so an empty or odd name can never remove
/// `Software\Classes` itself.
#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
pub fn unregister_url_scheme(scheme: &str) -> PlatformResult<()> {
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{RegDeleteTreeW, HKEY_CURRENT_USER};
    let schemes = UrlSchemes::new([scheme])
        .map_err(|error| PlatformError::InvalidInput(error.to_string()))?;
    let Some(scheme) = schemes.iter().next() else {
        return Err(PlatformError::InvalidInput("empty scheme".into()));
    };
    let key = wide(&format!(r"Software\Classes\{scheme}"));
    // SAFETY: `key` is a NUL-terminated UTF-16 buffer naming a subkey of
    // HKEY_CURRENT_USER; the call only deletes that subtree.
    let status = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
    if status == ERROR_SUCCESS || status == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(PlatformError::Failed(format!(
            "RegDeleteTreeW failed: {status}"
        )))
    }
}

#[cfg(target_os = "windows")]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
