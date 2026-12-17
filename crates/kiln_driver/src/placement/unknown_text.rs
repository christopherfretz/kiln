//! Witnesses for [`PlacementReason::UnknownText`] refusals (spec/ast.md
//! §4.3.1, WP-5420).
//!
//! A witness is diagnostic only. It never changes a verdict: every site
//! that refuses with `UnknownText` refuses exactly as before and only
//! states why.

use std::fmt;

use kiln_ast::decl::DeclKind;
use kiln_ast::ns_placement::PlacementIndex;
use kiln_ast::{Ast, DeclId};
use kiln_source::{Loc, SourceManager, Span};

use super::{PlacementHazardRule, PlacementReason, PlacementSite};

/// Why a cut refused with [`PlacementReason::UnknownText`] (WP-5420).
///
/// Carried by [`super::PlacementHazard::unknown_text`] on every hazard whose
/// reason is `UnknownText`, and returned for the verdict by
/// [`super::placement_unknown_text_witness`] /
/// [`super::placement_unknown_text_witness_in`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownTextWitness {
    /// The step or rule that refused: [`PlacementHazardRule::GapOrBoundary`]
    /// for steps 1 to 6 and the A8 observation, a step 7 rule otherwise.
    pub rule: PlacementHazardRule,
    /// What the refusal saw.
    pub class: UnknownTextClass,
    /// The source gap that steps 1 to 6 examined (file and byte range), when
    /// the refusal comes from the gap check.
    pub gap: Option<PlacementSite>,
    /// The first live token nothing accounts for, for the token-driven
    /// classes; `None` for a structural cause.
    pub token: Option<UnknownTextToken>,
}

/// One unaccounted token: where it is written and how it is spelled
/// (WP-5420).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnknownTextToken {
    /// Physical file, byte range and line of the token.
    pub site: PlacementSite,
    /// The token's spelling (for a directive, `#` and the directive name).
    pub spelling: String,
}

/// The class of an [`UnknownTextWitness`] (WP-5420).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum UnknownTextClass {
    // --- A token nothing accounts for. ---
    /// An outermost macro invocation with a non-empty expansion that no
    /// declaration extent covers (steps 1 to 6), or an unstable macro
    /// mention (step 7).
    MacroInvocation {
        /// The macro's name as written.
        name: String,
    },
    /// `#pragma`, `_Pragma` or `__pragma`.
    Pragma,
    /// `static_assert` or `_Static_assert` with no declaration extent.
    StaticAssert,
    /// A declaration of the opening that has no extent row in the
    /// placement index; the token is the first one of the gap before it.
    UnindexedDeclaration {
        /// The declaration's kind.
        kind: DeclKind,
    },
    /// A `;` that the gap check could not accept.
    StraySemicolon,
    /// A module or import declaration (`export module m;`, `import m;`).
    ModuleDeclaration,
    /// An attribute-declaration (`[[...]];`), which declares nothing.
    AttributeDeclaration,
    /// A lexical error, or a token that cannot be a C++ token.
    InvalidToken,
    /// The position lies inside a Phase-2 line splice.
    LineSplice,
    /// A live preprocessing directive other than `#pragma` (step 7).
    Directive {
        /// The directive name (`include`, `define`, ...), empty when none.
        name: String,
    },
    /// An entered `#include` in an opening gap whose header does not end at
    /// a declaration boundary (step 7 R4 H4).
    IncludeNotAtBoundary,
    /// A `##` paste product the caller's A7 policy does not admit.
    PasteProduct,
    /// Any other live token.
    OtherToken,
    // --- Structural causes, steps 1 to 6. ---
    /// The gap's ends lie in different source instances.
    GapCrossesFiles,
    /// A gap end or the position is not on a UTF-8 character boundary.
    NotCharBoundary,
    /// The position lies outside the gap between its neighbours.
    AtOutsideGap,
    /// The offset lies past the end of the file.
    OffsetPastEnd,
    /// The offset is 0 in a file that starts with a byte order mark.
    ByteOrderMark,
    /// The run recorded no declaration extents.
    NoDeclExtents,
    // --- Structural causes, step 7. ---
    /// The command reads a binary module image.
    BmiImage,
    /// A1: `defined` produced by a macro expansion, with no conditional
    /// witness.
    DefinedInMacro,
    /// A namespace opening on the walk has no declaration extent row.
    NoExtentRow,
    /// A namespace opening's head is not in an entered source instance.
    OpeningOutsideInstance,
    /// The instance was not scanned for configuration scope.
    InstanceNotScanned,
    /// The instance's scan disagrees with the preprocessing record.
    RowMismatch,
    /// The shipped `<stdint.h>` freestanding arm was excluded and the caller
    /// did not opt into A6 (or the receipt is not admissible).
    HostedStdintArm,
    /// A prefix or forced-include instance does not end at a declaration
    /// boundary.
    PrefixBoundary,
    // --- The A8 observation (`ScopeClaim::ObservedUnit`). ---
    /// The command has a preprocessing error.
    PreprocessingError,
    /// The file's name does not identify it across commands.
    UnstableFileName,
    /// An instance of the file has no stable instance key.
    NoInstanceKey,
    /// A dead arm enclosing the position cannot be identified.
    UnidentifiableArm,
    /// The position is not live in exactly the queried instance.
    InstanceNotUnique,
    /// A refusal without a classified site. Not expected; report it.
    Unattributed,
}

impl UnknownTextClass {
    /// A stable short name for the class, without its payload.
    #[must_use]
    pub const fn tag(&self) -> &'static str {
        match self {
            Self::MacroInvocation { .. } => "MacroInvocation",
            Self::Pragma => "Pragma",
            Self::StaticAssert => "StaticAssert",
            Self::UnindexedDeclaration { .. } => "UnindexedDeclaration",
            Self::StraySemicolon => "StraySemicolon",
            Self::ModuleDeclaration => "ModuleDeclaration",
            Self::AttributeDeclaration => "AttributeDeclaration",
            Self::InvalidToken => "InvalidToken",
            Self::LineSplice => "LineSplice",
            Self::Directive { .. } => "Directive",
            Self::IncludeNotAtBoundary => "IncludeNotAtBoundary",
            Self::PasteProduct => "PasteProduct",
            Self::OtherToken => "OtherToken",
            Self::GapCrossesFiles => "GapCrossesFiles",
            Self::NotCharBoundary => "NotCharBoundary",
            Self::AtOutsideGap => "AtOutsideGap",
            Self::OffsetPastEnd => "OffsetPastEnd",
            Self::ByteOrderMark => "ByteOrderMark",
            Self::NoDeclExtents => "NoDeclExtents",
            Self::BmiImage => "BmiImage",
            Self::DefinedInMacro => "DefinedInMacro",
            Self::NoExtentRow => "NoExtentRow",
            Self::OpeningOutsideInstance => "OpeningOutsideInstance",
            Self::InstanceNotScanned => "InstanceNotScanned",
            Self::RowMismatch => "RowMismatch",
            Self::HostedStdintArm => "HostedStdintArm",
            Self::PrefixBoundary => "PrefixBoundary",
            Self::PreprocessingError => "PreprocessingError",
            Self::UnstableFileName => "UnstableFileName",
            Self::NoInstanceKey => "NoInstanceKey",
            Self::UnidentifiableArm => "UnidentifiableArm",
            Self::InstanceNotUnique => "InstanceNotUnique",
            Self::Unattributed => "Unattributed",
        }
    }
}

impl fmt::Display for UnknownTextClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.tag())?;
        match self {
            Self::MacroInvocation { name } | Self::Directive { name } => write!(f, "({name})"),
            Self::UnindexedDeclaration { kind } => write!(f, "({kind:?})"),
            _ => Ok(()),
        }
    }
}

impl fmt::Display for UnknownTextWitness {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} [{}]", self.class, self.rule)?;
        if let Some(token) = &self.token {
            write!(f, " token {:?} at {}", token.spelling, token.site)?;
        }
        if let Some(gap) = &self.gap {
            write!(f, " gap {gap}")?;
        }
        Ok(())
    }
}

/// A refusal and, for `UnknownText`, its witness. Internal to placement:
/// the verdict forms keep returning the bare [`PlacementReason`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) reason: PlacementReason,
    pub(crate) witness: Option<Box<UnknownTextWitness>>,
}

impl Refusal {
    /// An `UnknownText` refusal with its witness.
    pub(crate) fn unknown(witness: UnknownTextWitness) -> Self {
        Self { reason: PlacementReason::UnknownText, witness: Some(Box::new(witness)) }
    }

    /// An `UnknownText` refusal of steps 1 to 6 with a structural class.
    pub(crate) fn structural(class: UnknownTextClass, gap: Option<PlacementSite>) -> Self {
        Self::unknown(UnknownTextWitness {
            rule: PlacementHazardRule::GapOrBoundary,
            class,
            gap,
            token: None,
        })
    }

    pub(crate) const fn reason(&self) -> PlacementReason {
        self.reason
    }
}

impl From<PlacementReason> for Refusal {
    fn from(reason: PlacementReason) -> Self {
        Self { reason, witness: None }
    }
}

/// The physical site of `[lo, hi)` (a point when `hi` is not in `lo`'s file).
pub(crate) fn site_of(sm: &SourceManager, lo: Loc, hi: Loc) -> Option<PlacementSite> {
    if !lo.is_valid() {
        return None;
    }
    let plo = if lo.is_file() { lo } else { sm.expansion_loc(lo) };
    let (file, start) = sm.offset_of(plo)?;
    let end = if hi.is_valid() {
        let phi = if hi.is_file() { hi } else { sm.expansion_loc(hi) };
        sm.offset_of(phi).filter(|&(f, e)| f == file && e >= start).map_or(start, |(_, e)| e)
    } else {
        start
    };
    let line = sm.line_col(plo).map_or(0, |lc| lc.line);
    Some(PlacementSite { file: sm.file_name(file).to_owned(), byte_range: (start, end), line })
}

/// The token written at file location `at`, read from the text alone:
/// `(span, spelling, directive name)`. A `#` (or `%:`) is read with the
/// directive name after it. Diagnostic only.
fn token_at(sm: &SourceManager, at: Loc) -> Option<(Span, String, Option<String>)> {
    let phys = if at.is_file() { at } else { sm.expansion_loc(at) };
    let (file, off) = sm.offset_of(phys)?;
    let text = sm.text(file);
    let bytes = text.as_bytes();
    let start = off as usize;
    let is_ident = |c: char| c == '_' || c == '$' || c.is_alphanumeric();
    let ident_end = |from: usize| {
        text.get(from..).map_or(from, |rest| {
            from + rest.char_indices().find(|&(_, c)| !is_ident(c)).map_or(rest.len(), |(i, _)| i)
        })
    };
    let first = text.get(start..)?.chars().next()?;
    let (end, directive) = if first == '#' || bytes.get(start..start + 2) == Some(b"%:") {
        let mut p = start + if first == '#' { 1 } else { 2 };
        while bytes.get(p).is_some_and(|&b| b == b' ' || b == b'\t') {
            p += 1;
        }
        let name_end = ident_end(p);
        (name_end, Some(text[p..name_end].to_owned()))
    } else if is_ident(first) {
        (ident_end(start), None)
    } else {
        (start + first.len_utf8(), None)
    };
    let span = Span::new(phys, phys.with_offset(u32::try_from(end - start).ok()?));
    let spelling = match &directive {
        Some(name) => format!("#{name}"),
        None => text[start..end].to_owned(),
    };
    Some((span, spelling, directive))
}

/// The witness for a step 7 hazard that refuses with `UnknownText` and has
/// no explicit class: its token at `at` (the raising location in the main
/// source manager) classified by `rule`, or a structural class without a
/// location.
pub(crate) fn step7_witness(
    sm: &SourceManager,
    rule: PlacementHazardRule,
    at: Option<Loc>,
) -> UnknownTextWitness {
    use PlacementHazardRule as H;
    let token = at.filter(|loc| loc.is_valid()).and_then(|loc| token_at(sm, loc));
    let class = match (&token, rule) {
        (None, H::PrefixBoundary) => UnknownTextClass::PrefixBoundary,
        (None, _) => UnknownTextClass::Unattributed,
        (Some(_), H::R4H4GapInclude | H::A6LiveConflict) => UnknownTextClass::IncludeNotAtBoundary,
        (Some((_, _, Some(name))), _) if name == "pragma" => UnknownTextClass::Pragma,
        (Some((_, _, Some(name))), _) => UnknownTextClass::Directive { name: name.clone() },
        (Some((_, spelling, None)), _) => match spelling.as_str() {
            "_Pragma" | "__pragma" => UnknownTextClass::Pragma,
            "static_assert" | "_Static_assert" => UnknownTextClass::StaticAssert,
            _ if matches!(rule, H::R2UnstableMacro | H::R4H3GapMacro | H::A5ExternalMacro) => {
                UnknownTextClass::MacroInvocation { name: spelling.clone() }
            }
            _ => UnknownTextClass::OtherToken,
        },
    };
    UnknownTextWitness {
        rule,
        class,
        gap: None,
        token: token.and_then(|(span, spelling, _)| {
            Some(UnknownTextToken { site: site_of(sm, span.lo, span.hi)?, spelling })
        }),
    }
}

/// A step 7 witness with an explicit token-driven class, with the token at
/// `at` when it can be read.
pub(crate) fn step7_token(
    sm: &SourceManager,
    rule: PlacementHazardRule,
    class: UnknownTextClass,
    at: Option<Loc>,
) -> UnknownTextWitness {
    let token = at.filter(|loc| loc.is_valid()).and_then(|loc| token_at(sm, loc)).and_then(
        |(span, spelling, _)| {
            Some(UnknownTextToken { site: site_of(sm, span.lo, span.hi)?, spelling })
        },
    );
    UnknownTextWitness { rule, class, gap: None, token }
}

/// A step 7 witness with an explicit structural class.
pub(crate) const fn step7_structural(
    rule: PlacementHazardRule,
    class: UnknownTextClass,
) -> UnknownTextWitness {
    UnknownTextWitness { rule, class, gap: None, token: None }
}

/// The class of the first live token `[lo, hi)` of a source gap of
/// `opening` that no extent accounts for (steps 1 to 6).
pub(crate) fn classify_gap_token(
    ast: &Ast,
    sm: &SourceManager,
    index: &PlacementIndex,
    opening: DeclId,
    gap_hi: Loc,
    (lo, spelling, invalid): (Loc, &str, bool),
) -> UnknownTextClass {
    if invalid {
        return UnknownTextClass::InvalidToken;
    }
    match spelling {
        "_Pragma" | "__pragma" => return UnknownTextClass::Pragma,
        "static_assert" | "_Static_assert" => return UnknownTextClass::StaticAssert,
        ";" => return UnknownTextClass::StraySemicolon,
        _ => {}
    }
    if index.macro_invocation_at(lo).is_some_and(|(_, empty)| !empty) {
        return UnknownTextClass::MacroInvocation { name: spelling.to_owned() };
    }
    if ast.decl_extents.module_decls().iter().any(|m| m.full.lo <= lo && lo < m.full.hi) {
        return UnknownTextClass::ModuleDeclaration;
    }
    if spelling == "["
        && sm.offset_of(lo).is_some_and(|(file, o)| {
            sm.text(file)
                .as_bytes()
                .get(o as usize + 1..)
                .is_some_and(|rest| rest.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'['))
        })
    {
        return UnknownTextClass::AttributeDeclaration;
    }
    // A lexical member of the opening whose location lies in the rest of
    // the gap has no extent row there.
    let unindexed = ast
        .decls
        .members(opening)
        .filter_map(|d| {
            let loc = ast.decls.get(d).loc();
            if !loc.is_valid() {
                return None;
            }
            let loc = if loc.is_file() { loc } else { sm.expansion_loc(loc) };
            (lo <= loc && loc < gap_hi && sm.same_entry_distance(lo, loc).is_some())
                .then_some((loc, d))
        })
        .min_by_key(|&(loc, _)| loc);
    match unindexed.map(|(_, d)| ast.decls.get(d).kind()) {
        Some(DeclKind::StaticAssert) => UnknownTextClass::StaticAssert,
        Some(kind) => UnknownTextClass::UnindexedDeclaration { kind },
        None => UnknownTextClass::OtherToken,
    }
}
