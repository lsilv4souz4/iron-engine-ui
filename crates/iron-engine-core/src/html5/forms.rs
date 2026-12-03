//! # HTML5 Constraint Validation API
//!
//! Implementation faithful to the W3C HTML5 specification for input validation
//! with ValidityState, check_validity and error reports.

use md3_design::color::Argb;

/// W3C validation state of a form control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ValidityState {
    /// Required value is missing.
    pub value_missing: bool,
    /// Value does not match the expected type.
    pub type_mismatch: bool,
    /// Value does not match the pattern (`pattern`).
    pub pattern_mismatch: bool,
    /// Value is longer than the maximum allowed.
    pub too_long: bool,
    /// Value is shorter than the minimum allowed.
    pub too_short: bool,
    /// Value is below the minimum.
    pub range_underflow: bool,
    /// Value is above the maximum.
    pub range_overflow: bool,
    /// Value is off the allowed step (`step`).
    pub step_mismatch: bool,
    /// Input that cannot be converted to the type.
    pub bad_input: bool,
    /// Error set by code with `setCustomValidity`.
    pub custom_error: bool,
}

impl ValidityState {
    #[inline]
    /// Tells whether no validation constraint was violated.
    pub fn valid(&self) -> bool {
        !self.value_missing
            && !self.type_mismatch
            && !self.pattern_mismatch
            && !self.too_long
            && !self.too_short
            && !self.range_underflow
            && !self.range_overflow
            && !self.step_mismatch
            && !self.bad_input
            && !self.custom_error
    }
}

/// HTML5 form rules validator.
#[derive(Debug, Clone, Copy, Default)]
pub struct Html5FormValidator;

impl Html5FormValidator {
    /// Validates the e-mail format (<input type="email">).
    pub fn validate_email(input: &str, required: bool) -> (ValidityState, Option<&'static str>) {
        let trimmed = input.trim();
        let mut state = ValidityState::default();

        if trimmed.is_empty() {
            if required {
                state.value_missing = true;
                return (state, Some("Fill in this e-mail field"));
            }
            return (state, None);
        }

        let mut parts = trimmed.split('@');
        let local = parts.next();
        let domain = parts.next();
        let extra = parts.next();

        let local_empty = match local {
            Some(s) => s.is_empty(),
            None => true,
        };
        let domain_invalid = match domain {
            Some(d) => !d.contains('.') || d.starts_with('.') || d.ends_with('.'),
            None => true,
        };

        if extra.is_some() || local_empty || domain_invalid {
            state.type_mismatch = true;

            return (
                state,
                Some("Enter a valid e-mail address (e.g. name@domain.com)"),
            );
        }

        (state, None)
    }

    /// Validates the URL format (<input type="url">).
    pub fn validate_url(input: &str, required: bool) -> (ValidityState, Option<&'static str>) {
        let trimmed = input.trim();
        let mut state = ValidityState::default();

        if trimmed.is_empty() {
            if required {
                state.value_missing = true;
                return (state, Some("Fill in this URL field"));
            }
            return (state, None);
        }

        if (trimmed.starts_with("https://") || trimmed.starts_with("http://"))
            && trimmed.len() > 10
            && trimmed.contains('.')
        {
            return (state, None);
        }

        state.type_mismatch = true;
        (
            state,
            Some("Enter a valid URL starting with http:// or https://"),
        )
    }

    /// Validates a numeric value (<input type="number">) against min, max and step.
    pub fn validate_number(
        val: f64,
        min: Option<f64>,
        max: Option<f64>,
        step: Option<f64>,
    ) -> (ValidityState, Option<&'static str>) {
        let mut state = ValidityState::default();

        if let Some(min_v) = min {
            if val < min_v {
                state.range_underflow = true;
                return (state, Some("The value is below the minimum allowed"));
            }
        }

        if let Some(max_v) = max {
            if val > max_v {
                state.range_overflow = true;
                return (state, Some("The value exceeds the maximum allowed"));
            }
        }

        if let Some(step_v) = step {
            if step_v > 0.0 {
                let remainder = (val / step_v).round() * step_v - val;
                if remainder.abs() > 1e-5 {
                    state.step_mismatch = true;
                    return (state, Some("The value is not a valid multiple of the step"));
                }
            }
        }

        (state, None)
    }

    /// Validates a Hex color code (<input type="color">).
    pub fn validate_hex_color(input: &str) -> Option<Argb> {
        Argb::from_hex(input)
    }
}
