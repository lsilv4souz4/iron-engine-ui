//! macOS packages (`.app` bundle and the Mac App Store `.pkg`): structure
//! only (decision U7: "macOS as structure, without acceptance").
//! [`MacAppBuilder::build`] returns [`ExportError::Unsupported`] until macOS
//! is covered.
//!
//! `tools/iron` (`iron bundle --macos`) already lays out a `.app` and signs
//! it with `codesign` on a Mac; this module is where the same layout will be
//! written in Rust, with the store's rules.
//!
//! The `.app` bundle:
//!
//! ```text
//! App.app/Contents/Info.plist            CFBundleIdentifier, CFBundleExecutable,
//!                                        CFBundleShortVersionString, CFBundleVersion,
//!                                        LSMinimumSystemVersion, LSApplicationCategoryType,
//!                                        CFBundleIconFile or CFBundleIconName
//! App.app/Contents/PkgInfo               "APPL????"
//! App.app/Contents/MacOS/App             Mach-O (universal: arm64 + x86_64)
//! App.app/Contents/Resources/App.icns    the icon
//! App.app/Contents/embedded.provisionprofile   (Mac App Store)
//! App.app/Contents/_CodeSignature/CodeResources
//! ```
//!
//! The Mac App Store takes a flat installer package (`.pkg`, a XAR archive
//! with `Distribution`, a payload `cpio` + gzip and a `Bom`), signed with a
//! "Mac Installer Distribution" certificate.
//!
//! What is missing before `build()` works:
//!
//! - **Code signature** of the Mach-O and of the bundle (as for iOS: code
//!   directory, entitlements with the App Sandbox the store requires, and a
//!   CMS signature; an ASN.1/X.509 writer the workspace lacks).
//! - **Notarization** for distribution outside the store (`notarytool`,
//!   an online service), and the **installer signature** of the `.pkg`.
//! - **Writers** for `.icns`, XAR, `cpio` and `Bom`.
//! - **Upload** with Transporter / `altool`, macOS only.

use crate::ExportError;

/// The values a macOS app bundle needs (see the [module](self) docs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MacAppBuilder {
    /// `CFBundleIdentifier`.
    pub bundle_id: String,
    /// `CFBundleName` / display name.
    pub display_name: String,
    /// `CFBundleShortVersionString`.
    pub version: String,
    /// `CFBundleVersion`.
    pub build: String,
    /// `LSMinimumSystemVersion` (`11.0`).
    pub minimum_system: String,
    /// `LSApplicationCategoryType` (`public.app-category.video`).
    pub category: String,
    /// The Mach-O executable.
    pub executable: Vec<u8>,
    /// Icon PNG (1024x1024) for the `.icns`.
    pub icon: Option<Vec<u8>>,
    /// Extra files under `Contents/Resources`, path -> bytes.
    pub resources: Vec<(String, Vec<u8>)>,
}

impl MacAppBuilder {
    /// Not built yet: returns [`ExportError::Unsupported`] with what is
    /// missing.
    pub fn build(&self) -> Result<Vec<u8>, ExportError> {
        Err(ExportError::Unsupported {
            format: "macOS .app/.pkg",
            missing: "the code signature with the App Sandbox entitlements, notarization or the installer signature, the .icns/XAR/cpio/Bom writers and the upload; see iron_export::macos",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::MacAppBuilder;
    use crate::ExportError;

    #[test]
    fn build_says_what_is_missing() {
        let err = MacAppBuilder::default().build();
        assert!(matches!(err, Err(ExportError::Unsupported { .. })));
    }
}
