//! GFM extended autolink: bare `www.` addresses, `http://`,
//! `https://` and `ftp://` URLs, and e-mail addresses in running text become
//! links.
//!
//! It is a pass over the parsed document, run only when the policy asks for it
//! (`ContentPolicy::with_extended_autolink`), so the inline parser, its memory
//! of previous results and every result with the option off stay as they were.
//! It runs before the link rule, so a link made here is checked like any other.
//!
//! The scan is linear: every candidate is read forward until a character that
//! cannot belong to it, and the text it consumed is not scanned again.

use super::*;

/// Turns the bare addresses of every text in `blocks` into links.
pub(super) fn autolink_blocks(blocks: &mut [MdBlock]) {
    for block in blocks {
        match block {
            MdBlock::Paragraph(items) | MdBlock::Heading(_, items) => {
                autolink_inlines(items, 0);
            }
            MdBlock::Quote(body) | MdBlock::Alert(_, body) => autolink_blocks(body),
            MdBlock::List { items, .. } => {
                for (_, body) in items {
                    autolink_blocks(body);
                }
            }
            MdBlock::Table { rows, .. } => {
                for cell in rows.iter_mut().flatten() {
                    autolink_inlines(cell, 0);
                }
            }
            MdBlock::Code(..) | MdBlock::Rule | MdBlock::Html(..) => {}
        }
    }
}

fn autolink_inlines(items: &mut Vec<Inline>, depth: usize) {
    if depth > MAX_DEPTH * 2 {
        return;
    }
    let old = std::mem::take(items);
    let mut previous_ok = true;
    for item in old {
        // What comes before the text decides if an address may start at its
        // first character: the start of the container, a line break or the
        // delimiter of an emphasis count (as `*`, `_`, `~`), but not a code
        // span, a link, an image or raw HTML.
        let next_ok = matches!(
            item,
            Inline::SoftBreak
                | Inline::HardBreak
                | Inline::Emph(_)
                | Inline::Strong(_)
                | Inline::Strike(_)
        );
        match item {
            Inline::Text(text) => match split_text(&text, previous_ok) {
                Some(parts) => items.extend(parts),
                None => items.push(Inline::Text(text)),
            },
            Inline::Emph(mut c) => {
                autolink_inlines(&mut c, depth + 1);
                items.push(Inline::Emph(c));
            }
            Inline::Strong(mut c) => {
                autolink_inlines(&mut c, depth + 1);
                items.push(Inline::Strong(c));
            }
            Inline::Strike(mut c) => {
                autolink_inlines(&mut c, depth + 1);
                items.push(Inline::Strike(c));
            }
            other => items.push(other),
        }
        previous_ok = next_ok;
    }
}

/// May an address start right after this character?
fn starts_after(c: char) -> bool {
    c.is_whitespace() || matches!(c, '*' | '_' | '~' | '(')
}

/// The text cut into plain text and links, or `None` when it holds no address.
fn split_text(text: &str, start_ok: bool) -> Option<Vec<Inline>> {
    if !text.contains('@') && !text.contains("://") && !text.contains("www.") {
        return None;
    }
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut plain_from = 0;
    let mut i = 0;
    while i < chars.len() {
        let boundary = match i.checked_sub(1).and_then(|p| chars.get(p)) {
            Some(c) => starts_after(*c),
            None => start_ok,
        };
        if boundary {
            if let Some((end, dest)) = url_at(&chars, i) {
                push_plain(&mut out, &chars, plain_from, i);
                push_link(&mut out, &chars, i, end, dest);
                plain_from = end;
                i = end;
                continue;
            }
        }
        if chars.get(i) == Some(&'@') {
            if let Some((start, end)) = email_at(&chars, i, plain_from) {
                push_plain(&mut out, &chars, plain_from, start);
                let address: String = chars.get(start..end).unwrap_or_default().iter().collect();
                push_link(&mut out, &chars, start, end, format!("mailto:{address}"));
                plain_from = end;
                i = end;
                continue;
            }
        }
        i += 1;
    }
    if out.is_empty() {
        return None;
    }
    push_plain(&mut out, &chars, plain_from, chars.len());
    Some(out)
}

fn push_plain(out: &mut Vec<Inline>, chars: &[char], from: usize, to: usize) {
    if from < to {
        let s: String = chars.get(from..to).unwrap_or_default().iter().collect();
        out.push(Inline::Text(s));
    }
}

fn push_link(out: &mut Vec<Inline>, chars: &[char], from: usize, to: usize, dest: String) {
    let label: String = chars.get(from..to).unwrap_or_default().iter().collect();
    out.push(Inline::Link {
        dest,
        title: String::new(),
        children: vec![Inline::Text(label)],
    });
}

/// Does `chars` hold `prefix` at `at`, ignoring ASCII case?
fn has_prefix(chars: &[char], at: usize, prefix: &str) -> bool {
    prefix.chars().enumerate().all(|(k, p)| {
        chars
            .get(at + k)
            .is_some_and(|c| c.eq_ignore_ascii_case(&p))
    })
}

fn domain_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.')
}

/// An address that starts at `at` (`www.` or a URL scheme): where it ends and
/// the link destination.
fn url_at(chars: &[char], at: usize) -> Option<(usize, String)> {
    let first = *chars.get(at)?;
    if !matches!(first, 'w' | 'h' | 'H' | 'f' | 'F') {
        return None;
    }
    let (domain_from, prefix, min_periods) = if chars.get(at..at + 4) == Some(&['w', 'w', 'w', '.'])
    {
        (at, "http://", 1)
    } else if has_prefix(chars, at, "https://") {
        (at + 8, "", 1)
    } else if has_prefix(chars, at, "http://") {
        (at + 7, "", 1)
    } else if has_prefix(chars, at, "ftp://") {
        (at + 6, "", 1)
    } else {
        return None;
    };
    // The domain: letters, digits, `_`, `-` and `.`.
    let mut j = domain_from;
    while chars.get(j).copied().is_some_and(domain_char) {
        j += 1;
    }
    // The rest of the address goes up to a space or `<`.
    let mut end = j;
    while chars
        .get(end)
        .is_some_and(|c| !c.is_whitespace() && *c != '<')
    {
        end += 1;
    }
    end = trim_trailing(chars, at, end);
    let domain_end = end.min(j);
    if !valid_domain(chars.get(domain_from..domain_end)?, min_periods) {
        return None;
    }
    // `www.` must be followed by something.
    if prefix == "http://" && domain_end <= at + 4 {
        return None;
    }
    let text: String = chars.get(at..end)?.iter().collect();
    Some((end, format!("{prefix}{text}")))
}

/// A domain needs `min_periods` periods, no empty part, and no `_` in its
/// last two parts.
fn valid_domain(domain: &[char], min_periods: usize) -> bool {
    let parts: Vec<&[char]> = domain.split(|c| *c == '.').collect();
    if parts.len() < min_periods + 1 || parts.iter().any(|p| p.is_empty()) {
        return false;
    }
    let tail = parts.len().saturating_sub(2);
    parts
        .get(tail..)
        .is_some_and(|last| last.iter().all(|p| !p.contains(&'_')))
}

/// Takes the trailing punctuation, unbalanced `)` and an entity-like `&xx;`
/// out of the address `chars[start..end]`.
fn trim_trailing(chars: &[char], start: usize, mut end: usize) -> usize {
    let mut open = 0usize;
    let mut close = 0usize;
    for c in chars.get(start..end).unwrap_or_default() {
        match c {
            '(' => open += 1,
            ')' => close += 1,
            _ => {}
        }
    }
    while end > start {
        match chars.get(end - 1) {
            Some('?' | '!' | '.' | ',' | ':' | '*' | '_' | '~') => end -= 1,
            Some(')') if close > open => {
                close -= 1;
                end -= 1;
            }
            Some(';') => {
                let mut k = end - 1;
                while k > start && chars.get(k - 1).is_some_and(char::is_ascii_alphanumeric) {
                    k -= 1;
                }
                if k > start && k < end - 1 && chars.get(k - 1) == Some(&'&') {
                    end = k - 1;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    end
}

/// An e-mail address around the `@` at `at`; the local part may not start
/// before `floor`. Returns where the address starts and ends.
fn email_at(chars: &[char], at: usize, floor: usize) -> Option<(usize, usize)> {
    let mut start = at;
    while start > floor
        && chars
            .get(start - 1)
            .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '+'))
    {
        start -= 1;
    }
    if start == at {
        return None;
    }
    let mut end = at + 1;
    while chars
        .get(end)
        .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        end += 1;
    }
    while end > at + 1 && chars.get(end - 1) == Some(&'.') {
        end -= 1;
    }
    let domain = chars.get(at + 1..end)?;
    let ok = domain.first().is_some_and(char::is_ascii_alphanumeric)
        && domain.last().is_some_and(char::is_ascii_alphanumeric)
        && domain.contains(&'.')
        && !domain.windows(2).any(|w| w == ['.', '.']);
    ok.then_some((start, end))
}
