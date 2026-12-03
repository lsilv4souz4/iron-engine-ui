//! Android App Bundles (`.aab`) of `NativeActivity` apps.
//!
//! The app has no Java or Kotlin code (`android:hasCode="false"`): the
//! system's `android.app.NativeActivity` loads the app's native library,
//! which exports `android_main` (the engine's Android host does). So the
//! bundle needs no `dex` and no compiler, only these files:
//!
//! ```text
//! BundleConfig.pb                      bundletool version (config.proto)
//! base/manifest/AndroidManifest.xml    aapt2 protobuf XML (see [`xml`])
//! base/resources.pb                    aapt2 ResourceTable: the app label
//!                                      and, when given, the launcher icon
//! base/native.pb                       ABI of each lib/ folder (files.proto)
//! base/res/mipmap/ic_launcher.png      the icon (optional)
//! base/lib/<abi>/lib<name>.so          the native libraries
//! base/assets/...                      the app's assets
//! ```
//!
//! [`AabBuilder::build_proto_apk`] writes the same base module as a
//! "proto APK" (the module's files at the root), the input of
//! `aapt2 convert --output-format binary`, so the bundle's content is
//! checked on a machine without bundletool.
//!
//! What a Play release still needs (not done here, on purpose):
//!
//! - **Signing the bundle** with the upload key (`jarsigner`, JAR
//!   signature v1 of the `.aab`); Play re-signs the APKs it generates with
//!   the app signing key.
//! - **Upload** to Play Console (or the Play Developer API), with the
//!   package name reserved there and a `targetSdkVersion` Play accepts that
//!   year.
//! - **bundletool**'s own checks (`bundletool validate`), not run in
//!   these tests; aapt2 checks the manifest and resource table.

mod proto;
pub mod xml;

use crate::image::is_png;
use crate::{path, ExportError};
use iron_engine_core::archive::ZipWriter;
use proto::Message;
use xml::{Attribute, Compiled, Element, ANDROID_NS};

/// The bundletool version written in `BundleConfig.pb`.
pub const BUNDLETOOL_VERSION: &str = "1.17.2";

/// `android.R.attr` ids of the attributes the manifest uses (from the SDK;
/// the same numbers `aapt2 dump xmltree` prints).
mod attr {
    pub const THEME: u32 = 0x0101_0000;
    pub const LABEL: u32 = 0x0101_0001;
    pub const ICON: u32 = 0x0101_0002;
    pub const NAME: u32 = 0x0101_0003;
    pub const HAS_CODE: u32 = 0x0101_000c;
    pub const DEBUGGABLE: u32 = 0x0101_000f;
    pub const EXPORTED: u32 = 0x0101_0010;
    pub const LAUNCH_MODE: u32 = 0x0101_001d;
    pub const CONFIG_CHANGES: u32 = 0x0101_001f;
    pub const VALUE: u32 = 0x0101_0024;
    pub const MIN_SDK: u32 = 0x0101_020c;
    pub const VERSION_CODE: u32 = 0x0101_021b;
    pub const VERSION_NAME: u32 = 0x0101_021c;
    pub const WINDOW_SOFT_INPUT_MODE: u32 = 0x0101_022b;
    pub const TARGET_SDK: u32 = 0x0101_0270;
    pub const EXTRACT_NATIVE_LIBS: u32 = 0x0101_04ea;
}

/// `@android:style/Theme.DeviceDefault.NoActionBar`.
const THEME_NO_ACTION_BAR: u32 = 0x0103_0129;
/// `configChanges` the engine handles itself (the activity is not
/// recreated): orientation, screenSize, screenLayout, smallestScreenSize,
/// keyboard, keyboardHidden, navigation, uiMode, density, fontScale,
/// locale, layoutDirection, colorMode.
const CONFIG_CHANGES: u32 = 0x4000_7ff4;
const CONFIG_CHANGES_TEXT: &str = "orientation|screenSize|screenLayout|smallestScreenSize|keyboard|keyboardHidden|navigation|uiMode|density|fontScale|locale|layoutDirection|colorMode";
/// `launchMode="singleTask"`.
const SINGLE_TASK: i32 = 2;
/// `windowSoftInputMode="adjustResize"`.
const ADJUST_RESIZE: u32 = 0x10;
/// The app's own resource package.
const APP_PACKAGE_ID: u32 = 0x7f;
/// Largest `versionCode` Google Play accepts.
const MAX_VERSION_CODE: u32 = 2_100_000_000;
/// Path of the launcher icon in the module.
const ICON_PATH: &str = "res/mipmap/ic_launcher.png";

/// An Android ABI (the `lib/<abi>` folder and bundletool's `Abi.AbiAlias`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum AndroidAbi {
    /// 32-bit ARM (`armeabi-v7a`).
    ArmeabiV7a,
    /// 64-bit ARM (`arm64-v8a`), the phones.
    Arm64V8a,
    /// 32-bit x86 (`x86`).
    X86,
    /// 64-bit x86 (`x86_64`), the emulator.
    X86_64,
}

impl AndroidAbi {
    /// The folder name under `lib/`.
    pub fn dir(self) -> &'static str {
        match self {
            Self::ArmeabiV7a => "armeabi-v7a",
            Self::Arm64V8a => "arm64-v8a",
            Self::X86 => "x86",
            Self::X86_64 => "x86_64",
        }
    }

    /// Parses a folder name.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "armeabi-v7a" => Some(Self::ArmeabiV7a),
            "arm64-v8a" => Some(Self::Arm64V8a),
            "x86" => Some(Self::X86),
            "x86_64" => Some(Self::X86_64),
            _ => None,
        }
    }

    /// `Abi.AbiAlias` of bundletool's `targeting.proto`.
    fn alias(self) -> u64 {
        match self {
            Self::ArmeabiV7a => 2,
            Self::Arm64V8a => 3,
            Self::X86 => 4,
            Self::X86_64 => 5,
        }
    }
}

/// Builds an App Bundle (see the [module](self) docs).
#[derive(Debug, Clone)]
pub struct AabBuilder {
    package: String,
    version_code: u32,
    version_name: String,
    min_sdk: u32,
    target_sdk: u32,
    label: Option<String>,
    icon: Option<Vec<u8>>,
    lib_name: Option<String>,
    debuggable: bool,
    extract_native_libs: bool,
    permissions: Vec<String>,
    libs: Vec<(AndroidAbi, String, Vec<u8>)>,
    assets: Vec<(String, Vec<u8>)>,
}

impl AabBuilder {
    /// A bundle of `package` (`com.example.app`) at `version_code` (1 to
    /// 2 100 000 000) shown as `version_name`. minSdk 26 and targetSdk 35,
    /// as the engine's Android host; not debuggable; native libraries
    /// extracted on install.
    pub fn new(
        package: impl Into<String>,
        version_code: u32,
        version_name: impl Into<String>,
    ) -> Self {
        Self {
            package: package.into(),
            version_code,
            version_name: version_name.into(),
            min_sdk: 26,
            target_sdk: 35,
            label: None,
            icon: None,
            lib_name: None,
            debuggable: false,
            extract_native_libs: true,
            permissions: Vec::new(),
            libs: Vec::new(),
            assets: Vec::new(),
        }
    }

    /// Oldest and target Android API levels.
    pub fn sdk(mut self, min: u32, target: u32) -> Self {
        self.min_sdk = min;
        self.target_sdk = target;
        self
    }

    /// The app's name on the launcher (required; a string resource).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// The launcher icon, a PNG (192x192 covers every density).
    pub fn icon(mut self, png: Vec<u8>) -> Self {
        self.icon = Some(png);
        self
    }

    /// The library `NativeActivity` loads (`android.app.lib_name`), without
    /// `lib` and `.so`; default: the first library added.
    pub fn lib_name(mut self, name: impl Into<String>) -> Self {
        self.lib_name = Some(name.into());
        self
    }

    /// `android:debuggable` (test builds: `run-as`, the debugger).
    pub fn debuggable(mut self, on: bool) -> Self {
        self.debuggable = on;
        self
    }

    /// `android:extractNativeLibs` (default `true`).
    pub fn extract_native_libs(mut self, on: bool) -> Self {
        self.extract_native_libs = on;
        self
    }

    /// Declares a permission (`android.permission.INTERNET`).
    pub fn permission(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        if !self.permissions.contains(&name) {
            self.permissions.push(name);
        }
        self
    }

    /// Adds the native library `file_name` (`libapp.so`) for `abi`.
    pub fn native_library(
        mut self,
        abi: AndroidAbi,
        file_name: impl Into<String>,
        bytes: Vec<u8>,
    ) -> Self {
        self.libs.push((abi, file_name.into(), bytes));
        self
    }

    /// Adds an asset at `path` under `assets/`.
    pub fn asset(mut self, path: impl Into<String>, bytes: Vec<u8>) -> Self {
        self.assets.push((path.into(), bytes));
        self
    }

    fn activity_lib(&self) -> Result<String, ExportError> {
        if let Some(name) = &self.lib_name {
            return Ok(name.clone());
        }
        let (_, file, _) = self
            .libs
            .first()
            .ok_or(ExportError::Missing("native library"))?;
        Ok(lib_stem(file).unwrap_or_default().to_owned())
    }

    fn validate(&self) -> Result<String, ExportError> {
        package_name(&self.package)?;
        if !(1..=MAX_VERSION_CODE).contains(&self.version_code) {
            return Err(ExportError::invalid(
                "version code",
                format!("{} (1 to {MAX_VERSION_CODE})", self.version_code),
            ));
        }
        text("version name", &self.version_name)?;
        let label = self.label.as_deref().ok_or(ExportError::Missing("label"))?;
        text("label", label)?;
        if !(21..=99).contains(&self.min_sdk)
            || self.target_sdk < self.min_sdk
            || self.target_sdk > 99
        {
            return Err(ExportError::invalid(
                "sdk",
                format!(
                    "min {} and target {} (21 <= min <= target)",
                    self.min_sdk, self.target_sdk
                ),
            ));
        }
        if let Some(icon) = &self.icon {
            if !is_png(icon) {
                return Err(ExportError::invalid("icon", "not a PNG"));
            }
        }
        for p in &self.permissions {
            let ok = p.split('.').count() >= 2
                && p.split('.').all(|s| {
                    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                });
            if !ok {
                return Err(ExportError::invalid("permission", format!("{p:?}")));
            }
        }
        if self.libs.is_empty() {
            return Err(ExportError::Missing("native library"));
        }
        let mut seen: Vec<(AndroidAbi, &str)> = Vec::new();
        for (abi, file, bytes) in &self.libs {
            if lib_stem(file).is_none() {
                return Err(ExportError::invalid(
                    "native library",
                    format!(
                        "{file:?} must be lib<name>.so, with ASCII letters, digits, '_' or '-'"
                    ),
                ));
            }
            if seen.contains(&(*abi, file.as_str())) {
                return Err(ExportError::invalid(
                    "native library",
                    format!("{file} twice for {}", abi.dir()),
                ));
            }
            if !bytes.starts_with(b"\x7fELF") {
                return Err(ExportError::invalid(
                    "native library",
                    format!("{file} is not an ELF file"),
                ));
            }
            seen.push((*abi, file));
        }
        let lib = self.activity_lib()?;
        let file = format!("lib{lib}.so");
        let mut abis: Vec<AndroidAbi> = self.libs.iter().map(|(a, _, _)| *a).collect();
        abis.dedup();
        for abi in abis {
            if !self.libs.iter().any(|(a, f, _)| *a == abi && *f == file) {
                return Err(ExportError::invalid(
                    "native library",
                    format!(
                        "{} has no {file} (the library NativeActivity loads)",
                        abi.dir()
                    ),
                ));
            }
        }
        for (asset, _) in &self.assets {
            path::check("asset path", asset)?;
        }
        let mut names: Vec<String> = self.assets.iter().map(|(p, _)| p.clone()).collect();
        names.sort();
        if let Some(dup) = names.windows(2).find(|w| w.first() == w.get(1)) {
            return Err(ExportError::invalid(
                "asset path",
                format!("{:?} twice", dup.first()),
            ));
        }
        Ok(lib)
    }

    /// Resource ids of the table: `(string type id, mipmap type id)`.
    /// Type ids start at 1, in name order as aapt2 assigns them.
    fn type_ids(&self) -> (u32, Option<u32>) {
        if self.icon.is_some() {
            (2, Some(1))
        } else {
            (1, None)
        }
    }

    fn res_id(type_id: u32) -> u32 {
        APP_PACKAGE_ID << 24 | type_id << 16
    }

    /// The manifest as an element tree (validated).
    pub fn manifest(&self) -> Result<Element, ExportError> {
        let lib = self.validate()?;
        let (string_type, mipmap_type) = self.type_ids();
        let mut root = Element::new("manifest")
            .attr(Attribute::plain("package", &self.package))
            .attr(Attribute::compiled(
                "versionCode",
                attr::VERSION_CODE,
                self.version_code.to_string(),
                Compiled::Int(i32::try_from(self.version_code).unwrap_or(i32::MAX)),
            ))
            .attr(Attribute::android(
                "versionName",
                attr::VERSION_NAME,
                &self.version_name,
            ));
        root.namespaces.push(("android", ANDROID_NS));
        let sdk = |v: u32| Compiled::Int(i32::try_from(v).unwrap_or(0));
        root = root.child(
            Element::new("uses-sdk")
                .attr(Attribute::compiled(
                    "minSdkVersion",
                    attr::MIN_SDK,
                    self.min_sdk.to_string(),
                    sdk(self.min_sdk),
                ))
                .attr(Attribute::compiled(
                    "targetSdkVersion",
                    attr::TARGET_SDK,
                    self.target_sdk.to_string(),
                    sdk(self.target_sdk),
                )),
        );
        for p in &self.permissions {
            root = root.child(Element::new("uses-permission").attr(Attribute::android(
                "name",
                attr::NAME,
                p,
            )));
        }
        let boolean = |name: &'static str, id: u32, v: bool| {
            Attribute::compiled(name, id, v.to_string(), Compiled::Bool(v))
        };
        let mut app = Element::new("application")
            .attr(Attribute::compiled(
                "label",
                attr::LABEL,
                "@string/app_name",
                Compiled::Reference(Self::res_id(string_type), "string/app_name".into()),
            ))
            .attr(boolean("hasCode", attr::HAS_CODE, false))
            .attr(boolean("debuggable", attr::DEBUGGABLE, self.debuggable))
            .attr(boolean(
                "extractNativeLibs",
                attr::EXTRACT_NATIVE_LIBS,
                self.extract_native_libs,
            ))
            .attr(Attribute::compiled(
                "theme",
                attr::THEME,
                "@android:style/Theme.DeviceDefault.NoActionBar",
                Compiled::Reference(
                    THEME_NO_ACTION_BAR,
                    "android:style/Theme.DeviceDefault.NoActionBar".into(),
                ),
            ));
        if let Some(mipmap) = mipmap_type {
            app = app.attr(Attribute::compiled(
                "icon",
                attr::ICON,
                "@mipmap/ic_launcher",
                Compiled::Reference(Self::res_id(mipmap), "mipmap/ic_launcher".into()),
            ));
        }
        let activity = Element::new("activity")
            .attr(Attribute::android(
                "name",
                attr::NAME,
                "android.app.NativeActivity",
            ))
            .attr(boolean("exported", attr::EXPORTED, true))
            .attr(Attribute::compiled(
                "launchMode",
                attr::LAUNCH_MODE,
                "singleTask",
                Compiled::Int(SINGLE_TASK),
            ))
            .attr(Attribute::compiled(
                "windowSoftInputMode",
                attr::WINDOW_SOFT_INPUT_MODE,
                "adjustResize",
                Compiled::Hex(ADJUST_RESIZE),
            ))
            .attr(Attribute::compiled(
                "configChanges",
                attr::CONFIG_CHANGES,
                CONFIG_CHANGES_TEXT,
                Compiled::Hex(CONFIG_CHANGES),
            ))
            .child(
                Element::new("meta-data")
                    .attr(Attribute::android(
                        "name",
                        attr::NAME,
                        "android.app.lib_name",
                    ))
                    .attr(Attribute::android("value", attr::VALUE, lib)),
            )
            .child(
                Element::new("intent-filter")
                    .child(Element::new("action").attr(Attribute::android(
                        "name",
                        attr::NAME,
                        "android.intent.action.MAIN",
                    )))
                    .child(Element::new("category").attr(Attribute::android(
                        "name",
                        attr::NAME,
                        "android.intent.category.LAUNCHER",
                    ))),
            );
        Ok(root.child(app.child(activity)))
    }

    /// `resources.pb`: the aapt2 `ResourceTable` with `string/app_name`
    /// and, with an icon, `mipmap/ic_launcher`.
    ///
    /// ```text
    /// ResourceTable { repeated Package package = 2; }
    /// Package       { PackageId package_id = 1; string package_name = 2; repeated Type type = 3; }
    /// Type          { TypeId type_id = 1; string name = 2; repeated Entry entry = 3; }
    /// Entry         { EntryId entry_id = 1; string name = 2; repeated ConfigValue config_value = 6; }
    /// ConfigValue   { Configuration config = 1; Value value = 2; }
    /// Value         { Item item = 4; }
    /// Item          { String str = 2; FileReference file = 5; }
    /// FileReference { string path = 1; Type type = 2; }   PNG = 1
    /// ```
    pub fn resources(&self) -> Result<Vec<u8>, ExportError> {
        self.validate()?;
        let label = self.label.as_deref().unwrap_or_default();
        let (string_type, mipmap_type) = self.type_ids();
        let id = |v: u32| Message::new().uint(1, u64::from(v));
        let entry = |name: &str, item: Message| {
            let value = Message::new().message(4, &item);
            let config_value = Message::new()
                .message(1, &Message::new())
                .message(2, &value);
            // EntryId 0 is the proto3 default: an empty message.
            Message::new()
                .message(1, &Message::new())
                .string(2, name)
                .message(6, &config_value)
        };
        let ty = |type_id: u32, name: &str, e: Message| {
            Message::new()
                .message(1, &id(type_id))
                .string(2, name)
                .message(3, &e)
        };
        let mut types = vec![(
            string_type,
            ty(
                string_type,
                "string",
                entry(
                    "app_name",
                    Message::new().message(2, &Message::new().string(1, label)),
                ),
            ),
        )];
        if let Some(mipmap) = mipmap_type {
            let file = Message::new().string(1, ICON_PATH).uint(2, 1);
            types.push((
                mipmap,
                ty(
                    mipmap,
                    "mipmap",
                    entry("ic_launcher", Message::new().message(5, &file)),
                ),
            ));
        }
        types.sort_by_key(|(id, _)| *id);
        let mut package = Message::new()
            .message(1, &id(APP_PACKAGE_ID))
            .string(2, &self.package);
        for (_, t) in &types {
            package = package.message(3, t);
        }
        Ok(Message::new().message(2, &package).into_bytes())
    }

    /// `BundleConfig.pb`: `BundleConfig { Bundletool bundletool = 1; }`,
    /// `Bundletool { string version = 2; }`.
    fn bundle_config() -> Vec<u8> {
        Message::new()
            .message(1, &Message::new().string(2, BUNDLETOOL_VERSION))
            .into_bytes()
    }

    /// `native.pb`: `NativeLibraries { repeated TargetedNativeDirectory
    /// directory = 1; }`, `TargetedNativeDirectory { string path = 1;
    /// NativeDirectoryTargeting targeting = 2; }`,
    /// `NativeDirectoryTargeting { Abi abi = 1; }`, `Abi { AbiAlias alias = 1; }`.
    fn native_config(&self) -> Vec<u8> {
        let mut abis: Vec<AndroidAbi> = self.libs.iter().map(|(a, _, _)| *a).collect();
        abis.sort();
        abis.dedup();
        let mut m = Message::new();
        for abi in abis {
            let targeting = Message::new().message(1, &Message::new().uint(1, abi.alias()));
            let dir = Message::new()
                .string(1, &format!("lib/{}", abi.dir()))
                .message(2, &targeting);
            m = m.message(1, &dir);
        }
        m.into_bytes()
    }

    /// The files of the base module, paths relative to the module.
    fn module_files(&self) -> Result<Vec<(String, Vec<u8>)>, ExportError> {
        let manifest = self.manifest()?.node().into_bytes();
        let mut files = vec![
            ("manifest/AndroidManifest.xml".to_owned(), manifest),
            ("resources.pb".to_owned(), self.resources()?),
            ("native.pb".to_owned(), self.native_config()),
        ];
        if let Some(icon) = &self.icon {
            files.push((ICON_PATH.to_owned(), icon.clone()));
        }
        for (abi, file, bytes) in &self.libs {
            files.push((format!("lib/{}/{file}", abi.dir()), bytes.clone()));
        }
        for (asset, bytes) in &self.assets {
            files.push((format!("assets/{asset}"), bytes.clone()));
        }
        Ok(files)
    }

    /// Writes the `.aab` (unsigned).
    pub fn build(&self) -> Result<Vec<u8>, ExportError> {
        let files = self.module_files()?;
        let mut zip = ZipWriter::new();
        zip.add("BundleConfig.pb", &Self::bundle_config());
        for (name, bytes) in &files {
            zip.add(&format!("base/{name}"), bytes);
        }
        Ok(zip.finish())
    }

    /// The base module as a proto APK (manifest at `AndroidManifest.xml`,
    /// the rest at the root; no `native.pb`), the input of
    /// `aapt2 convert --output-format binary`. A checking aid, not a store
    /// artefact: the APK aapt2 makes from it still needs zipalign and a
    /// signature to install.
    pub fn build_proto_apk(&self) -> Result<Vec<u8>, ExportError> {
        let files = self.module_files()?;
        let mut zip = ZipWriter::new();
        for (name, bytes) in &files {
            match name.as_str() {
                "native.pb" => {}
                "manifest/AndroidManifest.xml" => zip.add("AndroidManifest.xml", bytes),
                _ => zip.add(name, bytes),
            }
        }
        Ok(zip.finish())
    }
}

/// `libapp.so` -> `app` (ASCII letters, digits, `_`, `-`).
fn lib_stem(file: &str) -> Option<&str> {
    let stem = file.strip_prefix("lib")?.strip_suffix(".so")?;
    (!stem.is_empty()
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-'))
    .then_some(stem)
}

/// A Java package name: two or more `.`-separated parts of
/// `[A-Za-z][A-Za-z0-9_]*`, at most 255 characters (Play's rules).
fn package_name(name: &str) -> Result<(), ExportError> {
    let parts: Vec<&str> = name.split('.').collect();
    let ok = name.len() <= 255
        && parts.len() >= 2
        && parts.iter().all(|p| {
            p.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
    if ok {
        Ok(())
    } else {
        Err(ExportError::invalid(
            "package name",
            format!("{name:?} must be like com.example.app (parts start with a letter; letters, digits, '_')"),
        ))
    }
}

/// A short visible text: 1 to 100 characters, no control characters.
fn text(field: &'static str, value: &str) -> Result<(), ExportError> {
    let count = value.chars().count();
    if count == 0 || count > 100 || value.chars().any(char::is_control) || value.trim() != value {
        return Err(ExportError::invalid(
            field,
            format!("{value:?} (1 to 100 characters, no control characters or outer spaces)"),
        ));
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing, clippy::panic)]
mod tests {
    use super::*;
    use crate::xml::check_well_formed;
    use iron_engine_core::archive::stored_entries;

    const ELF: &[u8] = b"\x7fELF\x02\x01\x01\0";

    fn builder() -> AabBuilder {
        AabBuilder::new("com.example.app", 7, "1.2.3")
            .label("Example & Co")
            .permission("android.permission.INTERNET")
            .native_library(AndroidAbi::Arm64V8a, "libexample.so", ELF.to_vec())
            .native_library(AndroidAbi::X86_64, "libexample.so", ELF.to_vec())
            .asset("fonts/a.ttf", vec![1, 2, 3])
    }

    #[test]
    fn the_manifest_names_the_native_activity_and_its_library() {
        let text = builder().manifest().unwrap().to_text();
        check_well_formed(&text).unwrap();
        assert!(text.contains("package=\"com.example.app\""));
        assert!(text.contains("android:hasCode=\"false\""));
        assert!(text.contains("android:name=\"android.app.NativeActivity\""));
        assert!(text.contains("android:value=\"example\""));
        assert!(text.contains("android:label=\"@string/app_name\""));
        assert!(!text.contains("android:icon"), "no icon given");
    }

    #[test]
    fn the_bundle_has_the_module_layout() {
        let aab = builder()
            .icon(crate::image::PNG_SIGNATURE.to_vec())
            .build()
            .unwrap();
        let names: Vec<String> = stored_entries(&aab)
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(
            names,
            [
                "BundleConfig.pb",
                "base/manifest/AndroidManifest.xml",
                "base/resources.pb",
                "base/native.pb",
                "base/res/mipmap/ic_launcher.png",
                "base/lib/arm64-v8a/libexample.so",
                "base/lib/x86_64/libexample.so",
                "base/assets/fonts/a.ttf",
            ]
        );
        // BundleConfig { bundletool { version: "1.17.2" } }.
        let mut config = vec![0x0a, 0x08, 0x12, 0x06];
        config.extend_from_slice(BUNDLETOOL_VERSION.as_bytes());
        assert_eq!(AabBuilder::bundle_config(), config);
    }

    #[test]
    fn the_resource_table_holds_the_label() {
        let table = builder().resources().unwrap();
        let find = |needle: &[u8]| table.windows(needle.len()).any(|w| w == needle);
        assert!(find(b"com.example.app"));
        assert!(
            find(b"\x12\x0e\x0a\x0cExample & Co"),
            "Item {{ str {{ value }} }}"
        );
        assert!(find(b"\x0a\x02\x08\x7f"), "package id 0x7f");
        // With an icon, mipmap gets type id 1 and the label moves to 2.
        let with_icon = builder().icon(crate::image::PNG_SIGNATURE.to_vec());
        let m = with_icon.manifest().unwrap().to_text();
        assert!(m.contains("@mipmap/ic_launcher"));
        assert_eq!(with_icon.type_ids(), (2, Some(1)));
    }

    #[test]
    fn invalid_values_are_refused_with_the_field() {
        let field = |b: AabBuilder| match b.build() {
            Err(ExportError::Invalid { field, .. }) => field,
            Err(ExportError::Missing(field)) => field,
            other => panic!("{other:?}"),
        };
        assert_eq!(
            field(AabBuilder::new("app", 1, "1").label("x")),
            "package name"
        );
        assert_eq!(
            field(AabBuilder::new("com.1x", 1, "1").label("x")),
            "package name"
        );
        assert_eq!(
            field(AabBuilder::new("com.example", 0, "1").label("x")),
            "version code"
        );
        assert_eq!(
            field(AabBuilder::new("com.example", 2_100_000_001, "1").label("x")),
            "version code"
        );
        assert_eq!(field(AabBuilder::new("com.example", 1, "1")), "label");
        assert_eq!(
            field(AabBuilder::new("com.example", 1, "1").label("x")),
            "native library"
        );
        assert_eq!(field(builder().sdk(30, 29)), "sdk");
        assert_eq!(field(builder().icon(b"gif".to_vec())), "icon");
        assert_eq!(field(builder().asset("../x", vec![])), "asset path");
        assert_eq!(field(builder().asset("fonts/a.ttf", vec![])), "asset path");
        assert_eq!(field(builder().permission("INTERNET")), "permission");
        assert_eq!(
            field(builder().native_library(AndroidAbi::X86, "example.so", ELF.to_vec())),
            "native library"
        );
        assert_eq!(
            field(builder().native_library(AndroidAbi::X86, "libother.so", ELF.to_vec())),
            "native library"
        );
        assert_eq!(
            field(builder().native_library(AndroidAbi::X86, "libexample.so", b"MZ".to_vec())),
            "native library"
        );
        assert_eq!(field(builder().lib_name("other")), "native library");
    }

    #[test]
    fn lib_stems_and_abis() {
        assert_eq!(lib_stem("libiron_gallery_lib.so"), Some("iron_gallery_lib"));
        assert_eq!(lib_stem("lib.so"), None);
        assert_eq!(lib_stem("libx.so.1"), None);
        for abi in [
            AndroidAbi::ArmeabiV7a,
            AndroidAbi::Arm64V8a,
            AndroidAbi::X86,
            AndroidAbi::X86_64,
        ] {
            assert_eq!(AndroidAbi::parse(abi.dir()), Some(abi));
        }
    }
}
