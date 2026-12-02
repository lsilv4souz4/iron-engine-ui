//! Test-only shim for running a crate's ordinary `#[test]` functions on
//! `wasm32-unknown-unknown`.
//!
//! **Depends on:** no other workspace crate.
//!
//! `wasm-bindgen-test` only runs functions marked `#[wasm_bindgen_test]`. A
//! crate that wants its existing unit tests to run there adds, at its root:
//!
//! ```ignore
//! #[cfg(all(test, target_arch = "wasm32"))]
//! #[macro_use]
//! extern crate iron_wasm_test;
//! ```
//!
//! `#[macro_use]` puts this crate's `test` attribute ahead of the standard
//! one, so every `#[test]` in the crate becomes a `#[wasm_bindgen_test]`
//! without touching the tests. Native builds never see this crate.
//!
//! An integration test (a file under `tests/`) is a crate of its own and
//! takes the same three lines, with `cfg(target_arch = "wasm32")` alone.
//! wasm32 has no file system, so a test that reads fixtures takes them from
//! [`embed_dir!`] there.

use proc_macro::{Delimiter, Group, Ident, Punct, Spacing, Span, TokenStream, TokenTree};

/// Stands in for the standard `#[test]` on wasm32: re-emits the function
/// under `#[::wasm_bindgen_test::wasm_bindgen_test]`.
///
/// Clippy only recognizes a `#[test]` function as a test, so on wasm32 it
/// lost the workspace's `allow-indexing-slicing-in-tests` and flagged
/// indexing that passes natively. The function also gets
/// `#[allow(clippy::indexing_slicing)]`, the same rule in both builds.
#[proc_macro_attribute]
pub fn test(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut out: TokenStream = "#[allow(clippy::indexing_slicing)]"
        .parse()
        .unwrap_or_default();
    out.extend(wasm_bindgen_test_attr());
    out.extend(item);
    out
}

/// `#[::wasm_bindgen_test::wasm_bindgen_test]`.
fn wasm_bindgen_test_attr() -> TokenStream {
    let span = Span::call_site();
    let path = [
        TokenTree::Punct(Punct::new(':', Spacing::Joint)),
        TokenTree::Punct(Punct::new(':', Spacing::Alone)),
        TokenTree::Ident(Ident::new("wasm_bindgen_test", span)),
        TokenTree::Punct(Punct::new(':', Spacing::Joint)),
        TokenTree::Punct(Punct::new(':', Spacing::Alone)),
        TokenTree::Ident(Ident::new("wasm_bindgen_test", span)),
    ];
    let mut out = TokenStream::new();
    out.extend([
        TokenTree::Punct(Punct::new('#', Spacing::Alone)),
        TokenTree::Group(Group::new(
            Delimiter::Bracket,
            path.into_iter().collect(),
        )),
    ]);
    out
}

/// `embed_dir!("tests/data/jpeg")`: every file of that directory (relative to
/// the manifest of the crate being compiled, not recursive), embedded with
/// `include_bytes!`, as a `&[(&str, &[u8])]` of file name and contents sorted
/// by name. For tests on wasm32, which cannot read the disk.
///
/// The list of files is read when the test is compiled: cargo rebuilds when
/// one of the files changes, not when a file is added, so touch the test
/// after adding a fixture.
#[proc_macro]
pub fn embed_dir(input: TokenStream) -> TokenStream {
    let literal = input
        .into_iter()
        .next()
        .map(|token| token.to_string())
        .unwrap_or_default();
    let relative = literal.trim_matches('"');
    let base = std::env::var("CARGO_MANIFEST_DIR").unwrap_or_default();
    let dir = std::path::Path::new(&base).join(relative);
    let Ok(entries) = std::fs::read_dir(&dir) else {
        let message = format!("embed_dir!: cannot read {}", dir.display());
        return format!("compile_error!({message:?})")
            .parse()
            .unwrap_or_default();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.path().is_file())
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    let mut out = String::from("{ const FILES: &[(&str, &[u8])] = &[");
    for name in names {
        let path = dir.join(&name).display().to_string();
        out.push_str(&format!("({name:?}, include_bytes!({path:?})),"));
    }
    out.push_str("]; FILES }");
    out.parse().unwrap_or_default()
}

/// Marks an `async fn` test that needs a GPU device, so one body runs on
/// both targets:
///
/// - native: an ordinary `#[test]` that drives the future to the end on the
///   test thread (the GPU calls block there, so a spin with `yield_now` is
///   enough);
/// - wasm32: an async `#[wasm_bindgen_test]`, because a browser only
///   resolves an adapter, a device or a mapped buffer on a later turn of its
///   event loop. Node has no WebGPU, so the test is ignored unless this
///   crate is built with the `gpu` feature, which `tools/test-wasm.sh
///   --browser` turns on.
///
/// `#[gpu_test(LOCK)]` also holds `LOCK` (a `Mutex<()>`) for the whole test
/// on native, where drivers dislike devices created in parallel.
#[proc_macro_attribute]
pub fn gpu_test(attr: TokenStream, item: TokenStream) -> TokenStream {
    let tokens: Vec<TokenTree> = item.into_iter().collect();
    let async_at = tokens
        .iter()
        .position(|t| matches!(t, TokenTree::Ident(i) if i.to_string() == "async"));
    let (Some(async_at), Some(body)) = (async_at, tokens.last()) else {
        return "compile_error!(\"gpu_test goes on an `async fn`\");"
            .parse()
            .unwrap_or_default();
    };
    let attrs = tokens.get(..async_at).unwrap_or_default();
    let signature = tokens
        .get(async_at + 1..tokens.len() - 1)
        .unwrap_or_default();
    let parse = |text: &str| -> TokenStream { text.parse().unwrap_or_default() };
    let attr_for_web = attr.clone();

    // Native: #[test] fn name() -> R { guard; drive(async move body) }
    let mut native = parse("#[cfg(not(target_arch = \"wasm32\"))] #[test]");
    native.extend(attrs.iter().cloned());
    native.extend(signature.iter().cloned());
    let mut block = TokenStream::new();
    if !attr.is_empty() {
        block.extend(parse("let _gpu_test_guard ="));
        block.extend([TokenTree::Group(Group::new(Delimiter::Parenthesis, attr))]);
        block.extend(parse(".lock().unwrap_or_else(|p| p.into_inner());"));
    }
    block.extend(parse("let mut __future = ::std::boxed::Box::pin"));
    let mut future = parse("async move");
    future.extend([body.clone()]);
    block.extend([TokenTree::Group(Group::new(Delimiter::Parenthesis, future))]);
    block.extend(parse(
        "; let mut __cx = ::std::task::Context::from_waker(::std::task::Waker::noop());
        loop {
            if let ::std::task::Poll::Ready(__value) =
                ::std::future::Future::poll(__future.as_mut(), &mut __cx)
            {
                return __value;
            }
            ::std::thread::yield_now();
        }",
    ));
    native.extend([TokenTree::Group(Group::new(Delimiter::Brace, block))]);

    // wasm32: #[wasm_bindgen_test] async fn name() -> R body
    let mut web = parse(
        "#[cfg(target_arch = \"wasm32\")] #[::wasm_bindgen_test::wasm_bindgen_test]",
    );
    // A test that already carries its own wasm-only `ignore` keeps that one.
    let has_ignore = attrs.iter().any(|t| t.to_string().contains("ignore"));
    if !cfg!(feature = "gpu") && !has_ignore {
        web.extend(parse(
            "#[ignore = \"needs WebGPU: sh tools/test-wasm.sh --browser\"]",
        ));
    }
    web.extend(attrs.iter().cloned());
    web.extend(parse("async"));
    web.extend(signature.iter().cloned());
    if attr_for_web.is_empty() {
        web.extend([body.clone()]);
    } else {
        // The lock is not taken (one thread, one test at a time); naming it
        // keeps it from being reported as unused.
        let mut block = parse("let _ = &");
        block.extend([TokenTree::Group(Group::new(
            Delimiter::Parenthesis,
            attr_for_web,
        ))]);
        block.extend(parse(";"));
        block.extend([body.clone()]);
        web.extend([TokenTree::Group(Group::new(Delimiter::Brace, block))]);
    }

    native.extend(web);
    native
}

/// Marks a test that needs a page: a document, a canvas and the browser's
/// event loop (the DOM glue of `iron-host-web`, `iron-web`). It exists on
/// wasm32 only, as a `#[wasm_bindgen_test]` (sync or `async`); Node has no
/// DOM, so it is ignored there unless this crate is built with the `dom`
/// feature, which `tools/test-wasm.sh --browser` turns on.
#[proc_macro_attribute]
pub fn dom_test(_attr: TokenStream, item: TokenStream) -> TokenStream {
    let mut out: TokenStream =
        "#[cfg(target_arch = \"wasm32\")] #[::wasm_bindgen_test::wasm_bindgen_test]"
            .parse()
            .unwrap_or_default();
    if !cfg!(feature = "dom") {
        out.extend(
            "#[ignore = \"needs a DOM: sh tools/test-wasm.sh --browser\"]"
                .parse::<TokenStream>()
                .unwrap_or_default(),
        );
    }
    out.extend(item);
    out
}
