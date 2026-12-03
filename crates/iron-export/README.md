# iron-export

Store packages of Iron Engine UI apps, written in pure Rust. The packaging rules of each store live here, so an app is packaged without the platform SDK's packaging tools.

**Depends on:** `iron-engine-core` (ZIP writer, CRC-32 and DEFLATE of `iron_engine_core::archive`; the PNG codecs of `iron_engine_core::image` for the logo sizes) and `iron-engine-runtime` (SHA-256 and base64 of `iron_engine_runtime::common`).

No third-party crate is used. No `unsafe`.

## Formats

| Module | Package | State |
|---|---|---|
| `msix` | Unsigned MSIX of a Windows 10/11 desktop app (`Windows.FullTrustApplication`): `AppxManifest.xml`, `AppxBlockMap.xml` (SHA-256 of every 64 KiB block, each block DEFLATE-d on its own), `[Content_Types].xml`, logos and payload | Built; checked with the Windows SDK's `makeappx unpack` and `pack` |
| `aab` | Android App Bundle of a `NativeActivity` app without Java code: `BundleConfig.pb`, the manifest as aapt2 protobuf XML, `resources.pb`, `native.pb`, `lib/<abi>/*.so`, `assets/` | Built; the base module checked with `aapt2 convert` and `aapt2 dump badging` |
| `ios` | IPA | Structure and documentation only; `build()` returns `ExportError::Unsupported` |
| `macos` | `.app` / Mac App Store `.pkg` | Structure and documentation only; `build()` returns `ExportError::Unsupported` |

Nothing here signs a package, installs it or talks to a store. Each module lists what a store release still needs (signing, upload).

## Command line

```sh
cargo build --release -p iron-gallery
cargo run -p iron-export -- msix --exe target/release/iron-gallery.exe

# Android library built with the NDK linker (see tools/package-gallery-android.sh)
cargo run -p iron-export -- aab --lib target/aarch64-linux-android/release/libiron_gallery_lib.so \
  --proto-apk target/export/iron-gallery-proto.apk
```

`iron-export --help` lists the options; the defaults package the gallery.

## Tests

- Unit tests: SHA-256 block hashes against values computed outside the crate, the protobuf encoding of an `XmlNode` against hand-worked bytes, the XML well-formedness of every manifest, input validation.
- `tests/makeappx.rs`: `makeappx unpack` of a synthetic package and of the gallery (when built), a re-`pack` that validates the manifest schema, and a package with one changed byte that must be refused. Skipped when the Windows SDK is missing.
- `tests/aapt2.rs`: `aapt2 convert` and `dump badging` of the base module; with an emulator already attached, zipalign, debug signature, install and `pm path`. Skipped when the Android SDK is missing.
