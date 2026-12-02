//! The value rules of the MSIX manifest schema (`ST_PackageName`,
//! `ST_VersionQuad`, `ST_Publisher`, ...), checked before anything is written
//! so a bad value is refused here with its reason instead of by the system
//! at install time.

use crate::ExportError;

/// Device names Windows reserves; an identity name may not be one of them.
const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// `ST_PackageName`: 3 to 50 of `[-.A-Za-z0-9]`, not a reserved device
/// name, not ending with a dot.
pub(crate) fn identity_name(name: &str) -> Result<(), ExportError> {
    let field = "identity name";
    if !(3..=50).contains(&name.len()) {
        return Err(ExportError::invalid(
            field,
            format!("{name:?} must have 3 to 50 characters"),
        ));
    }
    if let Some(c) = name
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || *c == '-' || *c == '.'))
    {
        return Err(ExportError::invalid(
            field,
            format!("{name:?} has {c:?}; only ASCII letters, digits, '-' and '.'"),
        ));
    }
    if name.ends_with('.') {
        return Err(ExportError::invalid(
            field,
            format!("{name:?} ends with a dot"),
        ));
    }
    let stem = name.split('.').next().unwrap_or(name);
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        return Err(ExportError::invalid(
            field,
            format!("{name:?} is a reserved device name"),
        ));
    }
    Ok(())
}

/// `ST_VersionQuad`: four decimal parts of 0 to 65535 (`1.2.3.0`).
pub(crate) fn version(version: &str) -> Result<(), ExportError> {
    let parts: Vec<&str> = version.split('.').collect();
    let ok = parts.len() == 4
        && parts.iter().all(|p| {
            !p.is_empty()
                && p.len() <= 5
                && p.chars().all(|c| c.is_ascii_digit())
                && p.parse::<u32>().is_ok_and(|v| v <= 65_535)
        });
    if ok {
        Ok(())
    } else {
        Err(ExportError::invalid(
            "version",
            format!("{version:?} must be four numbers of 0 to 65535, as 1.2.3.0"),
        ))
    }
}

/// The attribute types the `ST_Publisher` pattern accepts.
const DN_KEYS: [&str; 20] = [
    "CN",
    "L",
    "O",
    "OU",
    "E",
    "C",
    "S",
    "STREET",
    "T",
    "G",
    "I",
    "SN",
    "DC",
    "SERIALNUMBER",
    "Description",
    "PostalCode",
    "POBox",
    "Phone",
    "X21Address",
    "dnQualifier",
];

/// `ST_Publisher`: a distinguished name as the schema's pattern spells it:
/// `KEY=value` parts joined by `", "`, each key one of [`DN_KEYS`] or
/// `OID.n.n...`, each value either free of `,+="<>#;` or in double quotes.
/// At most 8192 characters. Signing needs it equal to the certificate's
/// subject; that is checked by the signer, not here.
pub(crate) fn publisher(dn: &str) -> Result<(), ExportError> {
    let field = "publisher";
    let fail = |why: &str| ExportError::invalid(field, format!("{dn:?}: {why}"));
    if dn.is_empty() || dn.len() > 8192 {
        return Err(fail("must have 1 to 8192 characters"));
    }
    let mut rest = dn;
    loop {
        let (key, after) = rest
            .split_once('=')
            .ok_or_else(|| fail("expected KEY=value, as CN=Example"))?;
        let key_ok = DN_KEYS.contains(&key)
            || key.strip_prefix("OID.").is_some_and(|oid| {
                let arcs: Vec<&str> = oid.split('.').collect();
                arcs.len() >= 2
                    && arcs.iter().all(|a| {
                        !a.is_empty()
                            && a.chars().all(|c| c.is_ascii_digit())
                            && (a.len() == 1 || !a.starts_with('0'))
                    })
            });
        if !key_ok {
            return Err(fail(&format!("unknown attribute type {key:?}")));
        }
        // The value: quoted, or up to the next ", ".
        let (value_end, quoted) = if let Some(inner) = after.strip_prefix('"') {
            let close = inner.find('"').ok_or_else(|| fail("unterminated quote"))?;
            (close + 2, true)
        } else {
            (after.find(", ").unwrap_or(after.len()), false)
        };
        let value = after.get(..value_end).unwrap_or_default();
        if value.is_empty() || (quoted && value.len() < 2) {
            return Err(fail(&format!("empty value for {key}")));
        }
        if !quoted {
            if let Some(c) = value.chars().find(|c| ",+=\"<>#;".contains(*c)) {
                return Err(fail(&format!(
                    "{c:?} in the value of {key}; quote the value"
                )));
            }
        }
        let tail = after.get(value_end..).unwrap_or_default();
        if tail.is_empty() {
            return Ok(());
        }
        rest = tail
            .strip_prefix(", ")
            .ok_or_else(|| fail("parts are joined by \", \""))?;
    }
}

/// A display text of the manifest: 1 to `max` characters, no control
/// characters, no leading or trailing space.
pub(crate) fn text(field: &'static str, value: &str, max: usize) -> Result<(), ExportError> {
    let count = value.chars().count();
    if count == 0 || count > max {
        return Err(ExportError::invalid(
            field,
            format!("must have 1 to {max} characters"),
        ));
    }
    if value.chars().any(char::is_control) {
        return Err(ExportError::invalid(field, "has a control character"));
    }
    if value.trim() != value {
        return Err(ExportError::invalid(field, "starts or ends with a space"));
    }
    Ok(())
}

/// `BackgroundColor`: `transparent` or `#RRGGBB`.
pub(crate) fn color(value: &str) -> Result<(), ExportError> {
    let hex = value
        .strip_prefix('#')
        .is_some_and(|h| h.len() == 6 && h.chars().all(|c| c.is_ascii_hexdigit()));
    if hex || value == "transparent" {
        Ok(())
    } else {
        Err(ExportError::invalid(
            "background colour",
            format!("{value:?} must be \"transparent\" or #RRGGBB"),
        ))
    }
}

/// The `MinVersion` / `MaxVersionTested` of the target device family.
pub(crate) fn os_version(field: &'static str, value: &str) -> Result<(), ExportError> {
    version(value).map_err(|_| {
        ExportError::invalid(
            field,
            format!("{value:?} must be four numbers, as 10.0.17763.0"),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_names_follow_st_package_name() {
        for ok in ["Iron.Gallery", "abc", "a-b.c-1", &"x".repeat(50)] {
            assert!(identity_name(ok).is_ok(), "{ok}");
        }
        for bad in [
            "ab",
            "Iron Gallery",
            "Iron_Gallery",
            "Iron.",
            "CON",
            "nul.app",
            &"x".repeat(51),
        ] {
            assert!(identity_name(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn versions_are_four_u16_parts() {
        for ok in ["1.0.0.0", "65535.65535.65535.65535", "0.1.2.3"] {
            assert!(version(ok).is_ok(), "{ok}");
        }
        for bad in [
            "1.0.0",
            "1.0.0.0.0",
            "1.0.0.65536",
            "1.0.-1.0",
            "1.0.0.a",
            "1..0.0",
            "+1.0.0.0",
        ] {
            assert!(version(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn publishers_are_distinguished_names() {
        for ok in [
            "CN=Iron Engine",
            "CN=Iron Engine, O=Iron, C=BR",
            "CN=\"Iron, Inc.\", O=Iron",
            "OID.2.5.4.3=Iron",
            "CN=Contoso Software (Test)",
        ] {
            assert!(publisher(ok).is_ok(), "{ok}");
        }
        for bad in [
            "",
            "Iron Engine",
            "CN=",
            "XX=Iron",
            "CN=a,O=b",
            "CN=a;b",
            "CN=\"open",
            "OID.1=x",
            "OID.01.2=x",
            "CN=a, ",
        ] {
            assert!(publisher(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn texts_and_colours() {
        assert!(text("display name", "Iron Gallery", 256).is_ok());
        assert!(text("display name", "", 256).is_err());
        assert!(text("display name", " x", 256).is_err());
        assert!(text("display name", "a\nb", 256).is_err());
        assert!(text("display name", &"x".repeat(257), 256).is_err());
        assert!(color("transparent").is_ok());
        assert!(color("#1A2b3C").is_ok());
        for bad in ["#12345", "red", "#GGGGGG", "1A2B3C"] {
            assert!(color(bad).is_err(), "{bad}");
        }
    }
}
