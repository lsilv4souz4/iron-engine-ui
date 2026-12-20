# iron-platform-android

**Depends on:** `iron-platform` (the contracts it implements) and `iron-engine-runtime` (the thread that reads the motion sensor).

Android implementation of the [`iron-platform`](../iron-platform/README.md) contracts.
Everything goes through JNI on the activity that `android-activity` publishes in `ndk-context`
(the `NativeActivity` of the winit host), with no Kotlin or Java code in the app. The `unsafe` code
lives in `src/native.rs`, `src/sensor.rs`, `src/a11y/android.rs` and `src/overlay.rs`.

| Contract | Description |
|---|---|
| Preferences (`read`) | `Configuration.uiMode` (light/dark), `fontScale` (text scale), `Settings.Global` (`animator_duration_scale` equal to zero = reduced motion), `Settings.Secure` (high contrast), `system_accent1_500` (accent color, Android 12+). `transparency` is `None` |
| Preferences (`subscribe`) | Wake-up only. Android does not notify native code, so `notify_system_changed()` calls the registered `wake` callbacks and whoever was woken re-reads preferences and insets. No polling |
| System insets (`safe_area`) | `View.getRootWindowInsets()` of the activity window: system bars and camera cutout (`WindowInsets.Type`, Android 11+; before that, `getSystemWindowInset*` with `DisplayCutout`). The on-screen keyboard is not included. While the window is not on screen, error `Failed` |
| Clipboard | `ClipboardManager`: plain text and, with `set_text_and_html`, also HTML (`supports_html` = `true`). From Android 10 on, background reads come back empty |
| Open URL | `Intent.ACTION_VIEW` with `FLAG_ACTIVITY_NEW_TASK`, after `validate_url`. With no app that opens the URL, it becomes an error |
| Storage | `getFilesDir()`, in `<files>/<application>/<key>`; the application name is validated |
| Process metrics | CPU time (`utime + stime`) from `/proc/self/stat`, with 100 ticks per second |
| Dialogs | `Unsupported`: the document picker result only reaches Java, with no path back to native code |
| Motion sensor | Gravity sensor (accelerometer where there is none) through the NDK `ASensorManager`, about 15 readings per second on a thread of its own, only while something watches |
| GPU memory | `Unsupported`: no GPU budget (`supports_gpu_budget` = `false`) |
| Menu bar | `Unsupported` |
| Window queries | Global pointer, window under a point and capture answer `None`; pointer metrics are `Unsupported` |

```rust
let services = iron_platform_android::services();
assert_eq!(services.family, iron_platform::OsFamily::Android);
```

Outside Android the crate compiles and every contract answers `Unsupported` (CPU
time, `None`).

## Host integration

- Call `iron_platform_android::notify_system_changed()` on gaining focus, on a
  size change, on a window scale change or when the activity resumes (`resume`).
- After that, re-read `services.window.safe_area(..)` and apply the result as
  the root padding, converting with `SafeAreaInsets::to_logical(scale)`.
- `iron-platform-detect` picks this crate on `target_os = "android"`.

## Speech dictation

`AndroidSpeechRecognizer` drives `android.speech.SpeechRecognizer`. A
`RecognitionListener` must be a Java object and a `NativeActivity` app has no
dex of its own, so the app carries a small Kotlin bridge (the same pattern as
the Back and insets bridges: the Kotlin activity forwards to JNI functions the
app's Rust library exports). Without the bridge the recognizer is unsupported
and `Md3DictationButton` shows disabled.

| Direction | Call |
|---|---|
| Kotlin → Rust | `nativeRegister(bridge)` → `iron_platform_android::register_speech_bridge(&mut env, &bridge)` |
| Kotlin → Rust | `nativeEvent(kind, text, code, value)` → `iron_platform_android::jni_speech_event(&mut env, kind, &text, code, value)` |
| Rust → Kotlin | `bridge.start(String? language, boolean interim)`, `bridge.stop()`, `bridge.cancel()` |
| Rust → Kotlin | after a segment end: `bridge.listenAgain()` or `bridge.finish()` |

`kind`: 0 partial (`text`), 1 final (`text`), 2 `onRmsChanged` (`value` in dB),
3 end, 4 error (`code`: a `SpeechRecognizer.ERROR_*` value, or -1 when no
recognition service is available), 5 segment end (`code` 0 after
results, or the `ERROR_NO_MATCH` / `ERROR_SPEECH_TIMEOUT` code, or any code
after `stop`). Every session ends with one `end`, also after an error.
`ERROR_INSUFFICIENT_PERMISSIONS` (9) becomes `SpeechError::PermissionDenied`.

**Continuous sessions.** `SpeechRecognizer` hears one utterance per
`startListening`. The bridge reports the end of each one as a segment end and
waits; Rust answers `listenAgain()` (the next utterance, on a fresh
recognizer; the old one is destroyed first) until the user stops or nothing
was recognized for the shared silence rule (`iron_platform::speech::silence_timeout`, 8 s by default), then `finish()` (the bridge sends
`end` and releases the recognizer). Each utterance's result is its own final
phrase, so the whole session accumulates in the target. Some devices play
the recognizer's start sound at each utterance.

### 1. Manifest

```xml
<uses-permission android:name="android.permission.RECORD_AUDIO" />
<!-- Android 11+: without it isRecognitionAvailable() is false. -->
<queries>
    <intent>
        <action android:name="android.speech.RecognitionService" />
    </intent>
</queries>
```

### 2. Rust exports, in the app's library

JNI names carry the Kotlin class, so the app exports them (here for
`com.example.app.SpeechBridge`):

```rust,ignore
#[unsafe(no_mangle)]
extern "system" fn Java_com_example_app_SpeechBridge_nativeRegister(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    bridge: jni::objects::JObject,
) {
    let _ = iron_platform_android::register_speech_bridge(&mut env, &bridge);
}

#[unsafe(no_mangle)]
extern "system" fn Java_com_example_app_SpeechBridge_nativeEvent(
    mut env: jni::JNIEnv,
    _class: jni::objects::JClass,
    kind: jni::sys::jint,
    text: jni::objects::JString,
    code: jni::sys::jint,
    value: jni::sys::jfloat,
) {
    iron_platform_android::jni_speech_event(&mut env, kind, &text, code, value);
}
```

### 3. `SpeechBridge.kt`

Put it in the app under its own package
(`app/src/main/java/<your/package>/SpeechBridge.kt`).

```kotlin
package com.example.app

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import android.speech.RecognitionListener
import android.speech.RecognizerIntent
import android.speech.SpeechRecognizer

/**
 * Dictation bridge: Rust calls start/stop/cancel; the listener reports back.
 * Sessions are continuous. At the end of each utterance the bridge sends
 * SEGMENT_END and waits for Rust's listenAgain() or finish().
 */
class SpeechBridge(private val activity: Activity) : RecognitionListener {
    private var recognizer: SpeechRecognizer? = null
    private var request: Intent? = null
    private var pending: Pair<String?, Boolean>? = null
    private var open = false
    private var stopping = false

    /** One utterance ended; waiting for Rust's listenAgain() or finish(). */
    private var waiting = false

    /** Call once from onCreate, after the native library is loaded. */
    fun install() = nativeRegister(this)

    /** Called from Rust (any thread). */
    fun start(language: String?, interim: Boolean) = activity.runOnUiThread {
        if (!SpeechRecognizer.isRecognitionAvailable(activity)) {
            report(ERROR, code = NOT_AVAILABLE)
            report(END)
        } else if (activity.checkSelfPermission(Manifest.permission.RECORD_AUDIO)
            != PackageManager.PERMISSION_GRANTED
        ) {
            pending = language to interim
            activity.requestPermissions(arrayOf(Manifest.permission.RECORD_AUDIO), REQUEST_CODE)
        } else {
            begin(language, interim)
        }
    }

    /** Called from Rust: what was heard still becomes a result, then the session ends. */
    fun stop() = activity.runOnUiThread {
        if (open) {
            stopping = true
            // Between two utterances there is nothing left to hear: end now.
            if (waiting) finishSession() else recognizer?.stopListening()
        }
    }

    /** Called from Rust: drop the session, report nothing. */
    fun cancel() = activity.runOnUiThread {
        pending = null
        open = false
        stopping = false
        waiting = false
        request = null
        release()
    }

    /** Called from Rust after a segment end: the session goes on with another utterance. */
    fun listenAgain() {
        activity.window.decorView.post {
            if (open && waiting) {
                waiting = false
                if (stopping) finishSession() else listen()
            }
        }
    }

    /** Called from Rust after a segment end: the session is over. */
    fun finish() {
        activity.window.decorView.post { finishSession() }
    }

    /** Forward Activity.onRequestPermissionsResult here; true when it was ours. */
    fun onRequestPermissionsResult(requestCode: Int, grantResults: IntArray): Boolean {
        if (requestCode != REQUEST_CODE) return false
        val request = pending ?: return true
        pending = null
        if (grantResults.firstOrNull() == PackageManager.PERMISSION_GRANTED) {
            begin(request.first, request.second)
        } else {
            report(ERROR, code = SpeechRecognizer.ERROR_INSUFFICIENT_PERMISSIONS)
            report(END)
        }
        return true
    }

    private fun begin(language: String?, interim: Boolean) {
        request = Intent(RecognizerIntent.ACTION_RECOGNIZE_SPEECH).apply {
            putExtra(RecognizerIntent.EXTRA_LANGUAGE_MODEL, RecognizerIntent.LANGUAGE_MODEL_FREE_FORM)
            putExtra(RecognizerIntent.EXTRA_PARTIAL_RESULTS, interim)
            if (language != null) putExtra(RecognizerIntent.EXTRA_LANGUAGE, language)
        }
        open = true
        stopping = false
        waiting = false
        listen()
    }

    /**
     * One utterance on a fresh recognizer: reusing one after onResults fails on some
     * devices (ERROR_CLIENT, ERROR_RECOGNIZER_BUSY). The previous one is destroyed first.
     */
    private fun listen() {
        release()
        val intent = request ?: return finishSession()
        recognizer = SpeechRecognizer.createSpeechRecognizer(activity).also {
            it.setRecognitionListener(this)
            it.startListening(intent)
        }
    }

    private fun release() {
        recognizer?.destroy()
        recognizer = null
    }

    private fun finishSession() {
        if (!open) return
        open = false
        stopping = false
        waiting = false
        request = null
        report(END)
        activity.window.decorView.post { release() }
    }

    /** End of one utterance: Rust answers with listenAgain() or finish(). */
    private fun endSegment(code: Int) {
        waiting = true
        report(SEGMENT_END, code = code)
    }

    private fun report(kind: Int, text: String? = null, code: Int = 0, value: Float = 0f) =
        nativeEvent(kind, text, code, value)

    private fun best(results: Bundle?) =
        results?.getStringArrayList(SpeechRecognizer.RESULTS_RECOGNITION)
            ?.firstOrNull()?.takeIf { it.isNotBlank() }

    private val listening get() = open && !waiting

    override fun onPartialResults(partialResults: Bundle?) {
        if (listening) best(partialResults)?.let { report(PARTIAL, it) }
    }

    override fun onResults(results: Bundle?) {
        if (!listening) return
        best(results)?.let { report(FINAL, it) }
        endSegment(0)
    }

    override fun onError(error: Int) {
        if (!listening) return
        val silence = error == SpeechRecognizer.ERROR_NO_MATCH ||
            error == SpeechRecognizer.ERROR_SPEECH_TIMEOUT
        if (stopping || silence) {
            endSegment(error)
        } else {
            report(ERROR, code = error)
            finishSession()
        }
    }

    override fun onRmsChanged(rmsdB: Float) {
        if (listening) report(LEVEL, value = rmsdB)
    }

    override fun onReadyForSpeech(params: Bundle?) {}
    override fun onBeginningOfSpeech() {}
    override fun onBufferReceived(buffer: ByteArray?) {}
    override fun onEndOfSpeech() {}
    override fun onEvent(eventType: Int, params: Bundle?) {}

    companion object {
        private const val PARTIAL = 0
        private const val FINAL = 1
        private const val LEVEL = 2
        private const val END = 3
        private const val ERROR = 4
        private const val SEGMENT_END = 5
        private const val NOT_AVAILABLE = -1
        private const val REQUEST_CODE = 0x5EEC

        @JvmStatic external fun nativeRegister(bridge: SpeechBridge)
        @JvmStatic external fun nativeEvent(kind: Int, text: String?, code: Int, value: Float)
    }
}
```

### 4. Activity

```kotlin
private lateinit var speech: SpeechBridge

override fun onCreate(savedInstanceState: Bundle?) {
    super.onCreate(savedInstanceState)
    speech = SpeechBridge(this).also { it.install() }
}

override fun onRequestPermissionsResult(
    requestCode: Int,
    permissions: Array<out String>,
    grantResults: IntArray,
) {
    if (!speech.onRequestPermissionsResult(requestCode, grantResults)) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    }
}
```

### `RECORD_AUDIO` runtime permission

1. The first `start` without the permission shows the system dialog; the
   session waits for the answer.
2. Granted: the session starts at once (no second click).
3. Refused: `ERROR_INSUFFICIENT_PERMISSIONS`, then `end`; the button shows and
   announces "Microphone permission denied" and goes back to its microphone
   icon.
4. After "Don't allow" twice (or "Don't ask again"), Android refuses without a
   dialog and the same message shows; the user grants the permission again in
   the app settings.

Limitations: `SpeechRecognizer` ends after one phrase (Android has no
continuous dictation), so each session yields at most one final result; the
`onRmsChanged` level drives the button's ring.

## Accessibility (`a11y`)

It delivers to Android the same AccessKit tree that the host builds for the desktop, through `accesskit_android` injected into the activity's View (a Java class in an embedded `.dex`, with no Java or Kotlin in the app). `AndroidAccessibility::new(activation, action)` installs the delegate; `update_if_active` applies the tree only after a screen reader or a test has asked for it. Outside Android the module compiles empty (`a11y::AVAILABLE` is `false`). Limitation: the `NativeActivity` keeps the input queue, so "explore by touch" does not yet reach the View.
