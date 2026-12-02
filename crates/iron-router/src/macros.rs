//! The `routes!` macro: a declarative macro, no dependency.

/// Declares the routes of an app as an enum and writes its [`Routable`],
/// `Display` (the URL) and `FromStr` (from a URL).
///
/// ```
/// #[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// pub enum Tab { Cameras, Plates }
///
/// iron_router::routes! {
///     #[tabs(Tab)]
///     pub enum Route {
///         #[route("/login")]
///         Login,
///         #[shell(Tab::Cameras)] #[route("/cameras")]
///         Cameras,
///         #[shell(Tab::Cameras)] #[nest(Route::Cameras)] #[route("/cameras/:id")]
///         Camera { id: u32 },
///         #[shell(Tab::Plates)] #[route("/plates?:search&:page")]
///         Plates { search: Option<String>, #[param(default = 1)] page: u32 },
///         #[present] #[route("/plates/filter")]
///         Filter,
///         #[web("/help/*path")]
///         Help { path: String },
///         #[route("/*rest")]
///         NotFound { rest: Vec<String> },
///     }
/// }
///
/// use iron_router::Routable;
/// let route: Route = "/cameras/7".parse().unwrap();
/// assert_eq!(route, Route::Camera { id: 7 });
/// assert_eq!(route.to_string(), "/cameras/7");
/// assert_eq!(route.nest(), Some(Route::Cameras));
/// assert_eq!(Route::tab_root(Tab::Plates), Some(Route::Plates { search: None, page: 1 }));
/// ```
///
/// * `#[tabs(Tab)]`, first, names the tab type ([`NoTab`] without it).
/// * `#[route("/pattern")]` gives the URL pattern ([`Pattern`]); every
///   variant needs one, or `#[web("/pattern")]`.
/// * `#[shell(expr)]`: the tab of the route; `#[present]`: modal layer;
///   `#[nest(expr)]`: the parent route; in both the variant's fields are in
///   scope, as references.
/// * `#[web("/pattern")]` instead of `#[route]`: a web page of the app's
///   own site ([`Routable::web`]); the router opens it by its
///   [`WebPolicy`]. `#[web("/pattern", NewTab)]` names the route's own
///   policy ([`Routable::web_policy`]).
/// * Fields are the pattern's names, of any [`RouteParam`] type;
///   `#[param(default = expr)]` gives the value when the URL has none.
///
/// Checked while the app compiles: a malformed pattern, a pattern name
/// without a field, a field without a pattern name, and two routes that
/// match the same URLs, each named in the error. The enum derives `Debug`,
/// `Clone` and `PartialEq`; other attributes before `enum` are kept, and
/// `Route::ROUTE_PATTERNS` lists the patterns in declaration order.
///
/// [`Routable`]: crate::Routable
/// [`NoTab`]: crate::NoTab
/// [`Pattern`]: crate::Pattern
/// [`RouteParam`]: crate::RouteParam
/// [`Routable::web`]: crate::Routable::web
/// [`Routable::web_policy`]: crate::Routable::web_policy
/// [`WebPolicy`]: crate::WebPolicy
#[macro_export]
macro_rules! routes {
    (
        #[tabs($tab:ty)]
        $(#[$meta:meta])*
        $vis:vis enum $name:ident { $($body:tt)* }
    ) => {
        $crate::__routes_impl! { [$tab] [$(#[$meta])*] $vis $name { $($body)* } }
    };
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident { $($body:tt)* }
    ) => {
        $crate::__routes_impl! { [$crate::NoTab] [$(#[$meta])*] $vis $name { $($body)* } }
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __routes_impl {
    (
        [$tab:ty] [$($meta:tt)*] $vis:vis $name:ident {
            $(
                $(#[$($vattr:tt)*])*
                $variant:ident $( {
                    $( $(#[$($fattr:tt)*])* $field:ident : $fty:ty ),* $(,)?
                } )?
            ),* $(,)?
        }
    ) => {
        $($meta)*
        #[derive(Debug, Clone, PartialEq)]
        $vis enum $name {
            $(
                #[doc = concat!($( $crate::__route_doc!($($vattr)*) ),*)]
                $variant $( { $(
                    #[doc = concat!($( $crate::__route_doc!($($fattr)*) ),*)]
                    $field : $fty
                ),* } )?
            ),*
        }

        const _: () = {
            #[allow(non_camel_case_types, dead_code, clippy::upper_case_acronyms)]
            #[derive(Clone, Copy)]
            enum __Index { $($variant),* }

            const __PATTERNS: &[&str] = &[
                $( $crate::__route_pattern!($variant; $([$($vattr)*])*) ),*
            ];

            $(
                $crate::__route_check_attrs!($variant; $([$($vattr)*])*);
                $( $( $crate::__route_check_field_attrs!($field; $([$($fattr)*])*); )* )?
                #[allow(clippy::panic)]
                const _: () = $crate::__route_fail!(
                    $crate::check::check_route(
                        __PATTERNS,
                        __Index::$variant as usize,
                        &[ $( $( stringify!($field) ),* )? ],
                    ),
                    $variant
                );
            )*

            fn __table() -> ::core::result::Result<&'static $crate::Matcher, $crate::RouteError> {
                static TABLE: ::std::sync::OnceLock<
                    ::core::result::Result<$crate::Matcher, $crate::TableError>,
                > = ::std::sync::OnceLock::new();
                TABLE
                    .get_or_init(|| $crate::Matcher::from_patterns(__PATTERNS.iter().copied()))
                    .as_ref()
                    .map_err(|error| $crate::RouteError::Table(::core::clone::Clone::clone(error)))
            }

            #[allow(unused_variables)]
            fn __build(
                index: usize,
                params: &$crate::Params,
            ) -> ::core::result::Result<$name, $crate::RouteError> {
                $(
                    if index == __Index::$variant as usize {
                        return ::core::result::Result::Ok($name::$variant $( {
                            $( $field: $crate::__route_field!(
                                params, stringify!($field), $fty; $([$($fattr)*])*
                            )? ),*
                        } )?);
                    }
                )*
                ::core::result::Result::Err($crate::RouteError::NotFound)
            }

            impl $name {
                /// The URL pattern of each variant, in declaration order.
                pub const ROUTE_PATTERNS: &'static [&'static str] = __PATTERNS;
            }

            impl $crate::Routable for $name {
                type Tab = $tab;

                fn from_url(
                    url: &$crate::RouteUrl,
                ) -> ::core::result::Result<Self, $crate::RouteError> {
                    let found = __table()?.find(url).ok_or($crate::RouteError::NotFound)?;
                    __build(found.index, &found.params)
                }

                fn to_url(&self) -> ::std::string::String {
                    let ::core::result::Result::Ok(table) = __table() else {
                        return ::std::string::String::from("/");
                    };
                    match self {
                        $(
                            #[allow(unused_variables)]
                            $name::$variant $( { $( $field ),* } )? => {
                                let ::core::option::Option::Some(pattern) =
                                    table.pattern(__Index::$variant as usize)
                                else {
                                    return ::std::string::String::from("/");
                                };
                                pattern.format(&mut |name: &str, out: &mut ::std::vec::Vec<::std::string::String>| {
                                    let rest = pattern.is_rest(name);
                                    $( $(
                                        if name == stringify!($field) {
                                            $crate::RouteParam::to_values($field, out, rest);
                                        }
                                    )* )?
                                })
                            }
                        )*
                    }
                }

                fn shell(&self) -> ::core::option::Option<$tab> {
                    match self {
                        $(
                            #[allow(unused_variables)]
                            $name::$variant $( { $( $field ),* } )? => {
                                $crate::__route_shell!($([$($vattr)*])*)
                            }
                        )*
                    }
                }

                fn present(&self) -> bool {
                    match self {
                        $( $name::$variant { .. } => $crate::__route_present!($([$($vattr)*])*), )*
                    }
                }

                fn web(&self) -> bool {
                    match self {
                        $( $name::$variant { .. } => $crate::__route_web!($([$($vattr)*])*), )*
                    }
                }

                fn web_policy(&self) -> ::core::option::Option<$crate::WebPolicy> {
                    match self {
                        $( $name::$variant { .. } => $crate::__route_web_policy!($([$($vattr)*])*), )*
                    }
                }

                fn nest(&self) -> ::core::option::Option<Self> {
                    match self {
                        $(
                            #[allow(unused_variables)]
                            $name::$variant $( { $( $field ),* } )? => {
                                $crate::__route_nest!($([$($vattr)*])*)
                            }
                        )*
                    }
                }

                #[allow(unreachable_code, unused_variables)]
                fn tab_root(tab: $tab) -> ::core::option::Option<Self> {
                    // Each variant that builds without parameters, in order;
                    // its shell may read its fields, so it is asked after.
                    $(
                        if let ::core::result::Result::Ok(route) =
                            __build(__Index::$variant as usize, &$crate::Params::new())
                        {
                            if $crate::Routable::shell(&route) == ::core::option::Option::Some(tab) {
                                return ::core::option::Option::Some(route);
                            }
                        }
                    )*
                    ::core::option::Option::None
                }
            }

            impl ::core::fmt::Display for $name {
                fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                    f.write_str(&$crate::Routable::to_url(self))
                }
            }

            impl ::core::str::FromStr for $name {
                type Err = $crate::RouteError;
                fn from_str(text: &str) -> ::core::result::Result<Self, Self::Err> {
                    <Self as $crate::Routable>::parse_url(text)
                }
            }
        };
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_doc {
    (doc = $doc:literal) => {
        concat!($doc, "\n")
    };
    ($($other:tt)*) => {
        ""
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_pattern {
    ($variant:ident;) => {
        compile_error!(concat!(
            "route `",
            stringify!($variant),
            "` needs #[route(\"/pattern\")] or #[web(\"/pattern\")]"
        ))
    };
    ($variant:ident; [route($pattern:literal)] $($rest:tt)*) => {
        $pattern
    };
    ($variant:ident; [web($pattern:literal $(, $policy:ident)?)] $($rest:tt)*) => {
        $pattern
    };
    ($variant:ident; [$($other:tt)*] $($rest:tt)*) => {
        $crate::__route_pattern!($variant; $($rest)*)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_check_attrs {
    ($variant:ident;) => {};
    ($variant:ident; [route($($x:tt)*)] $($rest:tt)*) => { $crate::__route_check_attrs!($variant; $($rest)*); };
    ($variant:ident; [web($($x:tt)*)] $($rest:tt)*) => { $crate::__route_check_attrs!($variant; $($rest)*); };
    ($variant:ident; [shell($($x:tt)*)] $($rest:tt)*) => { $crate::__route_check_attrs!($variant; $($rest)*); };
    ($variant:ident; [nest($($x:tt)*)] $($rest:tt)*) => { $crate::__route_check_attrs!($variant; $($rest)*); };
    ($variant:ident; [present] $($rest:tt)*) => { $crate::__route_check_attrs!($variant; $($rest)*); };
    ($variant:ident; [doc $($x:tt)*] $($rest:tt)*) => { $crate::__route_check_attrs!($variant; $($rest)*); };
    ($variant:ident; [$($other:tt)*] $($rest:tt)*) => {
        compile_error!(concat!(
            "route `",
            stringify!($variant),
            "`: unknown attribute #[",
            stringify!($($other)*),
            "]; expected route, web, shell, present, nest or doc"
        ));
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_check_field_attrs {
    ($field:ident;) => {};
    ($field:ident; [param(default = $default:expr)] $($rest:tt)*) => {
        $crate::__route_check_field_attrs!($field; $($rest)*);
    };
    ($field:ident; [doc $($x:tt)*] $($rest:tt)*) => {
        $crate::__route_check_field_attrs!($field; $($rest)*);
    };
    ($field:ident; [$($other:tt)*] $($rest:tt)*) => {
        compile_error!(concat!(
            "field `",
            stringify!($field),
            "`: unknown attribute #[",
            stringify!($($other)*),
            "]; expected param(default = ...) or doc"
        ));
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_field {
    ($params:ident, $name:expr, $ty:ty;) => {
        $params.parse::<$ty>($name)
    };
    ($params:ident, $name:expr, $ty:ty; [param(default = $default:expr)] $($rest:tt)*) => {
        $params.parse_or::<$ty>($name, || $default)
    };
    ($params:ident, $name:expr, $ty:ty; [$($other:tt)*] $($rest:tt)*) => {
        $crate::__route_field!($params, $name, $ty; $($rest)*)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_shell {
    () => {
        ::core::option::Option::None
    };
    ([shell($tab:expr)] $($rest:tt)*) => {
        ::core::option::Option::Some($tab)
    };
    ([$($other:tt)*] $($rest:tt)*) => {
        $crate::__route_shell!($($rest)*)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_nest {
    () => {
        ::core::option::Option::None
    };
    ([nest($parent:expr)] $($rest:tt)*) => {
        ::core::option::Option::Some($parent)
    };
    ([$($other:tt)*] $($rest:tt)*) => {
        $crate::__route_nest!($($rest)*)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_present {
    () => {
        false
    };
    ([present] $($rest:tt)*) => {
        true
    };
    ([$($other:tt)*] $($rest:tt)*) => {
        $crate::__route_present!($($rest)*)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_web {
    () => {
        false
    };
    ([web($($pattern:tt)*)] $($rest:tt)*) => {
        true
    };
    ([$($other:tt)*] $($rest:tt)*) => {
        $crate::__route_web!($($rest)*)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_web_policy {
    () => {
        ::core::option::Option::None
    };
    ([web($pattern:literal, $policy:ident)] $($rest:tt)*) => {
        ::core::option::Option::Some($crate::WebPolicy::$policy)
    };
    ([$($other:tt)*] $($rest:tt)*) => {
        $crate::__route_web_policy!($($rest)*)
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __route_fail {
    ($code:expr, $variant:ident) => {
        match $code {
            $crate::check::OK => {}
            $crate::check::MISSING_LEADING_SLASH => panic!(concat!(
                "route `",
                stringify!($variant),
                "`: the pattern must start with '/'"
            )),
            $crate::check::EMPTY_SEGMENT => panic!(concat!(
                "route `",
                stringify!($variant),
                "`: the pattern has an empty segment"
            )),
            $crate::check::INVALID_NAME => panic!(concat!(
                "route `",
                stringify!($variant),
                "`: a parameter name is not an identifier"
            )),
            $crate::check::REST_NOT_LAST => panic!(concat!(
                "route `",
                stringify!($variant),
                "`: '*rest' must be the last segment"
            )),
            $crate::check::DUPLICATE_NAME => panic!(concat!(
                "route `",
                stringify!($variant),
                "`: a parameter name appears twice"
            )),
            $crate::check::INVALID_QUERY => panic!(concat!(
                "route `",
                stringify!($variant),
                "`: every query piece must be ':name'"
            )),
            $crate::check::NAME_WITHOUT_FIELD => panic!(concat!(
                "route `",
                stringify!($variant),
                "`: a pattern parameter has no field of that name"
            )),
            $crate::check::FIELD_WITHOUT_NAME => panic!(concat!(
                "route `",
                stringify!($variant),
                "`: a field is not a parameter of the pattern"
            )),
            _ => panic!(concat!(
                "route `",
                stringify!($variant),
                "`: another route matches the same URLs (same path shape)"
            )),
        }
    };
}
