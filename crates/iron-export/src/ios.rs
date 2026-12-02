//! iOS App Store packages (`.ipa`): structure only ("IPA as
//! structure, without acceptance"). [`IpaBuilder::build`] returns
//! [`ExportError::Unsupported`] until iOS devices are covered.
//!
//! What an IPA is: a ZIP holding `Payload/<App>.app/`, the app bundle:
//!
//! ```text
//! Payload/App.app/App                    Mach-O executable (arm64)
//! Payload/App.app/Info.plist             CFBundleIdentifier, CFBundleExecutable,
//!                                        CFBundleShortVersionString, CFBundleVersion,
//!                                        MinimumOSVersion, UIDeviceFamily,
//!                                        UILaunchStoryboardName or UILaunchScreen,
//!                                        UIRequiredDeviceCapabilities (arm64)
//! Payload/App.app/PkgInfo                "APPL????"
//! Payload/App.app/Assets.car             compiled asset catalog (AppIcon)
//! Payload/App.app/embedded.mobileprovision
//! Payload/App.app/_CodeSignature/CodeResources
//! ```
//!
//! What is missing before `build()` works (none of it is optional for the
//! store):
//!
//! - **Code signature.** The Mach-O needs an embedded signature (a
//!   `LC_CODE_SIGNATURE` blob: code directory with SHA-256 page hashes,
//!   requirements, entitlements, and a CMS signature by an Apple
//!   Distribution certificate), and `_CodeSignature/CodeResources` the hash
//!   of every other file. Writing the CMS part needs the private key and an
//!   ASN.1/X.509 writer, which the workspace does not have yet.
//! - **Provisioning profile** from the developer account
//!   (`embedded.mobileprovision`), matching the bundle id and entitlements.
//! - **Asset catalog.** The App Store requires `Assets.car` for the app
//!   icon; its format is undocumented (`actool` writes it).
//! - **Binary property list** writer for `Info.plist` (XML plists are
//!   accepted in the bundle, binary is what Xcode ships).
//! - **Upload** through App Store Connect (`altool`/Transporter), which
//!   runs only on macOS.

use crate::ExportError;

/// The values an IPA needs (see the [module](self) docs).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct IpaBuilder {
    /// `CFBundleIdentifier` (reverse DNS, as `com.example.app`).
    pub bundle_id: String,
    /// `CFBundleDisplayName`.
    pub display_name: String,
    /// `CFBundleShortVersionString` (`1.2.3`).
    pub version: String,
    /// `CFBundleVersion` (the build number).
    pub build: String,
    /// `MinimumOSVersion` (`15.0`).
    pub minimum_os: String,
    /// The arm64 Mach-O executable (`CFBundleExecutable`).
    pub executable: Vec<u8>,
    /// Icon PNG (1024x1024) for the asset catalog.
    pub icon: Option<Vec<u8>>,
    /// Extra files of the app bundle, path -> bytes.
    pub files: Vec<(String, Vec<u8>)>,
}

impl IpaBuilder {
    /// Not built yet: returns [`ExportError::Unsupported`] with what is
    /// missing.
    pub fn build(&self) -> Result<Vec<u8>, ExportError> {
        Err(ExportError::Unsupported {
            format: "IPA",
            missing: "the Mach-O code signature (CMS by an Apple Distribution certificate), the provisioning profile, the compiled asset catalog and the App Store Connect upload; see iron_export::ios",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::IpaBuilder;
    use crate::ExportError;

    #[test]
    fn build_says_what_is_missing() {
        let err = IpaBuilder::default().build();
        assert!(matches!(
            err,
            Err(ExportError::Unsupported { format: "IPA", .. })
        ));
    }
}
