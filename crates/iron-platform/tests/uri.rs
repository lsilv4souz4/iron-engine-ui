//! URL references split as RFC 3986 does, percent-encoding per
//! component, and `application/x-www-form-urlencoded` queries.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::indexing_slicing
)]

// Wasm tests (tools/test-wasm.sh): on wasm32 every `#[test]` here runs as
// a `#[wasm_bindgen_test]`.
#[cfg(target_arch = "wasm32")]
#[macro_use]
extern crate iron_wasm_test;

use iron_platform::uri::{
    form_decode, form_encode, percent_decode, percent_encode, EncodeSet, Uri, UriError,
};

#[test]
fn splits_the_five_components() {
    let uri = Uri::parse("app://user@host:8080/a/b%20c?x=1&y=%C3%A9#top").unwrap();
    assert_eq!(uri.scheme(), Some("app"));
    assert_eq!(uri.authority(), Some("user@host:8080"));
    assert_eq!(uri.host(), Some("host"));
    assert_eq!(uri.port(), Some(8080));
    assert_eq!(uri.path(), "/a/b%20c");
    assert_eq!(uri.query(), Some("x=1&y=%C3%A9"));
    assert_eq!(uri.fragment(), Some("top"));
    assert_eq!(uri.path_segments().collect::<Vec<_>>(), ["a", "b c"]);
    assert_eq!(
        uri.to_string(),
        "app://user@host:8080/a/b%20c?x=1&y=%C3%A9#top"
    );
}

#[test]
fn relative_references_and_ipv6() {
    let relative = Uri::parse("/placas?busca=ab").unwrap();
    assert_eq!(relative.scheme(), None);
    assert_eq!(relative.authority(), None);
    assert_eq!(relative.path(), "/placas");
    let v6 = Uri::parse("http://[::1]:3000/").unwrap();
    assert_eq!(v6.host(), Some("[::1]"));
    assert_eq!(v6.port(), Some(3000));
}

#[test]
fn rejects_what_is_not_a_uri() {
    assert_eq!(Uri::parse("a b"), Err(UriError::InvalidCharacter(' ')));
    assert_eq!(Uri::parse("1abc:x"), Err(UriError::InvalidScheme));
    assert!(Uri::parse("http://h:99999/").is_err(), "port out of range");
}

#[test]
fn percent_encoding_by_component() {
    assert_eq!(
        percent_encode("a b/é", EncodeSet::Component),
        "a%20b%2F%C3%A9"
    );
    assert_eq!(percent_encode("a b/é", EncodeSet::Path), "a%20b/%C3%A9");
    assert_eq!(percent_encode("a?b#c", EncodeSet::Query), "a?b%23c");
    assert_eq!(percent_decode("a%20b%2F%C3%A9").unwrap(), "a b/é");
}

#[test]
fn malformed_escapes_pass_through_and_bad_utf8_is_an_error() {
    assert_eq!(percent_decode("100%").unwrap(), "100%");
    assert_eq!(percent_decode("%zz").unwrap(), "%zz");
    assert_eq!(percent_decode("%C3"), Err(UriError::InvalidUtf8));
}

#[test]
fn form_queries_use_plus_for_space() {
    let pairs = form_decode("search=plate+abc&page=2&empty&x=a%26b");
    assert_eq!(
        pairs,
        vec![
            ("search".to_owned(), "plate abc".to_owned()),
            ("page".to_owned(), "2".to_owned()),
            ("empty".to_owned(), String::new()),
            ("x".to_owned(), "a&b".to_owned()),
        ]
    );
    assert_eq!(
        form_encode([("search", "plate abc"), ("x", "a&b=é")]),
        "search=plate+abc&x=a%26b%3D%C3%A9"
    );
}

/// Seeded random text (splitmix64): ASCII, accents, CJK, emoji and the
/// characters that need escaping, so every run checks the same cases.
struct Texts(u64);
impl Texts {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
    fn text(&mut self) -> String {
        const POOL: [&str; 16] = [
            "a", "Z", "0", " ", "+", "%", "&", "=", "/", "?", "#", "é", "ç", "語", "🚗", "~",
        ];
        let len = self.next() % 12;
        (0..len)
            .map(|_| POOL[(self.next() % POOL.len() as u64) as usize])
            .collect()
    }
}

const CASES: usize = 2000;

#[test]
fn any_text_survives_a_component_round_trip() {
    let mut texts = Texts(1);
    for _ in 0..CASES {
        let text = texts.text();
        let encoded = percent_encode(&text, EncodeSet::Component);
        assert!(encoded.bytes().all(|b| b.is_ascii_graphic()), "{encoded}");
        assert_eq!(percent_decode(&encoded).unwrap(), text);
    }
}

#[test]
fn any_pairs_survive_a_form_round_trip() {
    let mut texts = Texts(2);
    for _ in 0..CASES {
        let count = texts.next() % 6;
        let pairs: Vec<(String, String)> =
            (0..count).map(|_| (texts.text(), texts.text())).collect();
        let encoded = form_encode(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        assert_eq!(form_decode(&encoded), pairs, "{encoded}");
    }
}

#[test]
fn any_path_segments_survive_parse_and_display() {
    let mut texts = Texts(3);
    for _ in 0..CASES {
        let count = 1 + texts.next() % 4;
        let segments: Vec<String> = (0..count).map(|_| texts.text()).collect();
        let path: String = segments
            .iter()
            .map(|s| format!("/{}", percent_encode(s, EncodeSet::Component)))
            .collect();
        let uri = Uri::parse(&format!("app://host{path}")).unwrap();
        assert_eq!(uri.path_segments().collect::<Vec<_>>(), segments);
        assert_eq!(Uri::parse(&uri.to_string()).unwrap(), uri);
    }
}
