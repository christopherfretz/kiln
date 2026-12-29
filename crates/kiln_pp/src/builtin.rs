//! Builtin macros ([cpp.predefined] plus clang's extensions) and the
//! feature-query hook ([`FeatureQueries`]).
//!
//! Builtins live in the macro table (so `defined(__LINE__)` and
//! `#ifdef __has_include` are true, as in clang) with
//! [`crate::MacroDef::is_builtin`] set. The core computes the values
//! that depend only on the preprocessor (`__LINE__`, `__FILE__`,
//! `__COUNTER__`, `__has_include`, ...); everything that depends on the
//! language implementation or target (`__has_feature`,
//! `__has_builtin`, `__has_cpp_attribute`, `__is_target_os`, ...) is
//! asked of a [`FeatureQueries`] implementation (WP-015).

/// A builtin macro.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, kiln_snap::Snap)]
#[allow(missing_docs)]
pub enum Builtin {
    Line,
    File,
    Date,
    Time,
    Counter,
    IncludeLevel,
    BaseFile,
    FileName,
    Timestamp,
    FltEvalMethod,
    /// `_Pragma` ([cpp.pragma.op]).
    Pragma,
    HasInclude,
    HasIncludeNext,
    HasEmbed,
    HasFeature,
    HasExtension,
    HasBuiltin,
    HasConstexprBuiltin,
    HasAttribute,
    HasCppAttribute,
    /// `__has_c_attribute` (C only; `__has_cpp_attribute` is C++ only).
    HasCAttribute,
    HasDeclspecAttribute,
    HasWarning,
    IsIdentifier,
    IsTargetArch,
    IsTargetVendor,
    IsTargetOs,
    IsTargetEnvironment,
    IsTargetVariantOs,
    IsTargetVariantEnvironment,
    /// `__building_module(name)`: 1 when compiling module `name` (kiln
    /// builds no Clang modules, so always 0).
    BuildingModule,
}

/// How a token was made from the value of one place builtin and nothing
/// else.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Shape {
    /// The builtin's result itself.
    Raw,
    /// `#` of that result alone.
    Str,
    /// An encoding prefix pasted on the result itself.
    PrefixRaw,
    /// An encoding prefix pasted on `#` of the result.
    PrefixStr,
}

/// What a token that the preprocessor made says as a literal (spec/pp.md
/// "Builtin macros").
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TokenClass {
    /// Every byte of it is a function of one place value, and this is which.
    Place(CoordinateBuiltinKind, Shape),
    /// The characters that `#` spelled.
    Text,
    /// Neither.
    Core,
}

/// What the builtin-macro literal table (spec/pp.md "Builtin macros") has of
/// a token that the preprocessor made. [`Self::of_builtin`],
/// [`Self::stringized`] and [`Self::pasted`] make one, and nothing else does.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BuiltinToken {
    /// The recorded builtins whose results are in the token, a bit each.
    all: u16,
    first: Option<Builtin>,
    class: TokenClass,
}

impl BuiltinToken {
    /// The builtins the table records.
    pub const RECORDED: [Builtin; 10] = [
        Builtin::Line,
        Builtin::File,
        Builtin::FileName,
        Builtin::BaseFile,
        Builtin::Counter,
        Builtin::IncludeLevel,
        Builtin::Date,
        Builtin::Time,
        Builtin::Timestamp,
        Builtin::FltEvalMethod,
    ];

    /// The result of `b`, if the table records it.
    pub(crate) fn of_builtin(b: Builtin) -> Option<Self> {
        let class = match b.position_class() {
            BuiltinPositionClass::Coordinate(k) => TokenClass::Place(k, Shape::Raw),
            BuiltinPositionClass::Stateful(
                StatefulBuiltinKind::Counter
                | StatefulBuiltinKind::Timestamp
                | StatefulBuiltinKind::Date
                | StatefulBuiltinKind::Time,
            ) => TokenClass::Core,
            // The target's, and the one constant that is recorded.
            BuiltinPositionClass::Constant if b == Builtin::FltEvalMethod => TokenClass::Core,
            BuiltinPositionClass::Constant => return None,
        };
        let i = Self::RECORDED.iter().position(|&r| r == b)?;
        Some(Self { all: 1 << i, first: Some(b), class })
    }

    /// The token that `#` makes of `ops`, the operand's tokens: `None` for
    /// one without a record.
    pub(crate) fn stringized(ops: &[Option<Self>]) -> Self {
        let mut made = Self { all: 0, first: None, class: TokenClass::Text };
        for op in ops.iter().flatten() {
            made = made.with_builtins_of(*op);
        }
        // A builtin that is no place, however deep.
        let stays = |b| Self::of_builtin(b).is_none_or(|t| t.class == TokenClass::Core);
        if made.builtins().any(stays) {
            made.class = TokenClass::Core;
        } else if let [Some(op)] = ops {
            made.class = match op.class {
                TokenClass::Place(k, Shape::Raw) => TokenClass::Place(k, Shape::Str),
                TokenClass::Place(_, Shape::Str | Shape::PrefixRaw | Shape::PrefixStr)
                | TokenClass::Text
                | TokenClass::Core => TokenClass::Text,
            };
        }
        made
    }

    /// The token that one `##` makes of `lhs` and `rhs`: `None` for one
    /// without a record. `prefix_on_literal`: the left one is an encoding
    /// prefix, the right one a string or character literal without one, and
    /// the result is that literal with the prefix.
    pub(crate) const fn pasted(
        lhs: Option<Self>,
        rhs: Option<Self>,
        prefix_on_literal: bool,
    ) -> Option<Self> {
        let (made, class) = match (lhs, rhs) {
            (None, None) => return None,
            (None, Some(r)) if prefix_on_literal => {
                let class = match r.class {
                    TokenClass::Place(k, Shape::Raw) => TokenClass::Place(k, Shape::PrefixRaw),
                    TokenClass::Place(k, Shape::Str) => TokenClass::Place(k, Shape::PrefixStr),
                    TokenClass::Text => TokenClass::Text,
                    TokenClass::Place(_, Shape::PrefixRaw | Shape::PrefixStr)
                    | TokenClass::Core => TokenClass::Core,
                };
                (r, class)
            }
            (None, Some(t)) | (Some(t), None) => (t, TokenClass::Core),
            (Some(l), Some(r)) => (l.with_builtins_of(r), TokenClass::Core),
        };
        Some(Self { all: made.all, first: made.first, class })
    }

    /// This token with the builtins of `next`, which comes after it.
    const fn with_builtins_of(self, next: Self) -> Self {
        let first = if self.first.is_some() { self.first } else { next.first };
        Self { all: self.all | next.all, first, class: self.class }
    }

    /// The builtin that made the token, or that of its first operand that
    /// has one. `None` for a token of `#` without one.
    pub const fn first(self) -> Option<Builtin> {
        self.first
    }

    /// What the token says as a literal.
    pub const fn class(self) -> TokenClass {
        self.class
    }

    /// The recorded builtins in the token.
    pub fn builtins(self) -> impl Iterator<Item = Builtin> {
        Self::RECORDED
            .into_iter()
            .enumerate()
            .filter(move |(i, _)| self.all & (1 << i) != 0)
            .map(|(_, b)| b)
    }
}

/// Closed coordinate kind for position-dependent builtin macros (spec/ast.md
/// §4.3.3, Rule C-pp).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum CoordinateBuiltinKind {
    /// `__LINE__`.
    Line,
    /// `__FILE__`.
    File,
    /// `__FILE_NAME__`.
    FileName,
    /// `__BASE_FILE__`.
    BaseFile,
    /// `__INCLUDE_LEVEL__`.
    IncludeLevel,
}

/// Closed stateful/time-dependent builtin macro kind (spec/ast.md §4.3.3,
/// Rule C-pp).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub enum StatefulBuiltinKind {
    /// `__COUNTER__`.
    Counter,
    /// `__TIMESTAMP__`.
    Timestamp,
    /// `__DATE__`.
    Date,
    /// `__TIME__`.
    Time,
}

/// Exhaustive position classification of every [`Builtin`] macro (spec/ast.md
/// §4.3.3, Rule C-pp).
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum BuiltinPositionClass {
    /// Position-independent (feature/target/attribute queries, `_Pragma`,
    /// `__FLT_EVAL_METHOD__`).
    Constant,
    /// Decoded from source coordinates (`__LINE__`, `__FILE__`,
    /// `__FILE_NAME__`, `__BASE_FILE__`, `__INCLUDE_LEVEL__`).
    Coordinate(CoordinateBuiltinKind),
    /// Stateful or clock/file-time dependent (`__COUNTER__`, `__TIMESTAMP__`,
    /// `__DATE__`, `__TIME__`).
    Stateful(StatefulBuiltinKind),
}

impl Builtin {
    /// Exhaustive position classification (zero `_ =>` wildcard): adding a new
    /// [`Builtin`] variant fails to compile until its exact-path position
    /// class is decided here (spec/ast.md §4.3.3, Rule C-pp).
    #[must_use]
    pub const fn position_class(self) -> BuiltinPositionClass {
        match self {
            Self::Line => BuiltinPositionClass::Coordinate(CoordinateBuiltinKind::Line),
            Self::File => BuiltinPositionClass::Coordinate(CoordinateBuiltinKind::File),
            Self::FileName => BuiltinPositionClass::Coordinate(CoordinateBuiltinKind::FileName),
            Self::BaseFile => BuiltinPositionClass::Coordinate(CoordinateBuiltinKind::BaseFile),
            Self::IncludeLevel => {
                BuiltinPositionClass::Coordinate(CoordinateBuiltinKind::IncludeLevel)
            }
            Self::Counter => BuiltinPositionClass::Stateful(StatefulBuiltinKind::Counter),
            Self::Timestamp => BuiltinPositionClass::Stateful(StatefulBuiltinKind::Timestamp),
            Self::Date => BuiltinPositionClass::Stateful(StatefulBuiltinKind::Date),
            Self::Time => BuiltinPositionClass::Stateful(StatefulBuiltinKind::Time),
            Self::FltEvalMethod
            | Self::Pragma
            | Self::HasInclude
            | Self::HasIncludeNext
            | Self::HasEmbed
            | Self::HasFeature
            | Self::HasExtension
            | Self::HasBuiltin
            | Self::HasConstexprBuiltin
            | Self::HasAttribute
            | Self::HasCppAttribute
            | Self::HasCAttribute
            | Self::HasDeclspecAttribute
            | Self::HasWarning
            | Self::IsIdentifier
            | Self::IsTargetArch
            | Self::IsTargetVendor
            | Self::IsTargetOs
            | Self::IsTargetEnvironment
            | Self::IsTargetVariantOs
            | Self::IsTargetVariantEnvironment
            | Self::BuildingModule => BuiltinPositionClass::Constant,
        }
    }

    pub(crate) fn is_position_sensitive(self) -> bool {
        matches!(
            self,
            Self::Line | Self::File | Self::FileName | Self::IncludeLevel | Self::Timestamp
        )
    }

    /// Every builtin with its name, in clang's registration order.
    pub const ALL: &'static [(&'static str, Builtin)] = &[
        ("__LINE__", Builtin::Line),
        ("__FILE__", Builtin::File),
        ("__DATE__", Builtin::Date),
        ("__TIME__", Builtin::Time),
        ("__COUNTER__", Builtin::Counter),
        ("_Pragma", Builtin::Pragma),
        ("__FLT_EVAL_METHOD__", Builtin::FltEvalMethod),
        ("__has_cpp_attribute", Builtin::HasCppAttribute),
        ("__has_c_attribute", Builtin::HasCAttribute),
        ("__BASE_FILE__", Builtin::BaseFile),
        ("__INCLUDE_LEVEL__", Builtin::IncludeLevel),
        ("__TIMESTAMP__", Builtin::Timestamp),
        ("__FILE_NAME__", Builtin::FileName),
        ("__has_feature", Builtin::HasFeature),
        ("__has_extension", Builtin::HasExtension),
        ("__has_builtin", Builtin::HasBuiltin),
        ("__has_constexpr_builtin", Builtin::HasConstexprBuiltin),
        ("__has_attribute", Builtin::HasAttribute),
        ("__has_declspec_attribute", Builtin::HasDeclspecAttribute),
        ("__has_embed", Builtin::HasEmbed),
        ("__has_include", Builtin::HasInclude),
        ("__has_include_next", Builtin::HasIncludeNext),
        ("__has_warning", Builtin::HasWarning),
        ("__is_identifier", Builtin::IsIdentifier),
        ("__is_target_arch", Builtin::IsTargetArch),
        ("__is_target_vendor", Builtin::IsTargetVendor),
        ("__is_target_os", Builtin::IsTargetOs),
        ("__is_target_environment", Builtin::IsTargetEnvironment),
        ("__is_target_variant_os", Builtin::IsTargetVariantOs),
        ("__is_target_variant_environment", Builtin::IsTargetVariantEnvironment),
        ("__building_module", Builtin::BuildingModule),
    ];

    /// The macro name.
    pub fn name(self) -> &'static str {
        Builtin::ALL.iter().find(|&&(_, b)| b == self).map_or("", |&(n, _)| n)
    }
}

/// Which `__is_target_*` query.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum TargetQuery {
    /// `__is_target_arch`.
    Arch,
    /// `__is_target_vendor`.
    Vendor,
    /// `__is_target_os`.
    Os,
    /// `__is_target_environment`.
    Environment,
    /// `__is_target_variant_os`.
    VariantOs,
    /// `__is_target_variant_environment`.
    VariantEnvironment,
}

/// Answers the language- and target-dependent builtin queries.
///
/// To be implemented by WP-015 (feature tables generated from clang 19
/// for the configured target). The defaults are those of a compiler that
/// supports nothing beyond the standard: no features, extensions or
/// builtins; the standard attributes of [cpp.cond] Table 23 (with
/// clang 19's values); the C++26 keywords.
pub trait FeatureQueries {
    /// Stable digest of the inputs to these answers, for header-unit
    /// constant reuse. An implementation without comparable evidence
    /// returns `None`.
    fn header_input_digest(&self) -> Option<u64> {
        None
    }

    /// `__has_feature(name)`.
    fn has_feature(&self, name: &str) -> bool {
        let _ = name;
        false
    }

    /// `__has_extension(name)` (clang: features are also extensions).
    fn has_extension(&self, name: &str) -> bool {
        self.has_feature(name)
    }

    /// `__has_builtin(name)`: 0 if absent, else the value to produce
    /// (clang gives 201802 for `__builtin_operator_new`, 1 otherwise).
    /// The core answers `__is_target_*` itself.
    fn has_builtin(&self, name: &str) -> u32 {
        let _ = name;
        0
    }

    /// `__has_constexpr_builtin(name)`.
    fn has_constexpr_builtin(&self, name: &str) -> bool {
        let _ = name;
        false
    }

    /// `__has_attribute(name)` (GNU `__attribute__` syntax).
    fn has_attribute(&self, name: &str) -> u32 {
        let _ = name;
        0
    }

    /// `__has_cpp_attribute(scope::name)` / `__has_cpp_attribute(name)`.
    fn has_cpp_attribute(&self, scope: Option<&str>, name: &str) -> u32 {
        if scope.is_some() {
            return 0;
        }
        let name = name.strip_prefix("__").and_then(|n| n.strip_suffix("__")).unwrap_or(name);
        match name {
            "assume" => 202_207,
            "indeterminate" => 202_403,
            "carries_dependency" | "noreturn" => 200_809,
            "deprecated" => 201_309,
            "fallthrough" | "maybe_unused" => 201_603,
            "likely" | "unlikely" | "no_unique_address" => 201_803,
            "nodiscard" => 201_907,
            _ => 0,
        }
    }

    /// `__has_c_attribute(scope::name)` / `__has_c_attribute(name)` (C
    /// only): the C23 standard attributes (C23 6.7.13.1 Table 6.6).
    fn has_c_attribute(&self, scope: Option<&str>, name: &str) -> u32 {
        if scope.is_some() {
            return 0;
        }
        let name = name.strip_prefix("__").and_then(|n| n.strip_suffix("__")).unwrap_or(name);
        match name {
            "deprecated" => 201_904,
            "fallthrough" => 201_910,
            "maybe_unused" => 202_106,
            "nodiscard" => 202_003,
            "noreturn" | "_Noreturn" => 202_202,
            _ => 0,
        }
    }

    /// `__has_declspec_attribute(name)`.
    fn has_declspec_attribute(&self, name: &str) -> bool {
        let _ = name;
        false
    }

    /// True if `name` is a keyword (or alternative token) of the language:
    /// `__is_identifier(name)` is `!is_keyword(name)`.
    fn is_keyword(&self, name: &str) -> bool {
        CXX26_KEYWORDS.binary_search(&name).is_ok()
    }

    /// `__is_target_arch(name)` and friends.
    fn is_target(&self, query: TargetQuery, name: &str) -> bool {
        let _ = (query, name);
        false
    }

    /// The value of `__FLT_EVAL_METHOD__`.
    fn flt_eval_method(&self) -> i32 {
        0
    }
}

/// The default [`FeatureQueries`]: the trait defaults.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoFeatures;

impl FeatureQueries for NoFeatures {
    fn header_input_digest(&self) -> Option<u64> {
        Some(kiln_source::hash::content_hash(b"NoFeatures"))
    }
}

/// C++26 keywords ([lex.key] Table 5) and alternative tokens
/// ([lex.digraph] Table 6), sorted.
const CXX26_KEYWORDS: &[&str] = &[
    "alignas",
    "alignof",
    "and",
    "and_eq",
    "asm",
    "auto",
    "bitand",
    "bitor",
    "bool",
    "break",
    "case",
    "catch",
    "char",
    "char16_t",
    "char32_t",
    "char8_t",
    "class",
    "co_await",
    "co_return",
    "co_yield",
    "compl",
    "concept",
    "const",
    "const_cast",
    "consteval",
    "constexpr",
    "constinit",
    "continue",
    "contract_assert",
    "decltype",
    "default",
    "delete",
    "do",
    "double",
    "dynamic_cast",
    "else",
    "enum",
    "explicit",
    "export",
    "extern",
    "false",
    "float",
    "for",
    "friend",
    "goto",
    "if",
    "inline",
    "int",
    "long",
    "mutable",
    "namespace",
    "new",
    "noexcept",
    "not",
    "not_eq",
    "nullptr",
    "operator",
    "or",
    "or_eq",
    "private",
    "protected",
    "public",
    "register",
    "reinterpret_cast",
    "requires",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "static_assert",
    "static_cast",
    "struct",
    "switch",
    "template",
    "this",
    "thread_local",
    "throw",
    "true",
    "try",
    "typedef",
    "typeid",
    "typename",
    "union",
    "unsigned",
    "using",
    "virtual",
    "void",
    "volatile",
    "wchar_t",
    "while",
    "xor",
    "xor_eq",
];

/// The C++ alternative tokens that cannot be macro names
/// ([lex.digraph], [cpp.replace.general]/9), with the token each stands for.
pub(crate) const OPERATOR_NAMES: &[(&str, &str)] = &[
    ("and", "&&"),
    ("and_eq", "&="),
    ("bitand", "&"),
    ("bitor", "|"),
    ("compl", "~"),
    ("not", "!"),
    ("not_eq", "!="),
    ("or", "||"),
    ("or_eq", "|="),
    ("xor", "^"),
    ("xor_eq", "^="),
];

/// Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
pub(crate) fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = u32::try_from(doy - (153 * mp + 2) / 5 + 1).unwrap_or(1);
    let m = u32::try_from(if mp < 10 { mp + 3 } else { mp - 9 }).unwrap_or(1);
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// `__DATE__` and `__TIME__` spellings (without quotes) for `secs`
/// seconds since the epoch (UTC; clang uses local time, and the
/// container runs UTC).
pub(crate) fn date_time(secs: i64) -> (String, String) {
    const MONTHS: [&str; 12] =
        ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    let date = format!("{} {d:2} {y:4}", MONTHS[(m - 1) as usize]);
    let time = format!("{:02}:{:02}:{:02}", rem / 3600, rem / 60 % 60, rem % 60);
    (date, time)
}

/// `__TIMESTAMP__`'s spelling (without quotes) of local time `secs`
/// (seconds since the epoch, the zone's offset added): `asctime`'s
/// `%a %b %e %T %Y`, `Sun Nov 22 21:05:00 2026` (WP-2331).
pub(crate) fn timestamp(secs: i64) -> String {
    const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];
    let days = secs.div_euclid(86_400);
    let (date, time) = date_time(secs);
    let wd = DAYS[usize::try_from(days.rem_euclid(7)).unwrap_or(0)];
    // `date` is `Mmm dd yyyy`: the time goes before the year.
    let (md, y) = date.rsplit_once(' ').unwrap_or((&date, ""));
    format!("{wd} {md} {time} {y}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timestamps() {
        assert_eq!(timestamp(0), "Thu Jan  1 00:00:00 1970");
        // 2026-11-22 21:05:00 (a Sunday), and a day before the epoch.
        assert_eq!(timestamp(1_795_381_500), "Sun Nov 22 21:05:00 2026");
        assert_eq!(timestamp(-86_400), "Wed Dec 31 00:00:00 1969");
    }

    const SHAPES: [Shape; 4] = [Shape::Raw, Shape::Str, Shape::PrefixRaw, Shape::PrefixStr];

    /// Tokens of every class, with a place, with a builtin that is no place,
    /// with both and with none in them, and a token without a record.
    fn tokens() -> Vec<Option<BuiltinToken>> {
        let of = |b| BuiltinToken::of_builtin(b).unwrap();
        let mut out = vec![None];
        for b in BuiltinToken::RECORDED {
            out.push(Some(of(b)));
            for shape in SHAPES {
                if let TokenClass::Place(k, _) = of(b).class {
                    out.push(Some(BuiltinToken { class: TokenClass::Place(k, shape), ..of(b) }));
                }
            }
            for class in [TokenClass::Text, TokenClass::Core] {
                out.push(Some(BuiltinToken { class, ..of(b) }));
            }
        }
        let both = of(Builtin::Line).with_builtins_of(of(Builtin::Counter));
        out.push(Some(BuiltinToken { class: TokenClass::Core, ..both }));
        out.push(Some(BuiltinToken { all: 0, first: None, class: TokenClass::Text }));
        out
    }

    fn class_of(t: Option<BuiltinToken>) -> Option<TokenClass> {
        t.map(BuiltinToken::class)
    }

    fn bits(ops: &[Option<BuiltinToken>]) -> u16 {
        ops.iter().flatten().fold(0, |all, t| all | t.all)
    }

    fn first(ops: &[Option<BuiltinToken>]) -> Option<Builtin> {
        ops.iter().flatten().find_map(|t| t.first)
    }

    /// The class of each builtin's result. No clock, no counter and nothing
    /// of the target is a place.
    #[test]
    fn the_token_of_every_builtin() {
        use CoordinateBuiltinKind as K;
        for &(name, b) in Builtin::ALL {
            let t = BuiltinToken::of_builtin(b);
            let place = |k| Some(TokenClass::Place(k, Shape::Raw));
            let class = match name {
                "__LINE__" => place(K::Line),
                "__FILE__" => place(K::File),
                "__FILE_NAME__" => place(K::FileName),
                "__BASE_FILE__" => place(K::BaseFile),
                "__INCLUDE_LEVEL__" => place(K::IncludeLevel),
                "__COUNTER__"
                | "__DATE__"
                | "__TIME__"
                | "__TIMESTAMP__"
                | "__FLT_EVAL_METHOD__" => Some(TokenClass::Core),
                _ => None,
            };
            assert_eq!(class_of(t), class, "{name}");
            assert_eq!(t.is_some(), BuiltinToken::RECORDED.contains(&b), "{name}");
            if let Some(t) = t {
                assert_eq!((t.first, t.builtins().collect()), (Some(b), vec![b]), "{name}");
            }
        }
    }

    /// `##` gives a place for an encoding prefix on one place alone.
    #[test]
    fn the_token_of_every_paste() {
        for lhs in tokens() {
            for rhs in tokens() {
                for prefix in [false, true] {
                    let t = BuiltinToken::pasted(lhs, rhs, prefix);
                    let class = match (prefix, class_of(lhs), class_of(rhs)) {
                        (_, None, None) => None,
                        (true, None, Some(TokenClass::Place(k, Shape::Raw))) => {
                            Some(TokenClass::Place(k, Shape::PrefixRaw))
                        }
                        (true, None, Some(TokenClass::Place(k, Shape::Str))) => {
                            Some(TokenClass::Place(k, Shape::PrefixStr))
                        }
                        (true, None, Some(TokenClass::Text)) => Some(TokenClass::Text),
                        _ => Some(TokenClass::Core),
                    };
                    assert_eq!(class_of(t), class, "{lhs:?} {rhs:?} {prefix}");
                    if let Some(t) = t {
                        assert_eq!((t.all, t.first), (bits(&[lhs, rhs]), first(&[lhs, rhs])));
                    }
                }
            }
        }
    }

    /// `#` gives a place for one place's own value alone, and nothing that
    /// holds a counter, a clock or the target's value is text.
    #[test]
    fn the_token_of_every_stringizing() {
        let mut lists = vec![vec![]];
        for a in tokens() {
            lists.push(vec![a]);
            lists.extend(tokens().into_iter().map(|b| vec![a, b]));
        }
        for ops in lists {
            let t = BuiltinToken::stringized(&ops);
            let stays = |b: Builtin| {
                ["__COUNTER__", "__DATE__", "__TIME__", "__TIMESTAMP__", "__FLT_EVAL_METHOD__"]
                    .contains(&b.name())
            };
            let class = if ops.iter().flatten().any(|t| t.builtins().any(stays)) {
                TokenClass::Core
            } else if let [Some(BuiltinToken { class: TokenClass::Place(k, Shape::Raw), .. })] =
                ops[..]
            {
                TokenClass::Place(k, Shape::Str)
            } else {
                TokenClass::Text
            };
            assert_eq!(t.class, class, "{ops:?}");
            assert_eq!((t.all, t.first), (bits(&ops), first(&ops)), "{ops:?}");
        }
    }

    #[test]
    fn keywords_sorted() {
        assert!(CXX26_KEYWORDS.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn dates() {
        assert_eq!(date_time(0), ("Jan  1 1970".to_string(), "00:00:00".to_string()));
        assert_eq!(date_time(1_700_000_000), ("Nov 14 2023".to_string(), "22:13:20".to_string()));
    }
}
