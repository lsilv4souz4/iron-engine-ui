#!/bin/sh
# Builds a debug Android package (APK) of the gallery (examples/iron-gallery)
# WITHOUT Gradle and without compiling any Java: the APK has no code of its
# own (`android:hasCode="false"`), only the native library, loaded by the
# system's `android.app.NativeActivity` (the gallery exports `android_main`,
# see examples/iron-gallery/src/platform/android.rs). In a debug build the app
# turns the MCP test server on at 127.0.0.1:7777 and writes its session token
# to files/Logs/mcp.txt, which `iron test --android` reads with `run-as`.
#
# Needs (nothing is downloaded; a missing piece stops the script and says which):
#   - the Android SDK (ANDROID_HOME / ANDROID_SDK_ROOT, or the default folder of
#     the system) with build-tools (aapt2, aapt, zipalign, apksigner.jar), a
#     platform (android.jar) and platform-tools (adb);
#   - an NDK (ANDROID_NDK_HOME, or the newest stable one in <sdk>/ndk) for the
#     linker;
#   - the Rust target of the ABI: x86_64-linux-android (emulator) or
#     aarch64-linux-android (device);
#   - a JDK for apksigner (and keytool, only when there is no debug key yet):
#     JAVA_HOME, `java` on the PATH, or the JBR that ships with Android Studio.
#
# The debug key is the standard one of Android tools (~/.android/debug.keystore,
# alias androiddebugkey, password "android"); when it does not exist, one is
# generated with keytool in target/android/debug.keystore. It signs only debug
# packages: never use it for a release.
#
#   sh tools/package-gallery-android.sh                  x86_64 APK in target/android/
#   sh tools/package-gallery-android.sh --abi arm64-v8a  for a physical device
#   sh tools/package-gallery-android.sh --install        also install and start it
#                                                        on the attached device
#   sh tools/package-gallery-android.sh --package com.example.gallery
#
# Then, with the app open:
#   cargo run -q --release -p iron-engine-cli -- test examples/iron-gallery/scripts \
#     --android --package com.ironengine.gallery --platform android \
#     --report target/android/report
# (tools/battery.sh: IRON_ANDROID_PACKAGE=com.ironengine.gallery
#  IRON_ANDROID_SCRIPTS=examples/iron-gallery/scripts).
#
# Variables: ADB (path of adb), ANDROID_NDK_HOME, ANDROID_MIN_SDK (default 26),
# ANDROID_TARGET_SDK (default 35), ANDROID_SERIAL (device, for adb).
set -eu
cd "$(dirname "$0")/.."

ABI=x86_64
PACKAGE=com.ironengine.gallery
INSTALL=0
while [ $# -gt 0 ]; do
  case "$1" in
    --abi) ABI=${2:?--abi needs x86_64 or arm64-v8a}; shift ;;
    --package) PACKAGE=${2:?--package needs a name}; shift ;;
    --install) INSTALL=1 ;;
    -h|--help) sed -n '2,/^set -eu/p' "$0" | sed '$d;s/^# \{0,1\}//'; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
  shift
done
case "$ABI" in
  x86_64) TARGET=x86_64-linux-android ;;
  arm64-v8a) TARGET=aarch64-linux-android ;;
  *) echo "--abi must be x86_64 or arm64-v8a" >&2; exit 2 ;;
esac
MIN_SDK=${ANDROID_MIN_SDK:-26}
TARGET_SDK=${ANDROID_TARGET_SDK:-35}
# The device refuses a package older than the installed one: 1.2.3 is 10203.
VERSION=$(sed -n 's/^version = "\([0-9.]*\).*"/\1/p' "$(dirname "$0")/../Cargo.toml" | head -n 1)
VERSION_CODE=$(echo "$VERSION" | awk -F. '{ print $1 * 10000 + $2 * 100 + $3 }')
LIB=libiron_gallery_lib.so
LIB_NAME=iron_gallery_lib

die() { echo "error: $*" >&2; exit 1; }

# Path as the tool wants it (Windows tools do not read /c/...).
native() { if command -v cygpath >/dev/null 2>&1; then cygpath -m "$1"; else printf '%s\n' "$1"; fi; }
EXE=""
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*) EXE=.exe ;; esac
newest() { ls -1 "$1" 2>/dev/null | sort -V | tail -n 1; }

# --- SDK -------------------------------------------------------------------
SDK=${ANDROID_HOME:-${ANDROID_SDK_ROOT:-}}
if [ -z "$SDK" ]; then
  for d in "${LOCALAPPDATA:-/nonexistent}/Android/Sdk" "$HOME/Library/Android/sdk" "$HOME/Android/Sdk"; do
    if [ -d "$d" ]; then SDK=$d; break; fi
  done
fi
[ -d "${SDK:-}" ] || die "Android SDK not found (set ANDROID_HOME)"
BT_VER=$(newest "$SDK/build-tools")
[ -n "$BT_VER" ] || die "no build-tools in $SDK/build-tools"
BT=$SDK/build-tools/$BT_VER
for tool in "aapt2$EXE" "aapt$EXE" "zipalign$EXE" lib/apksigner.jar; do
  [ -e "$BT/$tool" ] || die "$BT/$tool missing (install build-tools with sdkmanager)"
done
PLATFORM=$(newest "$SDK/platforms")
[ -n "$PLATFORM" ] || die "no platform in $SDK/platforms"
ANDROID_JAR=$SDK/platforms/$PLATFORM/android.jar
[ -f "$ANDROID_JAR" ] || die "$ANDROID_JAR missing"
ADB=${ADB:-$SDK/platform-tools/adb$EXE}
if [ "$INSTALL" = 1 ] && [ ! -x "$ADB" ]; then die "adb not found at $ADB (set ADB)"; fi

# --- NDK -------------------------------------------------------------------
NDK=${ANDROID_NDK_HOME:-${ANDROID_NDK_ROOT:-}}
if [ -z "$NDK" ]; then
  # Stable releases only: preview folders (with a suffix) are skipped.
  v=$(ls -1 "$SDK/ndk" 2>/dev/null | grep -E '^[0-9]+\.[0-9]+\.[0-9]+$' | sort -V | tail -n 1 || true)
  [ -n "$v" ] || die "no NDK in $SDK/ndk (set ANDROID_NDK_HOME)"
  NDK=$SDK/ndk/$v
fi
HOST=""
for h in windows-x86_64 linux-x86_64 darwin-x86_64; do
  if [ -d "$NDK/toolchains/llvm/prebuilt/$h" ]; then HOST=$h; break; fi
done
[ -n "$HOST" ] || die "no LLVM toolchain in $NDK/toolchains/llvm/prebuilt"
NDKBIN=$NDK/toolchains/llvm/prebuilt/$HOST/bin
CLANG=$NDKBIN/$TARGET$MIN_SDK-clang
case "$HOST" in windows-*) CLANG=$CLANG.cmd ;; esac
[ -e "$CLANG" ] || die "$CLANG missing (NDK without API $MIN_SDK?)"
rustup target list --installed 2>/dev/null | grep -qx "$TARGET" || die "Rust target missing: rustup target add $TARGET"

# --- JDK (apksigner, keytool) ----------------------------------------------
JAVA_BIN=""
for d in "${JAVA_HOME:-}" "${PROGRAMFILES:-/nonexistent}/Android/Android Studio/jbr" \
  "/Applications/Android Studio.app/Contents/jbr/Contents/Home" /opt/android-studio/jbr "$HOME/android-studio/jbr"; do
  if [ -n "$d" ] && [ -x "$d/bin/java$EXE" ]; then JAVA_BIN=$d/bin; break; fi
done
if [ -z "$JAVA_BIN" ] && command -v java >/dev/null 2>&1; then JAVA_BIN=$(dirname "$(command -v java)"); fi
[ -n "$JAVA_BIN" ] || die "no JDK found (apksigner needs Java): set JAVA_HOME"
JAVA=$JAVA_BIN/java$EXE
KEYTOOL=$JAVA_BIN/keytool$EXE

OUT=target/android
WORK=$OUT/$ABI
APK=$OUT/iron-gallery-debug-$ABI.apk
rm -rf "$WORK"
mkdir -p "$WORK/stage/lib/$ABI"

# --- debug key -------------------------------------------------------------
KS=$HOME/.android/debug.keystore
if [ ! -f "$KS" ]; then
  KS=$OUT/debug.keystore
  if [ ! -f "$KS" ]; then
    [ -x "$KEYTOOL" ] || die "no debug key and no keytool next to $JAVA"
    "$KEYTOOL" -genkeypair -keystore "$(native "$KS")" -storepass android -keypass android \
      -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 \
      -dname "CN=Android Debug,O=Android,C=US" >/dev/null
  fi
fi

# --- native library --------------------------------------------------------
UPPER=$(printf '%s' "$TARGET" | tr 'a-z-' 'A-Z_')
LOWER=$(printf '%s' "$TARGET" | tr '-' '_')
export "CARGO_TARGET_${UPPER}_LINKER=$(native "$CLANG")"
export "CC_${LOWER}=$(native "$CLANG")"
export "AR_${LOWER}=$(native "$NDKBIN/llvm-ar$EXE")"
echo "==> cargo build (debug, $TARGET, NDK $(basename "$NDK"))"
cargo build -p iron-gallery --lib --target "$TARGET"
SO=target/$TARGET/debug/$LIB
[ -f "$SO" ] || die "$SO was not produced"
cp "$SO" "$WORK/stage/lib/$ABI/$LIB"
"$NDKBIN/llvm-strip$EXE" --strip-debug "$WORK/stage/lib/$ABI/$LIB"

# --- manifest and resources ------------------------------------------------
cat > "$WORK/AndroidManifest.xml" <<MANIFEST
<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="$PACKAGE"
    android:versionCode="$VERSION_CODE" android:versionName="$VERSION">
  <uses-permission android:name="android.permission.INTERNET" />
  <application
      android:label="Iron Gallery (debug)"
      android:hasCode="false"
      android:debuggable="true"
      android:extractNativeLibs="true"
      android:enableOnBackInvokedCallback="false"
      android:theme="@android:style/Theme.DeviceDefault.NoActionBar">
    <activity
        android:name="android.app.NativeActivity"
        android:exported="true"
        android:launchMode="singleTask"
        android:windowSoftInputMode="adjustResize"
        android:configChanges="orientation|screenSize|screenLayout|smallestScreenSize|keyboard|keyboardHidden|navigation|uiMode|density|fontScale|locale|layoutDirection|colorMode">
      <meta-data android:name="android.app.lib_name" android:value="$LIB_NAME" />
      <intent-filter>
        <action android:name="android.intent.action.MAIN" />
        <category android:name="android.intent.category.LAUNCHER" />
      </intent-filter>
    </activity>
  </application>
</manifest>
MANIFEST
echo "==> package $PACKAGE ($ABI)"
"$BT/aapt2$EXE" link --manifest "$(native "$WORK/AndroidManifest.xml")" -I "$(native "$ANDROID_JAR")" \
  --min-sdk-version "$MIN_SDK" --target-sdk-version "$TARGET_SDK" \
  -o "$(native "$WORK/base.apk")"
(cd "$WORK/stage" && "$BT/aapt$EXE" add ../base.apk "lib/$ABI/$LIB" >/dev/null)
"$BT/zipalign$EXE" -f -p 4 "$(native "$WORK/base.apk")" "$(native "$WORK/aligned.apk")"
"$JAVA" -jar "$(native "$BT/lib/apksigner.jar")" sign --ks "$(native "$KS")" \
  --ks-key-alias androiddebugkey --ks-pass pass:android --key-pass pass:android \
  --out "$(native "$APK")" "$(native "$WORK/aligned.apk")"
"$JAVA" -jar "$(native "$BT/lib/apksigner.jar")" verify "$(native "$APK")"
rm -rf "$WORK"
echo "APK: $APK ($(du -h "$APK" | cut -f1))"
echo "Package: $PACKAGE"

# --- install and start -----------------------------------------------------
if [ "$INSTALL" = 1 ]; then
  "$ADB" get-state >/dev/null 2>&1 || die "no device or emulator attached (adb devices)"
  echo "==> install and start"
  "$ADB" install -r -t "$(native "$APK")"
  "$ADB" shell am force-stop "$PACKAGE" || true
  "$ADB" shell run-as "$PACKAGE" rm -f files/Logs/mcp.txt >/dev/null 2>&1 || true
  "$ADB" shell am start -n "$PACKAGE/android.app.NativeActivity" >/dev/null
  i=0
  while [ $i -lt 60 ]; do
    if "$ADB" shell run-as "$PACKAGE" cat files/Logs/mcp.txt 2>/dev/null | grep -q '^http://'; then
      echo "MCP is up (token in files/Logs/mcp.txt)."
      echo "IRON_ANDROID_PACKAGE=$PACKAGE IRON_ANDROID_SCRIPTS=examples/iron-gallery/scripts"
      exit 0
    fi
    i=$((i + 1))
    sleep 1
  done
  echo "The app started but files/Logs/mcp.txt did not appear in 60 s (see adb logcat; files/Logs/error.txt)" >&2
  exit 1
fi
