//! General non-name-forming object-like attribute annotations (WP-5324).
//!
//! Supplies the allowlisted attribute replacement grammar, skipped-text
//! enclosing-parenthesis validation (Rule S), directive checks, and
//! conditional-mention checks plugged into [`super::export_annotation`]'s
//! shared translation-unit proof engine.

use std::collections::BTreeSet;

use kiln_lex::{Interner, Punct, Symbol, TokKind, Token};
use kiln_pp::{CondKind, DefSource, PpRecord};
use kiln_source::SourceManager;
use kiln_source::fx::FxHashSet;

use super::compiler_call::may_spell;
use super::numeric_fallback::{live_macro_state_changes, range_tokens};
use super::{CanonTok, NeutralityIndex};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Annotation {
    Empty,
    Visibility,
    Dll,
    Attribute,
    Declspec,
}

/// Immediately preceding token of an enclosing raw `(` group while scanning
/// skipped text for general attribute uses.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ParenHead {
    None,
    Ident(Symbol),
    Unknown,
}

fn strip_gnu_underscores(s: &str) -> &str {
    s.strip_prefix("__").and_then(|rest| rest.strip_suffix("__")).unwrap_or(s)
}

fn is_safe_gnu_attr_name(s: &str) -> bool {
    matches!(
        strip_gnu_underscores(s),
        "noinline"
            | "noreturn"
            | "malloc"
            | "pure"
            | "const"
            | "cold"
            | "hot"
            | "used"
            | "unused"
            | "minsize"
            | "nodebug"
            | "returns_nonnull"
            | "always_inline"
            | "flatten"
            | "deprecated"
            | "nothrow"
            | "warn_unused_result"
            | "optnone"
    )
}

fn is_safe_declspec_name(s: &str) -> bool {
    matches!(
        s,
        "noinline"
            | "noreturn"
            | "restrict"
            | "noalias"
            | "nothrow"
            | "novtable"
            | "empty_bases"
            | "selectany"
            | "deprecated"
    )
}

pub(super) fn annotation(syms: &Interner, body: &[CanonTok]) -> Option<Annotation> {
    use CanonTok::{Ident, Other, Punct as P};
    use Punct::{ColonColon as CC, LParen as L, LSquare as LS, RParen as R, RSquare as RS};
    match body {
        [] => Some(Annotation::Empty),
        [Ident(head), P(L), Ident(arg), P(R)] if syms.as_str(*head) == "__declspec" => {
            let arg = syms.as_str(*arg);
            if matches!(arg, "dllimport" | "dllexport") {
                Some(Annotation::Dll)
            } else if is_safe_declspec_name(arg) {
                Some(Annotation::Declspec)
            } else {
                None
            }
        }
        [Ident(head), P(L), P(L), Ident(attr), P(R), P(R)]
            if syms.as_str(*head) == "__attribute__"
                && is_safe_gnu_attr_name(syms.as_str(*attr)) =>
        {
            Some(Annotation::Attribute)
        }
        [Ident(head), P(L), P(L), Ident(attr), P(L), Other(value), P(R), P(R), P(R)]
            if syms.as_str(*head) == "__attribute__" =>
        {
            let attr = syms.as_str(*attr);
            if attr == "visibility" && value == "\"default\"" {
                Some(Annotation::Visibility)
            } else if strip_gnu_underscores(attr) == "visibility"
                && matches!(value.as_str(), "\"default\"" | "\"hidden\"")
            {
                Some(Annotation::Attribute)
            } else {
                None
            }
        }
        [P(LS), P(LS), Ident(attr), P(RS), P(RS)]
            if matches!(
                syms.as_str(*attr),
                "noreturn" | "nodiscard" | "maybe_unused" | "deprecated"
            ) =>
        {
            Some(Annotation::Attribute)
        }
        [P(LS), P(LS), Ident(ns), P(CC), Ident(attr), P(RS), P(RS)]
            if syms.as_str(*ns) == "gnu" && is_safe_gnu_attr_name(syms.as_str(*attr)) =>
        {
            Some(Annotation::Attribute)
        }
        [P(LS), P(LS), Ident(ns), P(CC), Ident(attr), P(L), Other(value), P(R), P(RS), P(RS)]
            if syms.as_str(*ns) == "gnu"
                && strip_gnu_underscores(syms.as_str(*attr)) == "visibility"
                && matches!(value.as_str(), "\"default\"" | "\"hidden\"") =>
        {
            Some(Annotation::Attribute)
        }
        _ => None,
    }
}

pub(super) fn replacement_with_parts(
    sm: &SourceManager,
    syms: &Interner,
    tokens: impl Iterator<Item = Token>,
    parts: &mut BTreeSet<String>,
) -> Option<Annotation> {
    let body = tokens
        .map(|t| match t.kind {
            TokKind::Identifier(sym) => Some(CanonTok::Ident(sym)),
            TokKind::Punct(p) => Some(CanonTok::Punct(p)),
            TokKind::StringLit(_) => Some(CanonTok::Other(sm.span_text(t.span)?.to_owned())),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    let kind = annotation(syms, &body)?;
    for tok in &body {
        if let CanonTok::Ident(sym) = tok {
            parts.insert(syms.as_str(*sym).to_owned());
        }
    }
    Some(kind)
}

pub(super) fn cond_mentions(index: &NeutralityIndex<'_>, pp: &PpRecord, name: &str) -> bool {
    let syms = Interner::new();
    let target = TokKind::Identifier(syms.intern(name));
    pp.conds().iter().any(|row| {
        if matches!(row.kind(), CondKind::Else | CondKind::Endif) {
            return false;
        }
        let Some(text) = index.sm.span_text(row.condition()) else {
            return true;
        };
        if !may_spell(index, text, name) {
            return false;
        }
        let Some(tokens) = range_tokens(index.sm, &syms, index.opts, row.cond, row.end, true)
        else {
            return true;
        };
        tokens.iter().any(|t| t.kind == target)
    })
}

/// Rule S for skipped-text mentions of a general attribute macro or wrapper:
/// refuse iff some enclosing raw parenthesis group, at any depth, is headed by
/// an unknown directive boundary or an identifier that is a macro name (read,
/// skipped, pushed, or state-changed) or open (mentioned in a conditional
/// directive). Parenthesis underflow is already ruled out by `TextShape`, and
/// skipped-header-only macro definitions are already excluded by the skipped-
/// include receipt.
pub(super) fn skipped_parens_ok(
    syms: &Interner,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    paren_heads: &[ParenHead],
) -> bool {
    paren_heads.iter().all(|&head| match head {
        ParenHead::None => true,
        ParenHead::Unknown => false,
        ParenHead::Ident(id) => {
            let name = syms.as_str(id);
            !index.all_macro_names.contains(name)
                && !live_macro_state_changes(index, pp, name)
                && !index.skipped_pragmas().has_named_skipped(name)
                && !pp.skipped_macros().iter().any(|row| row.is_undef() && row.name() == Some(name))
                && !cond_mentions(index, pp, name)
        }
    })
}

fn is_object_like_wrapper(index: &NeutralityIndex<'_>, pp: &PpRecord, wrapper: &str) -> bool {
    if let Some(defs) = index.defs_by_name.get(wrapper)
        && defs.iter().any(|d| d.source != DefSource::File || d.def.is_function_like())
    {
        return false;
    }
    if pp.skipped_macros().iter().any(|row| row.name() == Some(wrapper) && row.is_function_like()) {
        return false;
    }
    true
}

pub(super) fn directive_ok(
    syms: &Interner,
    index: &NeutralityIndex<'_>,
    pp: &PpRecord,
    directive: &[TokKind],
    operand: TokKind,
    wrappers: &FxHashSet<TokKind>,
    skipped: bool,
) -> bool {
    use TokKind::{Identifier as Id, Punct as P};
    let mut parens = Some(0usize);
    for (i, &kind) in directive.iter().enumerate() {
        if kind == operand {
            match directive {
                [Id(d), _]
                    if i == 1
                        && matches!(
                            syms.as_str(*d),
                            "ifdef" | "ifndef" | "elifdef" | "elifndef"
                        ) => {}
                [Id(d), _] if i == 1 && skipped && syms.as_str(*d) == "undef" => {}
                [Id(d), ..]
                    if matches!(syms.as_str(*d), "if" | "elif")
                        && (matches!(
                            &directive[..i],
                            [.., Id(op)] if syms.as_str(*op) == "defined"
                        ) || (matches!(
                            &directive[..i],
                            [.., Id(op), P(Punct::LParen)] if syms.as_str(*op) == "defined"
                        ) && directive.get(i + 1) == Some(&P(Punct::RParen)))) => {}
                [Id(d), _, ..] if i == 1 && syms.as_str(*d) == "define" => {}
                [Id(d), Id(wrapper), ..] if syms.as_str(*d) == "define" => {
                    if parens != Some(0)
                        || directive.iter().any(|t| matches!(t, P(Punct::Hash | Punct::HashHash)))
                        || !is_object_like_wrapper(index, pp, syms.as_str(*wrapper))
                    {
                        return false;
                    }
                }
                _ => return false,
            }
        } else if wrappers.contains(&kind) {
            match directive {
                [Id(d), _]
                    if i == 1
                        && matches!(
                            syms.as_str(*d),
                            "ifdef" | "ifndef" | "elifdef" | "elifndef"
                        ) => {}
                [Id(d), _] if i == 1 && skipped && syms.as_str(*d) == "undef" => {}
                [Id(d), _, ..] if i == 1 && syms.as_str(*d) == "define" => {}
                _ => return false,
            }
        }
        match kind {
            P(Punct::LParen) => parens = parens.map(|n| n + 1),
            P(Punct::RParen) => parens = parens.and_then(|n| n.checked_sub(1)),
            _ => {}
        }
    }
    true
}
