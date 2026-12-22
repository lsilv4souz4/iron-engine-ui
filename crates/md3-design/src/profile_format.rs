//! Text form of a mix of profiles: which factory profile each facet comes
//! from, with a format version, to save a look and load it later.

use crate::profile::{Facet, ProfileKind, ProfileSources, VisualProfile};

/// Version of the text form written by [`ProfileSources::to_json`].
pub const PROFILE_FORMAT_VERSION: u32 = 1;

/// Why a text was not accepted by [`ProfileSources::from_json`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ProfileFormatError {
    /// The text is not the expected JSON; `at` is the byte where reading
    /// stopped.
    Syntax {
        /// Byte offset in the text.
        at: usize,
    },
    /// No `version` field.
    MissingVersion,
    /// A version this library does not read.
    UnsupportedVersion(u32),
    /// A facet name that does not exist.
    UnknownFacet(String),
    /// A profile name that is not one of the factory profiles.
    UnknownProfile(String),
}

impl std::fmt::Display for ProfileFormatError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Syntax { at } => write!(f, "not a profile description (byte {at})"),
            Self::MissingVersion => f.write_str("the profile description has no version"),
            Self::UnsupportedVersion(v) => write!(
                f,
                "profile description version {v} is not supported (this library reads up to {PROFILE_FORMAT_VERSION})"
            ),
            Self::UnknownFacet(name) => write!(f, "unknown facet \"{name}\""),
            Self::UnknownProfile(name) => write!(f, "unknown profile \"{name}\""),
        }
    }
}

impl std::error::Error for ProfileFormatError {}

impl ProfileSources {
    /// The profile these sources describe: each facet taken from its factory
    /// profile. A facet recorded as [`ProfileKind::Custom`] gets the
    /// built-in values.
    pub fn profile(&self) -> VisualProfile {
        let mut profile = VisualProfile::mix();
        for facet in Facet::ALL {
            if let Some(from) = self.get(facet).profile() {
                profile = profile.with_facet_from(facet, &from);
            }
        }
        profile
    }

    /// Text form, to save a mix and load it later with
    /// [`from_json`](Self::from_json): the format version and the factory
    /// profile of each facet. Values set by the application (a facet recorded
    /// as [`ProfileKind::Custom`]) are not in it; that facet is left out and
    /// reads back as the built-in one.
    pub fn to_json(&self) -> String {
        let facets: Vec<String> = Facet::ALL
            .into_iter()
            .filter(|facet| self.get(*facet) != ProfileKind::Custom)
            .map(|facet| format!("    \"{}\": \"{}\"", facet.name(), self.get(facet).name()))
            .collect();
        format!(
            "{{\n  \"version\": {PROFILE_FORMAT_VERSION},\n  \"facets\": {{\n{}\n  }}\n}}\n",
            facets.join(",\n")
        )
    }

    /// Reads the text written by [`to_json`](Self::to_json). `profile`, when
    /// present, is the factory profile of every facet not listed in `facets`.
    /// Other fields are ignored, so a description can sit inside a larger
    /// theme file of the application.
    pub fn from_json(text: &str) -> Result<Self, ProfileFormatError> {
        let mut reader = FormatReader { text, at: 0 };
        let mut version = None;
        let mut base = ProfileKind::Md3Default;
        let mut facets: Vec<(Facet, ProfileKind)> = Vec::new();
        reader.expect('{')?;
        if !reader.eat('}') {
            loop {
                let key = reader.string()?;
                reader.expect(':')?;
                match key.as_str() {
                    "version" => version = Some(reader.number()?),
                    "profile" => base = factory_kind(reader.string()?)?,
                    "facets" => {
                        reader.expect('{')?;
                        if !reader.eat('}') {
                            loop {
                                let name = reader.string()?;
                                reader.expect(':')?;
                                let kind = factory_kind(reader.string()?)?;
                                let facet = Facet::from_name(&name)
                                    .ok_or(ProfileFormatError::UnknownFacet(name))?;
                                facets.push((facet, kind));
                                if !reader.eat(',') {
                                    reader.expect('}')?;
                                    break;
                                }
                            }
                        }
                    }
                    _ => reader.skip_value(0)?,
                }
                if !reader.eat(',') {
                    reader.expect('}')?;
                    break;
                }
            }
        }
        reader.skip_space();
        if reader.peek().is_some() {
            return Err(reader.syntax());
        }
        match version {
            None => Err(ProfileFormatError::MissingVersion),
            Some(v) if v == 0 || v > PROFILE_FORMAT_VERSION => {
                Err(ProfileFormatError::UnsupportedVersion(v))
            }
            Some(_) => {
                let mut sources = Self::all(base);
                for (facet, kind) in facets {
                    sources.set(facet, kind);
                }
                Ok(sources)
            }
        }
    }
}

/// The factory profile called `name`.
fn factory_kind(name: String) -> Result<ProfileKind, ProfileFormatError> {
    match ProfileKind::from_name(&name) {
        Some(kind) if kind != ProfileKind::Custom => Ok(kind),
        _ => Err(ProfileFormatError::UnknownProfile(name)),
    }
}

/// Deepest nesting of a field that is skipped.
const MAX_DEPTH: u32 = 32;

/// Reader of the JSON of a profile description.
struct FormatReader<'a> {
    text: &'a str,
    at: usize,
}

impl FormatReader<'_> {
    fn peek(&self) -> Option<char> {
        self.text
            .get(self.at..)
            .and_then(|rest| rest.chars().next())
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.at += c.len_utf8();
        Some(c)
    }

    fn skip_space(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.bump();
        }
    }

    fn syntax(&self) -> ProfileFormatError {
        ProfileFormatError::Syntax { at: self.at }
    }

    /// Consumes `c` after any white space; `false` when the next character
    /// is another.
    fn eat(&mut self, c: char) -> bool {
        self.skip_space();
        if self.peek() == Some(c) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect(&mut self, c: char) -> Result<(), ProfileFormatError> {
        if self.eat(c) {
            Ok(())
        } else {
            Err(self.syntax())
        }
    }

    fn string(&mut self) -> Result<String, ProfileFormatError> {
        self.expect('"')?;
        let mut out = String::new();
        loop {
            match self.bump() {
                Some('"') => return Ok(out),
                Some('\\') => match self.bump() {
                    Some(c @ ('"' | '\\' | '/')) => out.push(c),
                    _ => return Err(self.syntax()),
                },
                Some(c) => out.push(c),
                None => return Err(self.syntax()),
            }
        }
    }

    fn number(&mut self) -> Result<u32, ProfileFormatError> {
        self.skip_space();
        let start = self.at;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.bump();
        }
        self.text
            .get(start..self.at)
            .and_then(|digits| digits.parse().ok())
            .ok_or_else(|| self.syntax())
    }

    /// Skips one value of any kind, nested up to [`MAX_DEPTH`] levels.
    fn skip_value(&mut self, depth: u32) -> Result<(), ProfileFormatError> {
        self.skip_space();
        match self.peek() {
            Some('"') => self.string().map(|_| ()),
            Some(open @ ('{' | '[')) if depth < MAX_DEPTH => {
                self.bump();
                let close = if open == '{' { '}' } else { ']' };
                if self.eat(close) {
                    return Ok(());
                }
                loop {
                    if open == '{' {
                        self.string()?;
                        self.expect(':')?;
                    }
                    self.skip_value(depth + 1)?;
                    if !self.eat(',') {
                        return self.expect(close);
                    }
                }
            }
            Some(c) if c.is_ascii_alphanumeric() || c == '-' => {
                while self
                    .peek()
                    .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '+' | '.'))
                {
                    self.bump();
                }
                Ok(())
            }
            _ => Err(self.syntax()),
        }
    }
}

#[cfg(test)]
#[allow(clippy::panic, clippy::unwrap_used, clippy::expect_used)]
mod format_tests {
    use super::*;
    use crate::config::DesignConfig;

    #[test]
    fn a_mix_survives_the_text_form() {
        let mut sources = ProfileSources::all(ProfileKind::Md3Crisp);
        sources.set(Facet::Shape, ProfileKind::Md3Glass);
        sources.set(Facet::Motion, ProfileKind::Md3Minimal);
        let text = sources.to_json();
        assert!(text.contains("\"version\": 1"));
        assert_eq!(ProfileSources::from_json(&text), Ok(sources));
        // The profile it describes is the mix built by hand.
        let by_hand = VisualProfile::md3_crisp()
            .with_facet_from(Facet::Shape, &VisualProfile::md3_glass())
            .with_facet_from(Facet::Motion, &VisualProfile::md3_minimal());
        assert_eq!(sources.profile().sources(), by_hand.sources());
        assert_eq!(
            sources.profile().apply(DesignConfig::default()),
            by_hand.apply(DesignConfig::default())
        );
    }

    #[test]
    fn every_factory_profile_reads_back_as_itself() {
        for kind in ProfileKind::FACTORY {
            let sources = ProfileSources::all(kind);
            assert_eq!(ProfileSources::from_json(&sources.to_json()), Ok(sources));
            assert_eq!(sources.profile().kind(), kind);
        }
    }

    #[test]
    fn a_base_profile_fills_the_facets_not_listed() {
        let text = r#"{"facets": {"shape": "md3glass"}, "name": "mine", "dark": true,
            "colors": {"primary": "6750A4", "list": [1, [2, {}], "x"]}, "none": [],
            "profile": "MD3Minimal", "version": 1}"#;
        let sources = ProfileSources::from_json(text).expect("valid");
        assert_eq!(sources.get(Facet::Shape), ProfileKind::Md3Glass);
        assert_eq!(sources.get(Facet::Measures), ProfileKind::Md3Minimal);
    }

    #[test]
    fn a_custom_facet_is_left_out_and_reads_back_as_built_in() {
        let mut sources = ProfileSources::all(ProfileKind::Md3Glass);
        sources.set(Facet::Surface, ProfileKind::Custom);
        let text = sources.to_json();
        assert!(!text.contains("surface"));
        let back = ProfileSources::from_json(&text).expect("valid");
        assert_eq!(back.get(Facet::Surface), ProfileKind::Md3Default);
        assert_eq!(back.get(Facet::Shape), ProfileKind::Md3Glass);
    }

    #[test]
    fn a_bad_description_says_why() {
        use ProfileFormatError as E;
        assert_eq!(ProfileSources::from_json("{}"), Err(E::MissingVersion));
        assert_eq!(
            ProfileSources::from_json(r#"{"version": 2}"#),
            Err(E::UnsupportedVersion(2))
        );
        assert_eq!(
            ProfileSources::from_json(r#"{"version": 1, "facets": {"colour": "MD3Glass"}}"#),
            Err(E::UnknownFacet("colour".to_owned()))
        );
        assert_eq!(
            ProfileSources::from_json(r#"{"version": 1, "profile": "Custom"}"#),
            Err(E::UnknownProfile("Custom".to_owned()))
        );
        assert!(matches!(
            ProfileSources::from_json("version 1"),
            Err(E::Syntax { at: 0 })
        ));
        assert!(matches!(
            ProfileSources::from_json(r#"{"version": 1} x"#),
            Err(E::Syntax { .. })
        ));
        assert!(E::UnsupportedVersion(2).to_string().contains('2'));
    }
}
