//! Storage in the app's private folder (`Context.getFilesDir()`), in
//! `<files>/<application>/<key>`. The folder is read once per process; it
//! does not change while the app exists and disappears when it is uninstalled.

use crate::AndroidPlatform;
use iron_platform::storage::is_portable_component;
use iron_platform::{FileStorage, KeyValueStorage, PlatformError, PlatformResult, StorageProvider};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

/// Root of an application inside the private folder, validating the name.
pub(crate) fn app_root(files_dir: &Path, application: &str) -> PlatformResult<PathBuf> {
    if !is_portable_component(application) {
        return Err(PlatformError::InvalidInput(
            "invalid application name".into(),
        ));
    }
    Ok(files_dir.join(application))
}

/// The private folder, stored only after a successful read.
fn files_dir() -> PlatformResult<PathBuf> {
    static FILES_DIR: OnceLock<PathBuf> = OnceLock::new();
    if let Some(dir) = FILES_DIR.get() {
        return Ok(dir.clone());
    }
    let dir = read_files_dir()?;
    Ok(FILES_DIR.get_or_init(|| dir).clone())
}

impl StorageProvider for AndroidPlatform {
    fn open(&self, application: &str) -> PlatformResult<Arc<dyn KeyValueStorage>> {
        let root = app_root(&files_dir()?, application)?;
        Ok(Arc::new(FileStorage::new(root)))
    }
}

#[cfg(not(target_os = "android"))]
fn read_files_dir() -> PlatformResult<PathBuf> {
    Err(crate::off_android("armazenamento"))
}

#[cfg(target_os = "android")]
fn read_files_dir() -> PlatformResult<PathBuf> {
    crate::native::with_activity("armazenamento", |env, activity| {
        let file = env
            .call_method(activity, "getFilesDir", "()Ljava/io/File;", &[])?
            .l()?;
        let path = env
            .call_method(&file, "getAbsolutePath", "()Ljava/lang/String;", &[])?
            .l()?;
        let path: String = env.get_string(&path.into())?.into();
        Ok(PathBuf::from(path))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn application_names_are_checked_inside_the_private_folder() {
        let files = Path::new("/data/user/0/app/files");
        assert_eq!(app_root(files, "iron").ok(), Some(files.join("iron")));
        assert!(app_root(files, "../fora").is_err());
        assert!(app_root(files, "").is_err());
    }
}
