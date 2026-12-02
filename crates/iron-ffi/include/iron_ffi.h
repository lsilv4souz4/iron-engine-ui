/*
 * iron_ffi.h - stable C ABI of Iron Engine UI (ABI version 1).
 *
 * Design (see crates/iron-ffi/src/lib.rs):
 *   - IronApp is opaque: created by iron_app_new, released by iron_app_free.
 *   - Every fallible call returns an IronStatus (IRON_OK = 0). The message of
 *     the last failure on the calling thread is read with iron_last_error.
 *   - Strings are UTF-8, NUL-terminated, borrowed only for the call. Output
 *     buffers receive a NUL-terminated copy (truncated, if needed, on a UTF-8
 *     character boundary, so it stays valid UTF-8); a short
 *     buffer gives IRON_ERR_BUFFER and out_len holds the full length.
 *   - An app belongs to the thread that created it. Other threads get
 *     IRON_ERR_THREAD. iron_app_free from another thread is refused.
 *   - Callbacks run on the UI thread; their IronEvent strings are valid only
 *     during the call. A callback may call any iron_app_* function of the
 *     same app, except iron_app_free (refused while a callback runs).
 *     Events raised from inside a callback (iron_app_activate, navigation)
 *     are queued and delivered after it returns, never re-entered.
 *   - iron_app_free returns nothing: when it is refused, iron_last_error
 *     holds the reason (it is empty after a successful free).
 *   - Panics never cross the boundary (IRON_ERR_PANIC), including one raised
 *     while iron_app_run delivers events: iron_app_run returns
 *     IRON_ERR_PANIC, iron_last_error holds the panic message, and the app
 *     can be freed. In the other direction a callback must not unwind into
 *     the library (a C++ exception or a longjmp out of it is undefined
 *     behavior, as with any C library): catch inside the callback.
 */
#ifndef IRON_FFI_H
#define IRON_FFI_H

#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

/* ABI version: bumped only on incompatible changes. */
#define IRON_ABI_VERSION 1

/* Opaque application handle. */
typedef struct IronApp IronApp;

/* Status code returned by fallible calls. */
typedef int IronStatus;

/* Status codes. */
#define IRON_OK 0
#define IRON_ERR_NULL 1
#define IRON_ERR_UTF8 2
#define IRON_ERR_PARSE 3
#define IRON_ERR_SCHEMA 4
#define IRON_ERR_NOT_FOUND 5
#define IRON_ERR_TYPE 6
#define IRON_ERR_THREAD 7
#define IRON_ERR_NO_SCREEN 8
#define IRON_ERR_BUFFER 9
#define IRON_ERR_IO 10
#define IRON_ERR_RUNTIME 11
#define IRON_ERR_PANIC 12
#define IRON_ERR_INVALID 13
#define IRON_ERR_BUSY 14

/* Event kinds (IronEvent.kind). */
#define IRON_EVENT_CLICK 1
#define IRON_EVENT_CHANGE 2
#define IRON_EVENT_SUBMIT 3
#define IRON_EVENT_NAVIGATE 4

/* Color variants for iron_app_set_theme_variant (index order). */
#define IRON_VARIANT_TONAL_SPOT 0
#define IRON_VARIANT_NEUTRAL 1
#define IRON_VARIANT_VIBRANT 2
#define IRON_VARIANT_EXPRESSIVE 3
#define IRON_VARIANT_FIDELITY 4
#define IRON_VARIANT_CONTENT 5
#define IRON_VARIANT_RAINBOW 6
#define IRON_VARIANT_FRUIT_SALAD 7
#define IRON_VARIANT_MONOCHROME 8

/* Contrast levels for iron_app_set_contrast. */
#define IRON_CONTRAST_STANDARD 0
#define IRON_CONTRAST_MEDIUM 1
#define IRON_CONTRAST_HIGH 2

/* Event passed to the callback. Strings live only during the call. */
typedef struct IronEvent {
    uint32_t kind;
    const char *source;
    const char *action;
    const char *value;
} IronEvent;

/* void (*)(IronApp *app, const IronEvent *event, void *user_data) */
typedef void (*IronEventCallback)(IronApp *app, const IronEvent *event, void *user_data);

/* Library information. */

/* Returns the ABI version of the library (IRON_ABI_VERSION). */
uint32_t iron_abi_version(void);

/* Static NUL-terminated library version. Do not free. */
const char *iron_version(void);

/* Copies the last error of this thread into buf (NUL-terminated, truncated
 * if needed). Returns the full length in bytes; 0 after a success. */
size_t iron_last_error(char *buf, size_t cap);

/* Status of the last call on this thread (IRON_OK before any call). Use it to
 * read the outcome of iron_app_free, which returns nothing. */
IronStatus iron_last_status(void);

/* App lifetime. */

/* Creates an app with a window title (NULL is an error) and a size of
 * 1..=16384 per side. On success *out receives the handle. */
IronStatus iron_app_new(const char *title, uint32_t width, uint32_t height, IronApp **out);

/* Releases the app. NULL is a no-op. Refused (the handle stays valid) from
 * another thread, inside a callback or while the run loop is active; read the
 * outcome with iron_last_status().
 *
 * Contract: release each handle exactly once; the pointer must not be used
 * after it is released. A second free or a call with a stale pointer is
 * answered with IRON_ERR_INVALID on a best-effort basis (not guaranteed if
 * the address was reused by a newer app). */
void iron_app_free(IronApp *app);

/* Screens. Loading again hot-swaps the screen and keeps the state. */

/* Loads a declarative screen from a JSON string. */
IronStatus iron_app_load_json(IronApp *app, const char *json);

/* Loads a declarative screen from a TOML string. */
IronStatus iron_app_load_toml(IronApp *app, const char *toml);

/* Loads a .json or .toml file; the path is kept for hot reload. */
IronStatus iron_app_load_file(IronApp *app, const char *path);

/* Enables watching the loaded file in debug builds of the library (no effect
 * in release builds). */
IronStatus iron_app_set_hot_reload(IronApp *app, int enabled);

/* Events. */

/* Sets the event callback; NULL removes it. user_data is passed back as is. */
IronStatus iron_app_set_callback(IronApp *app, IronEventCallback cb, void *user_data);

/* Activates (presses) the button with the given node id. */
IronStatus iron_app_activate(IronApp *app, const char *node_id);

/* Values (state keys). Setting a value raises no event. */

/* Sets a text state value. */
IronStatus iron_app_set_text(IronApp *app, const char *key, const char *value);

/* Sets a boolean state value (0 = false, anything else = true). */
IronStatus iron_app_set_bool(IronApp *app, const char *key, int value);

/* Sets a numeric state value. */
IronStatus iron_app_set_number(IronApp *app, const char *key, double value);

/* Reads any value as text into buf. out_len (may be NULL) receives the full
 * length. Returns IRON_ERR_BUFFER if buf is too small; buf is NUL-terminated
 * whenever cap > 0. When cap is 0 nothing is written (buf may be NULL) and the
 * result is IRON_ERR_BUFFER, even for empty text; use out_len to size a buffer. */
IronStatus iron_app_get_text(IronApp *app, const char *key, char *buf, size_t cap, size_t *out_len);

/* Reads a boolean state value into *out (0 or 1). */
IronStatus iron_app_get_bool(IronApp *app, const char *key, int *out);

/* Reads a numeric state value into *out. */
IronStatus iron_app_get_number(IronApp *app, const char *key, double *out);

/* Navigation. */

/* Shows the page with the given id. */
IronStatus iron_app_navigate(IronApp *app, const char *page_id);

/* Copies the current page id into buf (same rules as iron_app_get_text). */
IronStatus iron_app_current_page(IronApp *app, char *buf, size_t cap, size_t *out_len);

/* Theme. Calls made before a screen is loaded are applied on load. */

/* Sets the seed color, 0xRRGGBB. */
IronStatus iron_app_set_theme_seed(IronApp *app, uint32_t rgb);

/* Sets the color variant (IRON_VARIANT_*). */
IronStatus iron_app_set_theme_variant(IronApp *app, uint32_t variant);

/* Sets dark mode (0 = light, anything else = dark). */
IronStatus iron_app_set_dark(IronApp *app, int dark);

/* Sets the contrast level (IRON_CONTRAST_*). */
IronStatus iron_app_set_contrast(IronApp *app, uint32_t contrast);

/* Sets a theme preset by id; NULL clears the preset. */
IronStatus iron_app_set_theme_preset(IronApp *app, const char *preset_id);

/* Run loop. */

/* Opens the window and blocks until it closes. Once per process. Requires a
 * loaded screen. */
IronStatus iron_app_run(IronApp *app);

/* Closes the window at the next idle point (usable from a callback). */
IronStatus iron_app_request_exit(IronApp *app);

#ifdef __cplusplus
}
#endif

#endif /* IRON_FFI_H */
