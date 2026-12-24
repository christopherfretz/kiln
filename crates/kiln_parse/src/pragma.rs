//! Pragmas and module directives the preprocessor passes to the parser
//! (spec/parse.md §2.3; clang's `ParsePragma.cpp`).
//!
//! The preprocessor handles `once`, `push_macro`, `poison`,
//! `system_header`, `message`, `GCC warning` and friends itself and hands
//! the rest over as `Marker::Pragma`. Like clang's pragma handlers,
//! [`classify`] checks a pragma's syntax when the token source reads it
//! (so its warnings come in clang's order) and turns the ones with a
//! semantic effect into an [`Event`] the parser acts on when it reaches
//! the next token (clang's annotation tokens). Unknown pragmas are
//! ignored with `-Wunknown-pragmas` ([cpp.pragma]/1: "Any pragma that is
//! not recognized by the implementation is ignored").

use kiln_ast::attr::UnitEffects;
use kiln_diag::{Diag, DiagEngine, DiagId};
use kiln_lex::{LexOptions, Punct, TokKind, Token};
use kiln_source::symbol::{Interner, Symbol};
use kiln_source::{Loc, SourceManager, Span};

use crate::parser::Parser;
use crate::tokens::{Event, LoopHintInfo};

/// Exact-path classification of every parser-level pragma (spec/ast.md §4.3.3).
///
/// Every pragma variant in [`Event`] and [`ParsedIgnoredPragma`] is classified
/// exhaustively with no wildcard arm so adding a new pragma fails to compile
/// until its exact-path semantics are handled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PragmaExactClass {
    /// Diagnostics-only, ignored by Kiln, or statement-local; does not affect
    /// moved declaration semantics across TU positions.
    Inert,
    /// Mutates declaration-affecting TU state captured in
    /// [`kiln_sema::ambient::AmbientSnapshot`] and compared at source vs destination
    /// of every moved declaration.
    State,
    /// Pending or name-keyed pragma whose relative order against declarations
    /// or target identifier names matters.
    Ordered,
}

/// Every recognized parser-level pragma that Kiln accepts with no semantic
/// [`Event`]. Adding a new variant forces an explicit exact-path
/// classification in [`ParsedIgnoredPragma::exact_class`] (zero wildcard arm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ParsedIgnoredPragma {
    Omp,
    GccDiagnostic,
    ClangDiagnostic,
    ClangMaxTokensHere,
    ClangMaxTokensTotal,
    ClangDebug,
}

impl ParsedIgnoredPragma {
    /// Exhaustive exact-path classification (zero `_ =>` wildcard).
    const fn exact_class(self) -> PragmaExactClass {
        match self {
            Self::Omp
            | Self::GccDiagnostic
            | Self::ClangDiagnostic
            | Self::ClangMaxTokensHere
            | Self::ClangMaxTokensTotal
            | Self::ClangDebug => PragmaExactClass::Inert,
        }
    }

    const ALL: &[Self] = &[
        Self::Omp,
        Self::GccDiagnostic,
        Self::ClangDiagnostic,
        Self::ClangMaxTokensHere,
        Self::ClangMaxTokensTotal,
        Self::ClangDebug,
    ];

    /// Exhaustive `(label, open, close)` wrap-differential perturbation pair
    /// for every [`ParsedIgnoredPragma`] variant (zero `_ =>` wildcard).
    const fn wrap_sample(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Self::Omp => ("parse:omp", "#pragma omp barrier\n", ""),
            Self::GccDiagnostic => (
                "parse:gcc_diagnostic",
                "#pragma GCC diagnostic push\n#pragma GCC diagnostic ignored \"-Wunused-variable\"\n",
                "#pragma GCC diagnostic pop\n",
            ),
            Self::ClangDiagnostic => (
                "parse:clang_diagnostic",
                "#pragma clang diagnostic push\n#pragma clang diagnostic ignored \"-Wunused-variable\"\n",
                "#pragma clang diagnostic pop\n",
            ),
            Self::ClangMaxTokensHere => {
                ("parse:clang_max_tokens_here", "#pragma clang max_tokens_here 100000\n", "")
            }
            Self::ClangMaxTokensTotal => {
                ("parse:clang_max_tokens_total", "#pragma clang max_tokens_total 100000\n", "")
            }
            Self::ClangDebug => ("parse:clang_debug", "#pragma clang __debug captured\n", ""),
        }
    }

    fn from_top_level(name: &str) -> Option<Self> {
        match name {
            "omp" => Some(Self::Omp),
            _ => None,
        }
    }

    fn from_scoped(ns: &str, sub: &str) -> Option<Self> {
        match (ns, sub) {
            ("GCC", "diagnostic") => Some(Self::GccDiagnostic),
            ("clang", "diagnostic") => Some(Self::ClangDiagnostic),
            ("clang", "max_tokens_here") => Some(Self::ClangMaxTokensHere),
            ("clang", "max_tokens_total") => Some(Self::ClangMaxTokensTotal),
            ("clang", "__debug") => Some(Self::ClangDebug),
            _ => None,
        }
    }
}

/// Exhaustive exact-path classification of every [`Event`] variant (zero `_ =>`
/// wildcard). Returns `None` for non-pragma module/import stream events.
pub(crate) fn classify_event_for_exact_path(e: &Event) -> Option<PragmaExactClass> {
    match e {
        Event::PragmaPack { .. }
        | Event::PragmaOptionsAlign { .. }
        | Event::PragmaMsStruct { .. }
        | Event::Visibility { .. }
        | Event::PragmaAttribute(_)
        | Event::PragmaClangSection(_)
        | Event::PragmaClangOptimize { .. }
        | Event::FpPragma { .. } => Some(PragmaExactClass::State),
        Event::PragmaWeak { .. } | Event::RedefineExtname { .. } | Event::PragmaUnused { .. } => {
            Some(PragmaExactClass::Ordered)
        }
        Event::LoopHints { .. } | Event::PragmaCommentLib(_) | Event::PragmaUnusedDiag { .. } => {
            Some(PragmaExactClass::Inert)
        }
        Event::ModuleDirective(_)
        | Event::UnitBegin { .. }
        | Event::UnitEnd { .. }
        | Event::EndPchPrefix => None,
    }
}

/// Test-only exhaustive list of `(label, open, close)` wrap-differential
/// perturbation pairs covering every [`ParsedIgnoredPragma`] AND every pragma
/// [`Event`] variant (zero wildcard arms).
#[doc(hidden)]
#[must_use]
pub fn wrap_differential_parse_pragmas() -> Vec<(&'static str, &'static str, &'static str)> {
    // Exhaustive compile-time check over every `Event` variant so adding a new
    // `Event` fails to compile until it is accounted for here.
    fn event_sample(e: &Event) -> Option<(&'static str, &'static str, &'static str)> {
        match e {
            Event::PragmaPack { .. } => {
                Some(("event:pack", "#pragma pack(push, 1)\n", "#pragma pack(pop)\n"))
            }
            Event::PragmaOptionsAlign { .. } => Some((
                "event:options_align",
                "#pragma options align=packed\n",
                "#pragma options align=reset\n",
            )),
            Event::PragmaMsStruct { .. } => {
                Some(("event:ms_struct", "#pragma ms_struct on\n", "#pragma ms_struct off\n"))
            }
            Event::Visibility { .. } => Some((
                "event:visibility",
                "#pragma GCC visibility push(hidden)\n",
                "#pragma GCC visibility pop\n",
            )),
            Event::PragmaAttribute(_) => Some((
                "event:clang_attribute",
                "#pragma clang attribute push(__attribute__((annotate(\"wrap\"))), apply_to = any(variable, function, record))\n",
                "#pragma clang attribute pop\n",
            )),
            Event::PragmaClangSection(_) => Some((
                "event:clang_section",
                "#pragma clang section data=\".wrap_data\"\n",
                "#pragma clang section data=\"\"\n",
            )),
            Event::PragmaClangOptimize { .. } => Some((
                "event:clang_optimize",
                "#pragma clang optimize off\n",
                "#pragma clang optimize on\n",
            )),
            Event::PragmaCommentLib(_) => {
                Some(("event:comment_lib", "#pragma comment(lib, \"m\")\n", ""))
            }
            Event::PragmaUnused { .. } => {
                Some(("event:unused", "#pragma unused(WRAP_UNUSED)\n", ""))
            }
            Event::PragmaUnusedDiag { .. } => Some(("event:unused_diag", "", "")),
            Event::FpPragma { .. } => Some((
                "event:fp_pragma",
                "#pragma STDC FENV_ROUND FE_UPWARD\n",
                "#pragma STDC FENV_ROUND FE_TONEAREST\n",
            )),
            Event::PragmaWeak { .. } => Some(("event:weak", "#pragma weak wrap_target\n", "")),
            Event::RedefineExtname { .. } => Some((
                "event:redefine_extname",
                "#pragma redefine_extname wrap_target wrap_renamed\n",
                "",
            )),
            Event::LoopHints { .. } => Some(("event:loop_hints", "", "")),
            Event::ModuleDirective(_)
            | Event::UnitBegin { .. }
            | Event::UnitEnd { .. }
            | Event::EndPchPrefix => None,
        }
    }
    let _ = event_sample as fn(&Event) -> Option<(&'static str, &'static str, &'static str)>;

    let mut out: Vec<(&'static str, &'static str, &'static str)> =
        ParsedIgnoredPragma::ALL.iter().map(|p| p.wrap_sample()).collect();
    out.extend([
        ("event:pack", "#pragma pack(push, 1)\n", "#pragma pack(pop)\n"),
        (
            "event:options_align",
            "#pragma options align=packed\n",
            "#pragma options align=reset\n",
        ),
        ("event:ms_struct", "#pragma ms_struct on\n", "#pragma ms_struct off\n"),
        (
            "event:visibility",
            "#pragma GCC visibility push(hidden)\n",
            "#pragma GCC visibility pop\n",
        ),
        (
            "event:clang_attribute",
            "#pragma clang attribute push(__attribute__((annotate(\"wrap\"))), apply_to = any(variable, function, record))\n",
            "#pragma clang attribute pop\n",
        ),
        (
            "event:clang_section",
            "#pragma clang section data=\".wrap_data\"\n",
            "#pragma clang section data=\"\"\n",
        ),
        (
            "event:clang_optimize",
            "#pragma clang optimize off\n",
            "#pragma clang optimize on\n",
        ),
        ("event:comment_lib", "#pragma comment(lib, \"m\")\n", ""),
        ("event:unused", "#pragma unused(WRAP_UNUSED)\n", ""),
        (
            "event:fp_pragma",
            "#pragma STDC FENV_ROUND FE_UPWARD\n",
            "#pragma STDC FENV_ROUND FE_TONEAREST\n",
        ),
        ("event:weak", "#pragma weak wrap_target\n", ""),
        ("event:redefine_extname", "#pragma redefine_extname wrap_target wrap_renamed\n", ""),
    ]);
    out
}

/// The `#pragma STDC` pragmas ([cpp.pragma]/2; C23 7.12.2, 7.6.1,
/// 7.3.4, 7.6.2).
const STDC: &[&str] = &["FP_CONTRACT", "FENV_ACCESS", "CX_LIMITED_RANGE", "FENV_ROUND"];

/// The visibilities of `#pragma GCC visibility push(...)`.
const VISIBILITIES: &[&str] = &["default", "hidden", "internal", "protected"];

/// What [`classify`] reads pragmas with.
pub(crate) struct PragmaCx<'x, 'sm> {
    pub diags: &'x DiagEngine<'sm>,
    pub interner: &'x Interner,
    pub sm: &'sm SourceManager,
    pub lex_opts: &'x LexOptions,
}

impl PragmaCx<'_, '_> {
    /// The identifier spelling of `t`, if it is an identifier (keywords
    /// included).
    pub(crate) fn word(&self, t: Option<&Token>) -> Option<&str> {
        match t?.kind {
            TokKind::Identifier(s) => Some(self.interner.as_str(s)),
            _ => None,
        }
    }

    pub(crate) fn report(&self, id: DiagId, loc: Loc) {
        Diag::new(id, Span::empty(loc)).emit(self.diags);
    }

    pub(crate) fn report_what(&self, id: DiagId, what: &str, loc: Loc) {
        Diag::new(id, Span::empty(loc)).arg(what).emit(self.diags);
    }
}

/// What the pragma with `tokens` can do to any declaration of the unit
/// ([`kiln_sema::static_init_attrs::pragma_effect`]).
pub(crate) fn effects(cx: &PragmaCx<'_, '_>, tokens: &[Token]) -> UnitEffects {
    let word = |i| cx.word(tokens.get(i)).unwrap_or_default();
    kiln_sema::static_init_attrs::pragma_effect(word(0), word(1))
}

/// Checks the pragma whose `pragma` / `_Pragma` token is at `span` (and
/// which starts at `start`, its `#` or `_Pragma`) and whose tokens are
/// `tokens`, reporting syntax warnings and unknown pragmas; returns the
/// event the parser acts on, if any.
pub(crate) fn classify(
    cx: &PragmaCx<'_, '_>,
    span: Span,
    start: Loc,
    eod: Loc,
    tokens: &[Token],
) -> Option<Event> {
    // Where clang reports a missing token: the `Eod` token's location
    // (falling back to the end of the last token if `eod` is invalid).
    let end = if eod.is_valid() { eod } else { tokens.last().map_or(span.hi, |t| t.span.hi) };
    let first = tokens.first();
    let Some(name) = cx.word(first) else {
        cx.report(DiagId::pp_unknown_pragma, first.map_or(end, |t| t.span.lo));
        return None;
    };
    let loc = tokens[0].span.lo;
    let rest = &tokens[1..];
    match name {
        "pack" => pack(cx, loc, rest, end),
        "GCC" | "clang" => {
            let second = rest.first();
            let Some(sub) = cx.word(second) else {
                cx.report(DiagId::pp_unknown_pragma, second.map_or(end, |t| t.span.lo));
                return None;
            };
            let loc = rest[0].span.lo;
            match (name, sub) {
                ("GCC", "visibility") => visibility(cx, loc, &rest[1..], end),
                // clang's `PragmaUnrollHintHandler` under its GCC names.
                ("GCC", "unroll") => unroll_hint(cx, "unroll", start, loc, &rest[1..], end),
                ("GCC", "nounroll") => unroll_hint(cx, "nounroll", start, loc, &rest[1..], end),
                ("clang", "loop") => clang_loop(cx, start, loc, &rest[1..], end),
                ("clang", "fp") => crate::fp_pragma::clang_fp(cx, loc, &rest[1..], end),
                ("clang", "attribute") => crate::attr_pragma::classify(cx, loc, &rest[1..], end),
                ("clang", "optimize") => clang_optimize(cx, loc, &rest[1..], end),
                ("clang", "max_tokens_here") => {
                    clang_max_tokens(cx, "max_tokens_here", &rest[1..], end)
                }
                ("clang", "max_tokens_total") => {
                    clang_max_tokens(cx, "max_tokens_total", &rest[1..], end)
                }
                // Validated and applied by the preprocessor (`diagnostic`), or
                // accepted without semantic effect by Kiln.
                (ns, s) if ParsedIgnoredPragma::from_scoped(ns, s).is_some() => {
                    let kind = ParsedIgnoredPragma::from_scoped(ns, s).expect("matched above");
                    debug_assert_eq!(
                        kind.exact_class(),
                        PragmaExactClass::Inert,
                        "ParsedIgnoredPragma ({kind:?}) must be Inert"
                    );
                    None
                }
                ("clang", "section") => clang_section(cx, &rest[1..], end),
                _ => {
                    cx.report(DiagId::pp_unknown_pragma, loc);
                    None
                }
            }
        }
        "STDC" => match cx.word(rest.first()) {
            Some(s) if STDC.contains(&s) => {
                crate::fp_pragma::stdc(cx, s, rest[0].span.lo, &rest[1..], end)
            }
            _ => {
                let at = rest.first().map_or(end, |t| t.span.lo);
                cx.report(DiagId::parse_pragma_stdc_unknown, at);
                None
            }
        },
        "float_control" => crate::fp_pragma::float_control(cx, loc, rest, end),
        "weak" => weak(cx, loc, rest, end),
        "redefine_extname" => redefine_extname(cx, rest, end),
        "ms_struct" => ms_struct(cx, loc, rest, end),
        "unroll" => unroll_hint(cx, "unroll", start, loc, rest, end),
        "nounroll" => unroll_hint(cx, "nounroll", start, loc, rest, end),
        "unroll_and_jam" => unroll_hint(cx, "unroll_and_jam", start, loc, rest, end),
        "nounroll_and_jam" => unroll_hint(cx, "nounroll_and_jam", start, loc, rest, end),
        "comment" => comment(cx, loc, rest, end),
        "unused" => unused(cx, loc, rest, end),
        s if ParsedIgnoredPragma::from_top_level(s).is_some() => {
            let kind = ParsedIgnoredPragma::from_top_level(s).expect("matched above");
            debug_assert_eq!(
                kind.exact_class(),
                PragmaExactClass::Inert,
                "ParsedIgnoredPragma ({kind:?}) must be Inert"
            );
            None
        }
        "options" => options_align(cx, loc, rest, end, true),
        "align" => options_align(cx, loc, rest, end, false),
        _ => {
            cx.report(DiagId::pp_unknown_pragma, loc);
            None
        }
    }
}

/// `#pragma pack ( ... )` (clang's `PragmaPackHandler`); `loc` is the
/// `pack` token. The forms: `()`, `(N)`, `(show)`, `(push|pop [, id]
/// [, N])`; a malformed one is ignored with clang's warning.
fn pack(cx: &PragmaCx<'_, '_>, loc: Loc, rest: &[Token], end: Loc) -> Option<Event> {
    use kiln_sema::pragma_pack::PackAction;
    const WHAT: &str = "pack";
    let at = |i: usize| rest.get(i).map_or(end, |t| t.span.lo);
    let kind = |i: usize| rest.get(i).map(|t| t.kind);
    let num = |i: usize| -> Option<Token> {
        rest.get(i).filter(|t| t.kind == TokKind::PpNumber).copied()
    };
    if kind(0) != Some(TokKind::Punct(Punct::LParen)) {
        cx.report_what(DiagId::parse_pragma_expected_lparen, WHAT, at(0));
        return None;
    }
    let mut action = PackAction::default();
    let mut label = None;
    let mut align = None;
    let mut i = 1;
    if let Some(a) = num(i) {
        align = Some(a);
        action.set = true;
        i += 1;
    } else if let Some(word) = cx.word(rest.get(i)) {
        if word == "show" {
            action.show = true;
            i += 1;
        } else {
            match word {
                "push" => action.push = true,
                "pop" => action.pop = true,
                _ => {
                    cx.report_what(DiagId::parse_pragma_invalid_action, WHAT, at(i));
                    return None;
                }
            }
            i += 1;
            if kind(i) == Some(TokKind::Punct(Punct::Comma)) {
                i += 1;
                if let Some(a) = num(i) {
                    align = Some(a);
                    action.set = true;
                    i += 1;
                } else if let Some(l) = cx.word(rest.get(i)) {
                    label = Some(l.to_owned());
                    i += 1;
                    if kind(i) == Some(TokKind::Punct(Punct::Comma)) {
                        i += 1;
                        let Some(a) = num(i) else {
                            cx.report(DiagId::parse_pragma_pack_malformed, at(i));
                            return None;
                        };
                        align = Some(a);
                        action.set = true;
                        i += 1;
                    }
                } else {
                    cx.report(DiagId::parse_pragma_pack_malformed, at(i));
                    return None;
                }
            }
        }
    }
    if kind(i) != Some(TokKind::Punct(Punct::RParen)) {
        cx.report_what(DiagId::parse_pragma_expected_rparen, WHAT, at(i));
        return None;
    }
    if rest.len() > i + 1 {
        cx.report_what(DiagId::parse_pragma_extra_tokens, WHAT, at(i + 1));
        return None;
    }
    Some(Event::PragmaPack { loc, action, label, align })
}

/// `#pragma options align=k` (`options`) and `#pragma align=k` (clang's
/// `ParseAlignPragma`); `loc` is the `options` / `align` token.
fn options_align(
    cx: &PragmaCx<'_, '_>,
    loc: Loc,
    rest: &[Token],
    end: Loc,
    options: bool,
) -> Option<Event> {
    use kiln_sema::pragma_pack::OptionsAlign;
    let name = if options { "options" } else { "align" };
    let shown = if options { "options align" } else { "align" };
    let at = |i: usize| rest.get(i).map_or(end, |t| t.span.lo);
    let mut i = 0;
    if options {
        if cx.word(rest.first()) != Some("align") {
            cx.report(DiagId::parse_pragma_options_expected_align, at(0));
            return None;
        }
        i = 1;
    }
    if rest.get(i).is_none_or(|t| t.kind != TokKind::Punct(Punct::Equal)) {
        cx.report_what(DiagId::parse_pragma_align_expected_equal, shown, at(i));
        return None;
    }
    i += 1;
    let Some(word) = cx.word(rest.get(i)) else {
        cx.report_what(DiagId::parse_pragma_expected_identifier, name, at(i));
        return None;
    };
    let kind = match word {
        "native" => OptionsAlign::Native,
        "natural" => OptionsAlign::Natural,
        "packed" => OptionsAlign::Packed,
        "power" => OptionsAlign::Power,
        "mac68k" => OptionsAlign::Mac68k,
        "reset" => OptionsAlign::Reset,
        _ => {
            cx.report_what(DiagId::parse_pragma_align_invalid_option, shown, at(i));
            return None;
        }
    };
    if rest.len() > i + 1 {
        cx.report_what(DiagId::parse_pragma_extra_tokens, name, at(i + 1));
        return None;
    }
    Some(Event::PragmaOptionsAlign { loc, kind })
}

/// `#pragma clang section kind="name" ...` (clang
/// `PragmaClangSectionHandler`): any number of `kind = string-literal`
/// with `kind` one of `bss`, `data`, `rodata`, `text`, `relro`; the
/// string is ordinary, adjacent ones concatenated. The entries before an
/// error take effect; the error ends the pragma.
fn clang_section(cx: &PragmaCx<'_, '_>, rest: &[Token], end: Loc) -> Option<Event> {
    use kiln_sema::section::ClangSectionKind;
    let at = |i: usize| rest.get(i).map_or(end, |t| t.span.lo);
    let mut entries = Vec::new();
    let mut i = 0;
    while i < rest.len() {
        let Some(kind) = cx.word(rest.get(i)).and_then(ClangSectionKind::from_name) else {
            cx.report_what(
                DiagId::parse_pragma_clang_section_expected_kind,
                "clang section",
                at(i),
            );
            break;
        };
        let kind_loc = at(i);
        i += 1;
        if rest.get(i).is_none_or(|t| t.kind != TokKind::Punct(Punct::Equal)) {
            cx.report_what(DiagId::parse_pragma_clang_section_expected_equal, kind.name(), at(i));
            break;
        }
        i += 1;
        // clang `Preprocessor::LexStringLiteral`: ordinary string
        // literals only.
        let ordinary = |t: Option<&Token>| {
            matches!(t.map(|t| t.kind), Some(TokKind::StringLit(kiln_lex::Encoding::Ordinary)))
        };
        if !ordinary(rest.get(i)) {
            cx.report_what(DiagId::parse_expected_string_literal_in, "pragma clang section", at(i));
            break;
        }
        let opts = kiln_lex::literal::LiteralOptions::new(
            cx.lex_opts.std,
            kiln_lex::literal::EncodingParams::default(),
        );
        let mut name = Vec::new();
        let mut bad = false;
        while ordinary(rest.get(i)) {
            let t = &rest[i];
            let sp = kiln_lex::spelling(cx.sm, t, cx.lex_opts);
            let lit = kiln_lex::literal::decode_string(&sp, opts);
            for d in kiln_pp::literal_diags(cx.sm, t, &sp, &lit.diags, None, cx.lex_opts) {
                d.emit(cx.diags);
            }
            if lit.ud_suffix.is_some() {
                cx.report(DiagId::pp_string_udl, t.span.lo);
            }
            bad |= lit.had_error;
            if let kiln_lex::literal::CodeUnits::U8(u) = &lit.units {
                name.extend_from_slice(u);
            }
            i += 1;
        }
        if bad {
            break;
        }
        entries.push((kind, kind_loc, name.into_boxed_slice()));
    }
    (!entries.is_empty()).then_some(Event::PragmaClangSection(entries))
}

/// `#pragma clang optimize off` / `on` (clang's `PragmaOptimizeHandler`,
/// WP-4111); `loc` is the `optimize` token.
fn clang_optimize(cx: &PragmaCx<'_, '_>, loc: Loc, rest: &[Token], end: Loc) -> Option<Event> {
    let Some(first) = rest.first() else {
        cx.report(DiagId::parse_pragma_optimize_missing_arg, end);
        return None;
    };
    let off = match cx.word(Some(first)) {
        Some("off") => true,
        Some("on") => false,
        _ => {
            let sp = kiln_lex::spelling(cx.sm, first, cx.lex_opts);
            cx.report_what(DiagId::parse_pragma_optimize_invalid_arg, &sp, first.span.lo);
            return None;
        }
    };
    if let Some(extra) = rest.get(1) {
        let sp = kiln_lex::spelling(cx.sm, extra, cx.lex_opts);
        cx.report_what(DiagId::parse_pragma_optimize_extra_arg, &sp, extra.span.lo);
        return None;
    }
    Some(Event::PragmaClangOptimize { loc, off })
}

/// `#pragma comment(kind [, "arg"])` on ELF (clang's `PragmaCommentHandler`,
/// WP-4111); `loc` is the `comment` token.
fn comment(cx: &PragmaCx<'_, '_>, loc: Loc, rest: &[Token], end: Loc) -> Option<Event> {
    let at = |i: usize| rest.get(i).map_or(end, |t| t.span.lo);
    if rest.first().is_none_or(|t| t.kind != TokKind::Punct(Punct::LParen)) {
        cx.report(DiagId::parse_pragma_comment_malformed, loc);
        return None;
    }
    let Some(kind) = cx.word(rest.get(1)) else {
        cx.report(DiagId::parse_pragma_comment_malformed, loc);
        return None;
    };
    let kind_loc = rest[1].span.lo;
    match kind {
        "lib" => {}
        "linker" | "compiler" | "user" | "exestr" => {
            cx.report_what(DiagId::parse_pragma_comment_ignored, kind, kind_loc);
            return None;
        }
        _ => {
            cx.report(DiagId::parse_pragma_comment_unknown_kind, kind_loc);
            return None;
        }
    }
    let mut i = 2;
    let mut arg = Vec::new();
    if rest.get(i).is_some_and(|t| t.kind == TokKind::Punct(Punct::Comma)) {
        i += 1;
        let ordinary = |t: Option<&Token>| {
            matches!(
                t.map(|t| t.kind),
                Some(
                    TokKind::StringLit(kiln_lex::Encoding::Ordinary)
                        | TokKind::RawStringLit(kiln_lex::Encoding::Ordinary)
                )
            )
        };
        if !ordinary(rest.get(i)) {
            cx.report_what(DiagId::parse_expected_string_literal_in, "pragma comment", at(i));
            return None;
        }
        let opts = kiln_lex::literal::LiteralOptions::new(
            cx.lex_opts.std,
            kiln_lex::literal::EncodingParams::default(),
        );
        let mut bad = false;
        while ordinary(rest.get(i)) {
            let t = &rest[i];
            let sp = kiln_lex::spelling(cx.sm, t, cx.lex_opts);
            let lit = kiln_lex::literal::decode_string(&sp, opts);
            for d in kiln_pp::literal_diags(cx.sm, t, &sp, &lit.diags, None, cx.lex_opts) {
                d.emit(cx.diags);
            }
            if lit.ud_suffix.is_some() {
                cx.report(DiagId::pp_string_udl, t.span.lo);
            }
            bad |= lit.had_error;
            if let kiln_lex::literal::CodeUnits::U8(u) = &lit.units {
                arg.extend_from_slice(u);
            }
            i += 1;
        }
        if bad {
            return None;
        }
    }
    if rest.get(i).is_none_or(|t| t.kind != TokKind::Punct(Punct::RParen)) {
        cx.report(DiagId::parse_pragma_comment_malformed, at(i));
        return None;
    }
    i += 1;
    if rest.len() > i {
        cx.report(DiagId::parse_pragma_comment_malformed, at(i));
        return None;
    }
    Some(Event::PragmaCommentLib(arg.into_boxed_slice()))
}

/// `#pragma unused(id1, id2, ...)` (clang's `PragmaUnusedHandler`, WP-4111,
/// WP-4162); `loc` is the `unused` token.
fn unused(_cx: &PragmaCx<'_, '_>, loc: Loc, rest: &[Token], end: Loc) -> Option<Event> {
    let at = |i: usize| rest.get(i).map_or(end, |t| t.span.lo);
    let diag = |id: DiagId, dloc: Loc, what: Option<&'static str>| {
        Some(Event::PragmaUnusedDiag { before: Loc::INVALID, id, loc: dloc, what })
    };
    if rest.first().is_none_or(|t| t.kind != TokKind::Punct(Punct::LParen)) {
        return diag(DiagId::parse_pragma_expected_lparen, at(0), Some("unused"));
    }
    let mut idents = Vec::new();
    let mut i = 1;
    loop {
        let Some(TokKind::Identifier(sym)) = rest.get(i).map(|t| t.kind) else {
            return diag(DiagId::parse_pragma_unused_expected_var, at(i), None);
        };
        idents.push((sym, rest[i].span.lo));
        i += 1;
        match rest.get(i).map(|t| t.kind) {
            Some(TokKind::Punct(Punct::Comma)) => i += 1,
            Some(TokKind::Punct(Punct::RParen)) => {
                i += 1;
                break;
            }
            _ => {
                return diag(DiagId::parse_pragma_unused_expected_punc, at(i), None);
            }
        }
    }
    if rest.len() > i {
        return diag(DiagId::parse_pragma_extra_tokens, at(i), Some("unused"));
    }
    Some(Event::PragmaUnused { before: Loc::INVALID, loc, idents })
}

/// `#pragma weak name` and `#pragma weak name = target` (clang's
/// `PragmaWeakHandler`); `loc` is the `weak` token. A missing
/// identifier, or tokens after the pragma, are ignored with a warning.
fn weak(cx: &PragmaCx<'_, '_>, _loc: Loc, rest: &[Token], end: Loc) -> Option<Event> {
    let at = |i: usize| rest.get(i).map_or(end, |t| t.span.lo);
    let ident = |i: usize| match rest.get(i).map(|t| t.kind) {
        Some(TokKind::Identifier(s)) => Some((s, at(i))),
        _ => None,
    };
    let Some((name, name_loc)) = ident(0) else {
        cx.report_what(DiagId::parse_pragma_expected_identifier, "weak", at(0));
        return None;
    };
    let mut next = 1;
    let mut target = None;
    if rest.get(1).is_some_and(|t| t.kind == TokKind::Punct(Punct::Equal)) {
        let Some(t) = ident(2) else {
            cx.report_what(DiagId::parse_pragma_expected_identifier, "weak", at(2));
            return None;
        };
        target = Some(t);
        next = 3;
    }
    if rest.len() > next {
        cx.report_what(DiagId::parse_pragma_extra_tokens, "weak", at(next));
        return None;
    }
    Some(Event::PragmaWeak { name, loc: name_loc, target })
}

/// `#pragma redefine_extname old new` (clang's
/// `PragmaRedefineExtnameHandler`): a missing identifier, or tokens
/// after the pragma, are ignored with a warning.
fn redefine_extname(cx: &PragmaCx<'_, '_>, rest: &[Token], end: Loc) -> Option<Event> {
    const WHAT: &str = "redefine_extname";
    let at = |i: usize| rest.get(i).map_or(end, |t| t.span.lo);
    let ident = |i: usize| {
        if let Some(TokKind::Identifier(s)) = rest.get(i).map(|t| t.kind) {
            Some((s, at(i)))
        } else {
            cx.report_what(DiagId::parse_pragma_expected_identifier, WHAT, at(i));
            None
        }
    };
    let old = ident(0)?;
    let new = ident(1)?;
    if rest.len() > 2 {
        cx.report_what(DiagId::parse_pragma_extra_tokens, WHAT, at(2));
        return None;
    }
    Some(Event::RedefineExtname { old, new })
}

/// `#pragma ms_struct on|off|reset` (clang's `PragmaMSStructHandler`):
/// anything else, or tokens after it, are ignored with a warning.
fn ms_struct(cx: &PragmaCx<'_, '_>, loc: Loc, rest: &[Token], end: Loc) -> Option<Event> {
    let at = |i: usize| rest.get(i).map_or(end, |t| t.span.lo);
    let on = match cx.word(rest.first()) {
        Some("on") => true,
        Some("off" | "reset") => false,
        _ => {
            cx.report(DiagId::parse_pragma_ms_struct_malformed, at(0));
            return None;
        }
    };
    if rest.len() > 1 {
        cx.report_what(DiagId::parse_pragma_extra_tokens, "ms_struct", at(1));
        return None;
    }
    Some(Event::PragmaMsStruct { loc, on })
}

/// `#pragma GCC visibility push(v)` / `pop` (clang's
/// `PragmaGCCVisibilityHandler`); `loc` is the `visibility` token.
fn visibility(cx: &PragmaCx<'_, '_>, loc: Loc, rest: &[Token], end: Loc) -> Option<Event> {
    const WHAT: &str = "visibility";
    let at = |i: usize| rest.get(i).map_or(end, |t| t.span.lo);
    let is = |i: usize, p: Punct| rest.get(i).is_some_and(|t| t.kind == TokKind::Punct(p));
    let (push, after) = match cx.word(rest.first()) {
        Some("push") => {
            if !is(1, Punct::LParen) {
                cx.report_what(DiagId::parse_pragma_expected_lparen, WHAT, at(1));
                return None;
            }
            let Some(v) = cx.word(rest.get(2)) else {
                cx.report_what(DiagId::parse_pragma_expected_identifier, WHAT, at(2));
                return None;
            };
            if !is(3, Punct::RParen) {
                cx.report_what(DiagId::parse_pragma_expected_rparen, WHAT, at(3));
                return None;
            }
            (Some(v.to_owned()), 4)
        }
        Some("pop") => (None, 1),
        _ => {
            cx.report_what(DiagId::parse_pragma_expected_identifier, WHAT, at(0));
            return None;
        }
    };
    if let Some(extra) = rest.get(after) {
        cx.report_what(DiagId::parse_pragma_extra_tokens, WHAT, extra.span.lo);
        return None;
    }
    Some(Event::Visibility { loc, push })
}

/// The `#pragma clang loop` options (clang's `PragmaLoopHintHandler`).
const LOOP_OPTIONS: &[&str] = &[
    "vectorize",
    "interleave",
    "unroll",
    "distribute",
    "vectorize_predicate",
    "vectorize_width",
    "interleave_count",
    "unroll_count",
    "pipeline",
    "pipeline_initiation_interval",
];

/// A loop hint's value (clang's `ParseLoopHintValue`): the tokens up to
/// the end of the pragma or, `in_parens`, the matching `)`. Returns the
/// value, where it ends (clang's `eof` terminator), and the number of
/// tokens read; `None` after reporting a missing `)`.
fn hint_value(
    cx: &PragmaCx<'_, '_>,
    toks: &[Token],
    in_parens: bool,
    end: Loc,
) -> Option<(Vec<Token>, Loc, usize)> {
    let mut open = usize::from(in_parens);
    let mut i = 0;
    while let Some(t) = toks.get(i) {
        match t.kind {
            TokKind::Punct(Punct::LParen) => open += 1,
            TokKind::Punct(Punct::RParen) => {
                open = open.saturating_sub(1);
                if open == 0 && in_parens {
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let value = toks[..i].to_vec();
    if in_parens {
        if i == toks.len() {
            cx.report_what(DiagId::parse_expected, "')'", end);
            return None;
        }
        i += 1;
    }
    let value_end = toks.get(i).map_or(end, |t| t.span.lo);
    Some((value, value_end, i))
}

/// `#pragma unroll [N | (N)]`, `nounroll`, `unroll_and_jam [N | (N)]`,
/// `nounroll_and_jam`, `GCC unroll` / `GCC nounroll` (clang's
/// `PragmaUnrollHintHandler`); `loc` is the pragma-name token.
fn unroll_hint(
    cx: &PragmaCx<'_, '_>,
    name: &'static str,
    start: Loc,
    loc: Loc,
    rest: &[Token],
    end: Loc,
) -> Option<Event> {
    let (value, value_end) = if let Some(first) = rest.first() {
        if name.starts_with("no") {
            cx.report_what(DiagId::parse_pragma_extra_tokens, name, first.span.lo);
            return None;
        }
        let parens = first.kind == TokKind::Punct(Punct::LParen);
        let toks = if parens { &rest[1..] } else { rest };
        let (value, value_end, n) = hint_value(cx, toks, parens, end)?;
        if let Some(extra) = toks.get(n) {
            cx.report_what(DiagId::parse_pragma_extra_tokens, "unroll", extra.span.lo);
            return None;
        }
        (Some(value), value_end)
    } else {
        (None, end)
    };
    let hint = LoopHintInfo { start, name, name_loc: loc, option: None, value, value_end };
    Some(Event::LoopHints { before: Loc::INVALID, hints: vec![hint] })
}

/// `#pragma clang loop option(value) ...` (clang's
/// `PragmaLoopHintHandler`); `loc` is the `loop` token. Any error drops
/// the whole pragma.
fn clang_loop(
    cx: &PragmaCx<'_, '_>,
    start: Loc,
    loc: Loc,
    rest: &[Token],
    end: Loc,
) -> Option<Event> {
    let at = |i: usize| rest.get(i).map_or(end, |t| t.span.lo);
    if cx.word(rest.first()).is_none() {
        Diag::new(DiagId::parse_pragma_loop_invalid_option, Span::empty(at(0)))
            .arg("1")
            .arg("")
            .emit(cx.diags);
        return None;
    }
    let mut hints = Vec::new();
    let mut i = 0;
    while let Some(word) = cx.word(rest.get(i)) {
        let Some(&option) = LOOP_OPTIONS.iter().find(|o| **o == word) else {
            Diag::new(DiagId::parse_pragma_loop_invalid_option, Span::empty(at(i)))
                .arg("0")
                .arg(format!(" '{word}'"))
                .emit(cx.diags);
            return None;
        };
        let option_loc = at(i);
        i += 1;
        if rest.get(i).is_none_or(|t| t.kind != TokKind::Punct(Punct::LParen)) {
            cx.report_what(DiagId::parse_expected, "'('", at(i));
            return None;
        }
        i += 1;
        let (value, value_end, n) = hint_value(cx, &rest[i..], true, end)?;
        i += n;
        hints.push(LoopHintInfo {
            start,
            name: "loop",
            name_loc: loc,
            option: Some((option, option_loc)),
            value: Some(value),
            value_end,
        });
    }
    if i < rest.len() {
        cx.report_what(DiagId::parse_pragma_extra_tokens, "clang loop", at(i));
        return None;
    }
    Some(Event::LoopHints { before: Loc::INVALID, hints })
}

/// `#pragma clang max_tokens_here N` / `#pragma clang max_tokens_total N`
/// (clang's `PragmaMaxTokensHereHandler` / `PragmaMaxTokensTotalHandler`).
fn clang_max_tokens(cx: &PragmaCx<'_, '_>, name: &str, rest: &[Token], end: Loc) -> Option<Event> {
    let Some(first) = rest.first() else {
        cx.report_what(DiagId::parse_pragma_max_tokens_missing_arg, name, end);
        return None;
    };
    let valid = if first.kind == TokKind::PpNumber {
        let sp = kiln_lex::spelling(cx.sm, first, cx.lex_opts);
        let n = kiln_lex::literal::classify_number_in(&sp, cx.lex_opts.std, cx.lex_opts.c);
        for d in kiln_pp::literal_diags(cx.sm, first, &sp, &n.diags, None, cx.lex_opts) {
            d.emit(cx.diags);
        }
        !n.has_error
            && matches!(
                n.class,
                kiln_lex::literal::NumberClass::Integer(i)
                    if i.ud_suffix.is_none()
                        && i.value().and_then(|v| u64::try_from(v).ok()).is_some()
            )
    } else {
        false
    };
    if !valid {
        cx.report_what(DiagId::parse_pragma_max_tokens_expected_int, name, first.span.lo);
        return None;
    }
    if let Some(extra) = rest.get(1) {
        cx.report_what(DiagId::parse_pragma_extra_tokens, &format!("clang {name}"), extra.span.lo);
    }
    None
}

/// Low 64 bits of an overflowing integer literal, matching clang's
/// `NumericLiteralParser::GetIntegerValue` wrap-on-overflow behavior.
fn wrapping_u64(l: &kiln_lex::literal::IntegerLiteral<'_>) -> u64 {
    let base = match l.radix {
        kiln_lex::literal::Radix::Binary => 2u64,
        kiln_lex::literal::Radix::Octal => 8,
        kiln_lex::literal::Radix::Decimal => 10,
        kiln_lex::literal::Radix::Hex => 16,
    };
    let mut acc = 0u64;
    for b in l.digits.bytes() {
        let d = match b {
            b'0'..=b'9' => u64::from(b - b'0'),
            b'a'..=b'f' => u64::from(b - b'a' + 10),
            b'A'..=b'F' => u64::from(b - b'A' + 10),
            _ => continue,
        };
        acc = acc.wrapping_mul(base).wrapping_add(d);
    }
    acc
}

impl Parser<'_, '_> {
    /// Parses the numeric alignment token of `#pragma pack(...)` (clang's
    /// `Parser::HandlePragmaPack` calling `Actions.ActOnNumericConstant`):
    /// diagnoses malformed literals, UDLs, and 64-bit overflows before handing
    /// the argument to [`kiln_sema::Sema::act_on_pragma_pack`].
    fn eval_pack_align(&mut self, t: Token) -> Option<kiln_sema::pragma_pack::PackAlignArg> {
        use kiln_lex::literal::{NumberClass, classify_number_in};
        use kiln_sema::pragma_pack::PackAlignArg;
        let sp = self.spelling_of(&t);
        let n = classify_number_in(&sp, self.std, self.lex_opts.c);
        self.literal_diags(&t, &sp, &n.diags, None);
        if n.has_error {
            return None;
        }
        match &n.class {
            NumberClass::Integer(l) => {
                if let Some(r) = self.ud_suffix_span(&t, &sp, l.ud_suffix) {
                    self.emit(self.s.diag(DiagId::parse_numeric_udl, r.lo));
                    return None;
                }
                match kiln_sema::literal::classify_integer_literal(&self.s, l) {
                    Ok(typed) => {
                        if let Some(w) = &typed.warning {
                            let d = w.diag(&self.s, t.span.lo);
                            self.emit(d);
                        }
                        Some(PackAlignArg::Int(u64::try_from(typed.value).ok()))
                    }
                    Err(err) => {
                        let d = err.diag(&self.s, t.span.lo);
                        self.emit(d);
                        Some(PackAlignArg::Int(Some(wrapping_u64(l))))
                    }
                }
            }
            NumberClass::Floating(l) => {
                if let Some(r) = self.ud_suffix_span(&t, &sp, l.ud_suffix) {
                    self.emit(self.s.diag(DiagId::parse_numeric_udl, r.lo));
                    return None;
                }
                Some(PackAlignArg::NotInteger)
            }
            NumberClass::Invalid => None,
        }
    }

    /// Acts on a preprocessor event (clang's annotation-token handlers).
    #[allow(clippy::too_many_lines, reason = "exhaustive Event variant dispatch")]
    pub(crate) fn on_event(&mut self, e: Event) {
        // Module events (and anything queued behind them) wait for the next
        // namespace-scope declaration (spec/modules.md §4).
        let module_event = matches!(
            e,
            Event::ModuleDirective(_) | Event::UnitBegin { .. } | Event::UnitEnd { .. }
        );
        if module_event || self.module_pending() {
            self.module_event(e);
            return;
        }
        let exact_class = classify_event_for_exact_path(&e);
        let epoch_before = self.s.ambient_epoch();
        match e {
            Event::ModuleDirective(_) | Event::UnitBegin { .. } | Event::UnitEnd { .. } => {}
            Event::PragmaPack { loc, action, label, align } => {
                let align = match align {
                    Some(t) => {
                        let Some(a) = self.eval_pack_align(t) else { return };
                        Some(a)
                    }
                    None => None,
                };
                self.s.act_on_pragma_pack(loc, action, label.as_deref(), align);
            }
            Event::PragmaOptionsAlign { loc, kind } => {
                self.s.act_on_pragma_options_align(kind, loc);
            }
            Event::PragmaMsStruct { loc: _, on } => {
                self.s.act_on_pragma_ms_struct(on);
            }
            Event::LoopHints { before, hints } => {
                // Applied when the statement at `before` is parsed (`INERT`).
                if let Some((_, v)) = self.loop_hints.iter_mut().find(|(l, _)| *l == before) {
                    v.extend(hints);
                } else {
                    self.loop_hints.push((before, hints));
                }
            }
            // `STATE`: applied through `Sema::ambient_mut` at `FpAt::File`.
            Event::FpPragma { before, pragma } => self.queue_fp_pragma(before, pragma),
            Event::PragmaClangSection(entries) => {
                for (kind, loc, name) in entries {
                    self.s.act_on_pragma_clang_section(kind, loc, &name);
                }
            }
            Event::PragmaClangOptimize { loc, off } => {
                self.s.act_on_pragma_optimize(loc, off);
            }
            Event::PragmaCommentLib(lib) => {
                self.s.act_on_pragma_comment_lib(&lib);
            }
            Event::PragmaUnused { before, loc, idents } => {
                if before == Loc::INVALID {
                    self.apply_pragma_unused(loc, &idents);
                } else {
                    self.unused_pragmas.push(crate::parser::UnusedPragma::Apply {
                        before,
                        loc,
                        idents,
                    });
                }
            }
            Event::PragmaUnusedDiag { before, id, loc, what } => {
                if before != Loc::INVALID
                    && self.unused_pragmas.iter().any(|p| p.before() == before)
                {
                    self.unused_pragmas.push(crate::parser::UnusedPragma::Diag {
                        before,
                        id,
                        loc,
                        what,
                    });
                } else {
                    self.emit_unused_syntax_diag(id, loc, what);
                }
            }
            // clang's `ActOnPragmaVisibility`; sema applies the pushed
            // visibility to the declarations that follow.
            Event::Visibility { loc, push: Some(v) } => {
                if VISIBILITIES.contains(&v.as_str()) {
                    self.s.act_on_pragma_visibility(Some(&v), loc);
                } else {
                    let d = self.s.diag(DiagId::sema_unknown_visibility, loc).arg(v);
                    self.emit(d);
                }
            }
            Event::Visibility { loc, push: None } => {
                self.s.act_on_pragma_visibility(None, loc);
            }
            Event::EndPchPrefix => self.s.clear_pragma_visibility(),
            Event::PragmaWeak { name, loc, target: None } => {
                self.s.act_on_pragma_weak(name, loc);
                self.record_ordered_pragma(loc, kiln_sema::OrderedPragmaKind::Weak, &[name]);
            }
            Event::PragmaWeak { name, loc, target: Some(t) } => {
                self.s.act_on_pragma_weak_alias((name, loc), t);
                self.record_ordered_pragma(loc, kiln_sema::OrderedPragmaKind::Weak, &[name, t.0]);
            }
            Event::RedefineExtname { old, new } => {
                self.s.act_on_pragma_redefine_extname(old, new);
                self.record_ordered_pragma(
                    old.1,
                    kiln_sema::OrderedPragmaKind::RedefineExtname,
                    &[old.0, new.0],
                );
            }
            Event::PragmaAttribute(p) => {
                self.act_on_attr_pragma(p);
            }
        }
        if exact_class == Some(PragmaExactClass::Inert) {
            debug_assert_eq!(
                self.s.ambient_epoch(),
                epoch_before,
                "an INERT event must not move the ambient epoch"
            );
        }
    }

    fn emit_unused_syntax_diag(&mut self, id: DiagId, loc: Loc, what: Option<&'static str>) {
        let mut d = self.s.diag(id, loc);
        if let Some(w) = what {
            d = d.arg(w);
        }
        self.emit(d);
    }

    /// Drains all queued `#pragma unused(...)` entries preceding the current
    /// token, preserving their source order.
    fn drain_unused_pragmas_here(&mut self) -> Vec<crate::parser::UnusedPragma> {
        if self.unused_pragmas.is_empty() {
            return Vec::new();
        }
        let here = self.loc();
        if !self.unused_pragmas.iter().any(|p| p.before() == here) {
            return Vec::new();
        }
        let mut taken = Vec::new();
        let mut rest = Vec::new();
        for p in std::mem::take(&mut self.unused_pragmas) {
            if p.before() == here {
                taken.push(p);
            } else {
                rest.push(p);
            }
        }
        self.unused_pragmas = rest;
        taken
    }

    /// Applies a `#pragma unused(...)` at the current scope, recording it as an
    /// `ORDERED` pragma whenever any target does not resolve to a parameter or
    /// non-`extern` function-local declaration (including all namespace-scope
    /// pragmas and in-function / inline-member-body / lambda-initializer
    /// pragmas referencing namespace-scope, block-scope `extern`, or undeclared
    /// names; WP-4259). In-function pragmas whose targets all resolve to
    /// parameters or non-`extern` function-local declarations are not recorded
    /// so they do not refuse unrelated namespace-scope moves.
    fn apply_pragma_unused(&mut self, loc: Loc, idents: &[(Symbol, Loc)]) {
        let non_local = self.s.act_on_pragma_unused(loc, idents);
        if !non_local.is_empty() {
            self.record_ordered_pragma(loc, kiln_sema::OrderedPragmaKind::Unused, &non_local);
        }
    }

    /// Applies any queued `#pragma unused(...)` pragmas preceding the current
    /// token at a valid translation-unit or compound-statement position
    /// (WP-4111, WP-4162).
    pub(crate) fn take_unused_pragmas(&mut self) {
        for p in self.drain_unused_pragmas_here() {
            match p {
                crate::parser::UnusedPragma::Apply { loc, idents, .. } => {
                    self.apply_pragma_unused(loc, &idents);
                }
                crate::parser::UnusedPragma::Diag { id, loc, what, .. } => {
                    self.emit_unused_syntax_diag(id, loc, what);
                }
            }
        }
    }

    /// Rejects any queued `#pragma unused(...)` pragmas preceding the current
    /// token inside a `struct` / `class` / `union` body (matching Clang's
    /// `this pragma cannot appear in <tag> declaration`, WP-4162). Returns
    /// `true` if at least one pragma was rejected.
    pub(crate) fn reject_unused_pragmas_in_class(&mut self) -> bool {
        let taken = self.drain_unused_pragmas_here();
        if taken.is_empty() {
            return false;
        }
        let tag = self.class_key_name();
        let mut rejected = false;
        for p in taken {
            match p {
                crate::parser::UnusedPragma::Apply { loc, .. } => {
                    let d = self.s.diag(DiagId::parse_pragma_misplaced_in_decl, loc).arg(tag);
                    self.emit(d);
                    rejected = true;
                }
                crate::parser::UnusedPragma::Diag { id, loc, what, .. } => {
                    self.emit_unused_syntax_diag(id, loc, what);
                }
            }
        }
        rejected
    }

    /// Rejects any queued `#pragma unused(...)` pragmas preceding the current
    /// token in a non-TU declaration context (namespace, linkage specification,
    /// export declaration, or after `__extension__`) with `expected
    /// unqualified-id` (WP-4162). Returns `true` if at least one pragma was
    /// rejected.
    pub(crate) fn reject_unused_pragmas_unqualified_id(&mut self) -> bool {
        let taken = self.drain_unused_pragmas_here();
        if taken.is_empty() {
            return false;
        }
        let mut rejected = false;
        for p in taken {
            match p {
                crate::parser::UnusedPragma::Apply { loc, .. } => {
                    let d = self.s.diag(DiagId::parse_expected_unqualified_id, loc);
                    self.emit(d);
                    rejected = true;
                }
                crate::parser::UnusedPragma::Diag { id, loc, what, .. } => {
                    self.emit_unused_syntax_diag(id, loc, what);
                }
            }
        }
        rejected
    }

    /// Rejects any queued `#pragma unused(...)` pragmas preceding the current
    /// token where `what` was expected (e.g. `"expression"` in a non-compound
    /// sub-statement or `"identifier"` in an enum body; WP-4162). Returns
    /// `true` if at least one pragma was rejected.
    pub(crate) fn reject_unused_pragmas_expected(&mut self, what: &'static str) -> bool {
        let taken = self.drain_unused_pragmas_here();
        if taken.is_empty() {
            return false;
        }
        let mut rejected = false;
        for p in taken {
            match p {
                crate::parser::UnusedPragma::Apply { loc, .. } => {
                    let d = self.s.diag(DiagId::parse_expected, loc).arg(what);
                    self.emit(d);
                    rejected = true;
                }
                crate::parser::UnusedPragma::Diag { id, loc, what, .. } => {
                    self.emit_unused_syntax_diag(id, loc, what);
                }
            }
        }
        rejected
    }

    /// Rejects any remaining queued `#pragma unused(...)` pragmas that were
    /// never consumed at a valid TU-scope or compound-statement position (e.g.
    /// inside an expression, initializer list, or parameter list; WP-4162).
    /// Callers at EOF must run [`Self::take_unused_pragmas`] first so valid
    /// top-level EOF pragmas are applied rather than rejected.
    pub(crate) fn flush_unused_pragmas(&mut self) {
        for p in std::mem::take(&mut self.unused_pragmas) {
            match p {
                crate::parser::UnusedPragma::Apply { loc, .. } => {
                    let d = self.s.diag(DiagId::parse_expected, loc).arg("expression");
                    self.emit(d);
                }
                crate::parser::UnusedPragma::Diag { id, loc, what, .. } => {
                    self.emit_unused_syntax_diag(id, loc, what);
                }
            }
        }
    }
}
