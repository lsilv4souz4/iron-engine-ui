//! Origins of URLs, parsed without crates: `scheme://host[:port]`, lowercase,
//! default ports removed. Anything that is not `http`/`https` has an opaque
//! origin (`null`), as in the browser.

/// Origin of a URL (`https://example.com`, `http://localhost:8080`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Origin {
    /// `http` or `https`; empty for an opaque origin.
    pub scheme: String,
    /// Host in lowercase, IPv6 literals keep their brackets.
    pub host: String,
    /// Explicit non-default port.
    pub port: Option<u16>,
}

/// `host` with its `%XX` escapes decoded and ASCII letters in lower case;
/// `None` for a broken escape or bytes that are not UTF-8.
fn decode_host(host: &str) -> Option<String> {
    if !host.contains('%') {
        return Some(host.to_owned());
    }
    let mut bytes = Vec::with_capacity(host.len());
    let mut rest = host.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        if first == b'%' {
            let pair = std::str::from_utf8(tail.get(..2)?).ok()?;
            bytes.push(u8::from_str_radix(pair, 16).ok()?);
            rest = tail.get(2..)?;
        } else {
            bytes.push(first);
            rest = tail;
        }
    }
    Some(String::from_utf8(bytes).ok()?.to_ascii_lowercase())
}

impl Origin {
    /// `false` for an internationalized host written in its Unicode form.
    /// Such a host has more than one spelling (`bücher.example` and
    /// `xn--bcher-kva.example`), so a list cannot be trusted to cover it.
    pub fn host_is_ascii(&self) -> bool {
        self.host.is_ascii()
    }

    /// Origin of `url`, or `None` when it is opaque (`about:`, `data:`,
    /// `file:`, `javascript:`...) or malformed.
    pub fn parse(url: &str) -> Option<Self> {
        let url = url.trim();
        let (scheme, rest) = url.split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        // `\` ends the authority too: browsers read it as `/` in http(s)
        // URLs, so `https://evil.com\@good.com` goes to `evil.com`.
        let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
        // Credentials (`user:pass@host`) never decide the origin.
        let authority = authority.rsplit('@').next().unwrap_or_default();
        if authority.is_empty() {
            return None;
        }
        let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
            let (inside, after) = stripped.split_once(']')?;
            let port = after.strip_prefix(':');
            (format!("[{}]", inside.to_ascii_lowercase()), port)
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) => (host.to_ascii_lowercase(), Some(port)),
                None => (authority.to_ascii_lowercase(), None),
            }
        };
        // Browsers decode `%` escapes in the host before they connect, so
        // `%62ad.com` is `bad.com`: decode first, then compare one spelling.
        let host = decode_host(&host)?;
        // One trailing dot names the same host (`bad.com.`); it is dropped so
        // deny and allow lists compare one spelling. Other dots stay.
        let host = match host.strip_suffix('.') {
            Some(without_dot) => without_dot.to_owned(),
            None => host,
        };
        // Malformed: an empty host, a second trailing dot, a `%` left after
        // decoding, white space, a backslash or a control character. A
        // non-ASCII host (IDN) is kept as written: this crate has no Unicode
        // table to bring it to one spelling, so `WebViewPolicy` refuses it
        // whenever a list exists (see [`Origin::host_is_ascii`]).
        if host.is_empty()
            || host.ends_with('.')
            || host
                .chars()
                .any(|c| c.is_whitespace() || c == '\\' || c == '%' || c.is_control())
        {
            return None;
        }
        let port = match port {
            None | Some("") => None,
            Some(text) => Some(text.parse::<u16>().ok()?),
        };
        let default = if scheme == "https" { 443 } else { 80 };
        Some(Self {
            port: port.filter(|p| *p != default),
            scheme,
            host,
        })
    }

    /// Loopback host (`localhost`, `127.x.x.x`, `[::1]`).
    pub fn is_loopback(&self) -> bool {
        self.host == "localhost"
            || self.host.ends_with(".localhost")
            || self.is_ipv4_loopback()
            || self.host == "[::1]"
    }

    /// `127.a.b.c` with four decimal parts (not a name like `127.evil.com`).
    fn is_ipv4_loopback(&self) -> bool {
        let parts: Vec<&str> = self.host.split('.').collect();
        parts.len() == 4
            && parts.first() == Some(&"127")
            && parts
                .iter()
                .all(|p| !p.is_empty() && p.len() <= 3 && p.parse::<u8>().is_ok())
    }

    /// Served over TLS.
    pub fn is_secure(&self) -> bool {
        self.scheme == "https"
    }

    /// `true` when `pattern` covers this origin. Patterns: `*` (any http/https
    /// origin), `https://example.com`, `https://*.example.com` (subdomains
    /// only), `example.com` (any scheme, exact host). A port in the pattern
    /// must match.
    pub fn matches(&self, pattern: &str) -> bool {
        let pattern = pattern.trim().to_ascii_lowercase();
        if pattern == "*" {
            return true;
        }
        let (scheme, rest) = match pattern.split_once("://") {
            Some((scheme, rest)) => (Some(scheme.to_owned()), rest.to_owned()),
            None => (None, pattern.clone()),
        };
        if scheme.as_deref().is_some_and(|s| s != self.scheme) {
            return false;
        }
        let rest = rest.trim_end_matches('/');
        // A trailing `:digits` is a port (after `]` for IPv6 literals).
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) if !rest.starts_with('[') || h.ends_with(']') => match p.parse::<u16>() {
                Ok(port) => (h.to_owned(), Some(port)),
                Err(_) => (rest.to_owned(), None),
            },
            _ => (rest.to_owned(), None),
        };
        if let Some(port) = port {
            let default = if self.scheme == "https" { 443 } else { 80 };
            if self.port.unwrap_or(default) != port {
                return false;
            }
        }
        // Same normalization as `Origin::parse`: `bad.com.` is `bad.com`.
        let host = match host.strip_suffix('.') {
            Some(without_dot) => without_dot.to_owned(),
            None => host,
        };
        match host.strip_prefix("*.") {
            Some(base) => self.host.ends_with(&format!(".{base}")),
            None => self.host == host,
        }
    }
}

impl std::fmt::Display for Origin {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.port {
            Some(port) => write!(f, "{}://{}:{port}", self.scheme, self.host),
            None => write!(f, "{}://{}", self.scheme, self.host),
        }
    }
}

/// Scheme of `url` in lowercase (`about`, `data`, `https`...).
pub fn scheme_of(url: &str) -> String {
    url.trim()
        .split_once(':')
        .map(|(s, _)| s.to_ascii_lowercase())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_normalizes() {
        let o = Origin::parse("HTTPS://Example.COM:443/a?b#c");
        assert_eq!(
            o.map(|o| o.to_string()).as_deref(),
            Some("https://example.com")
        );
        let o = Origin::parse("http://user:pw@127.0.0.1:8080/");
        assert_eq!(
            o.as_ref().map(|o| o.to_string()).as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert!(o.is_some_and(|o| o.is_loopback()));
        assert!(Origin::parse("http://[::1]:3000/x").is_some_and(|o| o.is_loopback()));
    }

    #[test]
    fn opaque_and_hostile_urls_have_no_origin() {
        for url in [
            "about:blank",
            "data:text/html,hi",
            "javascript:alert(1)",
            "file:///c:/x",
            "https://",
            "https://a b.com",
            "https://x.com:99999",
            "",
        ] {
            assert!(Origin::parse(url).is_none(), "{url}");
        }
    }

    #[test]
    fn backslash_ends_the_authority_like_in_browsers() {
        let o = Origin::parse("https://evil.com\\@good.com/x");
        assert_eq!(o.map(|o| o.host).as_deref(), Some("evil.com"));
    }

    #[test]
    fn host_is_normalized_without_a_trailing_dot() {
        let o = Origin::parse("https://Bad.COM./x");
        assert_eq!(o.map(|o| o.host).as_deref(), Some("bad.com"));
        // `%` escapes are decoded, as the browser does before it connects.
        let decoded = Origin::parse("https://%62ad.COM/x");
        assert_eq!(decoded.map(|o| o.host).as_deref(), Some("bad.com"));
        assert!(Origin::parse("https://bad%2").is_none());
        assert!(Origin::parse("https://bad%25.com").is_none());
        // An IDN host is kept as written and reported as not ASCII.
        let idn = Origin::parse("https://bücher.example");
        assert_eq!(idn.map(|o| o.host_is_ascii()), Some(false));
        assert!(Origin::parse("https://.").is_none());
    }

    #[test]
    fn list_pattern_with_a_trailing_dot_covers_the_same_host() {
        let Some(o) = Origin::parse("https://bad.com") else {
            return;
        };
        assert!(o.matches("https://bad.com."));
        assert!(o.matches("bad.com."));
    }

    #[test]
    fn only_numeric_127_hosts_are_loopback() {
        for url in [
            "http://127.evil.com/",
            "http://127.0.0.1.evil.com/",
            "http://10.0.0.5/",
            "http://192.168.127.1/",
        ] {
            assert!(
                Origin::parse(url).is_some_and(|o| !o.is_loopback()),
                "{url}"
            );
        }
        assert!(Origin::parse("http://127.1.2.3/").is_some_and(|o| o.is_loopback()));
    }

    #[test]
    fn patterns() {
        let Some(o) = Origin::parse("https://docs.example.com/x") else {
            return;
        };
        assert!(o.matches("*"));
        assert!(o.matches("https://*.example.com"));
        assert!(!o.matches("https://example.com"));
        assert!(o.matches("docs.example.com"));
        assert!(o.matches("https://docs.example.com:443"));
        assert!(!o.matches("http://docs.example.com"));
        assert!(!o.matches("https://*.evil.com"));
        // A suffix that is not a subdomain boundary never matches.
        let Some(evil) = Origin::parse("https://notexample.com") else {
            return;
        };
        assert!(!evil.matches("https://*.example.com"));
    }
}
