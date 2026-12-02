/*
 * hello.c - minimal C host for the Iron Engine UI ABI (iron_ffi).
 *
 * Build, from crates/iron-ffi, after `cargo build -p iron-ffi`:
 *
 *   MSVC (Developer Command Prompt):
 *     cl /nologo /I include examples\hello.c /link ..\..\target\debug\iron_ffi.dll.lib
 *     copy ..\..\target\debug\iron_ffi.dll .
 *     hello.exe
 *
 *   gcc / clang on Linux (libiron_ffi.so) or macOS (libiron_ffi.dylib):
 *     cc -std=c99 -I include examples/hello.c -L ../../target/debug -liron_ffi -o hello
 *     LD_LIBRARY_PATH=../../target/debug ./hello
 *
 *   gcc / clang with the Windows GNU toolchain (import library libiron_ffi.dll.a):
 *     gcc -std=c99 -I include examples/hello.c -L ../../target/debug -liron_ffi -o hello.exe
 *
 * The program opens a window: close it to end the program.
 *
 * `hello --check` runs headless instead: it creates the app, loads the
 * screen, sets and reads values, fires events through the API (with a
 * callback that re-enters it), checks error codes and exits 0 on success,
 * without opening a window. The Rust test `hello_example_runs_headless`
 * (tests/header.rs) builds and runs it this way when a C compiler exists.
 */
#include <stdio.h>
#include <string.h>
#include "iron_ffi.h"

static const char *SCREEN_JSON =
    "{\"version\": 1, \"title\": \"Hello\","
    " \"state\": {\"name\": \"\", \"agree\": false},"
    " \"pages\": [{\"id\": \"home\", \"root\": {\"type\": \"column\", \"children\": ["
    "   {\"type\": \"text_field\", \"id\": \"name\", \"label\": \"Name\", \"bind\": \"name\"},"
    "   {\"type\": \"switch\", \"label\": \"I agree\", \"bind\": \"agree\", \"on_change\": \"agree_changed\"},"
    "   {\"type\": \"button\", \"id\": \"save\", \"label\": \"Save\", \"on_click\": \"save\"}"
    " ]}}]}";

/* Called on the UI thread for every event of the screen. */
static void on_event(IronApp *app, const IronEvent *ev, void *user_data)
{
    int *clicks = (int *)user_data;
    char name[256];
    size_t len = 0;
    IronStatus st;

    printf("event kind=%u source=%s action=%s value=%s\n",
           (unsigned)ev->kind, ev->source, ev->action, ev->value);

    if (ev->kind == IRON_EVENT_CLICK && strcmp(ev->action, "save") == 0) {
        (*clicks)++;
        st = iron_app_get_text(app, "name", name, sizeof name, &len);
        if (st == IRON_OK) {
            printf("saved name=\"%s\" (click %d)\n", name, *clicks);
        } else {
            printf("get_text failed: status %d, needs %u bytes\n",
                   (int)st, (unsigned)len);
        }
    }
}

#define CHECK(cond, what)                                              \
    do {                                                               \
        if (!(cond)) {                                                 \
            char e_[512];                                              \
            iron_last_error(e_, sizeof e_);                            \
            fprintf(stderr, "check failed: %s (last error: %s)\n",     \
                    what, e_);                                         \
            failures++;                                                \
        }                                                              \
    } while (0)

/* Headless run: every call of the ABI except iron_app_run. */
static int check(void)
{
    IronApp *app = NULL;
    int clicks = 0;
    int failures = 0;
    int b = 0;
    double d = 0.0;
    char buf[256];
    char tiny[4];
    size_t len = 0;

    CHECK(iron_abi_version() == IRON_ABI_VERSION, "abi version");
    CHECK(iron_version() != NULL && iron_version()[0] != '\0', "version");

    CHECK(iron_app_new(NULL, 10, 10, &app) == IRON_ERR_NULL, "NULL title");
    CHECK(iron_last_error(NULL, 0) > 0, "error message after failure");
    CHECK(iron_app_new("x", 0, 10, &app) == IRON_ERR_INVALID, "zero width");
    CHECK(iron_app_new("Hello", 480, 320, &app) == IRON_OK, "app_new");
    CHECK(iron_last_error(NULL, 0) == 0, "no error after success");
    if (app == NULL) {
        return 1;
    }

    /* Before a screen: theme is queued, values are refused. */
    CHECK(iron_app_set_theme_seed(app, 0x386A20) == IRON_OK, "seed before load");
    CHECK(iron_app_set_text(app, "name", "x") == IRON_ERR_NO_SCREEN, "no screen");
    CHECK(iron_app_load_json(app, "{") == IRON_ERR_PARSE, "parse error");
    CHECK(iron_app_load_json(app, SCREEN_JSON) == IRON_OK, "load_json");
    CHECK(iron_app_set_callback(app, on_event, &clicks) == IRON_OK, "set_callback");
    CHECK(iron_app_set_dark(app, 1) == IRON_OK, "dark");
    CHECK(iron_app_set_theme_variant(app, IRON_VARIANT_VIBRANT) == IRON_OK, "variant");
    CHECK(iron_app_set_theme_variant(app, 99) == IRON_ERR_INVALID, "bad variant");
    CHECK(iron_app_set_contrast(app, IRON_CONTRAST_HIGH) == IRON_OK, "contrast");
    CHECK(iron_app_set_theme_preset(app, "no-such-preset") == IRON_ERR_NOT_FOUND,
          "bad preset");
    CHECK(iron_app_set_theme_preset(app, NULL) == IRON_OK, "clear preset");

    /* Values. */
    CHECK(iron_app_set_text(app, "name", "Ana \xC3\xA9") == IRON_OK, "set_text");
    CHECK(iron_app_get_text(app, "name", buf, sizeof buf, &len) == IRON_OK, "get_text");
    CHECK(strcmp(buf, "Ana \xC3\xA9") == 0 && len == 6, "text round trip");
    CHECK(iron_app_get_text(app, "name", tiny, sizeof tiny, &len) == IRON_ERR_BUFFER,
          "short buffer");
    CHECK(len == 6 && strcmp(tiny, "Ana") == 0, "truncated copy and full length");
    CHECK(iron_app_get_text(app, "name", NULL, 0, &len) == IRON_ERR_BUFFER && len == 6,
          "length query");
    CHECK(iron_app_set_bool(app, "agree", 1) == IRON_OK, "set_bool");
    CHECK(iron_app_get_bool(app, "agree", &b) == IRON_OK && b == 1, "get_bool");
    CHECK(iron_app_set_bool(app, "name", 1) == IRON_ERR_TYPE, "wrong type");
    CHECK(iron_app_set_text(app, "missing", "x") == IRON_ERR_NOT_FOUND, "missing key");
    CHECK(iron_app_get_number(app, "agree", &d) == IRON_ERR_TYPE, "number of bool");

    /* Events: the callback reads "name" back through the API. */
    CHECK(iron_app_activate(app, "save") == IRON_OK, "activate");
    CHECK(clicks == 1, "callback ran once");
    CHECK(iron_app_activate(app, "nope") == IRON_ERR_NOT_FOUND, "activate missing");

    /* Navigation. */
    CHECK(iron_app_current_page(app, buf, sizeof buf, NULL) == IRON_OK
              && strcmp(buf, "home") == 0,
          "current page");
    CHECK(iron_app_navigate(app, "nowhere") == IRON_ERR_NOT_FOUND, "navigate missing");

    /* Run-loop calls outside the loop. */
    CHECK(iron_app_request_exit(app) == IRON_ERR_RUNTIME, "request_exit not running");

    CHECK(iron_app_set_callback(app, NULL, NULL) == IRON_OK, "remove callback");
    CHECK(iron_app_activate(app, "save") == IRON_OK && clicks == 1, "no callback");

    iron_app_free(app);
    iron_app_free(NULL);

    if (failures == 0) {
        printf("hello --check: OK\n");
        return 0;
    }
    fprintf(stderr, "hello --check: %d failure(s)\n", failures);
    return 1;
}

int main(int argc, char **argv)
{
    IronApp *app = NULL;
    IronStatus st;
    int clicks = 0;
    char err[512];
    size_t n;

    if (argc > 1 && strcmp(argv[1], "--check") == 0) {
        return check();
    }

    printf("iron_ffi ABI %u, library %s\n",
           (unsigned)iron_abi_version(), iron_version());

    st = iron_app_new("Hello", 480, 320, &app);
    if (st != IRON_OK) {
        goto fail;
    }
    st = iron_app_load_json(app, SCREEN_JSON);
    if (st != IRON_OK) {
        goto fail;
    }
    st = iron_app_set_callback(app, on_event, &clicks);
    if (st != IRON_OK) {
        goto fail;
    }
    st = iron_app_set_theme_seed(app, 0x386A20);
    if (st != IRON_OK) {
        goto fail;
    }
    st = iron_app_set_dark(app, 1);
    if (st != IRON_OK) {
        goto fail;
    }

    st = iron_app_run(app); /* blocks until the window closes */
    if (st != IRON_OK) {
        goto fail;
    }
    iron_app_free(app);
    return 0;

fail:
    n = iron_last_error(err, sizeof err);
    fprintf(stderr, "iron error %d: %s\n", (int)st,
            n > 0 ? err : "(no message)");
    if (app != NULL) {
        iron_app_free(app);
    }
    return 1;
}
