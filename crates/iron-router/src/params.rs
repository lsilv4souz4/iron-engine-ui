//! Captured parameters and their typed conversion ([`RouteParam`]).

use std::fmt;

/// The decoded values captured for one parameter name.
#[derive(Debug, Clone, Copy)]
pub struct ParamValues<'a> {
    values: &'a [String],
    rest: bool,
}

impl<'a> ParamValues<'a> {
    /// Values of a parameter. `rest` is true for a `*rest` path parameter,
    /// whose values are path segments.
    pub fn new(values: &'a [String], rest: bool) -> Self {
        Self { values, rest }
    }

    /// No value at all (a missing query name, an empty rest).
    pub const EMPTY: ParamValues<'static> = ParamValues {
        values: &[],
        rest: false,
    };

    /// The values, in URL order.
    pub fn values(&self) -> &'a [String] {
        self.values
    }

    /// The first value, if any.
    pub fn first(&self) -> Option<&'a str> {
        self.values.first().map(String::as_str)
    }

    /// Whether there is no value.
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Whether these are the segments of a `*rest` parameter.
    pub fn is_rest(&self) -> bool {
        self.rest
    }
}

/// Why a parameter value could not become its field type.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum ParamError {
    /// The URL has no value for a required parameter.
    Missing,
    /// The value does not parse as the field type.
    Invalid(String),
}

impl fmt::Display for ParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing => f.write_str("missing value"),
            Self::Invalid(value) => write!(f, "invalid value {value:?}"),
        }
    }
}

impl std::error::Error for ParamError {}

/// A type that a route parameter can hold.
///
/// Implemented for `String`, the integer and float types, `bool` and `char`
/// (through `FromStr`/`Display`), `Option<T>` (absent value is `None`) and
/// `Vec<T>` (every value: the segments of `*rest`, or repeated query
/// names). Any `FromStr + Display` type of the app opts in with
/// [`from_str_param!`](crate::from_str_param).
pub trait RouteParam: Sized {
    /// Reads the parameter from its captured values.
    fn from_values(values: ParamValues<'_>) -> Result<Self, ParamError>;
    /// Pushes the values that represent `self`. `rest` is true when the
    /// parameter is a `*rest` path parameter.
    fn to_values(&self, out: &mut Vec<String>, rest: bool);
}

/// The single text of a parameter: the first value, or for `*rest` the
/// segments joined with `/`.
pub fn single_value(values: ParamValues<'_>) -> Result<std::borrow::Cow<'_, str>, ParamError> {
    if values.is_rest() {
        return Ok(std::borrow::Cow::Owned(values.values().join("/")));
    }
    values
        .first()
        .map(std::borrow::Cow::Borrowed)
        .ok_or(ParamError::Missing)
}

impl RouteParam for String {
    fn from_values(values: ParamValues<'_>) -> Result<Self, ParamError> {
        single_value(values).map(std::borrow::Cow::into_owned)
    }
    fn to_values(&self, out: &mut Vec<String>, rest: bool) {
        if rest {
            out.extend(self.split('/').map(str::to_owned));
        } else {
            out.push(self.clone());
        }
    }
}

impl<T: RouteParam> RouteParam for Option<T> {
    fn from_values(values: ParamValues<'_>) -> Result<Self, ParamError> {
        if values.is_empty() {
            return Ok(None);
        }
        // An empty value of a type that cannot be empty (`?page=`
        // for a number) is an absent value, not an error.
        match T::from_values(values) {
            Ok(value) => Ok(Some(value)),
            Err(ParamError::Missing) => Ok(None),
            Err(error) => Err(error),
        }
    }
    fn to_values(&self, out: &mut Vec<String>, rest: bool) {
        if let Some(value) = self {
            value.to_values(out, rest);
        }
    }
}

impl<T: RouteParam> RouteParam for Vec<T> {
    fn from_values(values: ParamValues<'_>) -> Result<Self, ParamError> {
        let mut items = Vec::with_capacity(values.values().len());
        for value in values.values() {
            match T::from_values(ParamValues::new(std::slice::from_ref(value), false)) {
                Ok(item) => items.push(item),
                // An empty value of a type that cannot be empty is absent.
                Err(ParamError::Missing) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(items)
    }
    fn to_values(&self, out: &mut Vec<String>, _rest: bool) {
        for item in self {
            item.to_values(out, false);
        }
    }
}

/// Implements [`RouteParam`] for types that are `FromStr + Display`: the
/// value is the text the type parses and prints.
///
/// ```
/// #[derive(Debug, PartialEq)]
/// struct Plate(String);
/// impl std::str::FromStr for Plate {
///     type Err = ();
///     fn from_str(text: &str) -> Result<Self, ()> { Ok(Plate(text.to_owned())) }
/// }
/// impl std::fmt::Display for Plate {
///     fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { f.write_str(&self.0) }
/// }
/// iron_router::from_str_param!(Plate);
/// ```
#[macro_export]
macro_rules! from_str_param {
    ($($ty:ty),+ $(,)?) => {$(
        impl $crate::RouteParam for $ty {
            fn from_values(
                values: $crate::ParamValues<'_>,
            ) -> ::core::result::Result<Self, $crate::ParamError> {
                let text = $crate::params::single_value(values)?;
                if text.is_empty() {
                    // `?page=`: no text, no value.
                    return ::core::result::Result::Err($crate::ParamError::Missing);
                }
                <$ty as ::core::str::FromStr>::from_str(&text)
                    .map_err(|_| $crate::ParamError::Invalid(::std::string::ToString::to_string(&*text)))
            }
            fn to_values(&self, out: &mut ::std::vec::Vec<::std::string::String>, _rest: bool) {
                out.push(::std::string::ToString::to_string(self));
            }
        }
    )+};
}

from_str_param!(u8, u16, u32, u64, u128, usize, i8, i16, i32, i64, i128, isize, bool, char);

/// Floats: like the other numbers, but `NaN` is refused. `NaN != NaN`, so a
/// route holding it would never compare equal to itself.
macro_rules! float_param {
    ($($ty:ty),+) => {$(
        impl RouteParam for $ty {
            fn from_values(values: ParamValues<'_>) -> Result<Self, ParamError> {
                let text = single_value(values)?;
                if text.is_empty() {
                    return Err(ParamError::Missing);
                }
                match text.parse::<$ty>() {
                    Ok(number) if !number.is_nan() => Ok(number),
                    _ => Err(ParamError::Invalid(text.into_owned())),
                }
            }
            fn to_values(&self, out: &mut Vec<String>, _rest: bool) {
                out.push(self.to_string());
            }
        }
    )+};
}

float_param!(f32, f64);

/// The parameters captured by a match, by name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Params {
    entries: Vec<(String, Vec<String>, bool)>,
}

impl Params {
    /// No parameter.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds the values of `name` (`rest` for a `*rest` parameter).
    pub fn insert(&mut self, name: &str, values: Vec<String>, rest: bool) {
        self.entries.push((name.to_owned(), values, rest));
    }

    /// The values of `name`; empty when it was not captured.
    pub fn get(&self, name: &str) -> ParamValues<'_> {
        self.entries
            .iter()
            .find(|(known, _, _)| known == name)
            .map_or(ParamValues::EMPTY, |(_, values, rest)| {
                ParamValues::new(values, *rest)
            })
    }

    /// Reads `name` as `T`.
    pub fn parse<T: RouteParam>(&self, name: &str) -> Result<T, crate::RouteError> {
        T::from_values(self.get(name)).map_err(|error| crate::RouteError::Param {
            name: name.to_owned(),
            error,
        })
    }

    /// Reads `name` as `T`, or `default` when it has no value.
    pub fn parse_or<T: RouteParam>(
        &self,
        name: &str,
        default: impl FnOnce() -> T,
    ) -> Result<T, crate::RouteError> {
        if self.get(name).is_empty() {
            return Ok(default());
        }
        match T::from_values(self.get(name)) {
            Ok(value) => Ok(value),
            // `?page=`: an empty number is an absent one, so the default.
            Err(ParamError::Missing) => Ok(default()),
            Err(error) => Err(crate::RouteError::Param {
                name: name.to_owned(),
                error,
            }),
        }
    }

    /// The captured names, in pattern order.
    pub fn names(&self) -> impl Iterator<Item = &str> + '_ {
        self.entries.iter().map(|(name, _, _)| name.as_str())
    }
}
