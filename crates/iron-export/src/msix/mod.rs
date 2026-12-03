//! Unsigned MSIX packages of Windows 10/11 desktop apps.
//!
//! [`MsixBuilder::build`] returns the bytes of a `.msix`: the payload (the
//! app's files and its logos), `AppxManifest.xml` (a full-trust desktop app,
//! entry point `Windows.FullTrustApplication`), `AppxBlockMap.xml` and
//! `[Content_Types].xml`, in that ZIP order. Every file is DEFLATE-d in
//! independent 64 KiB blocks as the block map requires (see [`blockmap`]),
//! or stored when that is not smaller.
//!
//! ```
//! use iron_export::msix::{MsixBuilder, MsixLogos};
//! # fn main() -> Result<(), iron_export::ExportError> {
//! let png = iron_engine_core::image::encode_png_rgba(1, 1, &[0, 0, 0, 255]).map_err(|e| iron_export::ExportError::Image(format!("{e:?}")))?;
//! let package = MsixBuilder::new("Example.App", "CN=Example", "1.0.0.0")
//!     .display_name("Example")
//!     .publisher_display_name("Example Inc.")
//!     .description("An example")
//!     .executable("app.exe")
//!     .file("app.exe", b"MZ".to_vec())
//!     .logos(MsixLogos::from_icon(&png)?)
//!     .build()?;
//! assert_eq!(&package[..4], b"PK\x03\x04");
//! # Ok(()) }
//! ```
//!
//! What a store release still needs (not done here, on purpose):
//!
//! - **Signing.** Windows installs only signed packages: `signtool sign`
//!   with a certificate whose subject equals [`MsixBuilder`]'s publisher
//!   (adds `AppxSignature.p7x`). The Microsoft Store signs packages itself
//!   on upload; sideloading needs the app's own certificate.
//! - **Upload.** Partner Center takes the `.msix` (or an `.msixupload`);
//!   its identity name and publisher come from the Store's reservation of
//!   the app name, and the Store wants the last version part to be 0.
//! - **`resources.pri`.** Scaled logo variants (`scale-200`, ...) and
//!   localized strings need a resource index (`makepri`); one logo per
//!   size, as here, needs none.

pub mod blockmap;
mod validate;

use crate::image::{is_png, square_png};
use crate::xml::escape;
use crate::{path, ExportError};
use blockmap::{block_map, content_types, MappedFile, BLOCK_SIZE};
use iron_engine_core::archive::ZipWriter;
use std::fmt::Write as _;

/// Files of the footprint, which the payload may not use.
const RESERVED: [&str; 4] = [
    "AppxManifest.xml",
    "AppxBlockMap.xml",
    "AppxSignature.p7x",
    "[Content_Types].xml",
];

/// Processor architecture of the package (`ProcessorArchitecture`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Architecture {
    /// 64-bit x86.
    #[default]
    X64,
    /// 64-bit ARM.
    Arm64,
    /// 32-bit x86.
    X86,
    /// Any (a package without native code).
    Neutral,
}

impl Architecture {
    /// The manifest value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::X64 => "x64",
            Self::Arm64 => "arm64",
            Self::X86 => "x86",
            Self::Neutral => "neutral",
        }
    }

    /// Parses a manifest value (`x64`, `arm64`, `x86`, `neutral`).
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "x64" => Some(Self::X64),
            "arm64" => Some(Self::Arm64),
            "x86" => Some(Self::X86),
            "neutral" => Some(Self::Neutral),
            _ => None,
        }
    }
}

/// A capability the app declares.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Capability {
    /// `rescap:runFullTrust`: a classic desktop process (always needed by
    /// `Windows.FullTrustApplication`; [`MsixBuilder::new`] adds it).
    RunFullTrust,
    /// `internetClient`: outgoing connections to the internet.
    InternetClient,
    /// `internetClientServer`: incoming and outgoing internet connections.
    InternetClientServer,
    /// `privateNetworkClientServer`: connections on home and work networks.
    PrivateNetworkClientServer,
}

impl Capability {
    fn element(self) -> &'static str {
        match self {
            Self::RunFullTrust => "<rescap:Capability Name=\"runFullTrust\"/>",
            Self::InternetClient => "<Capability Name=\"internetClient\"/>",
            Self::InternetClientServer => "<Capability Name=\"internetClientServer\"/>",
            Self::PrivateNetworkClientServer => "<Capability Name=\"privateNetworkClientServer\"/>",
        }
    }

    /// Foundation capabilities come before restricted ones in the schema.
    fn order(self) -> u8 {
        u8::from(self == Self::RunFullTrust)
    }
}

/// The three PNG logos the manifest names: the package logo of the Store
/// and of the installer (50x50), the Start tile (150x150) and the app list
/// and taskbar icon (44x44).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MsixLogos {
    /// `Assets/StoreLogo.png`, 50x50.
    pub store: Vec<u8>,
    /// `Assets/Square150x150Logo.png`.
    pub square150: Vec<u8>,
    /// `Assets/Square44x44Logo.png`.
    pub square44: Vec<u8>,
}

impl MsixLogos {
    /// The three sizes from one square PNG (any size; scaled to fit).
    pub fn from_icon(png: &[u8]) -> Result<Self, ExportError> {
        Ok(Self {
            store: square_png(png, 50)?,
            square150: square_png(png, 150)?,
            square44: square_png(png, 44)?,
        })
    }
}

const STORE_LOGO: &str = "Assets/StoreLogo.png";
const LOGO_150: &str = "Assets/Square150x150Logo.png";
const LOGO_44: &str = "Assets/Square44x44Logo.png";

/// Builds an unsigned MSIX (see the [module](self) docs).
#[derive(Debug, Clone)]
pub struct MsixBuilder {
    identity_name: String,
    publisher: String,
    version: String,
    architecture: Architecture,
    display_name: Option<String>,
    publisher_display_name: Option<String>,
    description: Option<String>,
    executable: Option<String>,
    app_id: String,
    background_color: String,
    language: String,
    min_version: String,
    max_version_tested: String,
    logos: Option<MsixLogos>,
    capabilities: Vec<Capability>,
    files: Vec<(String, Vec<u8>)>,
}

impl MsixBuilder {
    /// A package of `identity_name` (`Publisher.App`, 3 to 50 of
    /// `[-.A-Za-z0-9]`), signed later by `publisher` (a distinguished name,
    /// `CN=...`), at `version` (four parts, `1.0.0.0`). It declares
    /// `runFullTrust`; architecture x64; Windows 10 1809 or later.
    pub fn new(
        identity_name: impl Into<String>,
        publisher: impl Into<String>,
        version: impl Into<String>,
    ) -> Self {
        Self {
            identity_name: identity_name.into(),
            publisher: publisher.into(),
            version: version.into(),
            architecture: Architecture::X64,
            display_name: None,
            publisher_display_name: None,
            description: None,
            executable: None,
            app_id: "App".into(),
            background_color: "transparent".into(),
            language: "en-us".into(),
            min_version: "10.0.17763.0".into(),
            max_version_tested: "10.0.26100.0".into(),
            logos: None,
            capabilities: vec![Capability::RunFullTrust],
            files: Vec::new(),
        }
    }

    /// Name shown to the user (Start, app list, installer).
    pub fn display_name(mut self, name: impl Into<String>) -> Self {
        self.display_name = Some(name.into());
        self
    }

    /// Publisher name shown to the user.
    pub fn publisher_display_name(mut self, name: impl Into<String>) -> Self {
        self.publisher_display_name = Some(name.into());
        self
    }

    /// One-line description of the app.
    pub fn description(mut self, text: impl Into<String>) -> Self {
        self.description = Some(text.into());
        self
    }

    /// The `.exe` that starts the app: a payload path (`app.exe`,
    /// `bin/app.exe`).
    pub fn executable(mut self, path: impl Into<String>) -> Self {
        self.executable = Some(path.into());
        self
    }

    /// Processor architecture (default x64).
    pub fn architecture(mut self, architecture: Architecture) -> Self {
        self.architecture = architecture;
        self
    }

    /// The tile background: `transparent` (default) or `#RRGGBB`.
    pub fn background_color(mut self, color: impl Into<String>) -> Self {
        self.background_color = color.into();
        self
    }

    /// The package's language tag (default `en-us`).
    pub fn language(mut self, tag: impl Into<String>) -> Self {
        self.language = tag.into();
        self
    }

    /// Oldest and newest tested Windows versions (default 10.0.17763.0 and
    /// 10.0.26100.0).
    pub fn windows_versions(
        mut self,
        min: impl Into<String>,
        max_tested: impl Into<String>,
    ) -> Self {
        self.min_version = min.into();
        self.max_version_tested = max_tested.into();
        self
    }

    /// The three logos (required).
    pub fn logos(mut self, logos: MsixLogos) -> Self {
        self.logos = Some(logos);
        self
    }

    /// Declares `capability` (once, whatever the number of calls).
    pub fn capability(mut self, capability: Capability) -> Self {
        if !self.capabilities.contains(&capability) {
            self.capabilities.push(capability);
        }
        self
    }

    /// Adds a payload file at `path` (`/` separators).
    pub fn file(mut self, path: impl Into<String>, bytes: Vec<u8>) -> Self {
        self.files.push((path.into(), bytes));
        self
    }

    fn validate(&self) -> Result<(), ExportError> {
        validate::identity_name(&self.identity_name)?;
        validate::publisher(&self.publisher)?;
        validate::version(&self.version)?;
        let display = self
            .display_name
            .as_deref()
            .ok_or(ExportError::Missing("display name"))?;
        validate::text("display name", display, 256)?;
        let publisher_display = self
            .publisher_display_name
            .as_deref()
            .ok_or(ExportError::Missing("publisher display name"))?;
        validate::text("publisher display name", publisher_display, 256)?;
        let description = self
            .description
            .as_deref()
            .ok_or(ExportError::Missing("description"))?;
        validate::text("description", description, 2048)?;
        validate::color(&self.background_color)?;
        validate::os_version("minimum Windows version", &self.min_version)?;
        validate::os_version("tested Windows version", &self.max_version_tested)?;
        let language_ok = !self.language.is_empty()
            && self.language.len() <= 35
            && self
                .language
                .split('-')
                .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric()));
        if !language_ok {
            return Err(ExportError::invalid(
                "language",
                format!("{:?} is not a language tag", self.language),
            ));
        }
        let logos = self.logos.as_ref().ok_or(ExportError::Missing("logos"))?;
        for (name, png) in [
            (STORE_LOGO, &logos.store),
            (LOGO_150, &logos.square150),
            (LOGO_44, &logos.square44),
        ] {
            if !is_png(png) {
                return Err(ExportError::invalid(
                    "logos",
                    format!("{name} is not a PNG"),
                ));
            }
        }
        let mut seen: Vec<String> = [STORE_LOGO, LOGO_150, LOGO_44]
            .iter()
            .map(|p| p.to_ascii_lowercase())
            .collect();
        for (file, _) in &self.files {
            path::check("payload path", file)?;
            let lower = file.to_ascii_lowercase();
            if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(file))
                || lower.split('/').next() == Some("appxmetadata")
            {
                return Err(ExportError::invalid(
                    "payload path",
                    format!("{file:?} is reserved by the MSIX format"),
                ));
            }
            if seen.contains(&lower) {
                return Err(ExportError::invalid(
                    "payload path",
                    format!("{file:?} twice (names are case-insensitive)"),
                ));
            }
            seen.push(lower);
        }
        let exe = self
            .executable
            .as_deref()
            .ok_or(ExportError::Missing("executable"))?;
        if !exe.to_ascii_lowercase().ends_with(".exe") {
            return Err(ExportError::invalid(
                "executable",
                format!("{exe:?} is not an .exe"),
            ));
        }
        if !self.files.iter().any(|(p, _)| p == exe) {
            return Err(ExportError::invalid(
                "executable",
                format!("{exe:?} is not in the payload"),
            ));
        }
        Ok(())
    }

    /// `AppxManifest.xml` of the package (after validating every value).
    pub fn manifest(&self) -> Result<String, ExportError> {
        self.validate()?;
        let text = |v: &Option<String>| escape(v.as_deref().unwrap_or_default());
        let mut capabilities = self.capabilities.clone();
        capabilities.sort_by_key(|c| c.order());
        let mut caps = String::new();
        for c in capabilities {
            let _ = write!(caps, "\n    {}", c.element());
        }
        Ok(format!(
            r#"<?xml version="1.0" encoding="utf-8"?>
<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10" xmlns:uap="http://schemas.microsoft.com/appx/manifest/uap/windows10" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities" IgnorableNamespaces="uap rescap">
  <Identity Name="{id}" Publisher="{publisher}" Version="{version}" ProcessorArchitecture="{arch}"/>
  <Properties>
    <DisplayName>{display}</DisplayName>
    <PublisherDisplayName>{publisher_display}</PublisherDisplayName>
    <Description>{description}</Description>
    <Logo>Assets\StoreLogo.png</Logo>
  </Properties>
  <Dependencies>
    <TargetDeviceFamily Name="Windows.Desktop" MinVersion="{min}" MaxVersionTested="{max}"/>
  </Dependencies>
  <Resources>
    <Resource Language="{language}"/>
  </Resources>
  <Applications>
    <Application Id="{app_id}" Executable="{exe}" EntryPoint="Windows.FullTrustApplication">
      <uap:VisualElements DisplayName="{display}" Description="{description}" BackgroundColor="{background}" Square150x150Logo="Assets\Square150x150Logo.png" Square44x44Logo="Assets\Square44x44Logo.png"/>
    </Application>
  </Applications>
  <Capabilities>{caps}
  </Capabilities>
</Package>
"#,
            id = escape(&self.identity_name),
            publisher = escape(&self.publisher),
            version = escape(&self.version),
            arch = self.architecture.as_str(),
            display = text(&self.display_name),
            publisher_display = text(&self.publisher_display_name),
            description = text(&self.description),
            min = escape(&self.min_version),
            max = escape(&self.max_version_tested),
            language = escape(&self.language),
            app_id = escape(&self.app_id),
            exe = escape(
                &self
                    .executable
                    .as_deref()
                    .unwrap_or_default()
                    .replace('/', "\\")
            ),
            background = escape(&self.background_color),
        ))
    }

    /// Writes the unsigned package.
    pub fn build(&self) -> Result<Vec<u8>, ExportError> {
        let manifest = self.manifest()?;
        let logos = self.logos.as_ref().ok_or(ExportError::Missing("logos"))?;
        let mut parts: Vec<(&str, &[u8])> = vec![
            (STORE_LOGO, &logos.store),
            (LOGO_150, &logos.square150),
            (LOGO_44, &logos.square44),
        ];
        parts.extend(self.files.iter().map(|(p, b)| (p.as_str(), b.as_slice())));
        parts.push(("AppxManifest.xml", manifest.as_bytes()));
        let mut zip = ZipWriter::new();
        let mut mapped = Vec::with_capacity(parts.len());
        for (name, data) in &parts {
            let entry = zip.add_segmented(name, data, BLOCK_SIZE);
            mapped.push(MappedFile::new(
                name,
                data,
                entry.local_header_len,
                entry.compressed_segments.as_deref(),
            ));
        }
        zip.add("AppxBlockMap.xml", block_map(&mapped).as_bytes());
        let names: Vec<&str> = parts.iter().map(|(n, _)| *n).collect();
        zip.add("[Content_Types].xml", content_types(&names).as_bytes());
        Ok(zip.finish())
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;
    use crate::xml::check_well_formed;
    use iron_engine_core::archive::stored_entries;

    fn logo() -> Vec<u8> {
        iron_engine_core::image::encode_png_rgba(2, 2, &[255; 16]).unwrap()
    }

    fn builder() -> MsixBuilder {
        let png = logo();
        MsixBuilder::new("Iron.Test", "CN=Iron Test, O=Iron", "1.2.3.0")
            .display_name("Iron & Test")
            .publisher_display_name("Iron <Engine>")
            .description("A \"test\" app")
            .executable("bin/app.exe")
            .file("bin/app.exe", vec![0x4d; 200_000])
            .file("assets/data.json", b"{}".to_vec())
            .logos(MsixLogos {
                store: png.clone(),
                square150: png.clone(),
                square44: png,
            })
            .capability(Capability::InternetClient)
    }

    #[test]
    fn the_manifest_is_well_formed_and_escaped() {
        let manifest = builder().manifest().unwrap();
        check_well_formed(&manifest).unwrap();
        assert!(manifest.contains("<DisplayName>Iron &amp; Test</DisplayName>"));
        assert!(manifest.contains("Executable=\"bin\\app.exe\""));
        assert!(manifest.contains("EntryPoint=\"Windows.FullTrustApplication\""));
        assert!(manifest.contains("Publisher=\"CN=Iron Test, O=Iron\""));
        // Foundation capability first, then the restricted one.
        let internet = manifest.find("internetClient").unwrap();
        let full_trust = manifest.find("runFullTrust").unwrap();
        assert!(internet < full_trust);
    }

    #[test]
    fn the_package_holds_payload_manifest_and_footprint_in_order() {
        let bytes = builder().build().unwrap();
        let entries = stored_entries(&bytes).unwrap();
        let names: Vec<&str> = entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(
            names,
            [
                STORE_LOGO,
                LOGO_150,
                LOGO_44,
                "bin/app.exe",
                "assets/data.json",
                "AppxManifest.xml",
                "AppxBlockMap.xml",
                "[Content_Types].xml"
            ]
        );
        let map = std::str::from_utf8(&entries[6].data).unwrap();
        check_well_formed(map).unwrap();
        check_well_formed(std::str::from_utf8(&entries[7].data).unwrap()).unwrap();
        // 200 000 bytes = 4 blocks, DEFLATE-d (the data repeats).
        let exe = map
            .split("<File ")
            .find(|f| f.starts_with("Name=\"bin\\app.exe\""))
            .unwrap();
        assert_eq!(exe.matches("<Block ").count(), 4);
        assert!(exe.contains(&format!("LfhSize=\"{}\"", 30 + "bin/app.exe".len())));
        assert!(exe.contains(" Size=\"200000\""));
        assert!(!map.contains("AppxBlockMap.xml") && !map.contains("Content_Types"));
        assert!(map.contains("Name=\"AppxManifest.xml\""));
    }

    #[test]
    fn invalid_values_are_refused_with_the_field() {
        let field = |b: MsixBuilder| match b.build() {
            Err(ExportError::Invalid { field, .. }) => field,
            Err(ExportError::Missing(field)) => field,
            other => panic!("{other:?}"),
        };
        assert_eq!(field(builder().executable("missing.exe")), "executable");
        assert_eq!(
            field(builder().executable("assets/data.json")),
            "executable"
        );
        assert_eq!(
            field(builder().file("AppxManifest.xml", vec![])),
            "payload path"
        );
        assert_eq!(field(builder().file("BIN/APP.EXE", vec![])), "payload path");
        assert_eq!(field(builder().file("a b.txt", vec![])), "payload path");
        assert_eq!(
            field(builder().file("AppxMetadata/x", vec![])),
            "payload path"
        );
        assert_eq!(
            field(builder().background_color("blue")),
            "background colour"
        );
        let mut b = builder();
        b.identity_name = "x".into();
        assert_eq!(field(b), "identity name");
        let mut b = builder();
        b.version = "1.0".into();
        assert_eq!(field(b), "version");
        let mut b = builder();
        b.publisher = "Iron".into();
        assert_eq!(field(b), "publisher");
        let mut b = builder();
        b.logos = Some(MsixLogos {
            store: b"no".to_vec(),
            square150: logo(),
            square44: logo(),
        });
        assert_eq!(field(b), "logos");
        let mut b = builder();
        b.description = None;
        assert_eq!(field(b), "description");
    }
}
