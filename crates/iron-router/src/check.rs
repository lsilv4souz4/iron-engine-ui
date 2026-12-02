//! Compile-time checks of a route table.
//!
//! `const fn`s over pattern texts, so the `routes!` macro can refuse a
//! malformed pattern, a parameter without a field (or the reverse) and two
//! routes that match the same URLs while the app compiles. They answer an
//! error code ([`OK`] when there is nothing wrong); the macro turns each
//! code into a message that names the variant. The same rules as
//! [`Pattern::parse`](crate::Pattern::parse) and the
//! [`Matcher`](crate::Matcher) conflict check.

/// No problem.
pub const OK: u8 = 0;
/// The pattern does not start with `/`.
pub const MISSING_LEADING_SLASH: u8 = 1;
/// `//`, or a `/` at the end of a pattern other than `/`.
pub const EMPTY_SEGMENT: u8 = 2;
/// A `:` or `*` without an identifier after it.
pub const INVALID_NAME: u8 = 3;
/// A `*rest` segment that is not the last one.
pub const REST_NOT_LAST: u8 = 4;
/// The same name twice in one pattern.
pub const DUPLICATE_NAME: u8 = 5;
/// A query piece that is not `:name`.
pub const INVALID_QUERY: u8 = 6;
/// A pattern name without a field of that name.
pub const NAME_WITHOUT_FIELD: u8 = 7;
/// A field without a pattern name.
pub const FIELD_WITHOUT_NAME: u8 = 8;
/// Another pattern of the table has the same path shape.
pub const CONFLICT: u8 = 9;

/// `(before, Some(after))` at the first `separator`.
const fn split_once(bytes: &[u8], separator: u8) -> (&[u8], Option<&[u8]>) {
    let mut index = 0;
    let mut rest = bytes;
    while let Some((byte, tail)) = rest.split_first() {
        if *byte == separator {
            let (before, _) = bytes.split_at(index);
            return (before, Some(tail));
        }
        index += 1;
        rest = tail;
    }
    (bytes, None)
}

const fn bytes_eq(a: &[u8], b: &[u8]) -> bool {
    let (mut a, mut b) = (a, b);
    loop {
        match (a.split_first(), b.split_first()) {
            (None, None) => return true,
            (Some((x, a_tail)), Some((y, b_tail))) => {
                if *x != *y {
                    return false;
                }
                a = a_tail;
                b = b_tail;
            }
            _ => return false,
        }
    }
}

const fn is_identifier(name: &[u8]) -> bool {
    let Some((first, mut rest)) = name.split_first() else {
        return false;
    };
    if !(first.is_ascii_alphabetic() || *first == b'_') {
        return false;
    }
    while let Some((byte, tail)) = rest.split_first() {
        if !(byte.is_ascii_alphanumeric() || *byte == b'_') {
            return false;
        }
        rest = tail;
    }
    true
}

/// 0 static, 1 `:param`, 2 `*rest`.
const fn kind(segment: &[u8]) -> u8 {
    match segment.split_first() {
        Some((b':', _)) => 1,
        Some((b'*', _)) => 2,
        _ => 0,
    }
}

/// Bytes up to the next `/`, `?` or `&`.
const fn name_len(bytes: &[u8]) -> usize {
    let mut length = 0;
    let mut rest = bytes;
    while let Some((byte, tail)) = rest.split_first() {
        if *byte == b'/' || *byte == b'?' || *byte == b'&' {
            break;
        }
        length += 1;
        rest = tail;
    }
    length
}

/// The `n`-th parameter name of a pattern (path names, then query names).
const fn name_at(pattern: &[u8], n: usize) -> Option<&[u8]> {
    let mut rest = pattern;
    let mut previous = 0u8;
    let mut count = 0;
    while let Some((byte, tail)) = rest.split_first() {
        if (*byte == b':' || *byte == b'*')
            && (previous == b'/' || previous == b'?' || previous == b'&')
        {
            if count == n {
                return Some(tail.split_at(name_len(tail)).0);
            }
            count += 1;
        }
        previous = *byte;
        rest = tail;
    }
    None
}

const fn has_name(pattern: &[u8], name: &[u8]) -> bool {
    let mut n = 0;
    while let Some(known) = name_at(pattern, n) {
        if bytes_eq(known, name) {
            return true;
        }
        n += 1;
    }
    false
}

/// The error code of a pattern text ([`OK`] when it is valid).
pub const fn validate_pattern(pattern: &str) -> u8 {
    let bytes = pattern.as_bytes();
    let (path, query) = split_once(bytes, b'?');
    let Some((b'/', mut body)) = path.split_first() else {
        return MISSING_LEADING_SLASH;
    };
    if !body.is_empty() {
        let mut after_rest = false;
        loop {
            let (segment, next) = split_once(body, b'/');
            if after_rest {
                return REST_NOT_LAST;
            }
            if segment.is_empty() {
                return EMPTY_SEGMENT;
            }
            let segment_kind = kind(segment);
            if segment_kind != 0 {
                if let Some((_, name)) = segment.split_first() {
                    if !is_identifier(name) {
                        return INVALID_NAME;
                    }
                }
            }
            after_rest = segment_kind == 2;
            match next {
                Some(next) => body = next,
                None => break,
            }
        }
    }
    if let Some(mut query) = query {
        loop {
            let (piece, next) = split_once(query, b'&');
            match piece.split_first() {
                Some((b':', name)) => {
                    if !is_identifier(name) {
                        return INVALID_NAME;
                    }
                }
                _ => return INVALID_QUERY,
            }
            match next {
                Some(next) => query = next,
                None => break,
            }
        }
    }
    let mut i = 0;
    while let Some(name) = name_at(bytes, i) {
        let mut j = i + 1;
        while let Some(other) = name_at(bytes, j) {
            if bytes_eq(name, other) {
                return DUPLICATE_NAME;
            }
            j += 1;
        }
        i += 1;
    }
    OK
}

/// Whether two patterns match the same URLs: the same number of path
/// segments, the same kind at each position and the same static texts.
pub const fn same_shape(a: &str, b: &str) -> bool {
    let (a, _) = split_once(a.as_bytes(), b'?');
    let (b, _) = split_once(b.as_bytes(), b'?');
    let (Some((_, mut a)), Some((_, mut b))) = (a.split_first(), b.split_first()) else {
        return false;
    };
    if a.is_empty() || b.is_empty() {
        return a.is_empty() && b.is_empty();
    }
    loop {
        let (segment_a, next_a) = split_once(a, b'/');
        let (segment_b, next_b) = split_once(b, b'/');
        let kind_a = kind(segment_a);
        if kind_a != kind(segment_b) || (kind_a == 0 && !bytes_eq(segment_a, segment_b)) {
            return false;
        }
        match (next_a, next_b) {
            (None, None) => return true,
            (Some(next_a), Some(next_b)) => {
                a = next_a;
                b = next_b;
            }
            _ => return false,
        }
    }
}

/// Whether the pattern at `index` has the same shape as another one.
pub const fn conflicts(patterns: &[&str], index: usize) -> bool {
    let mut position = 0;
    let mut rest = patterns;
    let mut own: Option<&str> = None;
    while let Some((pattern, tail)) = rest.split_first() {
        if position == index {
            own = Some(pattern);
        }
        position += 1;
        rest = tail;
    }
    let Some(own) = own else {
        return false;
    };
    let mut position = 0;
    let mut rest = patterns;
    while let Some((pattern, tail)) = rest.split_first() {
        if position != index && same_shape(own, pattern) {
            return true;
        }
        position += 1;
        rest = tail;
    }
    false
}

/// Every check of one route: its pattern, its fields against the pattern's
/// names, and conflicts with the rest of the table.
pub const fn check_route(patterns: &[&str], index: usize, fields: &[&str]) -> u8 {
    let mut position = 0;
    let mut rest = patterns;
    let mut own: Option<&str> = None;
    while let Some((pattern, tail)) = rest.split_first() {
        if position == index {
            own = Some(pattern);
        }
        position += 1;
        rest = tail;
    }
    let Some(own) = own else {
        return OK;
    };
    let code = validate_pattern(own);
    if code != OK {
        return code;
    }
    let bytes = own.as_bytes();
    let mut n = 0;
    while let Some(name) = name_at(bytes, n) {
        let mut found = false;
        let mut rest = fields;
        while let Some((field, tail)) = rest.split_first() {
            if bytes_eq(field.as_bytes(), name) {
                found = true;
            }
            rest = tail;
        }
        if !found {
            return NAME_WITHOUT_FIELD;
        }
        n += 1;
    }
    let mut rest = fields;
    while let Some((field, tail)) = rest.split_first() {
        if !has_name(bytes, field.as_bytes()) {
            return FIELD_WITHOUT_NAME;
        }
        rest = tail;
    }
    if conflicts(patterns, index) {
        return CONFLICT;
    }
    OK
}
