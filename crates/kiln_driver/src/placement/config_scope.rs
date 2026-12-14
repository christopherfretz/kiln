//! Query-time configuration-scope analysis for namespace placement
//! (spec/ast.md §4.3.1 step 7, WP-5217).
//!
//! Lexes the finished unit's read files lazily on the first placement query
//! using `kiln_lex::Lexer` with the unit's `LexOptions` and a private
//! `Interner` (never mutating `ast.symbols()`), and caches the result beside
//! [`PlacementIndex`].

use kiln_ast::ns_placement::{PlacementIndex, PlacementScope};
use kiln_ast::{Ast, DeclId};
use kiln_lex::{
    Interner, LexMode, LexOptions, LexSeverity, Lexer, Punct, TokFlags, TokKind, Token,
};
use kiln_pp::{
    CondIx, CondKind, CondOutcome, IncKind, IncOutcome, PpRecord, ResolvedSkippedHeader,
    SkippedIncludeLookup, SkippedLookupResult, SkippedTargetKey,
};
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;
use kiln_source::{ExpansionKind, FileId, Loc, SourceManager, Span};

use super::{PlacementAssumptions, PlacementReason, condition_stack};

/// A witnessing conditional `(chain_opener, offending_arm)`.
type CondWitness = (CondIx, CondIx);

/// Maps an optional conditional witness to the appropriate refusal reason.
fn reason_for(witness: Option<CondWitness>) -> PlacementReason {
    witness.map_or(PlacementReason::UnknownText, |(chain, arm)| {
        PlacementReason::ConditionalArmChangesScope { chain, arm }
    })
}

/// Primary cause category of a configuration-scope hazard (for diagnostics and
/// measurement).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[allow(dead_code)]
pub(crate) enum HazardCause {
    OpenByTest,
    OpenByCmdline,
    UserPaste,
    PlatformPaste,
    RuleB1,
    RuleB2,
    RuleB3,
    SkippedInclude,
    ConditionalEntry,
    SystemIncludesUserText,
    Other,
}

/// A configuration-scope hazard active for every query strictly after `at`.
#[derive(Clone, Copy, Debug)]
struct Hazard {
    at: Loc,
    witness: Option<CondWitness>,
    #[allow(dead_code)]
    cause: HazardCause,
}

/// A macro mention recorded in an instance's running text (for R4 / H3).
#[derive(Clone, Copy, Debug)]
struct MentionRecord {
    lo: Loc,
    hi: Loc,
    unstable: bool,
    witness: Option<CondWitness>,
}

/// A directive location recorded in an instance (for R4 / H1).
#[derive(Clone, Copy, Debug)]
struct DirLoc {
    hash: Loc,
    witness: Option<CondWitness>,
}

/// A conditional directive row matched to `PpRecord::conds()` (for R4 / H2).
#[derive(Clone, Copy, Debug)]
struct CondRowRecord {
    hash: Loc,
    cond_ix: CondIx,
}

/// A closed conditional chain span `(opener_hash, endif_hash)` in an instance.
#[derive(Clone, Copy, Debug)]
struct ClosedChain {
    opener_hash: Loc,
    endif_hash: Loc,
}

/// An entered non-TU-system `#include` in an instance (for R3 / H4).
#[derive(Clone, Copy, Debug)]
struct EnteredChild {
    hash: Loc,
    child_base: Loc,
}

/// Effect of a fixed user macro on the declaration-boundary state.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum BoundaryEffect {
    /// Expands to nothing (preserves the preceding boundary state).
    Transparent,
    /// Ends in `;`, `{`, or `}` (establishes a declaration boundary).
    EndsAtBoundary,
    /// Any other expansion (clears the declaration-boundary state).
    #[default]
    NonBoundary,
}

/// Canonical token for `#define` equality comparison in user text.
#[derive(Clone, PartialEq, Eq)]
enum CanonTok {
    Ident(Symbol),
    Punct(Punct),
    PpNumber(String),
    Other(String),
}

/// Canonical representation of one user `#define` directive.
#[derive(Clone, PartialEq, Eq)]
struct CanonDef {
    func_like: bool,
    variadic: bool,
    params: Vec<Symbol>,
    tokens: Vec<CanonTok>,
}

/// Classification of one top-level comma piece passed to a callee inside a
/// `#define` body, used to propagate LHS-of-`##` parameter positions (Rule P).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PasteArgKind {
    /// Single enclosing parameter index `p` (or `+/-` prefix or `p ## ident/num`),
    /// forwarding `p` if this argument reaches an LHS-of-`##` position.
    Param(u8),
    /// Non-empty sequence of `pp-number` / `+` / `-` whose last token is a
    /// `pp-number`: pasting onto its right always yields a `pp-number` (or is
    /// ill-formed under A1).
    EndsPpNumber,
    /// Non-empty sequence of identifiers / literals / `+` / `-` that is safe
    /// ONLY at an RHS-only position of a platform `paste*` callee (such as
    /// `__int_c(v, __int64_c_suffix)`).
    RhsSafeIdent,
    /// Empty piece or tokens outside paste-safe forms (always unclosable for a
    /// `paste*` callee).
    Other,
}

/// One Rule-P reference inside a `#define` body (user or platform).
#[derive(Clone, Debug, PartialEq, Eq)]
enum PasteRef {
    /// No `(` directly follows `target` (unclosed iff `paste*(q)` and `any_func_like(q)`).
    Bare { target: Symbol },
    /// One or more `(...)` groups directly follow `target`.
    Call { target: Symbol, args: Vec<PasteArgKind>, extra_groups: bool },
}

/// Single bracket-language frame used by Rule B (definitions and mentions).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BracketFrame {
    /// `{` ... `}`.
    Brace,
    /// `(` ... `)`. In a `#define` body every paren group has `counted = true`;
    /// at a mention, plain-call groups (`f({1, 2})`) have `counted = false` and
    /// shield their content from B2 and B3 (not from B1).
    Paren { counted: bool },
    /// `__VA_OPT__(` ... `)`: does not count as a bracket for exposed/bare,
    /// only tracks matching `)` so nested brackets inside `__VA_OPT__(...)`
    /// cannot cross it.
    VaOpt,
}

fn is_exposed(stack: &[BracketFrame]) -> bool {
    !stack.iter().any(|f| matches!(f, BracketFrame::Paren { .. }))
}

fn is_bare(stack: &[BracketFrame]) -> bool {
    matches!(
        stack.iter().rev().find(|f| !matches!(f, BracketFrame::VaOpt)),
        Some(BracketFrame::Brace)
    )
}

fn in_counted_group(stack: &[BracketFrame]) -> bool {
    stack.iter().rev().find_map(|f| match *f {
        BracketFrame::Paren { counted } => Some(counted),
        _ => None,
    }) == Some(true)
}

/// Enclosing conditional `(chain, arm)` nesting path within one file instance.
type CondArmPath = Vec<(CondIx, CondIx)>;

/// Location and enclosing conditional path of a read `#define` directive.
type DefineSiteInfo = (Loc, Loc, CondArmPath);

/// Borrowed per-configuration arm key: `(instance_base, cond_arm_path)`.
type ArmKey<'a> = (Loc, &'a [(CondIx, CondIx)]);

/// One read `#define` site of a pure split opener or closer macro, keyed by
/// `(instance_base, cond_arm_path)` to enforce a 1-to-1 per-configuration arm
/// bijection with equal brace counts.
#[derive(Clone)]
struct SplitMacroDefSite {
    instance_base: Loc,
    def_hash: Loc,
    cond_arm_path: CondArmPath,
    brace_count: usize,
}

/// Whole-unit properties of a macro name `n` across all read files.
#[allow(clippy::struct_excessive_bools)]
#[derive(Default)]
struct NameEntry {
    /// Defined in user text (main file, user `#include`, prefix/`-include`/`-imacros`, `-D`).
    user_def: bool,
    /// Defined in platform text (TU-scope system headers or `<built-in>` predefines).
    platform_def: bool,
    /// Named by this run's command-line `-D` or `-U`.
    cmdline: bool,
    /// Tested by `#ifdef`/`#ifndef`/`#elifdef`/`#elifndef`/`defined` in a
    /// non-guard conditional of user text (set **E**).
    tested: bool,
    tested_witness: Option<CondWitness>,
    /// Any read definition is function-like.
    any_func_like: bool,
    first_canon: Option<CanonDef>,
    /// Read definition violated B1 (bracket nesting) or B2 (bare `,`/variadic
    /// in counted group), or B3 (populated in `finalize` from `paren_refs`).
    breaks_b1: bool,
    breaks_b2: bool,
    breaks_b3: bool,
    /// Read definition had unbalanced `(`/`)` ignoring braces (makes the name
    /// `Unstable` so its mention cannot bypass L1).
    paren_unbalanced: bool,
    /// Base comma-capability (`cc(n)`): `,` or variadic parameter at an exposed
    /// position in any read definition; closed to `cc*` in `finalize`.
    cc: bool,
    /// Base `##` presence in any read definition; closed to `paste*` in `finalize`.
    has_paste: bool,
    paste_star: bool,
    /// Bitmask of parameter indices (`0..64`) that can reach the LHS operand
    /// of a `##` chain directly or through calls to `paste*` callees.
    paste_lhs_params: u64,
    /// Conservative overflow flag when any parameter index `>= 64` or variadic
    /// parameter can reach the LHS operand of a `##` chain.
    paste_lhs_all: bool,
    /// Any `##` chain in this name's closure has an operand to the right of a
    /// non-parameter identifier (or non-pp-number), or passes a non-parameter
    /// identifier to an LHS-of-`##` parameter position, or has an unclosable
    /// paste reference; such a reference is never closed (Rule P).
    unclosable_paste: bool,
    /// Non-parameter identifiers appearing anywhere in any read definition body.
    body_refs: Vec<Symbol>,
    /// Non-parameter identifiers appearing inside a paren group in any read
    /// definition body (checked against `cc*` for B3 in `finalize`).
    paren_refs: Vec<Symbol>,
    /// Non-literal references inside definitions (checked against `paste*` for
    /// Rule P in `finalize`, for both user and platform bodies).
    paste_refs: Vec<PasteRef>,
    /// Macro names targeted by `push_macro`/`pop_macro` string literals in this
    /// macro's replacement list (for attaching conditional witnesses).
    pragma_targets: Vec<Symbol>,
    /// Accumulated non-platform instability evidence (differing defs,
    /// conditional def/include, `#undef`, push/pop, prefix).
    unstable_evidence: bool,
    /// Finalized `hot*` and `unstable*` properties (computed in `finalize`).
    hot: bool,
    hot_cause: Option<HazardCause>,
    unstable: bool,
    unstable_witness: Option<CondWitness>,
    /// Exact `(delta, min_prefix)` for fixed, non-paste, object-like user macros.
    fixed_braces: Option<(i32, i32)>,
    /// Declaration-boundary effect for fixed, non-paste user macros.
    boundary_effect: BoundaryEffect,
    /// Eligible for Rule P static paste evaluation: unique non-variadic user
    /// `#define` with `##`, otherwise Fixed (ignoring `has_paste`), Rule-B-clean,
    /// and all body identifiers Fixed, non-hot, non-paste, and non-open.
    static_paste_eligible: bool,
    /// Any read user `#define` of this name occurred in a prefix / PCH file.
    defined_in_prefix: bool,
    /// Any `#undef` of this name occurred in user text (live or skipped).
    has_undef: bool,
    /// Any read user `#define` of this name was neither empty nor a pure
    /// object-like namespace-opener sequence `[inline] namespace ... {`.
    non_pure_ns_opener_def: bool,
    /// Any read user `#define` of this name was neither empty nor pure `}+`.
    non_pure_rbrace_def: bool,
    /// All read user `#define` sites of this name while every definition stays
    /// a pure `[inline] namespace ... {` opener (or empty).
    pure_opener_defs: Vec<SplitMacroDefSite>,
    /// All read user `#define` sites of this name while every definition stays
    /// pure `}+` closing braces (or empty).
    pure_closer_defs: Vec<SplitMacroDefSite>,
    /// Single physical `(FileId, byte_offset)` where this user macro was
    /// `#define`d, if every read `#define` of it occurred at the exact same
    /// site (strict A4 include-guard check).
    single_def_site: Option<(FileId, u32)>,
    /// True if this macro was `#define`d at more than one physical site (or
    /// via `-D`, skipped `#include`, etc.), violating strict A4 ("defined only
    /// by its own `#define`").
    multiple_def_sites: bool,
}

impl NameEntry {
    fn has_def(&self) -> bool {
        self.user_def || self.platform_def
    }

    fn is_platform(&self) -> bool {
        self.platform_def && !self.user_def && !self.cmdline && !self.tested
    }

    fn is_open(&self) -> bool {
        self.cmdline || self.tested
    }

    fn breaks_b(&self) -> bool {
        self.breaks_b1 || self.breaks_b2 || self.breaks_b3
    }
}

/// Assumption A1: whether any read `#define` body in the unit spells `defined`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum DefinedInMacro {
    #[default]
    Absent,
    Present(Option<CondWitness>),
}

/// Whole-unit macro name table built from all read files (live and skipped).
struct NameTable {
    entries: FxHashMap<Symbol, NameEntry>,
    all_unstable: bool,
    all_unstable_witness: Option<CondWitness>,
    /// Assumption A1: if any read `#define` body spells `defined`, every query
    /// refuses with this witness (or `UnknownText`).
    defined_in_macro: DefinedInMacro,
    /// Names that have at least one non-empty or function-like `#define`
    /// (cannot be confirmed include guards).
    has_non_empty_def: FxHashSet<Symbol>,
    /// Names appearing in any `#define` replacement body or in running text of
    /// any user instance (cannot be confirmed include guards).
    used_in_body_or_running: FxHashSet<Symbol>,
    /// Names explicitly targeted by `#pragma push_macro` / `pop_macro` or a
    /// `_Pragma` string naming `push_macro` / `pop_macro`.
    pragma_pushed_or_popped: FxHashSet<Symbol>,
}

impl NameTable {
    fn new() -> Self {
        Self {
            entries: FxHashMap::default(),
            all_unstable: false,
            all_unstable_witness: None,
            defined_in_macro: DefinedInMacro::Absent,
            has_non_empty_def: FxHashSet::default(),
            used_in_body_or_running: FxHashSet::default(),
            pragma_pushed_or_popped: FxHashSet::default(),
        }
    }

    fn mark_all_unstable(&mut self, witness: Option<CondWitness>) {
        self.all_unstable = true;
        if self.all_unstable_witness.is_none() {
            self.all_unstable_witness = witness;
        }
    }

    fn mark_unstable(&mut self, sym: Symbol, witness: Option<CondWitness>) {
        let e = self.entries.entry(sym).or_default();
        e.unstable_evidence = true;
        if e.unstable_witness.is_none() {
            e.unstable_witness = witness;
        }
    }

    fn mark_pragma_macro(&mut self, sym: Symbol, witness: Option<CondWitness>) {
        self.mark_unstable(sym, witness);
        self.pragma_pushed_or_popped.insert(sym);
    }

    fn mark_user_undef(&mut self, sym: Symbol, witness: Option<CondWitness>) {
        let e = self.entries.entry(sym).or_default();
        e.has_undef = true;
        e.unstable_evidence = true;
        if e.unstable_witness.is_none() {
            e.unstable_witness = witness;
        }
    }

    fn mark_cmdline_undef(&mut self, sym: Symbol) {
        let e = self.entries.entry(sym).or_default();
        e.cmdline = true;
        e.unstable_evidence = true;
    }

    fn mark_tested(&mut self, sym: Symbol, witness: CondWitness) {
        self.mark_tested_opt(sym, Some(witness));
    }

    fn mark_tested_opt(&mut self, sym: Symbol, witness: Option<CondWitness>) {
        let e = self.entries.entry(sym).or_default();
        e.tested = true;
        if e.tested_witness.is_none() {
            e.tested_witness = witness;
        }
    }

    fn note_defined_in_body(&mut self, witness: Option<CondWitness>) {
        match &mut self.defined_in_macro {
            DefinedInMacro::Absent => self.defined_in_macro = DefinedInMacro::Present(witness),
            DefinedInMacro::Present(existing) if existing.is_none() => *existing = witness,
            DefinedInMacro::Present(_) => {}
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn record_user_define(
        &mut self,
        interner: &Interner,
        name: Symbol,
        canon: CanonDef,
        parsed: ParsedBody,
        cmdline: bool,
        in_prefix: bool,
        unstable_def: bool,
        witness: Option<CondWitness>,
        def_site: Option<DefineSiteInfo>,
        def_phys: Option<(FileId, u32)>,
    ) {
        if parsed.spelled_defined {
            self.note_defined_in_body(witness);
        }
        if parsed.func_like || !parsed.is_empty {
            self.has_non_empty_def.insert(name);
        }
        for &r in &parsed.body_refs {
            self.used_in_body_or_running.insert(r);
        }
        let pure_opener_braces = is_pure_ns_opener_or_empty(interner, &canon);
        let pure_rbrace_braces = is_pure_rbraces_or_empty(&canon);
        let e = self.entries.entry(name).or_default();
        match (def_phys, e.single_def_site) {
            (Some(site), None) if !e.multiple_def_sites => e.single_def_site = Some(site),
            (Some(site), Some(prev)) if prev == site => {}
            _ => {
                e.multiple_def_sites = true;
                e.single_def_site = None;
            }
        }
        if e.user_def {
            if e.first_canon.as_ref().is_some_and(|first| *first != canon) {
                e.unstable_evidence = true;
                if e.unstable_witness.is_none() {
                    e.unstable_witness = witness;
                }
            }
        } else {
            e.user_def = true;
            e.first_canon = Some(canon);
        }
        e.cmdline |= cmdline;
        e.defined_in_prefix |= in_prefix;
        if let (Some(brace_count), Some((instance_base, def_hash, cond_arm_path))) =
            (pure_opener_braces, def_site.clone())
            && !e.non_pure_ns_opener_def
        {
            e.pure_opener_defs.push(SplitMacroDefSite {
                instance_base,
                def_hash,
                cond_arm_path,
                brace_count,
            });
        } else {
            e.non_pure_ns_opener_def = true;
            e.pure_opener_defs.clear();
        }
        if let (Some(brace_count), Some((instance_base, def_hash, cond_arm_path))) =
            (pure_rbrace_braces, def_site)
            && !e.non_pure_rbrace_def
        {
            e.pure_closer_defs.push(SplitMacroDefSite {
                instance_base,
                def_hash,
                cond_arm_path,
                brace_count,
            });
        } else {
            e.non_pure_rbrace_def = true;
            e.pure_closer_defs.clear();
        }
        e.any_func_like |= parsed.func_like;
        e.breaks_b1 |= parsed.breaks_b1;
        e.breaks_b2 |= parsed.breaks_b2;
        e.paren_unbalanced |= parsed.paren_unbalanced;
        e.cc |= parsed.cc;
        e.has_paste |= parsed.has_paste;
        e.paste_lhs_params |= parsed.paste_lhs_params;
        e.paste_lhs_all |= parsed.paste_lhs_all;
        e.unclosable_paste |= parsed.unclosable_paste;
        if unstable_def {
            e.unstable_evidence = true;
            if e.unstable_witness.is_none() {
                e.unstable_witness = witness;
            }
        }
        for r in parsed.body_refs {
            if !e.body_refs.contains(&r) {
                e.body_refs.push(r);
            }
        }
        for r in parsed.paren_refs {
            if !e.paren_refs.contains(&r) {
                e.paren_refs.push(r);
            }
        }
        for pr in parsed.paste_refs {
            if !e.paste_refs.contains(&pr) {
                e.paste_refs.push(pr);
            }
        }
        for t in parsed.pragma_targets {
            if !e.pragma_targets.contains(&t) {
                e.pragma_targets.push(t);
            }
        }
    }

    fn record_platform_define(&mut self, name: Symbol, parsed: ParsedBody) {
        if parsed.spelled_defined {
            self.note_defined_in_body(None);
        }
        if parsed.func_like || !parsed.is_empty {
            self.has_non_empty_def.insert(name);
        }
        for &r in &parsed.body_refs {
            self.used_in_body_or_running.insert(r);
        }
        let e = self.entries.entry(name).or_default();
        e.platform_def = true;
        e.any_func_like |= parsed.func_like;
        e.breaks_b1 |= parsed.breaks_b1;
        e.breaks_b2 |= parsed.breaks_b2;
        e.paren_unbalanced |= parsed.paren_unbalanced;
        e.cc |= parsed.cc;
        e.has_paste |= parsed.has_paste;
        e.paste_lhs_params |= parsed.paste_lhs_params;
        e.paste_lhs_all |= parsed.paste_lhs_all;
        e.unclosable_paste |= parsed.unclosable_paste;
        for r in parsed.body_refs {
            if !e.body_refs.contains(&r) {
                e.body_refs.push(r);
            }
        }
        for r in parsed.paren_refs {
            if !e.paren_refs.contains(&r) {
                e.paren_refs.push(r);
            }
        }
        for pr in parsed.paste_refs {
            if !e.paste_refs.contains(&pr) {
                e.paste_refs.push(pr);
            }
        }
    }

    /// Runs the fixpoint closures for `cc*`, `paste*`, `unclosable_paste`, B3,
    /// Rule P, `hot*`, `unstable*`, `BoundaryEffect`, and `fixed_braces`.
    #[allow(clippy::too_many_lines)]
    fn finalize(&mut self, interner: &Interner) {
        let syms: Vec<Symbol> = self.entries.keys().copied().collect();

        // 1. Seed `paste_star` from `has_paste`, then close `cc*` and `paste*`
        //    over `body_refs`.
        for &sym in &syms {
            let e = self.entries.get_mut(&sym).expect("key exists");
            e.paste_star = e.has_paste;
        }
        loop {
            let mut changed = false;
            for &sym in &syms {
                let refs = self.entries[&sym].body_refs.clone();
                let mut add_cc = false;
                let mut add_paste = false;
                for r in refs {
                    if let Some(re) = self.entries.get(&r) {
                        add_cc |= re.cc;
                        add_paste |= re.paste_star;
                    }
                }
                let e = self.entries.get_mut(&sym).expect("key exists");
                if add_cc && !e.cc {
                    e.cc = true;
                    changed = true;
                }
                if add_paste && !e.paste_star {
                    e.paste_star = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // 1b. Close `paste_lhs_params` / `paste_lhs_all` through calls to
        //     `paste*` callees, and seed `unclosable_paste` from any body
        //     passing a non-parameter identifier / unclosed form into an
        //     LHS-of-`##` parameter position (or passing a bare function-like
        //     `paste*` name, or passing an identifier in a non-platform body).
        loop {
            let mut changed = false;
            for &sym in &syms {
                let is_platform = self.entries[&sym].is_platform();
                let paste_refs = self.entries[&sym].paste_refs.clone();
                let mut add_lhs_params = 0u64;
                let mut add_lhs_all = false;
                let mut add_unclosable = false;

                for pr in &paste_refs {
                    match pr {
                        PasteRef::Bare { target } => {
                            if self
                                .entries
                                .get(target)
                                .is_some_and(|te| te.paste_star && te.any_func_like)
                            {
                                add_unclosable = true;
                            }
                        }
                        PasteRef::Call { target, args, extra_groups } => {
                            let Some(te) = self.entries.get(target).filter(|te| te.paste_star)
                            else {
                                continue;
                            };
                            if *extra_groups || te.unclosable_paste {
                                add_unclosable = true;
                                continue;
                            }
                            for (arg_idx, &kind) in args.iter().enumerate() {
                                let is_lhs_pos = te.paste_lhs_all
                                    || (arg_idx < 64
                                        && (te.paste_lhs_params & (1u64 << arg_idx)) != 0);
                                match kind {
                                    PasteArgKind::Param(p) => {
                                        if is_lhs_pos {
                                            if p < 64 {
                                                add_lhs_params |= 1u64 << p;
                                            } else {
                                                add_lhs_all = true;
                                            }
                                        }
                                    }
                                    PasteArgKind::EndsPpNumber => {}
                                    PasteArgKind::RhsSafeIdent => {
                                        if is_lhs_pos || !is_platform {
                                            add_unclosable = true;
                                        }
                                    }
                                    PasteArgKind::Other => {
                                        add_unclosable = true;
                                    }
                                }
                            }
                        }
                    }
                }

                let e = self.entries.get_mut(&sym).expect("key exists");
                if (e.paste_lhs_params | add_lhs_params) != e.paste_lhs_params {
                    e.paste_lhs_params |= add_lhs_params;
                    changed = true;
                }
                if add_lhs_all && !e.paste_lhs_all {
                    e.paste_lhs_all = true;
                    changed = true;
                }
                if add_unclosable && !e.unclosable_paste {
                    e.unclosable_paste = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        loop {
            let mut changed = false;
            for &sym in &syms {
                if self.entries[&sym].unclosable_paste {
                    continue;
                }
                let refs = self.entries[&sym].body_refs.clone();
                if refs.iter().any(|r| self.entries.get(r).is_some_and(|re| re.unclosable_paste)) {
                    self.entries.get_mut(&sym).expect("key exists").unclosable_paste = true;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // 2. Apply B3 (comma-capable identifier inside a paren group of any
        //    read definition) and Rule P (unclosed paste reference in any
        //    non-platform name), then seed base `hot` and `unstable`.
        for &sym in &syms {
            let paren_refs = self.entries[&sym].paren_refs.clone();
            let b3 = paren_refs.iter().any(|r| self.entries.get(r).is_some_and(|re| re.cc));

            let is_platform = self.entries[&sym].is_platform();

            let e = self.entries.get_mut(&sym).expect("key exists");
            e.breaks_b3 |= b3;
            let is_open = e.is_open();

            // Base `hot(n)` and its primary cause.
            if is_open {
                e.hot = true;
                e.hot_cause = Some(if e.cmdline {
                    HazardCause::OpenByCmdline
                } else {
                    HazardCause::OpenByTest
                });
            } else if e.breaks_b() {
                e.hot = true;
                e.hot_cause = Some(if e.breaks_b1 {
                    HazardCause::RuleB1
                } else if e.breaks_b2 {
                    HazardCause::RuleB2
                } else {
                    HazardCause::RuleB3
                });
            } else if !is_platform && (e.has_paste || e.unclosable_paste) {
                e.hot = true;
                e.hot_cause = Some(if e.has_paste {
                    HazardCause::UserPaste
                } else {
                    HazardCause::PlatformPaste
                });
            }

            // Base `unstable(n)`.
            e.unstable = is_open
                || e.platform_def
                || e.paren_unbalanced
                || (!is_platform && e.has_paste)
                || e.unstable_evidence
                || self.all_unstable;
            if is_open && e.unstable_witness.is_none() {
                e.unstable_witness = e.tested_witness;
            }
            if self.all_unstable && e.unstable_witness.is_none() {
                e.unstable_witness = self.all_unstable_witness;
            }
        }

        // 3. Fixpoint closure of `hot*` and `unstable*` over `body_refs`.
        loop {
            let mut changed = false;
            for &sym in &syms {
                let refs = self.entries[&sym].body_refs.clone();
                let mut add_hot = false;
                let mut add_hot_cause = None;
                let mut add_unstable = false;
                let mut add_witness = None;
                for r in refs {
                    if let Some(re) = self.entries.get(&r) {
                        if re.hot {
                            add_hot = true;
                            if add_hot_cause.is_none() {
                                add_hot_cause = re.hot_cause;
                            }
                        }
                        if re.unstable {
                            add_unstable = true;
                            if add_witness.is_none() {
                                add_witness = re.unstable_witness;
                            }
                        }
                    }
                }
                let e = self.entries.get_mut(&sym).expect("key exists");
                if add_hot && !e.hot {
                    e.hot = true;
                    if e.hot_cause.is_none() {
                        e.hot_cause = add_hot_cause;
                    }
                    changed = true;
                }
                if add_unstable && !e.unstable {
                    e.unstable = true;
                    if e.unstable_witness.is_none() {
                        e.unstable_witness = add_witness;
                    }
                    changed = true;
                } else if e.unstable && e.unstable_witness.is_none() && add_witness.is_some() {
                    e.unstable_witness = add_witness;
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // 3b. Mark user `##` macros eligible for Rule P static paste closure.
        for &sym in &syms {
            let eligible = {
                let e = &self.entries[&sym];
                e.has_paste
                    && e.first_canon.as_ref().is_some_and(|c| !c.variadic)
                    && !e.is_open()
                    && !e.platform_def
                    && !e.paren_unbalanced
                    && !e.breaks_b()
                    && !e.unstable_evidence
                    && !self.all_unstable
                    && e.pragma_targets.is_empty()
                    && e.body_refs.iter().all(|r| {
                        self.entries.get(r).is_none_or(|re| {
                            !re.hot && !re.unstable && !re.paste_star && !re.is_open()
                        })
                    })
            };
            self.entries.get_mut(&sym).expect("key exists").static_paste_eligible = eligible;
        }

        // 4. Compute `BoundaryEffect` and `fixed_braces` for fixed user macros.
        for &sym in &syms {
            let eff = self.compute_boundary_effect(interner, sym, &mut FxHashSet::default());
            let fb = self.compute_fixed_braces(sym, &mut FxHashSet::default());
            if let Some(e) = self.entries.get_mut(&sym) {
                e.boundary_effect = eff;
                e.fixed_braces = fb;
            }
        }
    }

    fn compute_boundary_effect(
        &self,
        interner: &Interner,
        sym: Symbol,
        visiting: &mut FxHashSet<Symbol>,
    ) -> BoundaryEffect {
        let Some(e) = self.entries.get(&sym) else {
            return BoundaryEffect::NonBoundary;
        };
        if !e.user_def || e.platform_def || e.cmdline || e.unstable || e.paste_star {
            return BoundaryEffect::NonBoundary;
        }
        let Some(def) = &e.first_canon else {
            return BoundaryEffect::NonBoundary;
        };
        if !visiting.insert(sym) {
            return BoundaryEffect::NonBoundary;
        }
        let mut saw_non_transparent = false;
        let mut at_boundary = false;
        let mut k = 0usize;
        while k < def.tokens.len() {
            // `_Pragma("...")` with a known scope-free pragma produces zero C++ tokens.
            if let [
                CanonTok::Ident(id),
                CanonTok::Punct(Punct::LParen),
                CanonTok::Other(lit),
                CanonTok::Punct(Punct::RParen),
                ..,
            ] = &def.tokens[k..]
                && interner.as_str(*id) == "_Pragma"
                && decode_cleaned_string_literal(lit).is_some_and(|d| is_inert_u_pragma_decoded(&d))
            {
                k += 4;
                continue;
            }
            match &def.tokens[k] {
                CanonTok::Punct(Punct::Semi | Punct::RBrace | Punct::LBrace) => {
                    saw_non_transparent = true;
                    at_boundary = true;
                }
                CanonTok::Ident(id) if !def.params.contains(id) => {
                    if self.entries.get(id).is_some_and(NameEntry::has_def) {
                        match self.compute_boundary_effect(interner, *id, visiting) {
                            BoundaryEffect::Transparent => {}
                            BoundaryEffect::EndsAtBoundary => {
                                saw_non_transparent = true;
                                at_boundary = true;
                            }
                            BoundaryEffect::NonBoundary => {
                                saw_non_transparent = true;
                                at_boundary = false;
                            }
                        }
                    } else {
                        saw_non_transparent = true;
                        at_boundary = false;
                    }
                }
                _ => {
                    saw_non_transparent = true;
                    at_boundary = false;
                }
            }
            k += 1;
        }
        visiting.remove(&sym);
        if !saw_non_transparent {
            BoundaryEffect::Transparent
        } else if at_boundary {
            BoundaryEffect::EndsAtBoundary
        } else {
            BoundaryEffect::NonBoundary
        }
    }

    fn compute_fixed_braces(
        &self,
        sym: Symbol,
        visiting: &mut FxHashSet<Symbol>,
    ) -> Option<(i32, i32)> {
        let e = self.entries.get(&sym)?;
        if !e.user_def
            || e.platform_def
            || e.cmdline
            || e.any_func_like
            || e.unstable
            || e.paste_star
        {
            return None;
        }
        let def = e.first_canon.as_ref()?;
        if !visiting.insert(sym) {
            return None;
        }
        let mut delta = 0i32;
        let mut min_d = 0i32;
        for tok in &def.tokens {
            match tok {
                CanonTok::Punct(Punct::LBrace) => delta += 1,
                CanonTok::Punct(Punct::RBrace) => {
                    delta -= 1;
                    min_d = min_d.min(delta);
                }
                CanonTok::Ident(id) if self.entries.get(id).is_some_and(NameEntry::has_def) => {
                    let Some((cd, cm)) = self.compute_fixed_braces(*id, visiting) else {
                        visiting.remove(&sym);
                        return None;
                    };
                    min_d = min_d.min(delta + cm);
                    delta += cd;
                }
                _ => {}
            }
        }
        visiting.remove(&sym);
        Some((delta, min_d))
    }

    fn is_unstable(&self, sym: Symbol) -> bool {
        self.all_unstable || self.entries.get(&sym).is_some_and(|e| e.unstable)
    }

    fn unstable_witness(&self, sym: Symbol) -> Option<CondWitness> {
        self.entries.get(&sym).and_then(|e| e.unstable_witness).or(self.all_unstable_witness)
    }
}

/// Kind of inclusion directive encountered during raw lexing.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IncDirKind {
    Include,
    IncludeNext,
    Import,
    Embed,
}

/// Token/directive events collected during Pass 1 for a single user instance.
enum ScanEvent {
    Cond {
        hash: Loc,
        cond_ix: CondIx,
    },
    Include {
        hash: Loc,
        kind: IncDirKind,
        is_header_name: bool,
        operand_idents: Vec<Symbol>,
    },
    InertDir {
        hash: Loc,
    },
    NonInertDir {
        hash: Loc,
    },
    Ident {
        span: Span,
        sym: Symbol,
    },
    Punct {
        punct: Punct,
        hi: Loc,
    },
    StringTok {
        pragma_inert: bool,
    },
    /// Preprocessing number (paste-safe LHS or RHS literal for Rule P).
    PpNumber(Span),
    /// Character literal (paste-safe RHS literal, NOT an LHS pp-number).
    CharLit,
    OtherTok,
    LexError {
        at: Loc,
    },
}

/// One `#define` or `#undef` recorded during Pass 1 (for Rule E provably-dead
/// prior instance exclusion).
#[derive(Clone, Copy)]
struct RawMacroOp {
    hash: Loc,
    sym: Symbol,
    is_define: bool,
    guard_only_cond: Option<CondIx>,
    in_other_cond: bool,
}

/// Finalized `#define` or `#undef` recorded on an `InstanceScan`.
#[derive(Clone, Copy)]
struct MacroOp {
    hash: Loc,
    sym: Symbol,
    is_define: bool,
    /// Outside every conditional except this instance's `sound_guard_opener`.
    unconditional: bool,
}

/// Tracks whether a file instance is wrapped end-to-end by a single top-level
/// `NotTaken` `#ifndef G` or `#if !defined(G)` group (no `#else`/`#elif`, no
/// tokens or other directives outside the group).
#[derive(Clone, Copy, PartialEq, Eq)]
enum WholeFileDeadGuard {
    Start,
    Open(Symbol),
    Closed(Symbol),
    Invalid,
}

/// Temporary Pass-1 scan output for one user file instance.
struct RawInstance {
    base: Loc,
    row_mismatch: bool,
    /// Top-level (`cond_stack` empty) candidate include guard `(opener, macro)`.
    top_guard_candidate: Option<(CondIx, Symbol)>,
    /// Hash location of the first `#define` of `top_guard_candidate`'s macro
    /// standing directly inside the guard's opening group (not nested inside
    /// any inner conditional).
    direct_guard_define_hash: Option<Loc>,
    /// Hash location of the first `#pragma once` outside every conditional in
    /// this file.
    unconditional_pragma_once_hash: Option<Loc>,
    /// If this entire instance is wrapped end-to-end by a single `NotTaken`
    /// `#ifndef G` / `#if !defined(G)` group, `Some(G)`.
    dead_ifndef_guard: Option<Symbol>,
    /// `#define` / `#undef` directives in source order.
    macro_ops: Vec<RawMacroOp>,
    events: Vec<ScanEvent>,
}

/// Finalized query-time facts for one user file instance.
struct InstanceScan {
    /// True if `pp.conds()` rows did not match re-lexed conditional directives.
    row_mismatch: bool,
    /// R1 + R2 + R3 hazards, sorted by `at` (strictly before `query_at`).
    hazards: Vec<Hazard>,
    /// Hazards from unterminated conditional chains (no `#endif` in this
    /// instance), sorted by opener `at`; active for every `at > h.at`
    /// regardless of any `outer` floor.
    unterminated: Vec<Hazard>,
    /// All directive locations in source order (for H1).
    dirs: Vec<DirLoc>,
    /// Conditional rows in source order (for H2).
    cond_rows: Vec<CondRowRecord>,
    /// Fast lookup from `CondIx` to `boundary_ok` (for H2 chain walks).
    cond_boundary: FxHashMap<CondIx, bool>,
    /// Closed conditional chains `(opener_hash, endif_hash)` in this instance.
    closed_chains: Vec<ClosedChain>,
    /// All macro mentions in running text in source order (for H3).
    mentions: Vec<MentionRecord>,
    /// Entered non-TU-system child inclusions in source order (for H4).
    entered_children: Vec<EnteredChild>,
    /// Hash locations of entered TU-scope system headers in source order
    /// (for Rule E provably-dead intervening-header fail-closed checks).
    entered_sys_children: Vec<Loc>,
    /// Guard- or once-skipped `#include` directives in source order (for H4).
    skipped_guard_children: Vec<(Loc, Option<FileId>)>,
    /// Whether this instance's effective last running-text token is a
    /// declaration boundary (`;`, `}`, `EndsAtBoundary`, or none).
    ends_at_boundary: bool,
    /// Top-level raw brace balance (for live `#include` inside a conditional arm).
    top_brace_depth: i32,
    top_brace_min: i32,
    /// True if top-level live text had any `Hot` mention without a fixed brace delta.
    has_opaque_top_hot: bool,
    /// Opener of this instance's sound include guard (confirmed under A4,
    /// Fixed controlling macro, direct `#define` in the guard group; Rule E1).
    sound_guard_opener: Option<CondIx>,
    /// Earliest shield point `σ` in this instance: `#define G` of a sound
    /// guard, or `#pragma once` outside every conditional (Rule E2/E3).
    shield_at: Option<Loc>,
    /// Controlling macro `G` if this entire instance is a `NotTaken` whole-file
    /// `#ifndef G` / `#if !defined(G)` group (Rule E provably-dead exclusion).
    dead_ifndef_guard: Option<Symbol>,
    /// `#define` / `#undef` directives in source order (Rule E provably-dead check).
    macro_ops: Vec<MacroOp>,
    /// Certification assumptions recorded at directive/include sites in source
    /// order (WP-5271).
    assumptions: Vec<(Loc, PlacementAssumptions)>,
    /// Union of all certification assumptions relied upon anywhere in this
    /// instance and its entered children (WP-5271).
    all_assumptions: PlacementAssumptions,
}

impl InstanceScan {
    #[cfg(test)]
    fn first_hazard_in(&self, lo: Loc, at: Loc) -> Option<Hazard> {
        self.first_hazard_in_exempt(lo, at, &[])
    }

    fn first_hazard_in_exempt(&self, lo: Loc, at: Loc, exempt_locs: &[Loc]) -> Option<Hazard> {
        if self.row_mismatch {
            return Some(Hazard { at: Loc::INVALID, witness: None, cause: HazardCause::Other });
        }
        let unterm = self
            .unterminated
            .iter()
            .take_while(|h| h.at < at)
            .find(|h| !exempt_locs.contains(&h.at))
            .copied();
        let start = self.hazards.partition_point(|h| h.at < lo);
        let ordinary = self.hazards[start..]
            .iter()
            .take_while(|h| h.at < at)
            .find(|h| !exempt_locs.contains(&h.at))
            .copied();
        match (unterm, ordinary) {
            (Some(u), Some(o)) => Some(if o.at <= u.at { o } else { u }),
            (a, b) => a.or(b),
        }
    }

    fn first_hazard_any(&self) -> Option<Hazard> {
        if self.row_mismatch {
            return Some(Hazard { at: Loc::INVALID, witness: None, cause: HazardCause::Other });
        }
        self.hazards.first().copied()
    }

    fn assumptions_in(&self, lo: Loc, at: Loc) -> PlacementAssumptions {
        let start = self.assumptions.partition_point(|&(loc, _)| loc < lo);
        let mut out = PlacementAssumptions::NONE;
        for &(loc, a) in &self.assumptions[start..] {
            if loc >= at {
                break;
            }
            out.insert(a);
        }
        out
    }

    fn is_inside_closed_chain_in(&self, loc: Loc, g_lo: Loc, g_hi: Loc) -> bool {
        self.closed_chains.iter().any(|c| {
            g_lo <= c.opener_hash
                && c.opener_hash < loc
                && loc < c.endif_hash
                && c.endif_hash < g_hi
        })
    }
}

/// One user file instance queued for Pass-1 lexing.
struct ScanTarget {
    file: FileId,
    base: Loc,
    in_prefix: bool,
    enclosing_non_guard: Option<CondWitness>,
    enclosing_guard: Option<CondIx>,
}

/// Skipped `#include` queued during Pass 1 for discovery once all live user
/// instances have recorded their candidate include guards.
struct PendingSkippedInc {
    includer_file: FileId,
    hash: Loc,
    parsed_hdr: Option<(String, bool)>,
    ng: Option<CondWitness>,
}

/// Pass-1 deferred guard and `#if`-expression records resolved once the whole
/// unit's definitions have been collected.
#[derive(Default)]
struct Pass1Deferred {
    /// Candidate include guards `(opener, guard_macro_sym)`.
    guard_candidates: Vec<(CondIx, Symbol)>,
    /// Definitions / undefs inside a candidate guard without an enclosing
    /// non-guard conditional `(sym, guard_opener)`.
    defs_in_candidate_guard: Vec<(Symbol, CondIx)>,
    /// Bare identifiers in non-guard `#if`/`#elif` expressions (joined to E if
    /// the identifier has no read definition anywhere in the unit).
    bare_if_idents: Vec<(Symbol, CondWitness)>,
    /// Bare identifiers in `#if`/`#elif` expressions inside skipped `#include`
    /// closures (joined to E if the identifier has no read definition).
    skipped_bare_if_idents: Vec<(Symbol, Option<CondWitness>)>,
    /// Bare identifiers in a candidate guard's `#if` expression (joined to E
    /// only if the guard fails confirmation and the identifier has no def).
    guard_if_idents: Vec<(CondIx, Symbol, CondWitness)>,
    /// Skipped non-`#embed` `#include`/`#include_next`/`#import` sites
    /// `(parent_base, hash)` in user instances (for Rule E).
    skipped_inc_sites: Vec<(Loc, Loc)>,
    /// Skipped `#include` sites queued during Pass 1 for discovery once all
    /// live user instances have recorded their candidate include guards.
    skipped_inc_to_discover: Vec<PendingSkippedInc>,
}

/// Classification of an inclusion site for Rule E (single entry).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SiteKind {
    /// Live `#include`, `#import`, forced include, or TU start whose target
    /// file is fixed across every `C'`.
    Known(FileId),
    /// Skipped `#include`, `#include_next`, unstable/builtin macro-form
    /// operand, or directive with no entered or guard-/once-skipped file.
    Open,
}

/// One inclusion site in the unit (live, skipped, forced, TU-system entering
/// non-system, or TU start), used by Rule E.
#[derive(Clone, Copy, Debug)]
struct IncSite {
    /// Instance base containing this site (`Loc::INVALID` for `-include` /
    /// `-imacros` from `<built-in>`).
    parent_base: Loc,
    /// Expansion location of `#` in `parent_base` (or site key in
    /// `prefix_order` for `-include`/`-imacros`, or `main_base` for TU start).
    hash: Loc,
    /// Entered instance base if this site entered a live instance (used to
    /// exclude `e(f)` itself from `K(f)`).
    entered_base: Option<Loc>,
    /// Whether this site has a fixed known target `g` or is open.
    kind: SiteKind,
}

/// Lazily built, cached configuration-scope index for a finished unit.
pub(crate) struct ConfigScopeIndex {
    /// True when the unit imported a BMI / module image whose macro text is
    /// not present in source buffers (R3 fail-closed).
    has_bmi_image: bool,
    /// Assumption A1: if any read `#define` body spells `defined`, every query
    /// refuses with this witness.
    defined_in_macro: DefinedInMacro,
    /// Finalized per-instance scans keyed by instance base `Loc`.
    instances: FxHashMap<Loc, InstanceScan>,
    /// Instance bases skipped as TU-scope system headers (A2').
    tu_system_instances: FxHashSet<Loc>,
    /// TU-scope system-header instances (and non-system descendants entered
    /// under them) that transitively include a non-system file.
    system_includes_user: FxHashSet<Loc>,
    /// Bases belonging to a prefix file (`-include`/`-imacros`/PCH prefix) or
    /// included from one.
    prefix_bases: FxHashSet<Loc>,
    /// Ordered prefix root keys (PCH prefix main files then `-include` /
    /// `-imacros` sites) for TU-order comparisons in Rule E.
    prefix_order: Vec<Loc>,
    /// All Rule E sites across the unit.
    inc_sites: Vec<IncSite>,
    /// Entered instance bases whose entering site was classified `SiteKind::Known`
    /// (for Rule E0).
    known_entered_bases: FxHashSet<Loc>,
    /// Whether every entered instance of `FileId` ends at a declaration boundary.
    file_ends_at_boundary: FxHashMap<FileId, bool>,
    /// Union of skipped-include assumptions across entered instances of `FileId`.
    file_assumptions: FxHashMap<FileId, PlacementAssumptions>,
    /// Non-prefix live entered user instances of `FileId` that establish a
    /// strict A4 guard shield or unconditional `#pragma once`: `(base, sigma)`.
    file_live_shielded_instances: FxHashMap<FileId, Vec<(Loc, Loc)>>,
    /// Skipped `#include` sites certified non-`Open` for Rule E, with their
    /// certification assumptions `(parent_base, hash, assumptions)`.
    rule_e_skipped_assumptions: Vec<(Loc, Loc, PlacementAssumptions)>,
    /// True if an unanalyzable `push_macro`/`pop_macro` marked all names unstable.
    all_unstable: bool,
    /// Macro names targeted by `push_macro`/`pop_macro`.
    pragma_pushed_or_popped: FxHashSet<Symbol>,
    /// User macro names whose every read definition (live or skipped) is either
    /// empty or a pure `[inline] namespace ... {` opener with no macro/open/
    /// prefix/undef/push-pop taint, mapped to all their read `#define` sites
    /// (for per-arm split-cut paired opener exemption).
    pure_split_openers: FxHashMap<String, Vec<SplitMacroDefSite>>,
    /// User macro names whose every read definition (live or skipped) is either
    /// empty or pure `}+` closing braces with no open/prefix/undef/push-pop
    /// taint, mapped to all their read `#define` sites.
    pure_split_closers: FxHashMap<String, Vec<SplitMacroDefSite>>,
}

/// Bounds for transitive skipped-`#include` lex verification (WP-5271).
/// Exceeding any bound fails closed (treats the skipped `#include` as non-inert).
const MAX_SKIPPED_DEPTH: usize = 64;
const MAX_SKIPPED_FILES: usize = 512;
const MAX_SKIPPED_BYTES: usize = 4 * 1024 * 1024;
const MAX_SKIPPED_TOKENS: usize = 1_000_000;

/// Pass-1 resolution of a skipped `#include` site in a user instance.
enum SkippedIncSiteResolution {
    Opaque,
    NotFound,
    PlatformSystem { sm_file: Option<FileId> },
    UserHeader { root: SkippedTargetKey },
}

/// One `#include` edge encountered while lexing a skipped non-platform header.
#[derive(Clone)]
enum SkippedChildEdge {
    Opaque,
    NotFound,
    PlatformSystem { sm_file: Option<FileId> },
    UserHeader(SkippedTargetKey),
}

/// Pass-1 raw lex output for one unique skipped non-platform header (memoized
/// per canonical [`SkippedTargetKey`]).
struct SkippedFileRaw {
    sm_file: Option<FileId>,
    budget_exceeded: bool,
    has_lex_error: bool,
    events: Vec<ScanEvent>,
    cond_kinds: Vec<CondKind>,
    child_edges: Vec<SkippedChildEdge>,
    macro_ops: Vec<(Symbol, bool)>,
}

/// Compact boundary-effect instruction stream for one skipped header, used to
/// compute exact cycle-safe [`BoundaryEffect`] fixpoints over the skipped
/// include graph.
#[derive(Clone)]
enum BoundaryOp {
    Set(BoundaryEffect),
    Child(SkippedTargetKey),
    PushCond,
    NextArm { is_else: bool },
    PopCond,
}

/// Local (single-file) Phase-2 evaluation of one skipped non-platform header.
struct SkippedFileLocal {
    local_inert: bool,
    live_children: Vec<SkippedTargetKey>,
    direct_sm_files: Vec<FileId>,
    direct_assumptions: PlacementAssumptions,
    boundary_ops: Vec<BoundaryOp>,
}

/// Finalized transitive Phase-2 summary for one skipped non-platform header.
#[derive(Clone)]
struct SkippedFileSummary {
    inert: bool,
    impossible_unresolvable: bool,
    boundary: BoundaryEffect,
    sm_files: Vec<FileId>,
    macro_ops: Vec<(Symbol, bool)>,
    assumptions: PlacementAssumptions,
}

/// Finalized Phase-2 evaluation of one skipped `#include` site in a user instance.
enum SkippedSiteEval {
    Unresolvable,
    PlatformSystem {
        sm_file: Option<FileId>,
    },
    InertUser {
        impossible_unresolvable: bool,
        boundary: BoundaryEffect,
        sm_files: Vec<FileId>,
        macro_ops: Vec<(Symbol, bool)>,
        assumptions: PlacementAssumptions,
    },
    NonInert,
}

/// Memoized, cycle-safe, bounded skipped-`#include` cache shared across Pass 1
/// and Pass 2 of [`ConfigScopeIndex::build`] (WP-5271).
struct SkippedHeaderCache {
    scratch_sm: SourceManager,
    files: FxHashMap<SkippedTargetKey, SkippedFileRaw>,
    visiting: FxHashSet<SkippedTargetKey>,
    sites: FxHashMap<Loc, SkippedIncSiteResolution>,
    files_lexed: usize,
    bytes_lexed: usize,
    tokens_lexed: usize,
}

impl SkippedHeaderCache {
    fn new() -> Self {
        Self {
            scratch_sm: SourceManager::new(),
            files: FxHashMap::default(),
            visiting: FxHashSet::default(),
            sites: FxHashMap::default(),
            files_lexed: 0,
            bytes_lexed: 0,
            tokens_lexed: 0,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn discover_site(
        &mut self,
        sm: &SourceManager,
        lookup: Option<&dyn SkippedIncludeLookup>,
        interner: &Interner,
        opts: LexOptions,
        includer_file: FileId,
        site_hash: Loc,
        header: Option<&(String, bool)>,
        witness: Option<CondWitness>,
        file_guard_sites: &FxHashMap<FileId, (u32, u32)>,
        table: &mut NameTable,
        deferred: &mut Pass1Deferred,
    ) {
        let (Some(lookup), Some((name, angled))) = (lookup, header) else {
            self.sites.insert(site_hash, SkippedIncSiteResolution::Opaque);
            return;
        };
        let includer_name = sm.include_search_name(includer_file);
        let res = match lookup.resolve_skipped(sm, name, *angled, Some(includer_name)) {
            SkippedLookupResult::NotFound => SkippedIncSiteResolution::NotFound,
            SkippedLookupResult::PlatformSystem { sm_file } => {
                SkippedIncSiteResolution::PlatformSystem { sm_file }
            }
            SkippedLookupResult::Opaque => SkippedIncSiteResolution::Opaque,
            SkippedLookupResult::Found(hdr) => {
                let root = hdr.key.clone();
                if self.lex_transitive(
                    sm,
                    lookup,
                    interner,
                    opts,
                    hdr,
                    witness,
                    file_guard_sites,
                    table,
                    deferred,
                    0,
                ) {
                    SkippedIncSiteResolution::UserHeader { root }
                } else {
                    SkippedIncSiteResolution::Opaque
                }
            }
        };
        self.sites.insert(site_hash, res);
    }

    #[allow(clippy::too_many_arguments, clippy::too_many_lines)]
    fn lex_transitive(
        &mut self,
        sm: &SourceManager,
        lookup: &dyn SkippedIncludeLookup,
        interner: &Interner,
        opts: LexOptions,
        hdr: ResolvedSkippedHeader,
        witness: Option<CondWitness>,
        file_guard_sites: &FxHashMap<FileId, (u32, u32)>,
        table: &mut NameTable,
        deferred: &mut Pass1Deferred,
        depth: usize,
    ) -> bool {
        if self.files.contains_key(&hdr.key) || self.visiting.contains(&hdr.key) {
            return true;
        }
        if depth >= MAX_SKIPPED_DEPTH
            || self.files_lexed >= MAX_SKIPPED_FILES
            || self.bytes_lexed.saturating_add(hdr.text.len()) > MAX_SKIPPED_BYTES
            || self.tokens_lexed >= MAX_SKIPPED_TOKENS
        {
            return false;
        }
        let Ok(sfid) = self.scratch_sm.add_virtual(&hdr.search_name, hdr.text.to_string()) else {
            return false;
        };
        let Some(len) = self.scratch_sm.file_len(sfid) else {
            return false;
        };
        let sbase = self.scratch_sm.loc(sfid, 0);
        let own_guard = hdr.sm_file.and_then(|fid| file_guard_sites.get(&fid).copied());
        self.files_lexed += 1;
        self.bytes_lexed += hdr.text.len();
        self.visiting.insert(hdr.key.clone());

        let mut events = Vec::new();
        let mut cond_kinds = Vec::new();
        let mut child_edges = Vec::new();
        let mut macro_ops = Vec::new();
        let mut budget_exceeded = false;
        let mut has_lex_error = false;
        let mut pending_children: Vec<(usize, String, bool)> = Vec::new();

        {
            let mut lexer =
                Lexer::new_in_range(&self.scratch_sm, interner, sfid, 0..len, sbase, opts);
            lexer.set_start_of_line(true);
            lexer.set_keep_comments(false);
            lexer.set_record_comments(false);

            loop {
                let tok = lexer.next();
                let before_errs = events.len();
                drain_lex_errors(&mut lexer, &mut events);
                if events.len() != before_errs {
                    has_lex_error = true;
                }
                if tok.kind == TokKind::Eof {
                    break;
                }
                self.tokens_lexed += 1;
                if self.tokens_lexed > MAX_SKIPPED_TOKENS {
                    budget_exceeded = true;
                    break;
                }
                if tok.kind == TokKind::Punct(Punct::Hash)
                    && tok.flags.contains(TokFlags::START_OF_LINE)
                {
                    let hash = tok.span.lo;
                    let hash_off = self.scratch_sm.offset_of(hash).map(|(_, o)| o);
                    lexer.set_in_directive(true);
                    let dir_tok = lexer.next();
                    match dir_tok.kind {
                        TokKind::Eod | TokKind::Eof => {
                            events.push(ScanEvent::InertDir { hash });
                        }
                        TokKind::PpNumber => {
                            consume_to_eod(&mut lexer, dir_tok.kind);
                            events.push(ScanEvent::InertDir { hash });
                        }
                        TokKind::Identifier(id) => {
                            let kw = interner.as_str(id);
                            if let Some(ck) = parse_cond_kind(kw) {
                                let (tested, bare_if, _) =
                                    scan_cond_tested_names(&mut lexer, interner, ck);
                                let is_own_guard_opener =
                                    own_guard.is_some_and(|(goff, _)| hash_off == Some(goff));
                                if !is_own_guard_opener {
                                    for sym in tested {
                                        table.mark_tested_opt(sym, witness);
                                    }
                                    for sym in bare_if {
                                        deferred.skipped_bare_if_idents.push((sym, witness));
                                    }
                                }
                                cond_kinds.push(ck);
                                events
                                    .push(ScanEvent::Cond { hash, cond_ix: CondIx::from_index(0) });
                            } else {
                                match kw {
                                    "define" => {
                                        let def_phys = hdr.sm_file.zip(hash_off);
                                        let is_own_guard_def = own_guard
                                            .is_some_and(|(_, doff)| hash_off == Some(doff));
                                        let defined_name = parse_user_define_into_table(
                                            &self.scratch_sm,
                                            interner,
                                            &mut lexer,
                                            opts,
                                            table,
                                            false,
                                            false,
                                            !is_own_guard_def,
                                            witness,
                                            None,
                                            def_phys,
                                        );
                                        if let Some(sym) = defined_name {
                                            macro_ops.push((sym, true));
                                            events.push(ScanEvent::InertDir { hash });
                                        } else {
                                            events.push(ScanEvent::NonInertDir { hash });
                                        }
                                    }
                                    "undef" => {
                                        let target = lexer.next();
                                        if let TokKind::Identifier(sym) = target.kind {
                                            table.mark_user_undef(sym, witness);
                                            macro_ops.push((sym, false));
                                        }
                                        consume_to_eod(&mut lexer, target.kind);
                                        events.push(ScanEvent::InertDir { hash });
                                    }
                                    "include" | "include_next" | "import" | "embed" => {
                                        let ik = match kw {
                                            "include" => IncDirKind::Include,
                                            "include_next" => IncDirKind::IncludeNext,
                                            "import" => IncDirKind::Import,
                                            _ => IncDirKind::Embed,
                                        };
                                        let (is_header_name, operand_idents, parsed_hdr) =
                                            scan_include_operand(
                                                &self.scratch_sm,
                                                &mut lexer,
                                                opts,
                                            );
                                        if ik == IncDirKind::Embed {
                                            events.push(ScanEvent::NonInertDir { hash });
                                        } else {
                                            let edge_idx = child_edges.len();
                                            child_edges.push(SkippedChildEdge::Opaque);
                                            if ik == IncDirKind::Include
                                                && let Some((cname, cangled)) = parsed_hdr
                                            {
                                                pending_children.push((edge_idx, cname, cangled));
                                            }
                                            events.push(ScanEvent::Include {
                                                hash,
                                                kind: ik,
                                                is_header_name,
                                                operand_idents,
                                            });
                                        }
                                    }
                                    "pragma" => {
                                        let (inert, _) = scan_pragma_directive(
                                            &self.scratch_sm,
                                            interner,
                                            &mut lexer,
                                            opts,
                                            table,
                                            witness,
                                        );
                                        if inert {
                                            events.push(ScanEvent::InertDir { hash });
                                        } else {
                                            events.push(ScanEvent::NonInertDir { hash });
                                        }
                                    }
                                    "error" | "warning" => {
                                        consume_to_eod(&mut lexer, dir_tok.kind);
                                        let _ = lexer.take_diagnostics();
                                        events.push(ScanEvent::InertDir { hash });
                                    }
                                    "line" => {
                                        consume_to_eod(&mut lexer, dir_tok.kind);
                                        events.push(ScanEvent::InertDir { hash });
                                    }
                                    _ => {
                                        consume_to_eod(&mut lexer, dir_tok.kind);
                                        events.push(ScanEvent::NonInertDir { hash });
                                    }
                                }
                            }
                        }
                        _ => {
                            consume_to_eod(&mut lexer, dir_tok.kind);
                            events.push(ScanEvent::NonInertDir { hash });
                        }
                    }
                    lexer.set_in_directive(false);
                    let before_errs = events.len();
                    drain_lex_errors(&mut lexer, &mut events);
                    if events.len() != before_errs {
                        has_lex_error = true;
                    }
                    continue;
                }

                match tok.kind {
                    TokKind::Identifier(sym) => {
                        table.used_in_body_or_running.insert(sym);
                        if matches!(interner.as_str(sym), "push_macro" | "pop_macro") {
                            table.mark_all_unstable(witness);
                        }
                        events.push(ScanEvent::Ident { span: tok.span, sym });
                    }
                    TokKind::Punct(punct) => {
                        events.push(ScanEvent::Punct { punct, hi: tok.span.hi });
                    }
                    TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                        inspect_string_for_pragma_macro(
                            &self.scratch_sm,
                            interner,
                            tok,
                            opts,
                            table,
                            witness,
                            None,
                        );
                        let pragma_inert =
                            decode_simple_string_literal(&self.scratch_sm, tok, opts)
                                .is_some_and(|d| is_inert_u_pragma_decoded(&d));
                        events.push(ScanEvent::StringTok { pragma_inert });
                    }
                    TokKind::PpNumber => {
                        events.push(ScanEvent::PpNumber(tok.span));
                    }
                    TokKind::CharLit(_) => {
                        events.push(ScanEvent::CharLit);
                    }
                    TokKind::Unknown => {
                        has_lex_error = true;
                        events.push(ScanEvent::LexError { at: tok.span.lo });
                    }
                    _ => {
                        events.push(ScanEvent::OtherTok);
                    }
                }
            }
        }

        if !budget_exceeded {
            for (edge_idx, cname, cangled) in pending_children {
                let edge = match lookup.resolve_skipped(sm, &cname, cangled, Some(&hdr.search_name))
                {
                    SkippedLookupResult::NotFound => SkippedChildEdge::NotFound,
                    SkippedLookupResult::PlatformSystem { sm_file } => {
                        SkippedChildEdge::PlatformSystem { sm_file }
                    }
                    SkippedLookupResult::Opaque => SkippedChildEdge::Opaque,
                    SkippedLookupResult::Found(chdr) => {
                        let ckey = chdr.key.clone();
                        if self.lex_transitive(
                            sm,
                            lookup,
                            interner,
                            opts,
                            chdr,
                            witness,
                            file_guard_sites,
                            table,
                            deferred,
                            depth + 1,
                        ) {
                            SkippedChildEdge::UserHeader(ckey)
                        } else {
                            SkippedChildEdge::Opaque
                        }
                    }
                };
                child_edges[edge_idx] = edge;
            }
        }

        self.visiting.remove(&hdr.key);
        self.files.insert(
            hdr.key,
            SkippedFileRaw {
                sm_file: hdr.sm_file,
                budget_exceeded,
                has_lex_error,
                events,
                cond_kinds,
                child_edges,
                macro_ops,
            },
        );
        !budget_exceeded
    }

    #[allow(clippy::too_many_lines)]
    fn evaluate_all(
        &self,
        interner: &Interner,
        opts: LexOptions,
        table: &NameTable,
        pragma_op_sym: Symbol,
        va_opt_sym: Symbol,
        defined_sym: Symbol,
    ) -> FxHashMap<Loc, SkippedSiteEval> {
        if self.sites.is_empty() {
            return FxHashMap::default();
        }

        // Step 2a: compute `impossible_map` via monotone fixpoint over
        // top-level (cond_depth == 0) `NotFound` / `UserHeader` edges.
        let mut top_level_children: FxHashMap<&SkippedTargetKey, Vec<&SkippedTargetKey>> =
            FxHashMap::default();
        let mut impossible_map: FxHashMap<&SkippedTargetKey, bool> = FxHashMap::default();
        let mut cond_balanced: FxHashMap<&SkippedTargetKey, bool> = FxHashMap::default();

        for (key, raw) in &self.files {
            let mut depth = 0usize;
            let mut balanced = !raw.budget_exceeded && !raw.has_lex_error;
            let mut direct_not_found = false;
            let mut top_children = Vec::new();
            let mut c_idx = 0usize;
            let mut e_idx = 0usize;
            for ev in &raw.events {
                match ev {
                    ScanEvent::Cond { .. } => {
                        let ck = raw.cond_kinds[c_idx];
                        c_idx += 1;
                        match ck {
                            CondKind::If | CondKind::Ifdef | CondKind::Ifndef => depth += 1,
                            CondKind::Elif
                            | CondKind::Elifdef
                            | CondKind::Elifndef
                            | CondKind::Else => {
                                if depth == 0 {
                                    balanced = false;
                                }
                            }
                            CondKind::Endif => {
                                if depth == 0 {
                                    balanced = false;
                                } else {
                                    depth -= 1;
                                }
                            }
                        }
                    }
                    ScanEvent::Include { .. } => {
                        let edge = &raw.child_edges[e_idx];
                        e_idx += 1;
                        if depth == 0 {
                            match edge {
                                SkippedChildEdge::NotFound => direct_not_found = true,
                                SkippedChildEdge::UserHeader(ck) => top_children.push(ck),
                                SkippedChildEdge::Opaque
                                | SkippedChildEdge::PlatformSystem { .. } => {}
                            }
                        }
                    }
                    _ => {}
                }
            }
            if depth != 0 {
                balanced = false;
            }
            cond_balanced.insert(key, balanced);
            impossible_map.insert(key, balanced && direct_not_found);
            top_level_children.insert(key, top_children);
        }

        loop {
            let mut changed = false;
            for (key, children) in &top_level_children {
                if !cond_balanced.get(key).copied().unwrap_or(false)
                    || impossible_map.get(key).copied().unwrap_or(false)
                {
                    continue;
                }
                if children.iter().any(|ck| impossible_map.get(ck).copied().unwrap_or(false)) {
                    impossible_map.insert(key, true);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // Step 2b: evaluate each unique skipped file locally (ONCE per file)
        // against the finalized `NameTable`.
        let mut local_eval: FxHashMap<&SkippedTargetKey, SkippedFileLocal> = FxHashMap::default();
        for (key, raw) in &self.files {
            local_eval.insert(
                key,
                eval_skipped_file_local(
                    &self.scratch_sm,
                    interner,
                    opts,
                    table,
                    pragma_op_sym,
                    va_opt_sym,
                    defined_sym,
                    raw,
                    &impossible_map,
                ),
            );
        }

        // Step 2c: exact monotone fixpoint for `BoundaryEffect` over the
        // skipped include graph (starts at conservative `NonBoundary`).
        let mut boundary_map: FxHashMap<&SkippedTargetKey, BoundaryEffect> = self
            .files
            .keys()
            .map(|k| {
                let init = if impossible_map.get(k).copied().unwrap_or(false) {
                    BoundaryEffect::Transparent
                } else {
                    BoundaryEffect::NonBoundary
                };
                (k, init)
            })
            .collect();
        loop {
            let mut changed = false;
            for (key, local) in &local_eval {
                if impossible_map.get(key).copied().unwrap_or(false) || !local.local_inert {
                    continue;
                }
                let next = eval_boundary_ops(&local.boundary_ops, &boundary_map);
                let prev = boundary_map[key];
                if next != prev && boundary_rank(next) > boundary_rank(prev) {
                    boundary_map.insert(key, next);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }

        // Step 2d: memoize transitive `SkippedFileSummary` per root key.
        let mut summaries: FxHashMap<&SkippedTargetKey, SkippedFileSummary> = FxHashMap::default();
        let mut results: FxHashMap<Loc, SkippedSiteEval> = FxHashMap::default();
        for (&hash, res) in &self.sites {
            let eval = match res {
                SkippedIncSiteResolution::Opaque => SkippedSiteEval::NonInert,
                SkippedIncSiteResolution::NotFound => SkippedSiteEval::Unresolvable,
                SkippedIncSiteResolution::PlatformSystem { sm_file } => {
                    SkippedSiteEval::PlatformSystem { sm_file: *sm_file }
                }
                SkippedIncSiteResolution::UserHeader { root } => {
                    let summary = summaries
                        .entry(root)
                        .or_insert_with(|| {
                            build_skipped_file_summary(
                                root,
                                &self.files,
                                &local_eval,
                                &impossible_map,
                                &boundary_map,
                            )
                        })
                        .clone();
                    if summary.inert {
                        SkippedSiteEval::InertUser {
                            impossible_unresolvable: summary.impossible_unresolvable,
                            boundary: summary.boundary,
                            sm_files: summary.sm_files,
                            macro_ops: summary.macro_ops,
                            assumptions: summary.assumptions,
                        }
                    } else {
                        SkippedSiteEval::NonInert
                    }
                }
            };
            results.insert(hash, eval);
        }
        results
    }
}

fn boundary_rank(b: BoundaryEffect) -> u8 {
    match b {
        BoundaryEffect::NonBoundary => 0,
        BoundaryEffect::Transparent => 1,
        BoundaryEffect::EndsAtBoundary => 2,
    }
}

fn seq_boundary(a: BoundaryEffect, b: BoundaryEffect) -> BoundaryEffect {
    match b {
        BoundaryEffect::Transparent => a,
        BoundaryEffect::EndsAtBoundary => BoundaryEffect::EndsAtBoundary,
        BoundaryEffect::NonBoundary => BoundaryEffect::NonBoundary,
    }
}

fn join_boundary(a: BoundaryEffect, b: BoundaryEffect) -> BoundaryEffect {
    match (a, b) {
        (BoundaryEffect::NonBoundary, _) | (_, BoundaryEffect::NonBoundary) => {
            BoundaryEffect::NonBoundary
        }
        (BoundaryEffect::EndsAtBoundary, BoundaryEffect::EndsAtBoundary) => {
            BoundaryEffect::EndsAtBoundary
        }
        _ => BoundaryEffect::Transparent,
    }
}

fn eval_boundary_ops(
    ops: &[BoundaryOp],
    boundary_map: &FxHashMap<&SkippedTargetKey, BoundaryEffect>,
) -> BoundaryEffect {
    struct BFrame {
        entry: BoundaryEffect,
        joined: Option<BoundaryEffect>,
        has_else: bool,
    }
    let mut cur = BoundaryEffect::Transparent;
    let mut stack: Vec<BFrame> = Vec::new();
    for op in ops {
        match op {
            BoundaryOp::Set(b) => cur = seq_boundary(cur, *b),
            BoundaryOp::Child(k) => {
                let cb = boundary_map.get(k).copied().unwrap_or(BoundaryEffect::NonBoundary);
                cur = seq_boundary(cur, cb);
            }
            BoundaryOp::PushCond => {
                stack.push(BFrame { entry: cur, joined: None, has_else: false });
            }
            BoundaryOp::NextArm { is_else } => {
                if let Some(frame) = stack.last_mut() {
                    frame.joined = Some(match frame.joined {
                        Some(prev) => join_boundary(prev, cur),
                        None => cur,
                    });
                    if *is_else {
                        frame.has_else = true;
                    }
                    cur = frame.entry;
                } else {
                    return BoundaryEffect::NonBoundary;
                }
            }
            BoundaryOp::PopCond => {
                if let Some(frame) = stack.pop() {
                    let mut out = match frame.joined {
                        Some(prev) => join_boundary(prev, cur),
                        None => cur,
                    };
                    if !frame.has_else {
                        out = join_boundary(out, frame.entry);
                    }
                    cur = out;
                } else {
                    return BoundaryEffect::NonBoundary;
                }
            }
        }
    }
    if !stack.is_empty() {
        return BoundaryEffect::NonBoundary;
    }
    cur
}

#[allow(clippy::struct_excessive_bools)]
struct SkippedCondFrame {
    brace_depth: i32,
    brace_min: i32,
    arm_non_inert: bool,
    arm_has_lex_error: bool,
    arm_impossible_unresolvable: bool,
    arm_children: Vec<SkippedTargetKey>,
    arm_sm_files: Vec<FileId>,
    arm_assumptions: PlacementAssumptions,
    arm_bops_start: usize,
    chain_non_inert: bool,
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn eval_skipped_file_local(
    scratch_sm: &SourceManager,
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    pragma_op_sym: Symbol,
    va_opt_sym: Symbol,
    defined_sym: Symbol,
    raw: &SkippedFileRaw,
    impossible_map: &FxHashMap<&SkippedTargetKey, bool>,
) -> SkippedFileLocal {
    let mut direct_sm_files = Vec::new();
    if let Some(f) = raw.sm_file {
        direct_sm_files.push(f);
    }
    if raw.budget_exceeded {
        return SkippedFileLocal {
            local_inert: false,
            live_children: Vec::new(),
            direct_sm_files,
            direct_assumptions: PlacementAssumptions::NONE,
            boundary_ops: vec![BoundaryOp::Set(BoundaryEffect::NonBoundary)],
        };
    }

    let mut top_non_inert = raw.has_lex_error;
    let mut top_brace_depth = 0i32;
    let mut top_brace_min = 0i32;
    let mut live_children: Vec<SkippedTargetKey> = Vec::new();
    let mut direct_assumptions = PlacementAssumptions::NONE;
    let mut boundary_ops: Vec<BoundaryOp> = Vec::new();
    let mut stack: Vec<SkippedCondFrame> = Vec::new();

    let mut c_idx = 0usize;
    let mut e_idx = 0usize;
    let events = &raw.events;
    let mut i = 0usize;

    let finish_skipped_arm =
        |frame: &mut SkippedCondFrame,
         boundary_ops: &mut Vec<BoundaryOp>,
         live_children: &mut Vec<SkippedTargetKey>,
         direct_sm_files: &mut Vec<FileId>,
         direct_assumptions: &mut PlacementAssumptions| {
            if frame.arm_impossible_unresolvable && !frame.arm_has_lex_error {
                // Impossible arm under A1/A3'-unresolvable: discard its local
                // non-inert markers and treat its boundary effect as Transparent.
                boundary_ops.truncate(frame.arm_bops_start);
                direct_assumptions.insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                return;
            }
            if frame.arm_non_inert || frame.brace_depth != 0 || frame.brace_min < 0 {
                frame.chain_non_inert = true;
            }
            live_children.append(&mut frame.arm_children);
            direct_sm_files.append(&mut frame.arm_sm_files);
            direct_assumptions.insert(frame.arm_assumptions);
        };

    while i < events.len() {
        match &events[i] {
            ScanEvent::Cond { .. } => {
                let ck = raw.cond_kinds[c_idx];
                c_idx += 1;
                match ck {
                    CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                        boundary_ops.push(BoundaryOp::PushCond);
                        let arm_bops_start = boundary_ops.len();
                        stack.push(SkippedCondFrame {
                            brace_depth: 0,
                            brace_min: 0,
                            arm_non_inert: false,
                            arm_has_lex_error: false,
                            arm_impossible_unresolvable: false,
                            arm_children: Vec::new(),
                            arm_sm_files: Vec::new(),
                            arm_assumptions: PlacementAssumptions::NONE,
                            arm_bops_start,
                            chain_non_inert: false,
                        });
                    }
                    CondKind::Elif | CondKind::Elifdef | CondKind::Elifndef | CondKind::Else => {
                        if let Some(frame) = stack.last_mut() {
                            finish_skipped_arm(
                                frame,
                                &mut boundary_ops,
                                &mut live_children,
                                &mut direct_sm_files,
                                &mut direct_assumptions,
                            );
                            boundary_ops
                                .push(BoundaryOp::NextArm { is_else: ck == CondKind::Else });
                            frame.brace_depth = 0;
                            frame.brace_min = 0;
                            frame.arm_non_inert = false;
                            frame.arm_has_lex_error = false;
                            frame.arm_impossible_unresolvable = false;
                            frame.arm_children.clear();
                            frame.arm_sm_files.clear();
                            frame.arm_assumptions = PlacementAssumptions::NONE;
                            frame.arm_bops_start = boundary_ops.len();
                        } else {
                            top_non_inert = true;
                        }
                    }
                    CondKind::Endif => {
                        if let Some(mut frame) = stack.pop() {
                            finish_skipped_arm(
                                &mut frame,
                                &mut boundary_ops,
                                &mut live_children,
                                &mut direct_sm_files,
                                &mut direct_assumptions,
                            );
                            boundary_ops.push(BoundaryOp::PopCond);
                            if frame.chain_non_inert {
                                if let Some(outer) = stack.last_mut() {
                                    outer.arm_non_inert = true;
                                } else {
                                    top_non_inert = true;
                                }
                            }
                        } else {
                            top_non_inert = true;
                        }
                    }
                }
                i += 1;
            }
            ScanEvent::Include { .. } => {
                let edge = &raw.child_edges[e_idx];
                e_idx += 1;
                match edge {
                    SkippedChildEdge::Opaque => {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_non_inert = true;
                        } else {
                            top_non_inert = true;
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    }
                    SkippedChildEdge::NotFound => {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_impossible_unresolvable = true;
                            frame.arm_assumptions.insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                        } else {
                            direct_assumptions.insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                        }
                    }
                    SkippedChildEdge::PlatformSystem { sm_file } => {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_assumptions.insert(PlacementAssumptions::A2_PLATFORM);
                            if let Some(f) = *sm_file {
                                frame.arm_sm_files.push(f);
                            }
                        } else {
                            direct_assumptions.insert(PlacementAssumptions::A2_PLATFORM);
                            if let Some(f) = *sm_file {
                                direct_sm_files.push(f);
                            }
                        }
                    }
                    SkippedChildEdge::UserHeader(ck) => {
                        let child_imp = impossible_map.get(ck).copied().unwrap_or(false);
                        if child_imp {
                            if let Some(frame) = stack.last_mut() {
                                frame.arm_impossible_unresolvable = true;
                                frame
                                    .arm_assumptions
                                    .insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                            } else {
                                direct_assumptions.insert(PlacementAssumptions::A1_A3_UNRESOLVABLE);
                            }
                        } else {
                            if let Some(frame) = stack.last_mut() {
                                frame.arm_children.push(ck.clone());
                                frame
                                    .arm_assumptions
                                    .insert(PlacementAssumptions::R1_TRANSITIVE_LEX);
                            } else {
                                live_children.push(ck.clone());
                                direct_assumptions.insert(PlacementAssumptions::R1_TRANSITIVE_LEX);
                            }
                            boundary_ops.push(BoundaryOp::Child(ck.clone()));
                        }
                    }
                }
                i += 1;
            }
            ScanEvent::InertDir { .. } => {
                i += 1;
            }
            ScanEvent::NonInertDir { .. } => {
                if let Some(frame) = stack.last_mut() {
                    frame.arm_non_inert = true;
                } else {
                    top_non_inert = true;
                }
                i += 1;
            }
            ScanEvent::LexError { .. } => {
                if let Some(frame) = stack.last_mut() {
                    frame.arm_has_lex_error = true;
                    frame.arm_non_inert = true;
                } else {
                    top_non_inert = true;
                }
                boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                i += 1;
            }
            &ScanEvent::Punct { punct, .. } => {
                match punct {
                    Punct::LBrace => {
                        if let Some(frame) = stack.last_mut() {
                            frame.brace_depth += 1;
                        } else {
                            top_brace_depth += 1;
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::EndsAtBoundary));
                    }
                    Punct::RBrace => {
                        if let Some(frame) = stack.last_mut() {
                            frame.brace_depth -= 1;
                            frame.brace_min = frame.brace_min.min(frame.brace_depth);
                        } else {
                            top_brace_depth -= 1;
                            top_brace_min = top_brace_min.min(top_brace_depth);
                        }
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::EndsAtBoundary));
                    }
                    Punct::Semi => {
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::EndsAtBoundary));
                    }
                    _ => {
                        boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    }
                }
                i += 1;
            }
            ScanEvent::StringTok { .. }
            | ScanEvent::PpNumber(_)
            | ScanEvent::CharLit
            | ScanEvent::OtherTok => {
                boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                i += 1;
            }
            &ScanEvent::Ident { sym, .. } => {
                if sym == pragma_op_sym
                    && let [
                        ScanEvent::Punct { punct: Punct::LParen, .. },
                        ScanEvent::StringTok { pragma_inert },
                        ScanEvent::Punct { punct: Punct::RParen, .. },
                        ..,
                    ] = &events[i + 1..]
                {
                    if !*pragma_inert {
                        if let Some(frame) = stack.last_mut() {
                            frame.arm_non_inert = true;
                        } else {
                            top_non_inert = true;
                        }
                    }
                    i += 4;
                    continue;
                }

                let Some(entry) = table.entries.get(&sym).filter(|e| e.has_def() || e.is_open())
                else {
                    boundary_ops.push(BoundaryOp::Set(BoundaryEffect::NonBoundary));
                    i += 1;
                    continue;
                };

                let mut is_hot = entry.hot;
                let mut is_unstable = entry.unstable || table.all_unstable;

                let mut next_i = i + 1;
                let mut num_groups = 0u32;
                let mut all_groups_literal_only = true;
                let mut first_group_pp_mask = 0u64;
                let mut first_group_all_pp = false;
                let mut arg_hot = false;
                let mut arg_unstable = false;
                let mut arg_stopped = false;
                while matches!(
                    events.get(next_i),
                    Some(ScanEvent::Punct { punct: Punct::LParen, .. })
                ) {
                    num_groups += 1;
                    let arg_scan = scan_macro_group(events, next_i, table, va_opt_sym);
                    next_i = arg_scan.end_i;
                    if num_groups == 1 {
                        first_group_pp_mask = arg_scan.piece_pp_mask;
                        first_group_all_pp = arg_scan.all_pieces_end_pp_number;
                    }
                    all_groups_literal_only &= arg_scan.literal_only;
                    if arg_scan.hot_cause.is_some() {
                        arg_hot = true;
                        is_hot = true;
                    }
                    if arg_scan.has_unstable {
                        arg_unstable = true;
                        is_unstable = true;
                    }
                    if arg_scan.stopped_early {
                        arg_stopped = true;
                        break;
                    }
                }

                let static_paste_closed = entry.static_paste_eligible
                    && !arg_hot
                    && !arg_unstable
                    && !arg_stopped
                    && entry.first_canon.as_ref().is_some_and(|canon| {
                        eval_static_paste_mention(
                            scratch_sm,
                            interner,
                            opts,
                            table,
                            pragma_op_sym,
                            va_opt_sym,
                            defined_sym,
                            canon,
                            events,
                            i + 1,
                            num_groups,
                        )
                    });
                if static_paste_closed {
                    is_hot = false;
                    is_unstable = false;
                } else if entry.paste_star {
                    let closed = !entry.unclosable_paste
                        && if num_groups == 0 {
                            !entry.any_func_like
                        } else if entry.paste_lhs_all {
                            num_groups == 1 && all_groups_literal_only && first_group_all_pp
                        } else if entry.paste_lhs_params != 0 {
                            num_groups == 1
                                && all_groups_literal_only
                                && (first_group_pp_mask & entry.paste_lhs_params)
                                    == entry.paste_lhs_params
                        } else {
                            all_groups_literal_only
                        };
                    if !closed {
                        is_hot = true;
                    }
                }

                if is_hot {
                    if let Some(frame) = stack.last_mut() {
                        frame.arm_non_inert = true;
                    } else {
                        top_non_inert = true;
                    }
                }

                let beff = if !is_unstable && !entry.paste_star {
                    entry.boundary_effect
                } else {
                    BoundaryEffect::NonBoundary
                };
                if beff != BoundaryEffect::Transparent {
                    boundary_ops.push(BoundaryOp::Set(beff));
                }

                i = next_i;
            }
        }
    }

    let local_inert =
        !top_non_inert && stack.is_empty() && top_brace_depth == 0 && top_brace_min >= 0;

    SkippedFileLocal {
        local_inert,
        live_children,
        direct_sm_files,
        direct_assumptions,
        boundary_ops,
    }
}

fn build_skipped_file_summary(
    root: &SkippedTargetKey,
    files: &FxHashMap<SkippedTargetKey, SkippedFileRaw>,
    local_eval: &FxHashMap<&SkippedTargetKey, SkippedFileLocal>,
    impossible_map: &FxHashMap<&SkippedTargetKey, bool>,
    boundary_map: &FxHashMap<&SkippedTargetKey, BoundaryEffect>,
) -> SkippedFileSummary {
    if impossible_map.get(root).copied().unwrap_or(false) {
        return SkippedFileSummary {
            inert: true,
            impossible_unresolvable: true,
            boundary: BoundaryEffect::Transparent,
            sm_files: Vec::new(),
            macro_ops: Vec::new(),
            assumptions: PlacementAssumptions::A1_A3_UNRESOLVABLE,
        };
    }

    let mut visited: FxHashSet<&SkippedTargetKey> = FxHashSet::default();
    let mut worklist: Vec<&SkippedTargetKey> = vec![root];
    let mut inert = true;
    let mut sm_files_set: FxHashSet<FileId> = FxHashSet::default();
    let mut macro_ops: Vec<(Symbol, bool)> = Vec::new();
    let mut assumptions = PlacementAssumptions::R1_TRANSITIVE_LEX;

    while let Some(k) = worklist.pop() {
        if !visited.insert(k) {
            continue;
        }
        let (Some(raw), Some(loc)) = (files.get(k), local_eval.get(k)) else {
            inert = false;
            break;
        };
        if !loc.local_inert {
            inert = false;
            break;
        }
        assumptions.insert(loc.direct_assumptions);
        for &f in &loc.direct_sm_files {
            sm_files_set.insert(f);
        }
        macro_ops.extend(raw.macro_ops.iter().copied());
        for ck in &loc.live_children {
            if !visited.contains(ck) {
                worklist.push(ck);
            }
        }
    }

    let boundary = if inert {
        boundary_map.get(root).copied().unwrap_or(BoundaryEffect::NonBoundary)
    } else {
        BoundaryEffect::NonBoundary
    };

    SkippedFileSummary {
        inert,
        impossible_unresolvable: false,
        boundary,
        sm_files: sm_files_set.into_iter().collect(),
        macro_ops,
        assumptions,
    }
}

impl ConfigScopeIndex {
    #[allow(clippy::too_many_lines)]
    fn build(ast: &Ast, sm: &SourceManager, pp: &PpRecord, index: &PlacementIndex) -> Self {
        let Some(opts) = ast.placement_lex_options else {
            return Self {
                has_bmi_image: true,
                defined_in_macro: DefinedInMacro::Absent,
                instances: FxHashMap::default(),
                tu_system_instances: FxHashSet::default(),
                system_includes_user: FxHashSet::default(),
                prefix_bases: FxHashSet::default(),
                prefix_order: Vec::new(),
                inc_sites: Vec::new(),
                known_entered_bases: FxHashSet::default(),
                file_ends_at_boundary: FxHashMap::default(),
                file_assumptions: FxHashMap::default(),
                file_live_shielded_instances: FxHashMap::default(),
                rule_e_skipped_assumptions: Vec::new(),
                all_unstable: true,
                pragma_pushed_or_popped: FxHashSet::default(),
                pure_split_openers: FxHashMap::default(),
                pure_split_closers: FxHashMap::default(),
            };
        };

        let has_bmi_image = !pp.images().is_empty();

        // Pre-bucket `pp.conds()` by instance base `Loc`.
        let mut conds_by_base: FxHashMap<Loc, Vec<CondIx>> = FxHashMap::default();
        for (i, row) in pp.conds().iter().enumerate() {
            if let Some((b, _)) = sm.entry_bounds(row.hash) {
                conds_by_base.entry(b).or_default().push(CondIx::from_index(i));
            }
        }

        // Map `#include` directive expansion `#` Loc -> index in `pp.incs()`.
        let mut inc_by_hash: FxHashMap<Loc, usize> = FxHashMap::default();
        for (i, inc) in pp.incs().iter().enumerate() {
            if inc.kind != IncKind::CommandLine && inc.kind != IncKind::HeaderImport {
                inc_by_hash.entry(sm.expansion_loc(inc.hash)).or_insert(i);
            }
        }

        // Track prefix main files and command-line `-include`/`-imacros` bases
        // in TU order.
        let mut prefix_order: Vec<Loc> = Vec::new();
        let prefix_set: FxHashSet<Loc> = pp
            .prefix_main_files()
            .iter()
            .map(|&f| {
                let b = sm.loc(f, 0);
                prefix_order.push(b);
                b
            })
            .collect();
        let mut cmdline_bases: FxHashSet<Loc> = FxHashSet::default();
        for inc in pp.incs() {
            if inc.kind == IncKind::CommandLine {
                let key = match inc.outcome {
                    IncOutcome::Entered { base } => {
                        cmdline_bases.insert(base);
                        base
                    }
                    _ => inc.hash,
                };
                if !prefix_order.contains(&key) {
                    prefix_order.push(key);
                }
            }
        }

        let interner = Interner::new();
        let mut table = NameTable::new();
        let mut deferred = Pass1Deferred::default();

        // Pass 1a: lex `<built-in>` virtual buffers. Predefines before
        // `<command line>` (and after `# 1 "<built-in>" 2`) are platform text
        // (A2'); definitions/undefs inside `<command line>` are `-D`/`-U` (A3').
        for file in sm.file_ids() {
            if sm.is_virtual(file) && sm.file_name(file) == "<built-in>" {
                lex_builtin_buffer(sm, &interner, file, opts, &mut table);
            }
        }

        // Collect all user and TU-scope system-header instances, and detect
        // any TU-scope system header that transitively includes a non-system file.
        let mut to_scan: Vec<ScanTarget> = Vec::new();
        let mut sys_files: Vec<(FileId, Loc)> = Vec::new();
        let mut seen_bases: FxHashSet<Loc> = FxHashSet::default();
        let mut tu_system_instances: FxHashSet<Loc> = FxHashSet::default();
        let mut system_includes_user: FxHashSet<Loc> = FxHashSet::default();
        let mut seen_sys_files: FxHashSet<FileId> = FxHashSet::default();
        let mut prefix_bases: FxHashSet<Loc> = FxHashSet::default();

        if let Some(main) = pp.main_file() {
            let base = sm.loc(main, 0);
            if seen_bases.insert(base) {
                to_scan.push(ScanTarget {
                    file: main,
                    base,
                    in_prefix: false,
                    enclosing_non_guard: None,
                    enclosing_guard: None,
                });
            }
        }
        for &pf in pp.prefix_main_files() {
            let base = sm.loc(pf, 0);
            if sm.is_in_system_header(base) {
                tu_system_instances.insert(base);
                if seen_sys_files.insert(pf) {
                    sys_files.push((pf, base));
                }
            } else if seen_bases.insert(base) {
                prefix_bases.insert(base);
                to_scan.push(ScanTarget {
                    file: pf,
                    base,
                    in_prefix: true,
                    enclosing_non_guard: None,
                    enclosing_guard: None,
                });
            }
        }
        for inc in pp.incs() {
            if inc.kind == IncKind::Embed {
                continue;
            }
            // Check if this live inclusion sits inside a TU-scope system header
            // (or inside an already-tainted descendant of one) and resolved to
            // a non-system file: if so, mark the whole TU-system ancestor chain
            // (and this entered base, if entered) as `system_includes_user`.
            let parent_base_opt = inc.parent().and_then(|pi| match pp.inc(pi).outcome {
                IncOutcome::Entered { base } => Some(base),
                _ => None,
            });
            let under_tu_sys = parent_base_opt.is_some_and(|pb| {
                tu_system_instances.contains(&pb) || system_includes_user.contains(&pb)
            });
            if under_tu_sys
                && (!inc.resolved_system
                    || parent_base_opt.is_some_and(|pb| system_includes_user.contains(&pb)))
                && matches!(
                    inc.outcome,
                    IncOutcome::Entered { .. }
                        | IncOutcome::SkippedGuard { .. }
                        | IncOutcome::SkippedOnce
                )
            {
                if let IncOutcome::Entered { base } = inc.outcome {
                    system_includes_user.insert(base);
                }
                let mut p_opt = inc.parent();
                while let Some(pi) = p_opt {
                    let pinc = pp.inc(pi);
                    if let IncOutcome::Entered { base: pbase } = pinc.outcome
                        && (tu_system_instances.contains(&pbase)
                            || system_includes_user.contains(&pbase))
                    {
                        system_includes_user.insert(pbase);
                    }
                    p_opt = pinc.parent();
                }
            }

            let (Some(file), IncOutcome::Entered { base }) = (inc.file, inc.outcome) else {
                continue;
            };
            if (under_tu_sys && inc.resolved_system)
                || is_tu_system_header(sm, index, inc.kind, inc.hash, base, inc.resolved_system)
            {
                tu_system_instances.insert(base);
                if seen_sys_files.insert(file) {
                    sys_files.push((file, base));
                }
                continue;
            }
            if !seen_bases.insert(base) {
                continue;
            }
            let in_prefix =
                is_in_prefix_chain(sm, index, &prefix_set, &cmdline_bases, inc.kind, base);
            if in_prefix {
                prefix_bases.insert(base);
            }
            let (enclosing_non_guard, enclosing_guard) =
                enclosing_cond_on_include_stack(sm, pp, index, base);
            to_scan.push(ScanTarget {
                file,
                base,
                in_prefix,
                enclosing_non_guard,
                enclosing_guard,
            });
        }

        // Pass 1b (platform): read `#define` lines from TU-scope system headers
        // into `NameTable` (no conditional stack, row matching, `#undef`, or
        // pragma scanning; platform names are always unstable under A2').
        for (file, base) in &sys_files {
            lex_system_header_into_table(sm, &interner, *file, *base, opts, &mut table);
        }

        // Pass 1b (user): lex every user instance, cross-check `pp.conds()`,
        // collect E (tested names in non-guard conditionals) and user defs.
        // A recursive re-entry of a file whose outer instance has already
        // executed its direct guard `#define` is skipped by the guard in this
        // run (`NotTaken` wrapping the file), equivalent to `SkippedGuard`.
        let mut raw_instances: Vec<RawInstance> = Vec::with_capacity(to_scan.len());
        let mut open_guards: FxHashMap<Loc, (FileId, CondIx, Symbol, Loc)> = FxHashMap::default();
        let mut guard_skipped_reentries: Vec<(Loc, CondIx, Symbol)> = Vec::new();
        for t in to_scan {
            let expected = conds_by_base.get(&t.base).map_or(&[][..], Vec::as_slice);
            if let Some((outer_opener, gsym)) =
                find_guard_skipped_reentry(sm, pp, index, t.file, t.base, expected, &open_guards)
            {
                guard_skipped_reentries.push((t.base, outer_opener, gsym));
                continue;
            }
            let raw = lex_user_instance(
                sm,
                pp,
                &interner,
                t.file,
                t.base,
                opts,
                t.in_prefix,
                t.enclosing_non_guard,
                t.enclosing_guard,
                expected,
                &mut table,
                &mut deferred,
            );
            if let (Some((opener, gsym)), Some(def_hash)) =
                (raw.top_guard_candidate, raw.direct_guard_define_hash)
            {
                open_guards.insert(t.base, (t.file, opener, gsym, def_hash));
            }
            raw_instances.push(raw);
        }

        // Collect every live user file's candidate include-guard `(opener_off,
        // define_off)` so transitive lexing of a skipped `#include` that
        // reaches a live guarded file preserves that file's own include guard.
        let mut file_guard_sites: FxHashMap<FileId, (u32, u32)> = FxHashMap::default();
        for raw in &raw_instances {
            if let (Some((opener, _)), Some(def_hash)) =
                (raw.top_guard_candidate, raw.direct_guard_define_hash)
                && let (Some((fid, opener_off)), Some((dfid, def_off))) =
                    (sm.offset_of(pp.cond(opener).hash), sm.offset_of(def_hash))
                && fid == dfid
            {
                file_guard_sites.insert(fid, (opener_off, def_off));
            }
        }
        let mut skipped_cache = SkippedHeaderCache::new();
        let skipped_lookup = pp.skipped_include_lookup().map(AsRef::as_ref);
        let skipped_to_discover = std::mem::take(&mut deferred.skipped_inc_to_discover);
        for pending in skipped_to_discover {
            skipped_cache.discover_site(
                sm,
                skipped_lookup,
                &interner,
                opts,
                pending.includer_file,
                pending.hash,
                pending.parsed_hdr.as_ref(),
                pending.ng,
                &file_guard_sites,
                &mut table,
                &mut deferred,
            );
        }

        // Confirm include guards: a guard is confirmed only if its macro has an
        // empty replacement list and appears in no body or running text;
        // otherwise its operand joins E and enclosed definitions become unstable.
        let mut confirmed_guards: FxHashSet<CondIx> = FxHashSet::default();
        for &(opener, gsym) in &deferred.guard_candidates {
            let empty_only = !table.has_non_empty_def.contains(&gsym);
            let unused = !table.used_in_body_or_running.contains(&gsym);
            if empty_only && unused {
                confirmed_guards.insert(opener);
            } else {
                table.mark_tested(gsym, (opener, opener));
            }
        }
        for &(sym, opener) in &deferred.defs_in_candidate_guard {
            if !confirmed_guards.contains(&opener) {
                table.mark_unstable(sym, Some((opener, opener)));
            }
        }
        for &(opener, sym, w) in &deferred.guard_if_idents {
            if !confirmed_guards.contains(&opener)
                && !table.entries.get(&sym).is_some_and(NameEntry::has_def)
            {
                table.mark_tested(sym, w);
            }
        }
        // Identifiers in non-guard `#if`/`#elif` expressions of user text that
        // have no read definition anywhere in the unit join E (open).
        for &(sym, w) in &deferred.bare_if_idents {
            if !table.entries.get(&sym).is_some_and(NameEntry::has_def) {
                table.mark_tested(sym, w);
            }
        }
        for &(sym, w) in &deferred.skipped_bare_if_idents {
            if !table.entries.get(&sym).is_some_and(NameEntry::has_def) {
                table.mark_tested_opt(sym, w);
            }
        }

        // Propagate conditional witnesses for macros whose bodies contain
        // `push_macro`/`pop_macro` strings when mentioned inside a conditional arm.
        attach_pragma_macro_witnesses(pp, &confirmed_guards, &raw_instances, &mut table);

        // Fixpoint closures (cc*, paste*, unclosable_paste, B3, Rule P, hot*,
        // unstable*, BoundaryEffect, fixed_braces).
        table.finalize(&interner);

        let pragma_op_sym = interner.intern("_Pragma");
        let va_opt_sym = interner.intern("__VA_OPT__");
        let defined_sym = interner.intern("defined");

        // Evaluate all discovered skipped `#include` sites against the finalized
        // `NameTable` (memoized per canonical target key, cycle-safe, bounded).
        let skipped_inc_results = skipped_cache.evaluate_all(
            &interner,
            opts,
            &table,
            pragma_op_sym,
            va_opt_sym,
            defined_sym,
        );

        // Collect all Rule E sites through one classifier (`site_kind`).
        let mut inc_sites: Vec<IncSite> = Vec::new();
        let mut known_entered_bases: FxHashSet<Loc> = FxHashSet::default();
        let mut open_operand_hashes: FxHashSet<Loc> = FxHashSet::default();
        for raw in &raw_instances {
            for ev in &raw.events {
                if let ScanEvent::Include { hash, is_header_name: false, operand_idents, .. } = ev
                    && operand_is_open(&table, &interner, operand_idents)
                {
                    open_operand_hashes.insert(*hash);
                }
            }
        }
        if let Some(main) = pp.main_file() {
            let main_base = sm.loc(main, 0);
            inc_sites.push(IncSite {
                parent_base: main_base,
                hash: main_base,
                entered_base: Some(main_base),
                kind: SiteKind::Known(main),
            });
        }
        for inc in pp.incs() {
            if inc.kind == IncKind::Embed {
                continue;
            }
            let entered_base = match inc.outcome {
                IncOutcome::Entered { base } => Some(base),
                _ => None,
            };
            if inc.kind == IncKind::CommandLine {
                if let Some(eb) = entered_base
                    && tu_system_instances.contains(&eb)
                {
                    continue;
                }
                let key = entered_base.unwrap_or(inc.hash);
                let kind = site_kind(inc, key, &open_operand_hashes);
                if let Some(eb) = entered_base
                    && matches!(kind, SiteKind::Known(_))
                {
                    known_entered_bases.insert(eb);
                }
                inc_sites.push(IncSite {
                    parent_base: Loc::INVALID,
                    hash: key,
                    entered_base,
                    kind,
                });
                continue;
            }
            let hash = sm.expansion_loc(inc.hash);
            let parent_base = sm.entry_bounds(hash).map_or(Loc::INVALID, |(b, _)| b);
            if tu_system_instances.contains(&parent_base)
                && (inc.resolved_system
                    || !matches!(
                        inc.outcome,
                        IncOutcome::Entered { .. }
                            | IncOutcome::SkippedGuard { .. }
                            | IncOutcome::SkippedOnce
                    ))
            {
                continue;
            }
            let kind = site_kind(inc, hash, &open_operand_hashes);
            if let Some(eb) = entered_base
                && matches!(kind, SiteKind::Known(_))
            {
                known_entered_bases.insert(eb);
            }
            inc_sites.push(IncSite { parent_base, hash, entered_base, kind });
        }
        let mut rule_e_skipped_assumptions: Vec<(Loc, Loc, PlacementAssumptions)> = Vec::new();
        for &(parent_base, hash) in &deferred.skipped_inc_sites {
            match skipped_inc_results.get(&hash) {
                Some(SkippedSiteEval::Unresolvable) => {
                    rule_e_skipped_assumptions.push((
                        parent_base,
                        hash,
                        PlacementAssumptions::A1_A3_UNRESOLVABLE,
                    ));
                }
                Some(SkippedSiteEval::PlatformSystem { sm_file }) => {
                    if let Some(fid) = *sm_file {
                        inc_sites.push(IncSite {
                            parent_base,
                            hash,
                            entered_base: None,
                            kind: SiteKind::Known(fid),
                        });
                    }
                    rule_e_skipped_assumptions.push((
                        parent_base,
                        hash,
                        PlacementAssumptions::A2_PLATFORM,
                    ));
                }
                Some(SkippedSiteEval::InertUser { sm_files, assumptions, .. }) => {
                    for &fid in sm_files {
                        inc_sites.push(IncSite {
                            parent_base,
                            hash,
                            entered_base: None,
                            kind: SiteKind::Known(fid),
                        });
                    }
                    rule_e_skipped_assumptions.push((parent_base, hash, *assumptions));
                }
                Some(SkippedSiteEval::NonInert) | None => {
                    inc_sites.push(IncSite {
                        parent_base,
                        hash,
                        entered_base: None,
                        kind: SiteKind::Open,
                    });
                }
            }
        }

        // Pass 2: finalize user instances in DESCENDING `base` order so every
        // entered child inclusion is already finalized when its parent runs.
        raw_instances.sort_unstable_by_key(|b| std::cmp::Reverse(b.base));
        let mut instances: FxHashMap<Loc, InstanceScan> = FxHashMap::default();
        for (inner_base, outer_opener, gsym) in guard_skipped_reentries {
            let valid = confirmed_guards.contains(&outer_opener)
                && !table.all_unstable
                && table
                    .entries
                    .get(&gsym)
                    .is_some_and(|e| e.user_def && !e.unstable && !e.multiple_def_sites);
            instances.insert(
                inner_base,
                InstanceScan {
                    row_mismatch: !valid,
                    hazards: Vec::new(),
                    unterminated: Vec::new(),
                    dirs: Vec::new(),
                    cond_rows: Vec::new(),
                    cond_boundary: FxHashMap::default(),
                    closed_chains: Vec::new(),
                    mentions: Vec::new(),
                    entered_children: Vec::new(),
                    entered_sys_children: Vec::new(),
                    skipped_guard_children: Vec::new(),
                    ends_at_boundary: valid,
                    top_brace_depth: 0,
                    top_brace_min: 0,
                    has_opaque_top_hot: false,
                    sound_guard_opener: None,
                    shield_at: None,
                    dead_ifndef_guard: None,
                    macro_ops: Vec::new(),
                    assumptions: Vec::new(),
                    all_assumptions: PlacementAssumptions::NONE,
                },
            );
        }
        let effective_onces: FxHashSet<Loc> =
            pp.onces().iter().map(|&at| sm.expansion_loc(at)).collect();
        for raw in &raw_instances {
            let base = raw.base;
            let scan = analyze_instance(
                sm,
                pp,
                index,
                &interner,
                opts,
                &table,
                &confirmed_guards,
                &effective_onces,
                pragma_op_sym,
                va_opt_sym,
                defined_sym,
                &inc_by_hash,
                &open_operand_hashes,
                &tu_system_instances,
                &system_includes_user,
                &skipped_inc_results,
                &instances,
                raw,
            );
            instances.insert(base, scan);
        }

        // Build per-file boundary, assumption, and live shielded-instance maps
        // for H4 checks on guard-/once-skipped includes.
        let mut file_ends_at_boundary: FxHashMap<FileId, bool> = FxHashMap::default();
        let mut file_assumptions: FxHashMap<FileId, PlacementAssumptions> = FxHashMap::default();
        let mut file_live_shielded_instances: FxHashMap<FileId, Vec<(Loc, Loc)>> =
            FxHashMap::default();
        for &(file, _) in &sys_files {
            file_ends_at_boundary.entry(file).or_insert(true);
        }
        for (&base, scan) in &instances {
            if let Some((f, _)) = sm.offset_of(base) {
                *file_ends_at_boundary.entry(f).or_insert(true) &= scan.ends_at_boundary;
                file_assumptions
                    .entry(f)
                    .or_insert(PlacementAssumptions::NONE)
                    .insert(scan.all_assumptions);
                if !prefix_bases.contains(&base)
                    && !scan.row_mismatch
                    && let Some(sigma) = scan.shield_at
                {
                    file_live_shielded_instances.entry(f).or_default().push((base, sigma));
                }
            }
        }

        // Fail closed on any live macro expansion in a user instance whose name
        // has no read definition in `NameTable`.
        add_unclosed_live_expansion_hazards(
            sm,
            &interner,
            opts,
            &table,
            &tu_system_instances,
            &mut instances,
        );

        let mut pure_split_openers: FxHashMap<String, Vec<SplitMacroDefSite>> =
            FxHashMap::default();
        let mut pure_split_closers: FxHashMap<String, Vec<SplitMacroDefSite>> =
            FxHashMap::default();
        if !table.all_unstable {
            for (&sym, e) in &table.entries {
                let clean_base = e.user_def
                    && !e.is_open()
                    && !e.platform_def
                    && !e.defined_in_prefix
                    && !e.has_undef
                    && !e.has_paste
                    && !table.pragma_pushed_or_popped.contains(&sym);
                if !clean_base {
                    continue;
                }
                if !e.non_pure_ns_opener_def
                    && !e.pure_opener_defs.is_empty()
                    && e.body_refs.iter().all(|r| !table.entries.contains_key(r))
                {
                    pure_split_openers
                        .insert(interner.as_str(sym).to_owned(), e.pure_opener_defs.clone());
                }
                if !e.non_pure_rbrace_def && !e.pure_closer_defs.is_empty() {
                    pure_split_closers
                        .insert(interner.as_str(sym).to_owned(), e.pure_closer_defs.clone());
                }
            }
        }

        Self {
            has_bmi_image,
            defined_in_macro: table.defined_in_macro,
            instances,
            tu_system_instances,
            system_includes_user,
            prefix_bases,
            prefix_order,
            inc_sites,
            known_entered_bases,
            file_ends_at_boundary,
            file_assumptions,
            file_live_shielded_instances,
            rule_e_skipped_assumptions,
            all_unstable: table.all_unstable,
            pragma_pushed_or_popped: table.pragma_pushed_or_popped,
            pure_split_openers,
            pure_split_closers,
        }
    }
}

/// Verifies per-configuration 1-to-1 conditional-arm pairing with identical
/// brace counts for a split-cut paired opener/closer macro exemption.
fn split_macro_pair_is_matched(
    sm: &SourceManager,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    opener_base: Loc,
    opener_loc: Loc,
    opener_name: &str,
    closer_name: &str,
) -> bool {
    let (Some(openers), Some(closers)) =
        (cs.pure_split_openers.get(opener_name), cs.pure_split_closers.get(closer_name))
    else {
        return false;
    };
    if openers.is_empty() || openers.len() != closers.len() {
        return false;
    }
    let opener_path = tu_path(sm, index, opener_base, opener_loc);
    let mut opener_by_arm: FxHashMap<ArmKey<'_>, usize> = FxHashMap::default();
    for def in openers {
        let def_path = tu_path(sm, index, def.instance_base, def.def_hash);
        if tu_cmp_paths(cs, &def_path, &opener_path) != std::cmp::Ordering::Less {
            return false;
        }
        if opener_by_arm
            .insert((def.instance_base, def.cond_arm_path.as_slice()), def.brace_count)
            .is_some()
        {
            return false;
        }
    }
    let mut seen_closer_arms: FxHashSet<ArmKey<'_>> = FxHashSet::default();
    for def in closers {
        let def_path = tu_path(sm, index, def.instance_base, def.def_hash);
        if tu_cmp_paths(cs, &def_path, &opener_path) != std::cmp::Ordering::Less {
            return false;
        }
        let key = (def.instance_base, def.cond_arm_path.as_slice());
        if !seen_closer_arms.insert(key) {
            return false;
        }
        if opener_by_arm.get(&key) != Some(&def.brace_count) {
            return false;
        }
    }
    seen_closer_arms.len() == opener_by_arm.len()
}

/// Entry point called from `placement` after `check_gap`.
///
/// When `outer_first` is `None` (`outer == ast.tu`), enforces R1–R4 and Rule E
/// over the entire file instance, entered inclusions, includer chain, and
/// PCH/`-include`/`-imacros` prefixes (WP-5217). When `outer_first` is
/// `Some(first_decl)`, certifies a cut relative to `outer` (WP-5224): floors
/// R1–R3 at the start of R4's gap `G` before `outer`'s declaration, enforces
/// R4 (`H1`–`H4`) on `at` and on every enclosing namespace opening from `outer`
/// inwards (including `outer` itself), and omits the Rule E, includer-chain,
/// and PCH/`-include`-prefix walks above `outer`'s file.
///
/// `exempt_pairs` holds `(opener_loc, opener_name, closer_name)` tuples for
/// paired macro openers proved by `validate_reopen_chain` (empty for public
/// `placement_admissible` and `placement_admissible_in`). An opener is exempted
/// only if every read definition (live and skipped) of `opener_name` is empty
/// or a pure `[inline] namespace ... {` opener and every read definition of
/// `closer_name` is empty or pure `}+`, neither is open, platform,
/// prefix-defined, `#undef`'d, `##`-bearing, or `push_macro` /
/// `pop_macro`-tainted, and their read `#define` sites form a 1-to-1 bijection
/// by `(instance_base, cond_arm_path)` with equal brace counts strictly before
/// `opener_loc` in TU order.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
pub(crate) fn check_config_scope_with_exemptions(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    opening: DeclId,
    at_gap_lo: Loc,
    base: Loc,
    at: Loc,
    outer_first: Option<DeclId>,
    exempt_pairs: &[(Loc, &str, &str)],
) -> Result<PlacementAssumptions, (PlacementReason, HazardCause)> {
    let cs = index.config_scope(|| ConfigScopeIndex::build(ast, sm, pp, index));
    if cs.has_bmi_image {
        return Err((PlacementReason::UnknownText, HazardCause::Other));
    }
    if let DefinedInMacro::Present(witness) = cs.defined_in_macro {
        return Err((reason_for(witness), HazardCause::Other));
    }
    if cs.system_includes_user.contains(&base) {
        return Err((PlacementReason::SystemIncludesUserText, HazardCause::SystemIncludesUserText));
    }
    let exempt_locs: Vec<Loc> = exempt_pairs
        .iter()
        .filter(|&&(loc, opener, closer)| {
            sm.entry_bounds(loc).is_some_and(|(opener_base, _)| {
                split_macro_pair_is_matched(sm, index, cs, opener_base, loc, opener, closer)
            })
        })
        .map(|&(loc, _, _)| loc)
        .collect();

    // When certifying relative to `outer`, floor R1–R3 at the start of R4's
    // gap `G` before `outer`'s outermost shared declaration.
    let floor = if let Some(first_decl) = outer_first {
        let Some(first_def) = ast.decl_extents.namespace_def(ast, first_decl) else {
            return Err((PlacementReason::OuterNotEnclosing, HazardCause::Other));
        };
        let Some(ext) = ast.decl_extents.get(first_decl) else {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        };
        let head_lo = opening_edge(sm, ext.full.lo, false);
        let g_lo = opening_gap_lo(index, first_decl, first_def.parent, base, head_lo)?;
        Some(g_lo)
    } else {
        None
    };

    let mut assumptions = PlacementAssumptions::NONE;

    // R1 + R2 + R3 for `[floor.unwrap_or(base), at)` in the queried instance.
    assumptions.insert(check_instance_in_span_exempt(cs, base, floor, at, &exempt_locs)?);

    // R4 for `at` itself: gap `G = [at_gap_lo, at)`.
    assumptions.insert(check_gap_r4(sm, pp, index, cs, base, at_gap_lo, at, &exempt_locs)?);

    // R4 for every enclosing namespace opening `O` of `at` (from `outer`
    // inwards, including `outer`, when `outer_first` is `Some`).
    assumptions.insert(check_enclosing_openings_r4(
        ast,
        sm,
        pp,
        index,
        cs,
        opening,
        outer_first,
        &exempt_locs,
    )?);

    if outer_first.is_some() {
        return Ok(assumptions);
    }

    // Rule E (entry uniqueness) for every file on `at`'s includer path.
    assumptions.insert(check_rule_e_on_includer_path(sm, pp, index, cs, base)?);

    // Walk up the includer chain to the translation-unit root.
    let mut cur_base = base;
    while let Some(inc) = index.sources.entries.get(&cur_base) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < cur_base) else {
            break;
        };
        let is_builtin = sm
            .offset_of(parent_base)
            .is_some_and(|(f, _)| sm.is_virtual(f) && sm.file_name(f) == "<built-in>");
        if is_builtin {
            break;
        }
        if cs.system_includes_user.contains(&parent_base) {
            return Err((
                PlacementReason::SystemIncludesUserText,
                HazardCause::SystemIncludesUserText,
            ));
        }
        assumptions.insert(check_instance_before(cs, parent_base, hash)?);
        // R4 for the `#include` site on the includer path.
        let prev_sib = index.neighbours(ast.tu, parent_base, hash).0;
        let g_lo = prev_sib.map_or(parent_base, |m| m.span.hi);
        assumptions.insert(check_gap_r4(sm, pp, index, cs, parent_base, g_lo, hash, &[])?);
        cur_base = parent_base;
    }

    // Check prior main files replaced by `enter_next_main_file` (PCH snapshot
    // prefix files) and `-include`/`-imacros` command-line forced headers
    // entered before the current root file.
    for &prefix_file in pp.prefix_main_files() {
        let Some(len) = sm.file_len(prefix_file) else { continue };
        let pbase = sm.loc(prefix_file, 0);
        if pbase == cur_base {
            continue;
        }
        if cs.system_includes_user.contains(&pbase) {
            return Err((
                PlacementReason::SystemIncludesUserText,
                HazardCause::SystemIncludesUserText,
            ));
        }
        if cs.tu_system_instances.contains(&pbase) {
            continue;
        }
        assumptions.insert(check_prefix_instance(cs, pbase, pbase.with_offset(len))?);
    }
    for inc in pp.incs() {
        if inc.kind != IncKind::CommandLine {
            continue;
        }
        let (Some(cmd_file), IncOutcome::Entered { base: cmd_base }) = (inc.file, inc.outcome)
        else {
            continue;
        };
        if cmd_base == cur_base {
            break;
        }
        if cs.system_includes_user.contains(&cmd_base) {
            return Err((
                PlacementReason::SystemIncludesUserText,
                HazardCause::SystemIncludesUserText,
            ));
        }
        if cs.tu_system_instances.contains(&cmd_base) {
            continue;
        }
        let Some(len) = sm.file_len(cmd_file) else { continue };
        assumptions.insert(check_prefix_instance(cs, cmd_base, cmd_base.with_offset(len))?);
    }

    Ok(assumptions)
}

/// Detects a recursive re-entry of `file` while an outer instance of `file` on
/// its include stack has already executed its direct guard `#define`, so this
/// inner entry is skipped in full by the same guard (`NotTaken` wrapping the
/// file, equivalent to `IncOutcome::SkippedGuard`).
fn find_guard_skipped_reentry(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    file: FileId,
    inner_base: Loc,
    expected_conds: &[CondIx],
    open_guards: &FxHashMap<Loc, (FileId, CondIx, Symbol, Loc)>,
) -> Option<(CondIx, Symbol)> {
    let &first_c = expected_conds.first()?;
    let c0 = pp.cond(first_c);
    if c0.outcome() != CondOutcome::NotTaken {
        return None;
    }
    let next_c = c0.next()?;
    if pp.cond(next_c).kind() != CondKind::Endif {
        return None;
    }
    let c0_off = sm.offset_of(c0.hash)?.1;
    let mut cur = inner_base;
    while let Some(inc) = index.sources.entries.get(&cur) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < cur) else {
            break;
        };
        if let Some(&(of, outer_opener, gsym, def_hash)) = open_guards.get(&parent_base)
            && of == file
            && hash > def_hash
            && pp.cond(outer_opener).kind() == c0.kind()
            && sm.offset_of(pp.cond(outer_opener).hash).is_some_and(|(_, off)| off == c0_off)
        {
            return Some((outer_opener, gsym));
        }
        cur = parent_base;
    }
    None
}

/// Whether a macro-form `#include` operand is open: walks `operand_idents`
/// through `body_refs` and returns true if any reached identifier is unstable
/// (including open, platform, or `all_unstable`) or a dynamic built-in macro
/// (such as `__FILE__`, `__LINE__`, `__COUNTER__`, `__INCLUDE_LEVEL__`).
fn operand_is_open(table: &NameTable, interner: &Interner, operand_idents: &[Symbol]) -> bool {
    if table.all_unstable || operand_idents.is_empty() {
        return true;
    }
    let mut visited: FxHashSet<Symbol> = FxHashSet::default();
    let mut stack: Vec<Symbol> = operand_idents.to_vec();
    while let Some(sym) = stack.pop() {
        if !visited.insert(sym) {
            continue;
        }
        if table.is_unstable(sym) || is_fixed_builtin_macro(interner.as_str(sym)) {
            return true;
        }
        if let Some(entry) = table.entries.get(&sym) {
            stack.extend(entry.body_refs.iter().copied());
        }
    }
    false
}

/// Single classifier for Rule E sites (used by E0 and `inc_sites`).
fn site_kind(
    inc: &kiln_pp::Inclusion,
    hash: Loc,
    open_operand_hashes: &FxHashSet<Loc>,
) -> SiteKind {
    match inc.kind {
        IncKind::Include | IncKind::Import | IncKind::CommandLine => {}
        IncKind::IncludeNext | IncKind::HeaderImport | IncKind::Embed => return SiteKind::Open,
    }
    if inc.kind != IncKind::CommandLine && open_operand_hashes.contains(&hash) {
        return SiteKind::Open;
    }
    match inc.outcome {
        IncOutcome::Entered { .. } | IncOutcome::SkippedGuard { .. } | IncOutcome::SkippedOnce => {
            inc.file.map_or(SiteKind::Open, SiteKind::Known)
        }
        _ => SiteKind::Open,
    }
}

/// Computes the root-to-leaf inclusion path `[(base_0, loc_0), ...]` for a
/// directive site `(parent_base, loc)` so two sites can be compared in TU order.
fn tu_path(
    sm: &SourceManager,
    index: &PlacementIndex,
    parent_base: Loc,
    loc: Loc,
) -> Vec<(Loc, Loc)> {
    if parent_base == Loc::INVALID {
        return vec![(loc, loc)];
    }
    let mut path = vec![(parent_base, loc)];
    let mut cur = parent_base;
    while let Some(inc) = index.sources.entries.get(&cur) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((pb, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < cur) else {
            break;
        };
        let is_builtin = sm
            .offset_of(pb)
            .is_some_and(|(f, _)| sm.is_virtual(f) && sm.file_name(f) == "<built-in>");
        if is_builtin {
            break;
        }
        path.push((pb, hash));
        cur = pb;
    }
    path.reverse();
    path
}

/// Total order on root-to-leaf TU paths matching preprocessor execution order.
fn tu_cmp_paths(cs: &ConfigScopeIndex, pa: &[(Loc, Loc)], pb: &[(Loc, Loc)]) -> std::cmp::Ordering {
    let ra = pa[0].0;
    let rb = pb[0].0;
    if ra != rb {
        let pos_a = cs.prefix_order.iter().position(|&b| b == ra);
        let pos_b = cs.prefix_order.iter().position(|&b| b == rb);
        return match (pos_a, pos_b) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => ra.cmp(&rb),
        };
    }
    for k in 0..pa.len().min(pb.len()) {
        if pa[k].0 != pb[k].0 {
            return pa[k].0.cmp(&pb[k].0);
        }
        if pa[k].1 != pb[k].1 {
            return pa[k].1.cmp(&pb[k].1);
        }
    }
    pa.len().cmp(&pb.len())
}

/// One file instance on `at`'s path from leaf (`at`'s file) to root (main file).
struct PathStep {
    base: Loc,
    file: FileId,
    /// `None` for the root main file (`e(main)` = TU start);
    /// `Some((parent_base, hash, from_builtin))` for an included file.
    entry: Option<(Loc, Loc, bool)>,
}

/// E1 (certain entry): every path directive from the main file down to
/// `path[from_idx]` lies outside every conditional group of its file other than
/// that file's sound guard group, and is not in or entered from a prefix file.
fn path_entry_is_certain(
    sm: &SourceManager,
    pp: &PpRecord,
    cs: &ConfigScopeIndex,
    path: &[PathStep],
    from_idx: usize,
) -> bool {
    for anc in &path[from_idx..] {
        if cs.prefix_bases.contains(&anc.base) {
            return false;
        }
        let Some((p_base, s_hash, from_builtin)) = anc.entry else {
            continue;
        };
        if from_builtin || cs.prefix_bases.contains(&p_base) {
            return false;
        }
        let parent_guard = cs.instances.get(&p_base).and_then(|ins| ins.sound_guard_opener);
        let ok = condition_stack(sm, pp, p_base, s_hash).into_iter().all(|c| {
            let opener = pp.cond(c).opener().unwrap_or(c);
            parent_guard == Some(opener)
        });
        if !ok {
            return false;
        }
    }
    true
}

/// Builds the leaf-to-root includer path starting at `base` up to the main file
/// (or a `<built-in>` entry).
fn build_includer_path(sm: &SourceManager, index: &PlacementIndex, base: Loc) -> Vec<PathStep> {
    let mut path: Vec<PathStep> = Vec::new();
    let mut cur_base = base;
    while let Some((cur_file, _)) = sm.offset_of(cur_base) {
        if sm.is_virtual(cur_file) && sm.file_name(cur_file) == "<built-in>" {
            break;
        }
        let Some(inc) = index.sources.entries.get(&cur_base) else {
            path.push(PathStep { base: cur_base, file: cur_file, entry: None });
            break;
        };
        let s_hash = sm.expansion_loc(inc.lo);
        let s_parent_opt = sm.entry_bounds(s_hash).filter(|&(p, _)| p < cur_base).map(|(p, _)| p);
        let from_builtin = s_parent_opt.is_none_or(|p| {
            sm.offset_of(p)
                .is_some_and(|(f, _)| sm.is_virtual(f) && sm.file_name(f) == "<built-in>")
        });
        path.push(PathStep {
            base: cur_base,
            file: cur_file,
            entry: Some((s_parent_opt.unwrap_or(Loc::INVALID), s_hash, from_builtin)),
        });
        if from_builtin {
            break;
        }
        let Some(next_base) = s_parent_opt else { break };
        cur_base = next_base;
    }
    path
}

/// Returns true iff `instance` (and all its entered children) cannot `#undef`
/// or alter macro `g`. Fails closed on TU-scope system headers because their
/// `#undef` directives are not scanned into the name table.
fn instance_leaves_macro_alone(cs: &ConfigScopeIndex, base: Loc, g: Symbol) -> bool {
    if cs.tu_system_instances.contains(&base) {
        return false;
    }
    let Some(scan) = cs.instances.get(&base) else {
        return false;
    };
    if scan.row_mismatch
        || !scan.skipped_guard_children.is_empty()
        || !scan.entered_sys_children.is_empty()
    {
        return false;
    }
    if scan.macro_ops.iter().any(|op| op.sym == g) {
        return false;
    }
    scan.entered_children.iter().all(|c| instance_leaves_macro_alone(cs, c.child_base, g))
}

/// Rule E provably-dead prior instance exclusion:
/// Returns true iff `site` (a `Known(f)` site entering `b`) is guaranteed in
/// every configuration `C'` to skip its entire file `f` (emitting zero tokens
/// and zero directives and never reaching `at`):
/// 1. `site` stands in a certain-entry parent instance `p` (outside every
///    conditional except `p`'s sound guard, not in a prefix file), with no
///    `Open` site before `site` in TU order and no prior site targeting any
///    file on `p`'s includer path before its entry;
/// 2. `b` is wrapped end-to-end by a single top-level `NotTaken` `#ifndef G`
///    or `#if !defined(G)` group (no `#else`/`#elif`, no tokens outside);
/// 3. `p` has an unconditional `#define G` (outside every conditional except
///    `p`'s sound guard) before `site`, with no intervening `#undef G`, no
///    conditional `#define`/`#undef` of `G` in `p` or any entered child between
///    that `#define G` and `site`, no guard-/once-skipped `#include` between
///    them, and no `push_macro`/`pop_macro` affecting `G` (and `!all_unstable`).
fn is_site_provably_dead(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    site: &IncSite,
    site_path: &[(Loc, Loc)],
) -> bool {
    let Some(b) = site.entered_base else {
        return false;
    };
    let Some(g) = cs.instances.get(&b).and_then(|ins| ins.dead_ifndef_guard) else {
        return false;
    };
    if cs.all_unstable || cs.pragma_pushed_or_popped.contains(&g) {
        return false;
    }
    let p = site.parent_base;
    if p == Loc::INVALID || cs.prefix_bases.contains(&p) {
        return false;
    }
    let Some(p_scan) = cs.instances.get(&p) else {
        return false;
    };
    if p_scan.row_mismatch {
        return false;
    }
    // `site` itself must lie outside every conditional in `p` except `p`'s sound guard.
    let p_guard = p_scan.sound_guard_opener;
    let site_uncond = condition_stack(sm, pp, p, site.hash).into_iter().all(|c| {
        let opener = pp.cond(c).opener().unwrap_or(c);
        p_guard == Some(opener)
    });
    if !site_uncond {
        return false;
    }
    // `p` itself must have certain entry along known sites with no prior open
    // sites in TU order and no prior site targeting any file on `p`'s path.
    let p_path = build_includer_path(sm, index, p);
    if p_path.is_empty() {
        return false;
    }
    for step in &p_path {
        if step.entry.is_some() && !cs.known_entered_bases.contains(&step.base) {
            return false;
        }
    }
    if !path_entry_is_certain(sm, pp, cs, &p_path, 0) {
        return false;
    }
    for other in &cs.inc_sites {
        let other_sp = tu_path(sm, index, other.parent_base, other.hash);
        if tu_cmp_paths(cs, &other_sp, site_path) != std::cmp::Ordering::Less {
            continue;
        }
        if matches!(other.kind, SiteKind::Open) {
            return false;
        }
        for step in &p_path {
            if other.entered_base != Some(step.base) && other.kind == SiteKind::Known(step.file) {
                return false;
            }
        }
    }
    // Condition 3: last `#define`/`#undef` of `g` in `p` before `site.hash`
    // must be an unconditional `#define G`, with no intervening child altering `g`.
    let Some(last_op) = p_scan.macro_ops.iter().rev().find(|op| op.hash < site.hash && op.sym == g)
    else {
        return false;
    };
    if !last_op.is_define || !last_op.unconditional {
        return false;
    }
    let def_hash = last_op.hash;
    if p_scan.skipped_guard_children.iter().any(|&(h, _)| def_hash < h && h < site.hash)
        || p_scan.entered_sys_children.iter().any(|&h| def_hash < h && h < site.hash)
    {
        return false;
    }
    for child in &p_scan.entered_children {
        if def_hash < child.hash
            && child.hash < site.hash
            && !instance_leaves_macro_alone(cs, child.child_base, g)
        {
            return false;
        }
    }
    true
}

/// Rule E (single entry, spec/ast.md §4.3.1 step 7):
/// - **E0:** every path directive is a known site.
/// - Walk leaf to root (main file included) with horizon `h` (initially end of
///   TU). For each path file `f`, let `K(f)` be every site before `h`, other
///   than `e(f)` (and excluding provably-dead prior instances), that is open or
///   known with target `f`. If `K(f)` is non-empty, require **E1** (certain
///   entry), **E2** (shield point `σ`), and **E3** (every site in `K(f)`
///   strictly after `σ`), then set `h = σ`.
fn check_rule_e_on_includer_path(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    base: Loc,
) -> Result<PlacementAssumptions, (PlacementReason, HazardCause)> {
    let path = build_includer_path(sm, index, base);

    // E0: every path directive is a known site.
    for step in &path {
        if step.entry.is_some() && !cs.known_entered_bases.contains(&step.base) {
            return Err((
                PlacementReason::ConditionalEntry { file: step.file },
                HazardCause::ConditionalEntry,
            ));
        }
    }

    // Walk leaf to root with horizon `h` (initially end of TU).
    let mut horizon: Option<Vec<(Loc, Loc)>> = None;
    let mut assumptions = PlacementAssumptions::NONE;
    for (idx, step) in path.iter().enumerate() {
        for &(p_base, hash, a) in &cs.rule_e_skipped_assumptions {
            if let Some(hp) = &horizon {
                let sp = tu_path(sm, index, p_base, hash);
                if tu_cmp_paths(cs, &sp, hp) != std::cmp::Ordering::Less {
                    continue;
                }
            }
            assumptions.insert(a);
        }
        let mut k_paths: Vec<Vec<(Loc, Loc)>> = Vec::new();
        for site in &cs.inc_sites {
            if site.entered_base == Some(step.base) {
                continue;
            }
            let matches_f =
                matches!(site.kind, SiteKind::Open) || site.kind == SiteKind::Known(step.file);
            if !matches_f {
                continue;
            }
            let sp = tu_path(sm, index, site.parent_base, site.hash);
            if let Some(hp) = &horizon
                && tu_cmp_paths(cs, &sp, hp) != std::cmp::Ordering::Less
            {
                continue;
            }
            if site.kind == SiteKind::Known(step.file)
                && is_site_provably_dead(sm, pp, index, cs, site, &sp)
            {
                continue;
            }
            k_paths.push(sp);
        }
        if k_paths.is_empty() {
            continue;
        }
        // E1 (certain entry) + E2 (shield point `σ`) + E3 (every site in K(f) after `σ`).
        let sigma = if path_entry_is_certain(sm, pp, cs, &path, idx) {
            cs.instances.get(&step.base).and_then(|ins| ins.shield_at)
        } else {
            None
        };
        let Some(sigma_loc) = sigma else {
            return Err((
                PlacementReason::ConditionalEntry { file: step.file },
                HazardCause::ConditionalEntry,
            ));
        };
        let sigma_path = tu_path(sm, index, step.base, sigma_loc);
        if !k_paths
            .iter()
            .all(|sp| tu_cmp_paths(cs, sp, &sigma_path) == std::cmp::Ordering::Greater)
        {
            return Err((
                PlacementReason::ConditionalEntry { file: step.file },
                HazardCause::ConditionalEntry,
            ));
        }
        horizon = Some(sigma_path);
    }
    Ok(assumptions)
}

fn check_prefix_instance(
    cs: &ConfigScopeIndex,
    base: Loc,
    end: Loc,
) -> Result<PlacementAssumptions, (PlacementReason, HazardCause)> {
    let assumptions = check_instance_before(cs, base, end)?;
    if !cs.tu_system_instances.contains(&base)
        && let Some(inst) = cs.instances.get(&base)
        && !inst.ends_at_boundary
    {
        return Err((PlacementReason::UnknownText, HazardCause::Other));
    }
    Ok(assumptions)
}

fn check_instance_before(
    cs: &ConfigScopeIndex,
    base: Loc,
    at: Loc,
) -> Result<PlacementAssumptions, (PlacementReason, HazardCause)> {
    check_instance_in_span_exempt(cs, base, None, at, &[])
}

fn check_instance_in_span_exempt(
    cs: &ConfigScopeIndex,
    base: Loc,
    floor: Option<Loc>,
    at: Loc,
    exempt_locs: &[Loc],
) -> Result<PlacementAssumptions, (PlacementReason, HazardCause)> {
    if cs.system_includes_user.contains(&base) {
        return Err((PlacementReason::SystemIncludesUserText, HazardCause::SystemIncludesUserText));
    }
    if cs.tu_system_instances.contains(&base) {
        return Ok(PlacementAssumptions::NONE);
    }
    let Some(inst) = cs.instances.get(&base) else {
        return Err((PlacementReason::UnknownText, HazardCause::Other));
    };
    let lo = floor.unwrap_or(base).max(base);
    if let Some(h) = inst.first_hazard_in_exempt(lo, at, exempt_locs) {
        let reason = if h.cause == HazardCause::SystemIncludesUserText {
            PlacementReason::SystemIncludesUserText
        } else {
            reason_for(h.witness)
        };
        return Err((reason, h.cause));
    }
    Ok(inst.assumptions_in(lo, at))
}

/// Computes the start `g_lo` of R4's gap `G` preceding namespace opening `decl`
/// within instance `o_base`: the end of `decl`'s previous lexical sibling in
/// `parent`, else `parent`'s opening `{`, else `o_base`.
fn opening_gap_lo(
    index: &PlacementIndex,
    decl: DeclId,
    parent: DeclId,
    o_base: Loc,
    head_lo: Loc,
) -> Result<Loc, (PlacementReason, HazardCause)> {
    let parent_body_lo = match index.scope_at(head_lo) {
        Some(PlacementScope::Namespace(_, pbody)) => pbody.lo,
        Some(PlacementScope::LinkageOrExport) => {
            return Err((PlacementReason::InsideLinkageOrExport, HazardCause::Other));
        }
        Some(PlacementScope::SpansFiles) => {
            return Err((PlacementReason::OpeningSpansFiles, HazardCause::Other));
        }
        None => o_base,
    };
    let prev_sib = index
        .neighbours(parent, o_base, head_lo)
        .0
        .filter(|m| m.decl != decl && m.span.hi <= head_lo);
    Ok(prev_sib.map_or(parent_body_lo, |m| m.span.hi).max(o_base))
}

/// R4 (H1–H4) for every enclosing namespace opening `O` of `at` (stopping after
/// `stop_at_outer` when `placement_admissible_in` targets a namespace opening).
#[allow(clippy::too_many_arguments)]
fn check_enclosing_openings_r4(
    ast: &Ast,
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    opening: DeclId,
    stop_at_outer: Option<DeclId>,
    exempt_locs: &[Loc],
) -> Result<PlacementAssumptions, (PlacementReason, HazardCause)> {
    let mut assumptions = PlacementAssumptions::NONE;
    let mut cur = opening;
    while cur != ast.tu {
        let Some(def) = ast.decl_extents.namespace_def(ast, cur) else {
            break;
        };
        if def.component_index > 0 {
            cur = def.first_decl;
            continue;
        }
        let Some(ext) = ast.decl_extents.get(cur) else {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        };
        let head_lo = opening_edge(sm, ext.full.lo, false);
        let lbrace_lo = opening_edge(sm, def.lbrace, false);
        let lbrace_hi = opening_edge(sm, def.lbrace, true);
        let Some((o_base, _)) = sm.entry_bounds(head_lo) else {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        };
        if sm.same_entry_distance(head_lo, lbrace_lo).is_none() {
            return Err((PlacementReason::OpeningSpansFiles, HazardCause::Other));
        }
        let Some(inst) = cs.instances.get(&o_base) else {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        };
        if inst.row_mismatch {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        }

        // H1: no directive between `O`'s first token and its `{`.
        let d_start = inst.dirs.partition_point(|d| d.hash < head_lo);
        if let Some(d) = inst.dirs.get(d_start)
            && d.hash < lbrace_lo
        {
            return Err((reason_for(d.witness), HazardCause::Other));
        }

        // Compute `G = [g_lo, g_hi)` for opening `O`.
        let g_lo = opening_gap_lo(index, cur, def.parent, o_base, head_lo)?;
        // When `{` itself came from a macro invocation (e.g. `BEGIN_V`),
        // extend `g_hi` past the invocation so H3 inspects that mention too.
        let g_hi = if def.lbrace.is_macro() { lbrace_hi } else { lbrace_lo };
        assumptions.insert(check_gap_r4(sm, pp, index, cs, o_base, g_lo, g_hi, exempt_locs)?);

        if stop_at_outer == Some(cur) {
            break;
        }
        cur = def.parent;
    }
    Ok(assumptions)
}

/// Outermost-to-innermost enclosing conditional arms at `loc` within instance
/// `base`, excluding `base`'s own strict A4 `sound_guard_opener`.
fn non_guard_conds(
    sm: &SourceManager,
    pp: &PpRecord,
    cs: &ConfigScopeIndex,
    base: Loc,
    loc: Loc,
) -> Vec<CondIx> {
    let guard = cs.instances.get(&base).and_then(|ins| ins.sound_guard_opener);
    let mut stack: Vec<CondIx> = condition_stack(sm, pp, base, loc)
        .filter(|&c| {
            let opener = pp.cond(c).opener().unwrap_or(c);
            guard != Some(opener)
        })
        .collect();
    stack.reverse();
    stack
}

/// Returns true iff a guard-skipped or `#pragma once`-skipped re-entry of
/// `target_file` at `(parent_base, hash)` is guaranteed to be skipped in every
/// admissible configuration `C'` (contributing zero tokens) because an earlier
/// live entry `e_base` of `target_file` establishes a strict A4 include guard
/// or unconditional `#pragma once` shield `σ` that dominates `(parent_base, hash)`.
fn is_guard_reentry_guaranteed_skipped(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    parent_base: Loc,
    hash: Loc,
    target_file: FileId,
) -> bool {
    let Some(candidates) = cs.file_live_shielded_instances.get(&target_file) else {
        return false;
    };
    let s_path = tu_path(sm, index, parent_base, hash);
    if s_path.is_empty() {
        return false;
    }
    for &(e_base, sigma_loc) in candidates {
        let e_path = tu_path(sm, index, e_base, sigma_loc);
        if e_path.is_empty() || e_path[0].0 != s_path[0].0 {
            continue;
        }
        let mut lca_idx = 0usize;
        let max_common = e_path.len().min(s_path.len());
        while lca_idx + 1 < max_common && e_path[lca_idx + 1].0 == s_path[lca_idx + 1].0 {
            lca_idx += 1;
        }
        let lca_base = e_path[lca_idx].0;
        let e_loc = e_path[lca_idx].1;
        let s_loc = s_path[lca_idx].1;
        if e_loc >= s_loc {
            continue;
        }
        let e_conds = non_guard_conds(sm, pp, cs, lca_base, e_loc);
        let s_conds = non_guard_conds(sm, pp, cs, lca_base, s_loc);
        if !s_conds.starts_with(&e_conds) {
            continue;
        }
        let mut chain_ok = true;
        for j in (lca_idx + 1)..e_path.len() {
            let step_base = e_path[j].0;
            if !cs.known_entered_bases.contains(&step_base) || cs.prefix_bases.contains(&step_base)
            {
                chain_ok = false;
                break;
            }
            if j > lca_idx + 1 {
                let p_base = e_path[j - 1].0;
                let p_loc = e_path[j - 1].1;
                if !non_guard_conds(sm, pp, cs, p_base, p_loc).is_empty() {
                    chain_ok = false;
                    break;
                }
            }
        }
        if chain_ok {
            return true;
        }
    }
    false
}

/// Checks R4 rules H2, H3, and H4 on gap `[g_lo, g_hi)` within instance `base`.
#[allow(clippy::too_many_arguments)]
fn check_gap_r4(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    cs: &ConfigScopeIndex,
    base: Loc,
    g_lo: Loc,
    g_hi: Loc,
    exempt_locs: &[Loc],
) -> Result<PlacementAssumptions, (PlacementReason, HazardCause)> {
    if cs.tu_system_instances.contains(&base) {
        return Ok(PlacementAssumptions::NONE);
    }
    let Some(inst) = cs.instances.get(&base) else {
        return Err((PlacementReason::UnknownText, HazardCause::Other));
    };
    if inst.row_mismatch {
        return Err((PlacementReason::UnknownText, HazardCause::Other));
    }
    if g_hi < g_lo {
        return Ok(PlacementAssumptions::NONE);
    }

    let mut assumptions = PlacementAssumptions::NONE;

    // H3 also covers a mention that supplies the last token of the previous
    // sibling (`m.hi == g_lo`), even when `g_lo == g_hi`.
    let m_start = inst.mentions.partition_point(|m| m.hi < g_lo);
    for m in &inst.mentions[m_start..] {
        if m.lo >= g_hi {
            break;
        }
        if m.unstable
            && !exempt_locs.contains(&m.lo)
            && !inst.is_inside_closed_chain_in(m.lo, g_lo, g_hi)
        {
            return Err((reason_for(m.witness), HazardCause::Other));
        }
    }

    if g_hi == g_lo {
        return Ok(assumptions);
    }

    // H2: every conditional chain with a directive in `G` has ALL its
    // conditional directives before `g_hi` at a declaration boundary.
    let c_start = inst.cond_rows.partition_point(|r| r.hash < g_lo);
    let mut checked_chains: FxHashSet<CondIx> = FxHashSet::default();
    for r in &inst.cond_rows[c_start..] {
        if r.hash >= g_hi {
            break;
        }
        let chain = pp.cond(r.cond_ix).opener().unwrap_or(r.cond_ix);
        if !checked_chains.insert(chain) {
            continue;
        }
        let mut cur = Some(chain);
        while let Some(c) = cur {
            let crow = pp.cond(c);
            if crow.hash >= g_hi {
                break;
            }
            if !inst.cond_boundary.get(&c).copied().unwrap_or(false) {
                return Err((
                    PlacementReason::ConditionalArmChangesScope { chain, arm: c },
                    HazardCause::Other,
                ));
            }
            cur = crow.next();
        }
    }

    // H4: every entered user `#include` in `G` (outside a closed chain in `G`)
    // must end at a declaration boundary (`;`, `}`, `EndsAtBoundary`, or empty).
    let i_start = inst.entered_children.partition_point(|ch| ch.hash < g_lo);
    for ch in &inst.entered_children[i_start..] {
        if ch.hash >= g_hi {
            break;
        }
        if inst.is_inside_closed_chain_in(ch.hash, g_lo, g_hi) {
            continue;
        }
        let Some(child) = cs.instances.get(&ch.child_base) else {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        };
        if !child.ends_at_boundary {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        }
    }

    // H4 (guard-/once-skipped includes): a skipped `#include` in `G` is
    // admissible if either every entered instance of that file ends at a
    // declaration boundary, OR a dominating prior unconditional live entry
    // already established a strict A4 include guard or unconditional `#pragma
    // once` shield so this re-entry contributes zero tokens in every `C'`.
    let s_start = inst.skipped_guard_children.partition_point(|&(h, _)| h < g_lo);
    for &(hash, opt_file) in &inst.skipped_guard_children[s_start..] {
        if hash >= g_hi {
            break;
        }
        if inst.is_inside_closed_chain_in(hash, g_lo, g_hi) {
            continue;
        }
        let boundary_ok =
            opt_file.and_then(|f| cs.file_ends_at_boundary.get(&f).copied()).unwrap_or(false);
        if boundary_ok {
            if let Some(f) = opt_file
                && let Some(&a) = cs.file_assumptions.get(&f)
            {
                assumptions.insert(a);
            }
        } else if let Some(f) = opt_file
            && is_guard_reentry_guaranteed_skipped(sm, pp, index, cs, base, hash, f)
        {
            assumptions.insert(PlacementAssumptions::A4_GUARD_REENTRY);
            if let Some(&a) = cs.file_assumptions.get(&f) {
                assumptions.insert(a);
            }
        } else {
            return Err((PlacementReason::UnknownText, HazardCause::Other));
        }
    }

    Ok(assumptions)
}

fn opening_edge(sm: &SourceManager, at: Loc, end: bool) -> Loc {
    if at.is_macro() {
        let span = sm.expansion_span(at);
        if end { span.hi } else { span.lo }
    } else {
        at
    }
}

/// Returns true iff an entered inclusion is a system header entered at TU scope
/// (Assumption A2'). Requires `resolved_system` so a non-system file included
/// from a system header (or a user file with `#pragma GCC system_header`) is
/// never treated as platform text.
fn is_tu_system_header(
    sm: &SourceManager,
    index: &PlacementIndex,
    kind: IncKind,
    inc_hash: Loc,
    base: Loc,
    resolved_system: bool,
) -> bool {
    if !resolved_system || !sm.is_in_system_header(base) {
        return false;
    }
    if kind == IncKind::CommandLine {
        return true;
    }
    let mut site = sm.expansion_loc(inc_hash);
    loop {
        if index.lexical_opening_at(site).is_some() {
            return false;
        }
        let Some((parent_base, _)) = sm.entry_bounds(site) else {
            return true;
        };
        let Some(parent_inc) = index.sources.entries.get(&parent_base) else {
            return true;
        };
        site = sm.expansion_loc(parent_inc.lo);
    }
}

/// Returns true iff `base` is a `-include` / `-imacros` / PCH prefix file or
/// included from one.
fn is_in_prefix_chain(
    sm: &SourceManager,
    index: &PlacementIndex,
    prefix_set: &FxHashSet<Loc>,
    cmdline_bases: &FxHashSet<Loc>,
    kind: IncKind,
    mut base: Loc,
) -> bool {
    if kind == IncKind::CommandLine || prefix_set.contains(&base) || cmdline_bases.contains(&base) {
        return true;
    }
    while let Some(inc) = index.sources.entries.get(&base) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < base) else {
            break;
        };
        if prefix_set.contains(&parent_base) || cmdline_bases.contains(&parent_base) {
            return true;
        }
        base = parent_base;
    }
    false
}

/// Walks the entire includer chain above `base` and returns:
/// - the innermost enclosing non-guard conditional `(chain, arm)` if any, and
/// - the innermost enclosing candidate include-guard opener `CondIx` if any.
fn enclosing_cond_on_include_stack(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    mut base: Loc,
) -> (Option<CondWitness>, Option<CondIx>) {
    let mut non_guard = None;
    let mut guard = None;
    while let Some(inc) = index.sources.entries.get(&base) {
        let hash = sm.expansion_loc(inc.lo);
        let Some((parent_base, _)) = sm.entry_bounds(hash).filter(|&(p, _)| p < base) else {
            break;
        };
        for c in condition_stack(sm, pp, parent_base, hash) {
            let opener = pp.cond(c).opener().unwrap_or(c);
            if pp.cond(opener).is_guard() {
                if guard.is_none() {
                    guard = Some(opener);
                }
            } else if non_guard.is_none() {
                non_guard = Some((opener, c));
            }
        }
        base = parent_base;
    }
    (non_guard, guard)
}

/// Pass 1a: lex a `<built-in>` virtual buffer. Predefines outside
/// `<command line>` count as platform text (A2'); `#define`/`#undef` inside
/// `# 1 "<command line>" 1` .. `# 1 "<built-in>" 2` count as `-D`/`-U` (A3').
fn lex_builtin_buffer(
    sm: &SourceManager,
    interner: &Interner,
    file: FileId,
    opts: LexOptions,
    table: &mut NameTable,
) {
    let Some(len) = sm.file_len(file) else { return };
    let base = sm.loc(file, 0);
    let mut lexer = Lexer::new_in_range(sm, interner, file, 0..len, base, opts);
    lexer.set_start_of_line(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);

    let mut in_cmdline = false;

    loop {
        let tok = lexer.next();
        if tok.kind == TokKind::Eof {
            break;
        }
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            lexer.set_in_directive(true);
            let name_tok = lexer.next();
            match name_tok.kind {
                TokKind::PpNumber => {
                    let fname_tok = lexer.next();
                    if matches!(fname_tok.kind, TokKind::StringLit(_))
                        && let Some(decoded) = decode_simple_string_literal(sm, fname_tok, opts)
                    {
                        if decoded == "<command line>" {
                            in_cmdline = true;
                        } else if decoded == "<built-in>" {
                            in_cmdline = false;
                        }
                    }
                    consume_to_eod(&mut lexer, fname_tok.kind);
                }
                TokKind::Identifier(id) => match interner.as_str(id) {
                    "define" => {
                        if in_cmdline {
                            let _ = parse_user_define_into_table(
                                sm, interner, &mut lexer, opts, table, true, false, true, None,
                                None, None,
                            );
                        } else {
                            parse_platform_define_into_table(interner, &mut lexer, table);
                        }
                    }
                    "undef" => {
                        let target = lexer.next();
                        if let TokKind::Identifier(sym) = target.kind {
                            if in_cmdline {
                                table.mark_cmdline_undef(sym);
                            } else {
                                table.mark_unstable(sym, None);
                            }
                        }
                        consume_to_eod(&mut lexer, target.kind);
                    }
                    "pragma" => {
                        let _ = scan_pragma_directive(sm, interner, &mut lexer, opts, table, None);
                    }
                    _ => consume_to_eod(&mut lexer, name_tok.kind),
                },
                _ => consume_to_eod(&mut lexer, name_tok.kind),
            }
            lexer.set_in_directive(false);
        }
    }
}

/// Pass 1b (platform): stream a TU-scope system header and record ONLY its
/// `#define` lines into `NameTable` (Rule B, `cc`, `##`, `body_refs`,
/// `paren_refs`). No conditional stack, row matching, `#undef`, or pragma
/// scanning is needed because platform names are always unstable (A2').
fn lex_system_header_into_table(
    sm: &SourceManager,
    interner: &Interner,
    file: FileId,
    base: Loc,
    opts: LexOptions,
    table: &mut NameTable,
) {
    let Some(len) = sm.file_len(file) else { return };
    let mut lexer = Lexer::new_in_range(sm, interner, file, 0..len, base, opts);
    lexer.set_start_of_line(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);

    loop {
        let tok = lexer.next();
        if tok.kind == TokKind::Eof {
            break;
        }
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            lexer.set_in_directive(true);
            let dir_tok = lexer.next();
            if let TokKind::Identifier(id) = dir_tok.kind {
                match interner.as_str(id) {
                    "define" => parse_platform_define_into_table(interner, &mut lexer, table),
                    "error" | "warning" => {
                        consume_to_eod(&mut lexer, dir_tok.kind);
                        let _ = lexer.take_diagnostics();
                    }
                    _ => consume_to_eod(&mut lexer, dir_tok.kind),
                }
            } else {
                consume_to_eod(&mut lexer, dir_tok.kind);
            }
            lexer.set_in_directive(false);
        }
    }
}

/// Active Pass-1 conditional frame in user instances.
struct Pass1CondFrame {
    chain: CondIx,
    cur_arm: CondIx,
    is_guard: bool,
}

fn current_non_guard_witness(
    stack: &[Pass1CondFrame],
    outer: Option<CondWitness>,
) -> Option<CondWitness> {
    stack.iter().rev().find(|f| !f.is_guard).map(|f| (f.chain, f.cur_arm)).or(outer)
}

fn current_candidate_guard(
    stack: &[Pass1CondFrame],
    outer_guard: Option<CondIx>,
) -> Option<CondIx> {
    stack.iter().rev().find(|f| f.is_guard).map(|f| f.chain).or(outer_guard)
}

/// Pass 1b (user): lex a user file instance, cross-check every conditional
/// directive against `expected_conds`, populate E and `NameTable`, and collect
/// `ScanEvent`s.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn lex_user_instance(
    sm: &SourceManager,
    pp: &PpRecord,
    interner: &Interner,
    file: FileId,
    base: Loc,
    opts: LexOptions,
    in_prefix: bool,
    enclosing_non_guard: Option<CondWitness>,
    enclosing_guard: Option<CondIx>,
    expected_conds: &[CondIx],
    table: &mut NameTable,
    deferred: &mut Pass1Deferred,
) -> RawInstance {
    let Some(len) = sm.file_len(file) else {
        return RawInstance {
            base,
            row_mismatch: true,
            top_guard_candidate: None,
            direct_guard_define_hash: None,
            unconditional_pragma_once_hash: None,
            dead_ifndef_guard: None,
            macro_ops: Vec::new(),
            events: Vec::new(),
        };
    };
    let mut lexer = Lexer::new_in_range(sm, interner, file, 0..len, base, opts);
    lexer.set_start_of_line(true);
    lexer.set_keep_comments(false);
    lexer.set_record_comments(false);

    let mut events = Vec::new();
    let mut cond_cursor = 0usize;
    let mut row_mismatch = false;
    let mut cond_stack: Vec<Pass1CondFrame> = Vec::new();
    let mut top_guard_candidate: Option<(CondIx, Symbol)> = None;
    let mut direct_guard_define_hash: Option<Loc> = None;
    let mut unconditional_pragma_once_hash: Option<Loc> = None;
    let mut dead_guard_state = WholeFileDeadGuard::Start;
    let mut macro_ops: Vec<RawMacroOp> = Vec::new();

    loop {
        let tok = lexer.next();
        let before_errs = events.len();
        drain_lex_errors(&mut lexer, &mut events);
        if events.len() != before_errs && cond_stack.is_empty() {
            dead_guard_state = WholeFileDeadGuard::Invalid;
        }
        if tok.kind == TokKind::Eof {
            break;
        }
        if tok.kind == TokKind::Punct(Punct::Hash) && tok.flags.contains(TokFlags::START_OF_LINE) {
            let hash = tok.span.lo;
            lexer.set_in_directive(true);
            let dir_tok = lexer.next();
            match dir_tok.kind {
                TokKind::Eod | TokKind::Eof => {
                    if cond_stack.is_empty() {
                        dead_guard_state = WholeFileDeadGuard::Invalid;
                    }
                    events.push(ScanEvent::InertDir { hash });
                }
                TokKind::PpNumber => {
                    if cond_stack.is_empty() {
                        dead_guard_state = WholeFileDeadGuard::Invalid;
                    }
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    events.push(ScanEvent::InertDir { hash });
                }
                TokKind::Identifier(id) => {
                    let kw = interner.as_str(id);
                    if let Some(ck) = parse_cond_kind(kw) {
                        let (tested, bare_if, not_defined_guard) =
                            scan_cond_tested_names(&mut lexer, interner, ck);
                        if let Some(&cix) = expected_conds.get(cond_cursor)
                            && pp.cond(cix).hash == hash
                            && pp.cond(cix).kind() == ck
                        {
                            cond_cursor += 1;
                            if cond_stack.is_empty() {
                                if dead_guard_state == WholeFileDeadGuard::Start
                                    && let Some(gsym) = not_defined_guard
                                    && pp.cond(cix).outcome() == CondOutcome::NotTaken
                                {
                                    dead_guard_state = WholeFileDeadGuard::Open(gsym);
                                } else {
                                    dead_guard_state = WholeFileDeadGuard::Invalid;
                                }
                            } else if cond_stack.len() == 1 {
                                if ck == CondKind::Endif {
                                    if let WholeFileDeadGuard::Open(gsym) = dead_guard_state {
                                        dead_guard_state = WholeFileDeadGuard::Closed(gsym);
                                    } else {
                                        dead_guard_state = WholeFileDeadGuard::Invalid;
                                    }
                                } else if matches!(
                                    ck,
                                    CondKind::Else
                                        | CondKind::Elif
                                        | CondKind::Elifdef
                                        | CondKind::Elifndef
                                ) {
                                    dead_guard_state = WholeFileDeadGuard::Invalid;
                                }
                            }
                            let opener = pp.cond(cix).opener().unwrap_or(cix);
                            let is_guard_cand = pp.cond(opener).is_guard();
                            if is_guard_cand && cix == opener && tested.len() == 1 {
                                deferred.guard_candidates.push((opener, tested[0]));
                                if cond_stack.is_empty() && top_guard_candidate.is_none() {
                                    top_guard_candidate = Some((opener, tested[0]));
                                }
                                for sym in bare_if {
                                    deferred.guard_if_idents.push((opener, sym, (opener, cix)));
                                }
                            } else if !is_guard_cand || cix != opener {
                                for sym in tested {
                                    table.mark_tested(sym, (opener, cix));
                                }
                                for sym in bare_if {
                                    deferred.bare_if_idents.push((sym, (opener, cix)));
                                }
                            } else {
                                // `is_guard()` with != 1 tested name cannot be
                                // a single-macro guard; treat operands as open.
                                for sym in tested {
                                    table.mark_tested(sym, (opener, cix));
                                }
                                for sym in bare_if {
                                    deferred.bare_if_idents.push((sym, (opener, cix)));
                                }
                            }
                            update_pass1_cond_stack(pp, cix, ck, &mut cond_stack);
                            events.push(ScanEvent::Cond { hash, cond_ix: cix });
                        } else {
                            row_mismatch = true;
                        }
                    } else {
                        if cond_stack.is_empty() {
                            dead_guard_state = WholeFileDeadGuard::Invalid;
                        }
                        match kw {
                            "define" => {
                                let ng =
                                    current_non_guard_witness(&cond_stack, enclosing_non_guard);
                                let cand_guard = if ng.is_none() {
                                    current_candidate_guard(&cond_stack, enclosing_guard)
                                } else {
                                    None
                                };
                                let cond_arm_path: Vec<(CondIx, CondIx)> =
                                    cond_stack.iter().map(|f| (f.chain, f.cur_arm)).collect();
                                let defined_name = parse_user_define_into_table(
                                    sm,
                                    interner,
                                    &mut lexer,
                                    opts,
                                    table,
                                    false,
                                    in_prefix,
                                    in_prefix || ng.is_some(),
                                    ng,
                                    Some((base, hash, cond_arm_path)),
                                    sm.offset_of(hash),
                                );
                                if let Some(sym) = defined_name {
                                    let (guard_only_cond, in_other_cond) =
                                        classify_macro_op_cond(&cond_stack, top_guard_candidate);
                                    macro_ops.push(RawMacroOp {
                                        hash,
                                        sym,
                                        is_define: true,
                                        guard_only_cond,
                                        in_other_cond,
                                    });
                                    if cond_stack.len() == 1
                                        && cond_stack[0].cur_arm == cond_stack[0].chain
                                        && top_guard_candidate == Some((cond_stack[0].chain, sym))
                                    {
                                        direct_guard_define_hash.get_or_insert(hash);
                                    }
                                    if let Some(g) = cand_guard {
                                        deferred.defs_in_candidate_guard.push((sym, g));
                                    }
                                    events.push(ScanEvent::InertDir { hash });
                                } else {
                                    events.push(ScanEvent::NonInertDir { hash });
                                }
                            }
                            "undef" => {
                                let ng =
                                    current_non_guard_witness(&cond_stack, enclosing_non_guard);
                                let target = lexer.next();
                                if let TokKind::Identifier(sym) = target.kind {
                                    table.mark_user_undef(sym, ng);
                                    let (guard_only_cond, in_other_cond) =
                                        classify_macro_op_cond(&cond_stack, top_guard_candidate);
                                    macro_ops.push(RawMacroOp {
                                        hash,
                                        sym,
                                        is_define: false,
                                        guard_only_cond,
                                        in_other_cond,
                                    });
                                }
                                consume_to_eod(&mut lexer, target.kind);
                                events.push(ScanEvent::InertDir { hash });
                            }
                            "include" | "include_next" | "import" | "embed" => {
                                let ik = match kw {
                                    "include" => IncDirKind::Include,
                                    "include_next" => IncDirKind::IncludeNext,
                                    "import" => IncDirKind::Import,
                                    _ => IncDirKind::Embed,
                                };
                                let (is_header_name, operand_idents, parsed_hdr) =
                                    scan_include_operand(sm, &mut lexer, opts);
                                let is_skipped = cond_stack
                                    .iter()
                                    .any(|f| pp.cond(f.cur_arm).outcome() != CondOutcome::Taken);
                                if is_skipped && ik != IncDirKind::Embed {
                                    deferred.skipped_inc_sites.push((base, hash));
                                    if ik == IncDirKind::Include {
                                        let ng = current_non_guard_witness(
                                            &cond_stack,
                                            enclosing_non_guard,
                                        );
                                        deferred.skipped_inc_to_discover.push(PendingSkippedInc {
                                            includer_file: file,
                                            hash,
                                            parsed_hdr,
                                            ng,
                                        });
                                    }
                                }
                                events.push(ScanEvent::Include {
                                    hash,
                                    kind: ik,
                                    is_header_name,
                                    operand_idents,
                                });
                            }
                            "pragma" => {
                                let ng =
                                    current_non_guard_witness(&cond_stack, enclosing_non_guard);
                                let (inert, is_once) = scan_pragma_directive(
                                    sm, interner, &mut lexer, opts, table, ng,
                                );
                                if is_once && cond_stack.is_empty() {
                                    unconditional_pragma_once_hash.get_or_insert(hash);
                                }
                                if inert {
                                    events.push(ScanEvent::InertDir { hash });
                                } else {
                                    events.push(ScanEvent::NonInertDir { hash });
                                }
                            }
                            "error" | "warning" => {
                                consume_to_eod(&mut lexer, dir_tok.kind);
                                // Discard lex diagnostics produced by free-form
                                // `#error`/`#warning` prose (e.g. apostrophes).
                                let _ = lexer.take_diagnostics();
                                events.push(ScanEvent::InertDir { hash });
                            }
                            "line" => {
                                consume_to_eod(&mut lexer, dir_tok.kind);
                                events.push(ScanEvent::InertDir { hash });
                            }
                            _ => {
                                consume_to_eod(&mut lexer, dir_tok.kind);
                                events.push(ScanEvent::NonInertDir { hash });
                            }
                        }
                    }
                }
                _ => {
                    if cond_stack.is_empty() {
                        dead_guard_state = WholeFileDeadGuard::Invalid;
                    }
                    consume_to_eod(&mut lexer, dir_tok.kind);
                    events.push(ScanEvent::NonInertDir { hash });
                }
            }
            lexer.set_in_directive(false);
            let before_errs = events.len();
            drain_lex_errors(&mut lexer, &mut events);
            if events.len() != before_errs && cond_stack.is_empty() {
                dead_guard_state = WholeFileDeadGuard::Invalid;
            }
            continue;
        }

        if cond_stack.is_empty() {
            dead_guard_state = WholeFileDeadGuard::Invalid;
        }

        // Running-text token.
        match tok.kind {
            TokKind::Identifier(sym) => {
                table.used_in_body_or_running.insert(sym);
                if matches!(interner.as_str(sym), "push_macro" | "pop_macro") {
                    let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                    table.mark_all_unstable(ng);
                }
                events.push(ScanEvent::Ident { span: tok.span, sym });
            }
            TokKind::Punct(punct) => {
                events.push(ScanEvent::Punct { punct, hi: tok.span.hi });
            }
            TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                let ng = current_non_guard_witness(&cond_stack, enclosing_non_guard);
                inspect_string_for_pragma_macro(sm, interner, tok, opts, table, ng, None);
                let pragma_inert = decode_simple_string_literal(sm, tok, opts)
                    .is_some_and(|d| is_inert_u_pragma_decoded(&d));
                events.push(ScanEvent::StringTok { pragma_inert });
            }
            TokKind::PpNumber => {
                events.push(ScanEvent::PpNumber(tok.span));
            }
            TokKind::CharLit(_) => {
                events.push(ScanEvent::CharLit);
            }
            TokKind::Unknown => {
                events.push(ScanEvent::LexError { at: tok.span.lo });
            }
            _ => {
                events.push(ScanEvent::OtherTok);
            }
        }
    }

    if cond_cursor != expected_conds.len() {
        row_mismatch = true;
    }

    let dead_ifndef_guard = if !row_mismatch && let WholeFileDeadGuard::Closed(g) = dead_guard_state
    {
        Some(g)
    } else {
        None
    };

    RawInstance {
        base,
        row_mismatch,
        top_guard_candidate,
        direct_guard_define_hash,
        unconditional_pragma_once_hash,
        dead_ifndef_guard,
        macro_ops,
        events,
    }
}

fn classify_macro_op_cond(
    cond_stack: &[Pass1CondFrame],
    top_guard_candidate: Option<(CondIx, Symbol)>,
) -> (Option<CondIx>, bool) {
    if cond_stack.is_empty() {
        (None, false)
    } else if cond_stack.len() == 1
        && cond_stack[0].cur_arm == cond_stack[0].chain
        && top_guard_candidate.is_some_and(|(opener, _)| opener == cond_stack[0].chain)
    {
        (Some(cond_stack[0].chain), false)
    } else {
        (None, true)
    }
}

/// Attaches a conditional witness to any macro targeted by a `push_macro` /
/// `pop_macro` string literal inside a macro body (e.g. `#define DO_POP
/// _Pragma("pop_macro(\"BEGIN_V\")")`) when that macro is mentioned inside a
/// non-guard conditional arm.
fn attach_pragma_macro_witnesses(
    pp: &PpRecord,
    confirmed_guards: &FxHashSet<CondIx>,
    raws: &[RawInstance],
    table: &mut NameTable,
) {
    let has_any = table.entries.values().any(|e| !e.pragma_targets.is_empty());
    if !has_any {
        return;
    }
    for raw in raws {
        let mut stack: Vec<Pass1CondFrame> = Vec::new();
        for ev in &raw.events {
            match *ev {
                ScanEvent::Cond { cond_ix, .. } => {
                    let ck = pp.cond(cond_ix).kind();
                    match ck {
                        CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                            stack.push(Pass1CondFrame {
                                chain: cond_ix,
                                cur_arm: cond_ix,
                                is_guard: confirmed_guards.contains(&cond_ix),
                            });
                        }
                        CondKind::Elif
                        | CondKind::Elifdef
                        | CondKind::Elifndef
                        | CondKind::Else => {
                            if let Some(top) = stack.last_mut() {
                                top.cur_arm = cond_ix;
                            }
                        }
                        CondKind::Endif => {
                            let _ = stack.pop();
                        }
                    }
                }
                ScanEvent::Ident { sym, .. } => {
                    if let Some(f) = stack.iter().rev().find(|f| !f.is_guard)
                        && let Some(targets) = table
                            .entries
                            .get(&sym)
                            .filter(|e| !e.pragma_targets.is_empty())
                            .map(|e| e.pragma_targets.clone())
                    {
                        for t in targets {
                            table.mark_unstable(t, Some((f.chain, f.cur_arm)));
                        }
                    }
                }
                _ => {}
            }
        }
    }
}

/// Returns true for preprocessor built-in predicate operators whose balanced
/// parenthesized argument lists should not be scanned as bare `#if` macro names.
fn is_pp_cond_builtin_op(name: &str) -> bool {
    matches!(
        name,
        "__has_include"
            | "__has_include_next"
            | "__has_embed"
            | "__has_builtin"
            | "__has_constexpr_builtin"
            | "__has_feature"
            | "__has_extension"
            | "__has_attribute"
            | "__has_cpp_attribute"
            | "__has_c_attribute"
            | "__has_declspec_attribute"
            | "__has_warning"
            | "__is_identifier"
    )
}

/// Returns true for C++ keywords / alternative operator tokens that can appear
/// in `#if` expressions without naming a macro.
fn is_pp_cond_keyword(name: &str) -> bool {
    matches!(
        name,
        "true"
            | "false"
            | "and"
            | "or"
            | "not"
            | "bitand"
            | "bitor"
            | "xor"
            | "compl"
            | "and_eq"
            | "or_eq"
            | "xor_eq"
            | "not_eq"
    )
}

/// Scans a conditional directive's condition tokens to EOD and returns:
/// - `tested`: macro names explicitly tested for definedness (`#ifdef`,
///   `#ifndef`, `#elifdef`, `#elifndef`, `defined(N)` / `defined N`), and
/// - `bare_if`: other identifiers in `#if`/`#elif` expressions (which join E
///   if they have no read definition anywhere in the unit).
/// - `not_defined_guard`: `Some(G)` iff the directive is a bare `#ifndef G` or
///   `#if !defined G` / `#if !defined(G)` with no trailing tokens.
#[allow(clippy::too_many_lines)]
fn scan_cond_tested_names(
    lexer: &mut Lexer<'_>,
    interner: &Interner,
    ck: CondKind,
) -> (Vec<Symbol>, Vec<Symbol>, Option<Symbol>) {
    let mut tested = Vec::new();
    let mut bare_if = Vec::new();
    let mut not_defined_guard = None;
    match ck {
        CondKind::Ifdef | CondKind::Ifndef | CondKind::Elifdef | CondKind::Elifndef => {
            let t = lexer.next();
            if let TokKind::Identifier(sym) = t.kind {
                tested.push(sym);
                if ck == CondKind::Ifndef {
                    let after = lexer.next();
                    if matches!(after.kind, TokKind::Eod | TokKind::Eof) {
                        not_defined_guard = Some(sym);
                    } else {
                        consume_to_eod(lexer, after.kind);
                    }
                    return (tested, bare_if, not_defined_guard);
                }
            }
            consume_to_eod(lexer, t.kind);
        }
        CondKind::If | CondKind::Elif => {
            // Tracks exact `#if !defined G` or `#if !defined(G)`.
            #[derive(Clone, Copy)]
            enum NotDef {
                Start,
                Bang,
                Defined,
                LParen,
                Ident(Symbol),
                LParenIdent(Symbol),
                Closed(Symbol),
                Bad,
            }
            let mut nd = if ck == CondKind::If { NotDef::Start } else { NotDef::Bad };
            loop {
                let t = lexer.next();
                match t.kind {
                    TokKind::Eod | TokKind::Eof => break,
                    TokKind::Punct(Punct::Exclaim) => {
                        nd = match nd {
                            NotDef::Start => NotDef::Bang,
                            _ => NotDef::Bad,
                        };
                    }
                    TokKind::Punct(Punct::RParen) => {
                        nd = match nd {
                            NotDef::LParenIdent(sym) => NotDef::Closed(sym),
                            _ => NotDef::Bad,
                        };
                    }
                    TokKind::Identifier(id) => {
                        let s = interner.as_str(id);
                        if s == "defined" {
                            nd = match nd {
                                NotDef::Bang => NotDef::Defined,
                                _ => NotDef::Bad,
                            };
                            let next = lexer.next();
                            match next.kind {
                                TokKind::Identifier(sym) => {
                                    if !tested.contains(&sym) {
                                        tested.push(sym);
                                    }
                                    nd = match nd {
                                        NotDef::Defined => NotDef::Ident(sym),
                                        _ => NotDef::Bad,
                                    };
                                }
                                TokKind::Punct(Punct::LParen) => {
                                    nd = match nd {
                                        NotDef::Defined => NotDef::LParen,
                                        _ => NotDef::Bad,
                                    };
                                    let inner = lexer.next();
                                    if let TokKind::Identifier(sym) = inner.kind {
                                        if !tested.contains(&sym) {
                                            tested.push(sym);
                                        }
                                        nd = match nd {
                                            NotDef::LParen => NotDef::LParenIdent(sym),
                                            _ => NotDef::Bad,
                                        };
                                    } else {
                                        nd = NotDef::Bad;
                                    }
                                    if matches!(inner.kind, TokKind::Eod | TokKind::Eof) {
                                        break;
                                    }
                                }
                                TokKind::Eod | TokKind::Eof => {
                                    nd = NotDef::Bad;
                                    break;
                                }
                                _ => {
                                    nd = NotDef::Bad;
                                }
                            }
                        } else if is_pp_cond_builtin_op(s) {
                            nd = NotDef::Bad;
                            // Skip balanced `(...)` arguments of `__has_include(...)`, etc.
                            let next = lexer.next();
                            if next.kind == TokKind::Punct(Punct::LParen) {
                                let mut depth = 1u32;
                                while depth > 0 {
                                    let inner = lexer.next();
                                    match inner.kind {
                                        TokKind::Punct(Punct::LParen) => depth += 1,
                                        TokKind::Punct(Punct::RParen) => depth -= 1,
                                        TokKind::Eod | TokKind::Eof => break,
                                        _ => {}
                                    }
                                }
                            } else if matches!(next.kind, TokKind::Eod | TokKind::Eof) {
                                break;
                            }
                        } else {
                            nd = NotDef::Bad;
                            if !is_pp_cond_keyword(s) && !bare_if.contains(&id) {
                                bare_if.push(id);
                            }
                        }
                    }
                    _ => {
                        nd = NotDef::Bad;
                    }
                }
            }
            if let NotDef::Ident(sym) | NotDef::Closed(sym) = nd {
                not_defined_guard = Some(sym);
            }
        }
        CondKind::Else | CondKind::Endif => {
            consume_to_eod(lexer, TokKind::Other('#'));
        }
    }
    (tested, bare_if, not_defined_guard)
}

fn update_pass1_cond_stack(
    pp: &PpRecord,
    cix: CondIx,
    ck: CondKind,
    stack: &mut Vec<Pass1CondFrame>,
) {
    match ck {
        CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
            let is_guard = pp.cond(cix).is_guard();
            stack.push(Pass1CondFrame { chain: cix, cur_arm: cix, is_guard });
        }
        CondKind::Elif | CondKind::Elifdef | CondKind::Elifndef | CondKind::Else => {
            if let Some(top) = stack.last_mut() {
                top.cur_arm = cix;
            }
        }
        CondKind::Endif => {
            let _ = stack.pop();
        }
    }
}

fn parse_cond_kind(kw: &str) -> Option<CondKind> {
    match kw {
        "if" => Some(CondKind::If),
        "ifdef" => Some(CondKind::Ifdef),
        "ifndef" => Some(CondKind::Ifndef),
        "elif" => Some(CondKind::Elif),
        "elifdef" => Some(CondKind::Elifdef),
        "elifndef" => Some(CondKind::Elifndef),
        "else" => Some(CondKind::Else),
        "endif" => Some(CondKind::Endif),
        _ => None,
    }
}

fn drain_lex_errors(lexer: &mut Lexer<'_>, events: &mut Vec<ScanEvent>) {
    for diag in lexer.take_diagnostics() {
        if diag.kind.severity() == LexSeverity::Error {
            events.push(ScanEvent::LexError { at: diag.span.lo });
        }
    }
}

fn consume_to_eod(lexer: &mut Lexer<'_>, last: TokKind) {
    if matches!(last, TokKind::Eod | TokKind::Eof) {
        return;
    }
    loop {
        let t = lexer.next();
        if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
            break;
        }
    }
}

fn scan_include_operand(
    sm: &SourceManager,
    lexer: &mut Lexer<'_>,
    opts: LexOptions,
) -> (bool, Vec<Symbol>, Option<(String, bool)>) {
    lexer.set_mode(LexMode::HeaderName);
    let first = lexer.next();
    lexer.set_mode(LexMode::Normal);
    if matches!(first.kind, TokKind::Eod | TokKind::Eof) {
        return (false, Vec::new(), None);
    }
    if first.kind == TokKind::HeaderName {
        let trailing = lexer.next();
        let clean_eod = matches!(trailing.kind, TokKind::Eod | TokKind::Eof);
        if !clean_eod {
            consume_to_eod(lexer, trailing.kind);
        }
        let parsed = clean_eod.then(|| sm.span_text(first.span)).flatten().and_then(|raw| {
            let cleaned = kiln_lex::clean(raw, first.kind, opts.trigraphs);
            if cleaned.len() >= 3 && cleaned.starts_with('<') && cleaned.ends_with('>') {
                Some((cleaned[1..cleaned.len() - 1].to_owned(), true))
            } else if cleaned.len() >= 3 && cleaned.starts_with('"') && cleaned.ends_with('"') {
                Some((cleaned[1..cleaned.len() - 1].to_owned(), false))
            } else {
                None
            }
        });
        return (true, Vec::new(), parsed);
    }
    let mut idents = Vec::new();
    let mut cur = first;
    loop {
        if let TokKind::Identifier(sym) = cur.kind {
            idents.push(sym);
        }
        if matches!(cur.kind, TokKind::Eod | TokKind::Eof) {
            break;
        }
        cur = lexer.next();
    }
    (false, idents, None)
}

/// Lightweight token kind used for Rule B & Rule P analysis on a `#define` body.
#[derive(Clone, Copy, PartialEq, Eq)]
enum BodyTok {
    Ident(Symbol),
    LParen,
    RParen,
    LBrace,
    RBrace,
    Comma,
    PpNumber,
    PlusMinus,
    CharOrStringLit,
    HashHash,
    Other,
}

/// Extracted Rule-B / Rule-P / A1 facts for a single `#define` body.
#[allow(clippy::struct_excessive_bools)]
struct ParsedBody {
    func_like: bool,
    is_empty: bool,
    breaks_b1: bool,
    breaks_b2: bool,
    paren_unbalanced: bool,
    cc: bool,
    has_paste: bool,
    paste_lhs_params: u64,
    paste_lhs_all: bool,
    unclosable_paste: bool,
    spelled_defined: bool,
    body_refs: Vec<Symbol>,
    paren_refs: Vec<Symbol>,
    paste_refs: Vec<PasteRef>,
    pragma_targets: Vec<Symbol>,
}

/// Parses the parameter list (if any) of a `#define` after the macro name.
/// Returns `None` if a function-like parameter list is unclosed.
struct ParsedParams {
    func_like: bool,
    variadic: bool,
    variadic_param: Option<Symbol>,
    params: Vec<Symbol>,
    first_body_tok: Token,
}

fn parse_define_params(lexer: &mut Lexer<'_>, interner: &Interner) -> Option<ParsedParams> {
    let cur = lexer.next();
    if cur.kind != TokKind::Punct(Punct::LParen) || cur.flags.contains(TokFlags::LEADING_SPACE) {
        return Some(ParsedParams {
            func_like: false,
            variadic: false,
            variadic_param: None,
            params: Vec::new(),
            first_body_tok: cur,
        });
    }
    let mut params = Vec::new();
    let mut variadic = false;
    let mut variadic_param = None;
    let mut last_ident = None;
    let mut closed = false;
    loop {
        let p = lexer.next();
        match p.kind {
            TokKind::Punct(Punct::RParen) => {
                closed = true;
                break;
            }
            TokKind::Identifier(psym) => {
                params.push(psym);
                last_ident = Some(psym);
            }
            TokKind::Punct(Punct::Ellipsis) => {
                variadic = true;
                variadic_param = Some(last_ident.unwrap_or_else(|| interner.intern("__VA_ARGS__")));
            }
            TokKind::Punct(Punct::Comma) => {
                last_ident = None;
            }
            TokKind::Eod | TokKind::Eof => break,
            _ => last_ident = None,
        }
    }
    if !closed {
        return None;
    }
    Some(ParsedParams {
        func_like: true,
        variadic,
        variadic_param,
        params,
        first_body_tok: lexer.next(),
    })
}

/// Runs Rule B (single bracket stack, with `__VA_OPT__(`..`)` nested on its own)
/// and Rule P over a `#define` replacement list.
#[allow(clippy::too_many_lines)]
fn analyze_define_body(
    interner: &Interner,
    body: &[BodyTok],
    params: &[Symbol],
    variadic_param: Option<Symbol>,
    func_like: bool,
    pragma_targets: Vec<Symbol>,
) -> ParsedBody {
    let va_opt_sym = interner.intern("__VA_OPT__");
    let defined_sym = interner.intern("defined");

    let mut stack: Vec<BracketFrame> = Vec::new();
    let mut paren_only_depth = 0u32;
    let mut paren_unbalanced = false;
    let mut breaks_b1 = false;
    let mut breaks_b2 = false;
    let mut cc = false;
    let mut has_paste = false;
    let mut paste_lhs_params = 0u64;
    let mut paste_lhs_all = false;
    let mut unclosable_paste = false;
    let mut spelled_defined = false;
    let mut body_refs: Vec<Symbol> = Vec::new();
    let mut paren_refs: Vec<Symbol> = Vec::new();
    let mut paste_refs: Vec<PasteRef> = Vec::new();

    let mut k = 0usize;
    while k < body.len() {
        // `__VA_OPT__(` must nest on its own; its parens are not a group for
        // exposed/bare/counted.
        if let [BodyTok::Ident(id), BodyTok::LParen, ..] = &body[k..]
            && *id == va_opt_sym
        {
            stack.push(BracketFrame::VaOpt);
            paren_only_depth += 1;
            k += 2;
            continue;
        }
        match body[k] {
            BodyTok::LBrace => stack.push(BracketFrame::Brace),
            BodyTok::RBrace => {
                if stack.pop() != Some(BracketFrame::Brace) {
                    breaks_b1 = true;
                }
            }
            BodyTok::LParen => {
                stack.push(BracketFrame::Paren { counted: true });
                paren_only_depth += 1;
            }
            BodyTok::RParen => {
                if paren_only_depth == 0 {
                    paren_unbalanced = true;
                } else {
                    paren_only_depth -= 1;
                }
                match stack.pop() {
                    Some(BracketFrame::Paren { .. } | BracketFrame::VaOpt) => {}
                    _ => breaks_b1 = true,
                }
            }
            BodyTok::Comma => {
                if is_exposed(&stack) {
                    cc = true;
                }
                if in_counted_group(&stack) && is_bare(&stack) {
                    breaks_b2 = true;
                }
            }
            BodyTok::HashHash => {
                has_paste = true;
                // Rule P: inspect the LHS operand of `##`.
                // A `pp-number` LHS always yields a `pp-number` (or is
                // ill-formed under A1); a parameter LHS records its parameter
                // index so callers must supply a `pp-number`; any non-parameter
                // identifier or other token makes the paste unclosable.
                if k > 0 && k + 1 < body.len() {
                    match body[k - 1] {
                        BodyTok::PpNumber => {}
                        BodyTok::Ident(lhs) => {
                            if let Some(pos) = params.iter().position(|&p| p == lhs) {
                                if variadic_param == Some(lhs) || pos >= 64 {
                                    paste_lhs_all = true;
                                } else {
                                    paste_lhs_params |= 1u64 << pos;
                                }
                            } else if variadic_param == Some(lhs) {
                                paste_lhs_all = true;
                            } else {
                                unclosable_paste = true;
                            }
                        }
                        _ => {
                            unclosable_paste = true;
                        }
                    }
                }
            }
            BodyTok::Ident(sym) => {
                let is_variadic = variadic_param == Some(sym);
                if is_variadic {
                    if is_exposed(&stack) {
                        cc = true;
                    }
                    if in_counted_group(&stack) && is_bare(&stack) {
                        breaks_b2 = true;
                    }
                } else if !params.contains(&sym) {
                    if sym == defined_sym {
                        spelled_defined = true;
                    }
                    if !body_refs.contains(&sym) {
                        body_refs.push(sym);
                    }
                    if in_counted_group(&stack) && !paren_refs.contains(&sym) {
                        paren_refs.push(sym);
                    }
                    let pr = classify_body_paste_ref(sym, body, k + 1, params, variadic_param);
                    if !paste_refs.contains(&pr) {
                        paste_refs.push(pr);
                    }
                }
            }
            BodyTok::PpNumber | BodyTok::PlusMinus | BodyTok::CharOrStringLit | BodyTok::Other => {}
        }
        k += 1;
    }

    if !stack.is_empty() {
        breaks_b1 = true;
    }
    if paren_only_depth != 0 {
        paren_unbalanced = true;
    }

    ParsedBody {
        func_like,
        is_empty: body.is_empty(),
        breaks_b1,
        breaks_b2,
        paren_unbalanced,
        cc,
        has_paste,
        paste_lhs_params,
        paste_lhs_all,
        unclosable_paste,
        spelled_defined,
        body_refs,
        paren_refs,
        paste_refs,
        pragma_targets,
    }
}

/// Classifies one top-level comma piece passed in a body call for Rule P.
fn classify_body_paste_arg(
    piece: &[BodyTok],
    params: &[Symbol],
    variadic_param: Option<Symbol>,
) -> PasteArgKind {
    if piece.is_empty() {
        return PasteArgKind::Other;
    }
    // Single parameter `p`, optional `+/-` prefix before `p`, or `p ## ident/num`
    // (as in clang's `__uint_c(v, suffix) __int_c_join(v##U, suffix)`).
    if let [BodyTok::Ident(sym)] = piece
        && variadic_param != Some(*sym)
        && let Some(pos) = params.iter().position(|&p| p == *sym)
        && let Ok(p) = u8::try_from(pos)
    {
        return PasteArgKind::Param(p);
    }
    if let [BodyTok::Ident(sym), BodyTok::HashHash, rhs] = piece
        && matches!(rhs, BodyTok::Ident(_) | BodyTok::PpNumber)
        && variadic_param != Some(*sym)
        && let Some(pos) = params.iter().position(|&p| p == *sym)
        && let Ok(p) = u8::try_from(pos)
    {
        return PasteArgKind::Param(p);
    }
    // Non-empty `+/-` + `pp-number` ending in a `pp-number`.
    if piece.iter().all(|t| matches!(t, BodyTok::PpNumber | BodyTok::PlusMinus))
        && matches!(piece.last(), Some(BodyTok::PpNumber))
    {
        return PasteArgKind::EndsPpNumber;
    }
    // Non-empty RHS-safe sequence (identifiers, literals, `+/-`).
    if piece.iter().all(|t| {
        matches!(
            t,
            BodyTok::Ident(_) | BodyTok::PpNumber | BodyTok::PlusMinus | BodyTok::CharOrStringLit
        )
    }) {
        return PasteArgKind::RhsSafeIdent;
    }
    PasteArgKind::Other
}

/// Classifies a non-parameter identifier reference inside a `#define` body
/// (user or platform) for Rule P.
fn classify_body_paste_ref(
    target: Symbol,
    body: &[BodyTok],
    mut idx: usize,
    params: &[Symbol],
    variadic_param: Option<Symbol>,
) -> PasteRef {
    if !matches!(body.get(idx), Some(BodyTok::LParen)) {
        return PasteRef::Bare { target };
    }
    idx += 1;
    let mut depth = 1u32;
    let mut args: Vec<PasteArgKind> = Vec::new();
    let mut piece_start = idx;
    let mut closed = false;
    while idx < body.len() && depth > 0 {
        match body[idx] {
            BodyTok::LParen => depth += 1,
            BodyTok::RParen => {
                depth -= 1;
                if depth == 0 {
                    args.push(classify_body_paste_arg(
                        &body[piece_start..idx],
                        params,
                        variadic_param,
                    ));
                    closed = true;
                }
            }
            BodyTok::Comma if depth == 1 => {
                args.push(classify_body_paste_arg(&body[piece_start..idx], params, variadic_param));
                piece_start = idx + 1;
            }
            _ => {}
        }
        idx += 1;
    }
    let extra_groups = !closed || matches!(body.get(idx), Some(BodyTok::LParen));
    PasteRef::Call { target, args, extra_groups }
}

fn tok_to_body_tok(kind: TokKind) -> BodyTok {
    match kind {
        TokKind::Identifier(sym) => BodyTok::Ident(sym),
        TokKind::Punct(Punct::LParen) => BodyTok::LParen,
        TokKind::Punct(Punct::RParen) => BodyTok::RParen,
        TokKind::Punct(Punct::LBrace) => BodyTok::LBrace,
        TokKind::Punct(Punct::RBrace) => BodyTok::RBrace,
        TokKind::Punct(Punct::Comma) => BodyTok::Comma,
        TokKind::Punct(Punct::HashHash) => BodyTok::HashHash,
        TokKind::PpNumber => BodyTok::PpNumber,
        TokKind::Punct(Punct::Plus | Punct::Minus) => BodyTok::PlusMinus,
        TokKind::CharLit(_) | TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
            BodyTok::CharOrStringLit
        }
        _ => BodyTok::Other,
    }
}

/// Parses a `#define` line in user text (or `<command line>`) into `NameTable`.
/// Returns `Some(name)` on a well-formed directive, `None` otherwise.
#[allow(clippy::too_many_arguments)]
fn parse_user_define_into_table(
    sm: &SourceManager,
    interner: &Interner,
    lexer: &mut Lexer<'_>,
    opts: LexOptions,
    table: &mut NameTable,
    cmdline: bool,
    in_prefix: bool,
    unstable_def: bool,
    witness: Option<CondWitness>,
    def_site: Option<DefineSiteInfo>,
    def_phys: Option<(FileId, u32)>,
) -> Option<Symbol> {
    let name_tok = lexer.next();
    let TokKind::Identifier(name) = name_tok.kind else {
        consume_to_eod(lexer, name_tok.kind);
        return None;
    };
    let pparams = parse_define_params(lexer, interner)?;

    let mut tokens: Vec<CanonTok> = Vec::new();
    let mut body: Vec<BodyTok> = Vec::new();
    let mut pragma_targets: Vec<Symbol> = Vec::new();
    let mut cur = pparams.first_body_tok;

    while !matches!(cur.kind, TokKind::Eod | TokKind::Eof) {
        body.push(tok_to_body_tok(cur.kind));
        match cur.kind {
            TokKind::Identifier(sym) => {
                if matches!(interner.as_str(sym), "push_macro" | "pop_macro") {
                    table.mark_all_unstable(witness);
                }
                tokens.push(CanonTok::Ident(sym));
            }
            TokKind::Punct(p) => {
                tokens.push(CanonTok::Punct(p));
            }
            TokKind::StringLit(_) | TokKind::RawStringLit(_) => {
                inspect_string_for_pragma_macro(
                    sm,
                    interner,
                    cur,
                    opts,
                    table,
                    witness,
                    Some(&mut pragma_targets),
                );
                let text = sm
                    .span_text(cur.span)
                    .map(|s| kiln_lex::clean(s, cur.kind, opts.trigraphs))
                    .unwrap_or_default();
                tokens.push(CanonTok::Other(text));
            }
            TokKind::PpNumber => {
                let text = sm
                    .span_text(cur.span)
                    .map(|s| kiln_lex::clean(s, cur.kind, opts.trigraphs))
                    .unwrap_or_default();
                tokens.push(CanonTok::PpNumber(text));
            }
            _ => {
                let text = sm
                    .span_text(cur.span)
                    .map(|s| kiln_lex::clean(s, cur.kind, opts.trigraphs))
                    .unwrap_or_default();
                tokens.push(CanonTok::Other(text));
            }
        }
        cur = lexer.next();
    }

    let parsed = analyze_define_body(
        interner,
        &body,
        &pparams.params,
        pparams.variadic_param,
        pparams.func_like,
        pragma_targets,
    );
    let canon = CanonDef {
        func_like: pparams.func_like,
        variadic: pparams.variadic,
        params: pparams.params,
        tokens,
    };
    table.record_user_define(
        interner,
        name,
        canon,
        parsed,
        cmdline,
        in_prefix,
        unstable_def,
        witness,
        def_site,
        def_phys,
    );
    Some(name)
}

/// Parses a `#define` line in platform text (TU-scope system headers and
/// `<built-in>` predefines) without allocating canonical token strings.
fn parse_platform_define_into_table(
    interner: &Interner,
    lexer: &mut Lexer<'_>,
    table: &mut NameTable,
) {
    let name_tok = lexer.next();
    let TokKind::Identifier(name) = name_tok.kind else {
        consume_to_eod(lexer, name_tok.kind);
        return;
    };
    let Some(pparams) = parse_define_params(lexer, interner) else {
        return;
    };

    let mut body: Vec<BodyTok> = Vec::new();
    let mut cur = pparams.first_body_tok;
    while !matches!(cur.kind, TokKind::Eod | TokKind::Eof) {
        body.push(tok_to_body_tok(cur.kind));
        cur = lexer.next();
    }

    let parsed = analyze_define_body(
        interner,
        &body,
        &pparams.params,
        pparams.variadic_param,
        pparams.func_like,
        Vec::new(),
    );
    table.record_platform_define(name, parsed);
}

/// Scans a `#pragma` line (after `pragma`). Updates `NameTable` for
/// `push_macro`/`pop_macro` and returns `(is_inert, is_once)`.
fn scan_pragma_directive(
    sm: &SourceManager,
    interner: &Interner,
    lexer: &mut Lexer<'_>,
    opts: LexOptions,
    table: &mut NameTable,
    witness: Option<CondWitness>,
) -> (bool, bool) {
    let mut toks: Vec<Token> = Vec::new();
    loop {
        let t = lexer.next();
        if matches!(t.kind, TokKind::Eod | TokKind::Eof) {
            break;
        }
        toks.push(t);
    }
    let Some(first) = toks.first() else {
        return (true, false); // empty `#pragma`
    };
    let TokKind::Identifier(first_id) = first.kind else {
        return (false, false);
    };
    let first_str = interner.as_str(first_id);
    if matches!(first_str, "push_macro" | "pop_macro") {
        let parsed = parse_pragma_macro_tokens(sm, &toks[1..], opts);
        if let Some(name) = parsed {
            let sym = interner.intern(&name);
            table.mark_pragma_macro(sym, witness);
        } else {
            table.mark_all_unstable(witness);
        }
        return (true, false);
    }

    for &t in &toks[1..] {
        if let TokKind::Identifier(id) = t.kind
            && matches!(interner.as_str(id), "push_macro" | "pop_macro")
        {
            table.mark_all_unstable(witness);
        } else if matches!(t.kind, TokKind::StringLit(_) | TokKind::RawStringLit(_)) {
            inspect_string_for_pragma_macro(sm, interner, t, opts, table, witness, None);
        }
    }

    let second_str = toks.get(1).and_then(|t| match t.kind {
        TokKind::Identifier(id) => Some(interner.as_str(id)),
        _ => None,
    });
    (is_known_scope_free_pragma(first_str, second_str), first_str == "once")
}

fn is_known_scope_free_pragma(first: &str, second: Option<&str>) -> bool {
    match first {
        "once" | "warning" | "diagnostic" | "pack" | "message" | "region" | "endregion"
        | "comment" | "STDC" | "ident" | "mark" | "hdrstop" | "system_header" | "intrinsic"
        | "function" | "optimize" | "section" | "init_seg" | "data_seg" | "code_seg"
        | "const_seg" | "bss_seg" | "vtordisp" | "float_control" | "fp_contract"
        | "fenv_access" | "include_alias" | "detect_mismatch" | "deprecated" | "unroll"
        | "nounroll" | "ivdep" => true,
        "GCC" => matches!(
            second,
            Some(
                "diagnostic"
                    | "warning"
                    | "error"
                    | "system_header"
                    | "dependency"
                    | "poison"
                    | "ivdep"
                    | "unroll"
                    | "novector"
                    | "optimize"
                    | "target"
            )
        ),
        "clang" => matches!(
            second,
            Some(
                "diagnostic"
                    | "loop"
                    | "fp"
                    | "optimize"
                    | "section"
                    | "builtin"
                    | "final"
                    | "deprecated"
                    | "denormal_fpenv"
                    | "system_header"
            )
        ),
        _ => false,
    }
}

/// Parses `( "NAME" )` after `#pragma push_macro` / `#pragma pop_macro`.
fn parse_pragma_macro_tokens(
    sm: &SourceManager,
    rest: &[Token],
    opts: LexOptions,
) -> Option<String> {
    if rest.len() < 3 {
        return None;
    }
    if rest.first()?.kind != TokKind::Punct(Punct::LParen)
        || rest.last()?.kind != TokKind::Punct(Punct::RParen)
    {
        return None;
    }
    let mut name = String::new();
    for &t in &rest[1..rest.len() - 1] {
        if !matches!(t.kind, TokKind::StringLit(_) | TokKind::RawStringLit(_)) {
            return None;
        }
        let s = decode_simple_string_literal(sm, t, opts)?;
        name.push_str(&s);
    }
    (!name.is_empty()).then_some(name)
}

/// Inspects a string or raw-string literal for `push_macro`/`pop_macro`
/// (e.g. `_Pragma("pop_macro(\"FOO\")")`).
fn inspect_string_for_pragma_macro(
    sm: &SourceManager,
    interner: &Interner,
    tok: Token,
    opts: LexOptions,
    table: &mut NameTable,
    witness: Option<CondWitness>,
    out_targets: Option<&mut Vec<Symbol>>,
) {
    let Some(raw) = sm.span_text(tok.span) else { return };
    let maybe_macro = raw.contains("macro")
        || raw.contains("\\x")
        || raw.contains("\\u")
        || raw.contains("\\U")
        || raw.contains("\\0")
        || raw.contains("\\1")
        || (raw.contains("push") && raw.contains('\\'))
        || (raw.contains("pop") && raw.contains('\\'));
    if !maybe_macro {
        return;
    }
    let Some(decoded) = decode_simple_string_literal(sm, tok, opts) else {
        if raw.contains("push") || raw.contains("pop") || raw.contains("macro") {
            table.mark_all_unstable(witness);
        }
        return;
    };
    if !decoded.contains("push_macro") && !decoded.contains("pop_macro") {
        return;
    }
    if let Some(name) = parse_pragma_string_macro_name(&decoded) {
        let sym = interner.intern(&name);
        table.mark_pragma_macro(sym, witness);
        if let Some(targets) = out_targets
            && !targets.contains(&sym)
        {
            targets.push(sym);
        }
    } else {
        table.mark_all_unstable(witness);
    }
}

/// Returns true iff a decoded `_Pragma(...)` string names `push_macro`,
/// `pop_macro`, or a known scope-free pragma.
fn is_inert_u_pragma_decoded(decoded: &str) -> bool {
    fn word(src: &str) -> (&str, &str) {
        let end = src
            .bytes()
            .position(|b| !(b.is_ascii_alphanumeric() || b == b'_'))
            .unwrap_or(src.len());
        (&src[..end], src[end..].trim_start())
    }
    let s = decoded.trim();
    if s.is_empty() {
        return true;
    }
    let (first, rest) = word(s);
    if matches!(first, "push_macro" | "pop_macro") {
        return true;
    }
    let (second, _) = word(rest);
    is_known_scope_free_pragma(first, (!second.is_empty()).then_some(second))
}

/// Decodes a cleaned string or raw-string literal (as stored in `CanonTok::Other`).
fn decode_cleaned_string_literal(cleaned: &str) -> Option<String> {
    let quote = cleaned.find('"')?;
    let prefix = &cleaned[..quote];
    if prefix.ends_with('R') {
        let after_quote = &cleaned[quote + 1..];
        let open_paren = after_quote.find('(')?;
        let delim = &after_quote[..open_paren];
        let close_pat = format!("){delim}\"");
        let body_and_rest = &after_quote[open_paren + 1..];
        let close_pos = body_and_rest.rfind(&close_pat)?;
        Some(body_and_rest[..close_pos].to_owned())
    } else {
        let last_q = cleaned.rfind('"')?;
        if last_q <= quote {
            return None;
        }
        unescape_c_string(&cleaned[quote + 1..last_q])
    }
}

/// Decodes a C++ string literal or raw-string literal to its character payload.
fn decode_simple_string_literal(
    sm: &SourceManager,
    tok: Token,
    opts: LexOptions,
) -> Option<String> {
    let raw = sm.span_text(tok.span)?;
    let cleaned = kiln_lex::clean(raw, tok.kind, opts.trigraphs);
    match tok.kind {
        TokKind::RawStringLit(_) | TokKind::StringLit(_) => decode_cleaned_string_literal(&cleaned),
        _ => None,
    }
}

/// Minimal C/C++ string escape decoder sufficient for `_Pragma` / `#pragma` strings.
fn unescape_c_string(s: &str) -> Option<String> {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let esc = chars.next()?;
        match esc {
            '"' => out.push('"'),
            '\'' => out.push('\''),
            '\\' => out.push('\\'),
            '?' => out.push('?'),
            'n' => out.push('\n'),
            'r' => out.push('\r'),
            't' => out.push('\t'),
            'v' => out.push('\x0B'),
            'f' => out.push('\x0C'),
            'a' => out.push('\x07'),
            'b' => out.push('\x08'),
            'x' => {
                let mut val = 0u32;
                let mut any = false;
                while let Some(&h) = chars.peek() {
                    let Some(d) = h.to_digit(16) else { break };
                    any = true;
                    val = val.checked_mul(16)?.checked_add(d)?;
                    chars.next();
                }
                if !any {
                    return None;
                }
                out.push(char::from_u32(val)?);
            }
            '0'..='7' => {
                let mut val = esc.to_digit(8)?;
                for _ in 0..2 {
                    if let Some(&o) = chars.peek()
                        && let Some(d) = o.to_digit(8)
                    {
                        val = val * 8 + d;
                        chars.next();
                    } else {
                        break;
                    }
                }
                out.push(char::from_u32(val)?);
            }
            'u' | 'U' => {
                let n = if esc == 'u' { 4 } else { 8 };
                let mut val = 0u32;
                for _ in 0..n {
                    val = val * 16 + chars.next()?.to_digit(16)?;
                }
                out.push(char::from_u32(val)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Parses a `_Pragma` payload of the form `push_macro("NAME")` or
/// `pop_macro("NAME")` (ignoring surrounding whitespace). Returns `None` for
/// any other form so the caller fails closed (`all_unstable = true`).
fn parse_pragma_string_macro_name(decoded: &str) -> Option<String> {
    let s = decoded.trim();
    let rest = s.strip_prefix("push_macro").or_else(|| s.strip_prefix("pop_macro"))?.trim_start();
    let rest = rest.strip_prefix('(')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut inner = String::new();
    let mut chars = rest.chars();
    let mut closed = false;
    while let Some(c) = chars.next() {
        if c == '"' {
            closed = true;
            break;
        }
        if c == '\\' {
            inner.push(c);
            inner.push(chars.next()?);
        } else {
            inner.push(c);
        }
    }
    if !closed {
        return None;
    }
    let tail = chars.as_str().trim_start();
    let tail = tail.strip_prefix(')')?.trim();
    if !tail.is_empty() {
        return None;
    }
    let name = unescape_c_string(&inner)?;
    (!name.is_empty()).then_some(name)
}

/// Per-frame conditional state maintained during Pass 2.
#[allow(clippy::struct_excessive_bools)]
struct CondFrame {
    chain: CondIx,
    cur_arm: CondIx,
    chain_lo: Loc,
    is_guard: bool,
    arm_is_live: bool,
    brace_depth: i32,
    brace_min: i32,
    used_live_fixed_macro: bool,
    arm_non_inert_witness: Option<(CondWitness, HazardCause)>,
    arm_has_lex_error: bool,
    arm_impossible_unresolvable: bool,
    non_inert_witness: Option<(CondWitness, HazardCause)>,
    entry_boundary: bool,
    all_arms_boundary: bool,
    has_else: bool,
}

/// Pass 2: analyze one user instance (after all its entered children have been
/// finalized) to produce hazards, H1–H4 tables, and top-level balance.
#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
fn analyze_instance(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    confirmed_guards: &FxHashSet<CondIx>,
    effective_onces: &FxHashSet<Loc>,
    pragma_op_sym: Symbol,
    va_opt_sym: Symbol,
    defined_sym: Symbol,
    inc_by_hash: &FxHashMap<Loc, usize>,
    open_operand_hashes: &FxHashSet<Loc>,
    tu_system_instances: &FxHashSet<Loc>,
    system_includes_user: &FxHashSet<Loc>,
    skipped_inc_results: &FxHashMap<Loc, SkippedSiteEval>,
    done_children: &FxHashMap<Loc, InstanceScan>,
    raw: &RawInstance,
) -> InstanceScan {
    let sound_guard = raw.top_guard_candidate.filter(|&(opener, gsym)| {
        raw.direct_guard_define_hash.is_some()
            && confirmed_guards.contains(&opener)
            && !table.all_unstable
            && table
                .entries
                .get(&gsym)
                .is_some_and(|e| e.user_def && !e.unstable && !e.multiple_def_sites)
    });
    let sound_guard_opener = sound_guard.map(|(opener, _)| opener);
    let guard_shield = sound_guard.and(raw.direct_guard_define_hash);
    // `#pragma once` in the main file is ignored unless the main file is
    // compiled as a header (`opts.main_is_header`); `pp.onces()` records only
    // directives that took effect.
    let once_shield = raw.unconditional_pragma_once_hash.filter(|h| effective_onces.contains(h));
    let shield_at = match (guard_shield, once_shield) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    if raw.row_mismatch {
        return InstanceScan {
            row_mismatch: true,
            hazards: Vec::new(),
            unterminated: Vec::new(),
            dirs: Vec::new(),
            cond_rows: Vec::new(),
            cond_boundary: FxHashMap::default(),
            closed_chains: Vec::new(),
            mentions: Vec::new(),
            entered_children: Vec::new(),
            entered_sys_children: Vec::new(),
            skipped_guard_children: Vec::new(),
            ends_at_boundary: false,
            top_brace_depth: 0,
            top_brace_min: 0,
            has_opaque_top_hot: false,
            sound_guard_opener: None,
            shield_at: None,
            dead_ifndef_guard: None,
            macro_ops: Vec::new(),
            assumptions: Vec::new(),
            all_assumptions: PlacementAssumptions::NONE,
        };
    }
    let mut macro_ops: Vec<MacroOp> = raw
        .macro_ops
        .iter()
        .map(|op| MacroOp {
            hash: op.hash,
            sym: op.sym,
            is_define: op.is_define,
            unconditional: !op.in_other_cond
                && (op.guard_only_cond.is_none() || op.guard_only_cond == sound_guard_opener),
        })
        .collect();

    let mut hazards: Vec<Hazard> = Vec::new();
    let mut dirs: Vec<DirLoc> = Vec::new();
    let mut cond_rows: Vec<CondRowRecord> = Vec::new();
    let mut cond_boundary: FxHashMap<CondIx, bool> = FxHashMap::default();
    let mut closed_chains: Vec<ClosedChain> = Vec::new();
    let mut mentions: Vec<MentionRecord> = Vec::new();
    let mut entered_children: Vec<EnteredChild> = Vec::new();
    let mut entered_sys_children: Vec<Loc> = Vec::new();
    let mut skipped_guard_children: Vec<(Loc, Option<FileId>)> = Vec::new();
    let mut assumptions: Vec<(Loc, PlacementAssumptions)> = Vec::new();
    let mut all_assumptions = PlacementAssumptions::NONE;

    let mut cond_stack: Vec<CondFrame> = Vec::new();
    let mut at_boundary = true;
    let mut top_brace_depth = 0i32;
    let mut top_brace_min = 0i32;
    let mut has_opaque_top_hot = false;

    let events = &raw.events;
    let mut i = 0usize;
    while i < events.len() {
        let all_live = cond_stack.iter().all(|f| f.arm_is_live);
        match &events[i] {
            &ScanEvent::Cond { hash, cond_ix } => {
                let crow = pp.cond(cond_ix);
                let ck = crow.kind();
                let opener = crow.opener().unwrap_or(cond_ix);
                dirs.push(DirLoc { hash, witness: Some((opener, cond_ix)) });
                cond_rows.push(CondRowRecord { hash, cond_ix });

                match ck {
                    CondKind::If | CondKind::Ifdef | CondKind::Ifndef => {
                        cond_boundary.insert(cond_ix, at_boundary);
                        let is_guard = confirmed_guards.contains(&cond_ix);
                        let arm_is_live = crow.outcome() == CondOutcome::Taken;
                        cond_stack.push(CondFrame {
                            chain: cond_ix,
                            cur_arm: cond_ix,
                            chain_lo: hash,
                            is_guard,
                            arm_is_live,
                            brace_depth: 0,
                            brace_min: 0,
                            used_live_fixed_macro: false,
                            arm_non_inert_witness: None,
                            arm_has_lex_error: false,
                            arm_impossible_unresolvable: false,
                            non_inert_witness: None,
                            entry_boundary: at_boundary,
                            all_arms_boundary: true,
                            has_else: false,
                        });
                    }
                    CondKind::Elif | CondKind::Elifdef | CondKind::Elifndef | CondKind::Else => {
                        if let Some(frame) = cond_stack.last_mut() {
                            let arm_boundary = finish_arm_check(sm, pp, index, frame, at_boundary);
                            cond_boundary.insert(cond_ix, arm_boundary);
                            frame.all_arms_boundary &= arm_boundary;
                            if ck == CondKind::Else {
                                frame.has_else = true;
                            }
                            frame.cur_arm = cond_ix;
                            frame.arm_is_live = crow.outcome() == CondOutcome::Taken;
                            frame.brace_depth = 0;
                            frame.brace_min = 0;
                            frame.used_live_fixed_macro = false;
                            frame.arm_non_inert_witness = None;
                            frame.arm_has_lex_error = false;
                            frame.arm_impossible_unresolvable = false;
                            at_boundary = frame.entry_boundary;
                        } else {
                            cond_boundary.insert(cond_ix, at_boundary);
                            hazards.push(Hazard {
                                at: hash,
                                witness: Some((opener, cond_ix)),
                                cause: HazardCause::Other,
                            });
                            at_boundary = false;
                        }
                    }
                    CondKind::Endif => {
                        if let Some(mut frame) = cond_stack.pop() {
                            let arm_boundary =
                                finish_arm_check(sm, pp, index, &mut frame, at_boundary);
                            cond_boundary.insert(cond_ix, arm_boundary);
                            closed_chains.push(ClosedChain {
                                opener_hash: frame.chain_lo,
                                endif_hash: hash,
                            });
                            if !frame.is_guard
                                && let Some((w, cause)) = frame.non_inert_witness
                            {
                                hazards.push(Hazard { at: hash, witness: Some(w), cause });
                                if let Some(outer) =
                                    cond_stack.iter_mut().rev().find(|f| !f.is_guard)
                                {
                                    outer.arm_non_inert_witness.get_or_insert((w, cause));
                                }
                            }
                            at_boundary = frame.all_arms_boundary
                                && arm_boundary
                                && (frame.has_else || frame.entry_boundary);
                        } else {
                            cond_boundary.insert(cond_ix, at_boundary);
                            hazards.push(Hazard {
                                at: hash,
                                witness: Some((opener, cond_ix)),
                                cause: HazardCause::Other,
                            });
                            at_boundary = false;
                        }
                    }
                }
                i += 1;
            }
            ScanEvent::Include { hash, kind, is_header_name, operand_idents } => {
                let hash = *hash;
                let kind = *kind;
                let is_header_name = *is_header_name;
                dirs.push(DirLoc { hash, witness: None });

                if !all_live {
                    match skipped_inc_results.get(&hash) {
                        Some(SkippedSiteEval::Unresolvable) => {
                            let a = PlacementAssumptions::A1_A3_UNRESOLVABLE;
                            assumptions.push((hash, a));
                            all_assumptions.insert(a);
                            if let Some(frame) = cond_stack.last_mut() {
                                frame.arm_impossible_unresolvable = true;
                            }
                        }
                        Some(SkippedSiteEval::PlatformSystem { .. }) => {
                            let a = PlacementAssumptions::A2_PLATFORM;
                            assumptions.push((hash, a));
                            all_assumptions.insert(a);
                        }
                        Some(SkippedSiteEval::InertUser {
                            impossible_unresolvable,
                            boundary,
                            macro_ops: skipped_mops,
                            assumptions: a,
                            ..
                        }) => {
                            assumptions.push((hash, *a));
                            all_assumptions.insert(*a);
                            for &(sym, is_define) in skipped_mops {
                                macro_ops.push(MacroOp {
                                    hash,
                                    sym,
                                    is_define,
                                    unconditional: false,
                                });
                            }
                            if *impossible_unresolvable && let Some(frame) = cond_stack.last_mut() {
                                frame.arm_impossible_unresolvable = true;
                            }
                            match boundary {
                                BoundaryEffect::Transparent => {}
                                BoundaryEffect::EndsAtBoundary => at_boundary = true,
                                BoundaryEffect::NonBoundary => at_boundary = false,
                            }
                        }
                        Some(SkippedSiteEval::NonInert) | None => {
                            mark_innermost_non_guard_non_inert(
                                &mut cond_stack,
                                HazardCause::SkippedInclude,
                            );
                            at_boundary = false;
                        }
                    }
                    i += 1;
                    continue;
                }

                // R3: macro-form operand must be all fixed (no unstable/platform/open/builtin ident).
                if !is_header_name && open_operand_hashes.contains(&hash) {
                    let w = operand_idents
                        .iter()
                        .find_map(|&s| table.is_unstable(s).then(|| table.unstable_witness(s)))
                        .flatten();
                    hazards.push(Hazard { at: hash, witness: w, cause: HazardCause::Other });
                    mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other);
                }

                if kind == IncDirKind::Embed {
                    mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other);
                    at_boundary = false;
                    i += 1;
                    continue;
                }

                let Some(&inc_idx) = inc_by_hash.get(&hash) else {
                    hazards.push(Hazard { at: hash, witness: None, cause: HazardCause::Other });
                    mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other);
                    at_boundary = false;
                    i += 1;
                    continue;
                };
                match pp.incs()[inc_idx].outcome {
                    IncOutcome::Entered { base: child_base } => {
                        if tu_system_instances.contains(&child_base) {
                            entered_sys_children.push(hash);
                            if system_includes_user.contains(&child_base) {
                                hazards.push(Hazard {
                                    at: hash,
                                    witness: None,
                                    cause: HazardCause::SystemIncludesUserText,
                                });
                                mark_innermost_non_guard_non_inert(
                                    &mut cond_stack,
                                    HazardCause::SystemIncludesUserText,
                                );
                            }
                            // A2': TU-scope system header is balanced and hazard-free.
                            at_boundary = true;
                        } else if let Some(child) = done_children.get(&child_base) {
                            entered_children.push(EnteredChild { hash, child_base });
                            if !child.all_assumptions.is_empty() {
                                assumptions.push((hash, child.all_assumptions));
                                all_assumptions.insert(child.all_assumptions);
                            }
                            if let Some(h) = child.first_hazard_any() {
                                hazards.push(Hazard {
                                    at: hash,
                                    witness: h.witness,
                                    cause: h.cause,
                                });
                                mark_innermost_non_guard_non_inert(&mut cond_stack, h.cause);
                            }
                            if child.top_brace_depth != 0
                                || child.top_brace_min < 0
                                || child.has_opaque_top_hot
                            {
                                mark_innermost_non_guard_non_inert(
                                    &mut cond_stack,
                                    HazardCause::RuleB1,
                                );
                            }
                            if let Some(frame) = cond_stack.last_mut()
                                && !frame.is_guard
                            {
                                frame.brace_min =
                                    frame.brace_min.min(frame.brace_depth + child.top_brace_min);
                                frame.brace_depth += child.top_brace_depth;
                            } else {
                                top_brace_min =
                                    top_brace_min.min(top_brace_depth + child.top_brace_min);
                                top_brace_depth += child.top_brace_depth;
                            }
                            at_boundary = child.ends_at_boundary;
                        } else {
                            hazards.push(Hazard {
                                at: hash,
                                witness: None,
                                cause: HazardCause::Other,
                            });
                            mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other);
                            at_boundary = false;
                        }
                    }
                    IncOutcome::SkippedOnce | IncOutcome::SkippedGuard { .. } => {
                        skipped_guard_children.push((hash, pp.incs()[inc_idx].file));
                    }
                    IncOutcome::Imported
                    | IncOutcome::NotFound
                    | IncOutcome::DepthLimit
                    | IncOutcome::AfterDepthLimit
                    | IncOutcome::Malformed
                    | IncOutcome::Embedded => {
                        hazards.push(Hazard { at: hash, witness: None, cause: HazardCause::Other });
                        mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other);
                        at_boundary = false;
                    }
                }
                i += 1;
            }
            &ScanEvent::InertDir { hash } => {
                dirs.push(DirLoc { hash, witness: None });
                i += 1;
            }
            &ScanEvent::NonInertDir { hash } => {
                dirs.push(DirLoc { hash, witness: None });
                mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other);
                i += 1;
            }
            &ScanEvent::LexError { at } => {
                if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
                    frame.arm_has_lex_error = true;
                    frame
                        .arm_non_inert_witness
                        .get_or_insert(((frame.chain, frame.cur_arm), HazardCause::Other));
                } else if all_live {
                    hazards.push(Hazard { at, witness: None, cause: HazardCause::Other });
                }
                at_boundary = false;
                i += 1;
            }
            &ScanEvent::Punct { punct, .. } => {
                match punct {
                    Punct::LBrace => {
                        if let Some(frame) = cond_stack.last_mut()
                            && !frame.is_guard
                        {
                            frame.brace_depth += 1;
                        } else if all_live {
                            top_brace_depth += 1;
                        }
                        at_boundary = true;
                    }
                    Punct::RBrace => {
                        if let Some(frame) = cond_stack.last_mut()
                            && !frame.is_guard
                        {
                            frame.brace_depth -= 1;
                            frame.brace_min = frame.brace_min.min(frame.brace_depth);
                        } else if all_live {
                            top_brace_depth -= 1;
                            top_brace_min = top_brace_min.min(top_brace_depth);
                        }
                        at_boundary = true;
                    }
                    Punct::Semi => at_boundary = true,
                    _ => at_boundary = false,
                }
                i += 1;
            }
            &ScanEvent::StringTok { .. }
            | &ScanEvent::PpNumber(_)
            | &ScanEvent::CharLit
            | &ScanEvent::OtherTok => {
                at_boundary = false;
                i += 1;
            }
            &ScanEvent::Ident { span, sym } => {
                // `_Pragma("...")` is a preprocessing operator producing zero
                // C++ tokens; preserve `at_boundary` and check arm inertness.
                if sym == pragma_op_sym
                    && let [
                        ScanEvent::Punct { punct: Punct::LParen, .. },
                        ScanEvent::StringTok { pragma_inert },
                        ScanEvent::Punct { punct: Punct::RParen, .. },
                        ..,
                    ] = &events[i + 1..]
                {
                    dirs.push(DirLoc { hash: span.lo, witness: None });
                    if !*pragma_inert {
                        mark_innermost_non_guard_non_inert(&mut cond_stack, HazardCause::Other);
                    }
                    i += 4;
                    continue;
                }

                // Mention = any running-text identifier with a read definition
                // or that is open.
                let Some(entry) = table.entries.get(&sym).filter(|e| e.has_def() || e.is_open())
                else {
                    at_boundary = false;
                    i += 1;
                    continue;
                };

                let mut is_hot = entry.hot;
                let mut hot_cause = entry.hot_cause;
                let mut is_unstable = entry.unstable || table.all_unstable;
                let mut witness = entry.unstable_witness.or(table.all_unstable_witness);

                // Always scan every paren group that directly follows `n`.
                let mut next_i = i + 1;
                let mut mention_hi = span.hi;
                let mut num_groups = 0u32;
                let mut all_groups_literal_only = true;
                let mut first_group_pp_mask = 0u64;
                let mut first_group_all_pp = false;
                let mut arg_hot = false;
                let mut arg_unstable = false;
                let mut arg_stopped = false;
                while matches!(
                    events.get(next_i),
                    Some(ScanEvent::Punct { punct: Punct::LParen, .. })
                ) {
                    num_groups += 1;
                    let arg_scan = scan_macro_group(events, next_i, table, va_opt_sym);
                    next_i = arg_scan.end_i;
                    if let Some(ehi) = arg_scan.end_hi {
                        mention_hi = ehi;
                    }
                    if num_groups == 1 {
                        first_group_pp_mask = arg_scan.piece_pp_mask;
                        first_group_all_pp = arg_scan.all_pieces_end_pp_number;
                    }
                    all_groups_literal_only &= arg_scan.literal_only;
                    if let Some(c) = arg_scan.hot_cause {
                        arg_hot = true;
                        is_hot = true;
                        if hot_cause.is_none() {
                            hot_cause = Some(c);
                        }
                    }
                    if arg_scan.has_unstable {
                        arg_unstable = true;
                        is_unstable = true;
                        if witness.is_none() {
                            witness = arg_scan.unstable_witness;
                        }
                    }
                    if arg_scan.stopped_early {
                        arg_stopped = true;
                        break;
                    }
                }

                // Rule P static paste closure: if `n` is an otherwise-Fixed,
                // Rule-B-clean user `##` macro and every `##` chain evaluates
                // statically (with raw argument tokens per `[cpp.concat]`) to a
                // single identifier/pp-number that is neither Open nor Hot /
                // Unstable / paste* / function-like, the mention is Identical.
                let static_paste_closed = entry.static_paste_eligible
                    && !arg_hot
                    && !arg_unstable
                    && !arg_stopped
                    && entry.first_canon.as_ref().is_some_and(|canon| {
                        eval_static_paste_mention(
                            sm,
                            interner,
                            opts,
                            table,
                            pragma_op_sym,
                            va_opt_sym,
                            defined_sym,
                            canon,
                            events,
                            i + 1,
                            num_groups,
                        )
                    });
                if static_paste_closed {
                    is_hot = false;
                    hot_cause = None;
                    is_unstable = false;
                    witness = None;
                } else if entry.paste_star {
                    // Rule P on `n` itself: if `paste*(n)` holds, it must be closed
                    // (not `unclosable_paste`, either bare with `!any_func_like` or
                    // literal-only groups with every LHS-of-`##` argument ending in
                    // a `pp-number`).
                    let closed = !entry.unclosable_paste
                        && if num_groups == 0 {
                            !entry.any_func_like
                        } else if entry.paste_lhs_all {
                            num_groups == 1 && all_groups_literal_only && first_group_all_pp
                        } else if entry.paste_lhs_params != 0 {
                            num_groups == 1
                                && all_groups_literal_only
                                && (first_group_pp_mask & entry.paste_lhs_params)
                                    == entry.paste_lhs_params
                        } else {
                            all_groups_literal_only
                        };
                    if !closed {
                        is_hot = true;
                        if hot_cause.is_none() {
                            hot_cause = Some(if entry.is_platform() {
                                HazardCause::PlatformPaste
                            } else {
                                HazardCause::UserPaste
                            });
                        }
                    }
                }

                mentions.push(MentionRecord {
                    lo: span.lo,
                    hi: mention_hi,
                    unstable: is_unstable,
                    witness,
                });

                // R1: check `Hot` mention inside any non-guard conditional arm.
                let cause = hot_cause.unwrap_or(HazardCause::Other);
                if is_hot
                    && let Some(frame) = cond_stack.last_mut()
                    && !frame.is_guard
                {
                    if all_live
                        && !is_unstable
                        && num_groups == 0
                        && let Some((d, m)) = entry.fixed_braces
                    {
                        frame.brace_min = frame.brace_min.min(frame.brace_depth + m);
                        frame.brace_depth += d;
                        frame.used_live_fixed_macro = true;
                    } else {
                        frame
                            .arm_non_inert_witness
                            .get_or_insert(((frame.chain, frame.cur_arm), cause));
                    }
                } else if all_live {
                    if !is_unstable
                        && num_groups == 0
                        && let Some((d, m)) = entry.fixed_braces
                    {
                        top_brace_min = top_brace_min.min(top_brace_depth + m);
                        top_brace_depth += d;
                    } else if is_hot {
                        has_opaque_top_hot = true;
                    }
                }

                // R2: shared-text `Hot && Unstable` mention (live text).
                if all_live && is_hot && is_unstable {
                    let w = witness.or_else(|| {
                        cond_stack.iter().rev().find(|f| !f.is_guard).map(|f| (f.chain, f.cur_arm))
                    });
                    hazards.push(Hazard { at: span.lo, witness: w, cause });
                }

                // Update declaration-boundary state.
                if !is_unstable && !entry.paste_star {
                    match entry.boundary_effect {
                        BoundaryEffect::Transparent => {}
                        BoundaryEffect::EndsAtBoundary => at_boundary = true,
                        BoundaryEffect::NonBoundary => at_boundary = false,
                    }
                } else {
                    at_boundary = false;
                }

                i = next_i;
            }
        }
    }

    // Unterminated conditional chains are non-inert at their opener.
    let mut unterminated: Vec<Hazard> = Vec::new();
    for frame in cond_stack {
        let h = Hazard {
            at: frame.chain_lo,
            witness: Some((frame.chain, frame.cur_arm)),
            cause: HazardCause::Other,
        };
        hazards.push(h);
        unterminated.push(h);
    }

    hazards.sort_unstable_by_key(|h| h.at);
    unterminated.sort_unstable_by_key(|h| h.at);
    macro_ops.sort_by_key(|op| op.hash);
    assumptions.sort_by_key(|&(loc, _)| loc);

    InstanceScan {
        row_mismatch: false,
        hazards,
        unterminated,
        dirs,
        cond_rows,
        cond_boundary,
        closed_chains,
        mentions,
        entered_children,
        entered_sys_children,
        skipped_guard_children,
        ends_at_boundary: at_boundary,
        top_brace_depth,
        top_brace_min,
        has_opaque_top_hot,
        sound_guard_opener,
        shield_at,
        dead_ifndef_guard: raw.dead_ifndef_guard,
        macro_ops,
        assumptions,
        all_assumptions,
    }
}

/// Evaluates every `##` chain in a single-definition, otherwise-Fixed,
/// Rule-B-clean user macro against the mention's raw argument tokens (matching
/// `[cpp.concat]`, where `##` operands are unexpanded). Returns `true` iff
/// every chain yields a single valid identifier or `pp-number` token (lexed
/// with `kiln_lex::Lexer`) that is neither Open nor Hot / Unstable / `paste*` /
/// function-like / special preprocessing operator.
#[allow(clippy::too_many_arguments)]
fn eval_static_paste_mention(
    sm: &SourceManager,
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    pragma_op_sym: Symbol,
    va_opt_sym: Symbol,
    defined_sym: Symbol,
    canon: &CanonDef,
    events: &[ScanEvent],
    lparen_i: usize,
    num_groups: u32,
) -> bool {
    let args: Vec<&[ScanEvent]> = if canon.func_like {
        if num_groups != 1 {
            return false;
        }
        let Some(pieces) = split_mention_group_raw_args(events, lparen_i) else {
            return false;
        };
        if canon.params.is_empty() {
            if pieces.len() != 1 || !pieces[0].is_empty() {
                return false;
            }
            Vec::new()
        } else {
            if pieces.len() != canon.params.len() {
                return false;
            }
            pieces
        }
    } else {
        if num_groups != 0 {
            return false;
        }
        Vec::new()
    };

    let toks = &canon.tokens;
    let mut saw_paste = false;
    let mut k = 0usize;
    while k < toks.len() {
        if matches!(toks[k], CanonTok::Punct(Punct::HashHash)) {
            // Leading `##` is ill-formed.
            return false;
        }
        if k + 1 < toks.len() && matches!(toks[k + 1], CanonTok::Punct(Punct::HashHash)) {
            saw_paste = true;
            let mut buf = String::new();
            let mut idx = k;
            loop {
                if !append_paste_operand(sm, interner, opts, canon, &args, &toks[idx], &mut buf) {
                    return false;
                }
                if idx + 1 < toks.len() && matches!(toks[idx + 1], CanonTok::Punct(Punct::HashHash))
                {
                    if idx + 2 >= toks.len() {
                        // Trailing `##` is ill-formed.
                        return false;
                    }
                    idx += 2;
                } else {
                    break;
                }
            }
            if !pasted_result_is_closed(
                interner,
                opts,
                table,
                pragma_op_sym,
                va_opt_sym,
                defined_sym,
                buf,
            ) {
                return false;
            }
            k = idx + 1;
        } else {
            k += 1;
        }
    }
    saw_paste
}

/// Splits a balanced `(...)` group starting at `lparen_i` into its raw
/// top-level comma-separated argument slices.
fn split_mention_group_raw_args(
    events: &[ScanEvent],
    lparen_i: usize,
) -> Option<Vec<&[ScanEvent]>> {
    if !matches!(events.get(lparen_i), Some(ScanEvent::Punct { punct: Punct::LParen, .. })) {
        return None;
    }
    let mut pieces = Vec::new();
    let mut piece_start = lparen_i + 1;
    let mut depth = 1u32;
    let mut j = lparen_i + 1;
    while j < events.len() {
        match &events[j] {
            ScanEvent::Punct { punct: Punct::LParen, .. } => depth += 1,
            ScanEvent::Punct { punct: Punct::RParen, .. } => {
                depth -= 1;
                if depth == 0 {
                    pieces.push(&events[piece_start..j]);
                    return Some(pieces);
                }
            }
            ScanEvent::Punct { punct: Punct::Comma, .. } if depth == 1 => {
                pieces.push(&events[piece_start..j]);
                piece_start = j + 1;
            }
            _ => {}
        }
        j += 1;
    }
    None
}

fn append_paste_operand(
    sm: &SourceManager,
    interner: &Interner,
    opts: LexOptions,
    canon: &CanonDef,
    args: &[&[ScanEvent]],
    tok: &CanonTok,
    buf: &mut String,
) -> bool {
    match tok {
        CanonTok::Ident(sym) => {
            if let Some(pidx) = canon.params.iter().position(|&p| p == *sym) {
                // Fail closed on empty `##` operands and multi-token/non-ident/non-pp-number
                // operands (no placemarker pasting).
                match args[pidx] {
                    [ScanEvent::Ident { sym: asym, .. }] => {
                        buf.push_str(interner.as_str(*asym));
                        true
                    }
                    [ScanEvent::PpNumber(span)] => {
                        let Some(raw) = sm.span_text(*span) else {
                            return false;
                        };
                        if raw.contains('\\') {
                            return false;
                        }
                        buf.push_str(&kiln_lex::clean(raw, TokKind::PpNumber, opts.trigraphs));
                        true
                    }
                    _ => false,
                }
            } else {
                buf.push_str(interner.as_str(*sym));
                true
            }
        }
        CanonTok::PpNumber(s) => {
            buf.push_str(s);
            true
        }
        CanonTok::Punct(_) | CanonTok::Other(_) => false,
    }
}

/// Scope-relevant C++ keywords that must never be certified when formed by `##`.
fn is_scope_keyword(s: &str) -> bool {
    matches!(s, "namespace" | "extern" | "inline" | "using" | "export" | "module" | "import")
}

/// Returns `Some(brace_count)` iff `canon` is an object-like empty definition
/// (`Some(0)`) or one or more pure `[inline] namespace [ident (:: [inline] ident)*] {`
/// openers (no declarations, attributes, closing braces, `extern`, or `##`).
fn is_pure_ns_opener_or_empty(interner: &Interner, canon: &CanonDef) -> Option<usize> {
    if canon.func_like || canon.variadic {
        return None;
    }
    let toks = &canon.tokens;
    if toks.is_empty() {
        return Some(0);
    }
    let mut braces = 0usize;
    let mut i = 0;
    while i < toks.len() {
        if let Some(CanonTok::Ident(s)) = toks.get(i)
            && interner.as_str(*s) == "inline"
        {
            i += 1;
        }
        let Some(CanonTok::Ident(ns)) = toks.get(i) else {
            return None;
        };
        if interner.as_str(*ns) != "namespace" {
            return None;
        }
        i += 1;
        if let Some(CanonTok::Ident(name)) = toks.get(i) {
            if is_scope_keyword(interner.as_str(*name)) {
                return None;
            }
            i += 1;
            while matches!(toks.get(i), Some(CanonTok::Punct(Punct::ColonColon))) {
                i += 1;
                if let Some(CanonTok::Ident(s)) = toks.get(i)
                    && interner.as_str(*s) == "inline"
                {
                    i += 1;
                }
                let Some(CanonTok::Ident(seg)) = toks.get(i) else {
                    return None;
                };
                if is_scope_keyword(interner.as_str(*seg)) {
                    return None;
                }
                i += 1;
            }
        }
        if !matches!(toks.get(i), Some(CanonTok::Punct(Punct::LBrace))) {
            return None;
        }
        braces += 1;
        i += 1;
    }
    Some(braces)
}

/// Returns `Some(brace_count)` iff `canon` is an object-like empty definition
/// (`Some(0)`) or pure `}+`.
fn is_pure_rbraces_or_empty(canon: &CanonDef) -> Option<usize> {
    if canon.func_like || canon.variadic {
        return None;
    }
    if canon.tokens.iter().all(|t| matches!(t, CanonTok::Punct(Punct::RBrace))) {
        Some(canon.tokens.len())
    } else {
        None
    }
}

fn pasted_result_is_closed(
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    pragma_op_sym: Symbol,
    va_opt_sym: Symbol,
    defined_sym: Symbol,
    buf: String,
) -> bool {
    if buf.is_empty() {
        return false;
    }
    let scratch_sm = SourceManager::new();
    let Ok(fid) = scratch_sm.add_virtual("<paste>", buf) else {
        return false;
    };
    let len = scratch_sm.file_len(fid).unwrap_or(0);
    let mut lx =
        Lexer::new_in_range(&scratch_sm, interner, fid, 0..len, scratch_sm.loc(fid, 0), opts);
    let t1 = lx.next();
    let t2 = lx.next();
    if t2.kind != TokKind::Eof || !lx.diagnostics().is_empty() {
        return false;
    }
    match t1.kind {
        TokKind::PpNumber => true,
        TokKind::Identifier(psym) => {
            let p_str = interner.as_str(psym);
            if psym == pragma_op_sym
                || psym == va_opt_sym
                || psym == defined_sym
                || is_scope_keyword(p_str)
                || is_fixed_builtin_macro(p_str)
            {
                return false;
            }
            // Reject ANY identifier known to the unit's macro table (live or
            // skipped `#define`/`#undef`, platform, `-D`/`-U`, tested in `#if`,
            // or targeted by `push_macro`/`pop_macro`).
            !table.entries.contains_key(&psym)
        }
        _ => false,
    }
}

fn finish_arm_check(
    sm: &SourceManager,
    pp: &PpRecord,
    index: &PlacementIndex,
    frame: &mut CondFrame,
    at_boundary: bool,
) -> bool {
    if frame.is_guard {
        return at_boundary;
    }
    if !frame.arm_is_live && frame.arm_impossible_unresolvable && !frame.arm_has_lex_error {
        // Under A1 + A3', an arm that unconditionally executes an unresolvable
        // literal `#include` can never be live in any well-formed `C'`.
        return frame.entry_boundary;
    }
    if let Some(w) = frame.arm_non_inert_witness {
        frame.non_inert_witness.get_or_insert(w);
    }
    if frame.brace_depth != 0 || frame.brace_min < 0 {
        frame.non_inert_witness.get_or_insert(((frame.chain, frame.cur_arm), HazardCause::RuleB1));
    }
    if frame.used_live_fixed_macro {
        let same_scope = pp
            .group(sm, frame.cur_arm)
            .is_some_and(|g| index.lexical_opening_at(g.lo) == index.lexical_opening_at(g.hi));
        if !same_scope {
            frame
                .non_inert_witness
                .get_or_insert(((frame.chain, frame.cur_arm), HazardCause::RuleB1));
        }
    }
    at_boundary
}

fn mark_innermost_non_guard_non_inert(cond_stack: &mut [CondFrame], cause: HazardCause) {
    if let Some(frame) = cond_stack.iter_mut().rev().find(|f| !f.is_guard) {
        frame.arm_non_inert_witness.get_or_insert(((frame.chain, frame.cur_arm), cause));
    }
}

#[allow(clippy::struct_excessive_bools)]
struct GroupScanResult {
    end_i: usize,
    end_hi: Option<Loc>,
    hot_cause: Option<HazardCause>,
    has_unstable: bool,
    unstable_witness: Option<CondWitness>,
    literal_only: bool,
    piece_pp_mask: u64,
    all_pieces_end_pp_number: bool,
    stopped_early: bool,
}

/// Scans one balanced `(...)` group starting at `lparen_i`.
///
/// Group extent is delimited by parentheses alone (matching C/C++ preprocessor
/// argument scanning), while Rule B's single bracket stack checks B1–B3 and
/// Rule P checks `paste*` references throughout the entire group (including
/// inside shielded groups). Never consumes a directive or conditional event.
#[allow(clippy::too_many_lines)]
fn scan_macro_group(
    events: &[ScanEvent],
    lparen_i: usize,
    table: &NameTable,
    va_opt_sym: Symbol,
) -> GroupScanResult {
    let mut paren_depth = 1u32;
    let mut stack: Vec<BracketFrame> = vec![BracketFrame::Paren { counted: true }];
    let mut hot_cause: Option<HazardCause> = None;
    let mut has_unstable = false;
    let mut unstable_witness: Option<CondWitness> = None;
    let mut literal_only = true;
    let mut piece_idx = 0usize;
    let mut cur_piece_last_pp = false;
    let mut piece_pp_mask = 0u64;
    let mut all_pieces_end_pp_number = true;

    let mut at_piece_start = true;
    let mut prev_was_def_or_open = false;
    let mut prev_was_rparen = false;

    let mut set_hot = |c: HazardCause| {
        if hot_cause.is_none() {
            hot_cause = Some(c);
        }
    };

    let mut j = lparen_i + 1;
    while j < events.len() {
        // `__VA_OPT__(` must nest on its own; its parens are not a group for
        // exposed/bare/counted, while still counting toward raw paren extent.
        if let [ScanEvent::Ident { sym, .. }, ScanEvent::Punct { punct: Punct::LParen, .. }, ..] =
            &events[j..]
            && *sym == va_opt_sym
        {
            paren_depth += 1;
            stack.push(BracketFrame::VaOpt);
            literal_only = false;
            cur_piece_last_pp = false;
            prev_was_def_or_open = false;
            prev_was_rparen = false;
            j += 2;
            continue;
        }

        match &events[j] {
            ScanEvent::Cond { .. }
            | ScanEvent::Include { .. }
            | ScanEvent::InertDir { .. }
            | ScanEvent::NonInertDir { .. } => {
                // Stop BEFORE the directive so Pass 2 never drops it.
                set_hot(HazardCause::Other);
                return GroupScanResult {
                    end_i: j,
                    end_hi: None,
                    hot_cause,
                    has_unstable: true,
                    unstable_witness,
                    literal_only: false,
                    piece_pp_mask: 0,
                    all_pieces_end_pp_number: false,
                    stopped_early: true,
                };
            }
            ScanEvent::LexError { .. } => {
                set_hot(HazardCause::Other);
                has_unstable = true;
                literal_only = false;
                cur_piece_last_pp = false;
                prev_was_def_or_open = false;
                prev_was_rparen = false;
                at_piece_start = false;
            }
            &ScanEvent::Punct { punct, hi } => match punct {
                Punct::LParen => {
                    paren_depth += 1;
                    literal_only = false;
                    cur_piece_last_pp = false;
                    let counted = prev_was_def_or_open
                        || prev_was_rparen
                        || (in_counted_group(&stack) && !is_bare(&stack) && at_piece_start);
                    stack.push(BracketFrame::Paren { counted });
                    at_piece_start = counted;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::RParen => {
                    paren_depth -= 1;
                    let closed_va_opt = match stack.pop() {
                        Some(BracketFrame::VaOpt) => true,
                        Some(BracketFrame::Paren { .. }) => false,
                        Some(BracketFrame::Brace) => {
                            set_hot(HazardCause::RuleB1);
                            while matches!(stack.last(), Some(BracketFrame::Brace)) {
                                stack.pop();
                            }
                            matches!(stack.pop(), Some(BracketFrame::VaOpt))
                        }
                        None => {
                            set_hot(HazardCause::RuleB1);
                            false
                        }
                    };
                    if paren_depth == 0 {
                        if cur_piece_last_pp {
                            if piece_idx < 64 {
                                piece_pp_mask |= 1u64 << piece_idx;
                            }
                        } else {
                            all_pieces_end_pp_number = false;
                        }
                        if !stack.is_empty() {
                            set_hot(HazardCause::RuleB1);
                        }
                        return GroupScanResult {
                            end_i: j + 1,
                            end_hi: Some(hi),
                            hot_cause,
                            has_unstable,
                            unstable_witness,
                            literal_only,
                            piece_pp_mask,
                            all_pieces_end_pp_number,
                            stopped_early: false,
                        };
                    }
                    literal_only = false;
                    cur_piece_last_pp = false;
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = !closed_va_opt;
                }
                Punct::LBrace => {
                    literal_only = false;
                    cur_piece_last_pp = false;
                    stack.push(BracketFrame::Brace);
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::RBrace => {
                    literal_only = false;
                    cur_piece_last_pp = false;
                    if stack.last() == Some(&BracketFrame::Brace) {
                        stack.pop();
                    } else {
                        set_hot(HazardCause::RuleB1);
                    }
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::Comma => {
                    if paren_depth == 1 {
                        if cur_piece_last_pp {
                            if piece_idx < 64 {
                                piece_pp_mask |= 1u64 << piece_idx;
                            }
                        } else {
                            all_pieces_end_pp_number = false;
                        }
                        piece_idx += 1;
                        cur_piece_last_pp = false;
                    }
                    if in_counted_group(&stack) && is_bare(&stack) {
                        set_hot(HazardCause::RuleB2);
                    }
                    at_piece_start = in_counted_group(&stack) && !is_bare(&stack);
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                Punct::Plus | Punct::Minus => {
                    cur_piece_last_pp = false;
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
                _ => {
                    literal_only = false;
                    cur_piece_last_pp = false;
                    at_piece_start = false;
                    prev_was_def_or_open = false;
                    prev_was_rparen = false;
                }
            },
            &ScanEvent::Ident { sym, .. } => {
                literal_only = false;
                cur_piece_last_pp = false;
                at_piece_start = false;
                prev_was_rparen = false;
                if let Some(ae) = table.entries.get(&sym) {
                    if ae.hot {
                        set_hot(ae.hot_cause.unwrap_or(HazardCause::Other));
                    }
                    if ae.unstable {
                        has_unstable = true;
                        if unstable_witness.is_none() {
                            unstable_witness = ae.unstable_witness;
                        }
                    }
                    if in_counted_group(&stack) && ae.cc {
                        set_hot(HazardCause::RuleB3);
                    }
                    // Rule P on `paste*` references inside a mention's group
                    // (including inside shielded groups).
                    if ae.paste_star
                        && (ae.unclosable_paste
                            || !is_closed_mention_paste_ref(
                                events,
                                j + 1,
                                ae.any_func_like,
                                ae.paste_lhs_params,
                                ae.paste_lhs_all,
                            ))
                    {
                        set_hot(if ae.is_platform() {
                            HazardCause::PlatformPaste
                        } else {
                            HazardCause::UserPaste
                        });
                    }
                    prev_was_def_or_open = ae.has_def() || ae.is_open();
                } else {
                    prev_was_def_or_open = false;
                }
            }
            ScanEvent::PpNumber(_) => {
                cur_piece_last_pp = paren_depth == 1;
                at_piece_start = false;
                prev_was_def_or_open = false;
                prev_was_rparen = false;
            }
            ScanEvent::CharLit | ScanEvent::StringTok { .. } => {
                cur_piece_last_pp = false;
                at_piece_start = false;
                prev_was_def_or_open = false;
                prev_was_rparen = false;
            }
            ScanEvent::OtherTok => {
                literal_only = false;
                cur_piece_last_pp = false;
                at_piece_start = false;
                prev_was_def_or_open = false;
                prev_was_rparen = false;
            }
        }
        j += 1;
    }

    // Unclosed group at EOF: both Hot and Unstable.
    set_hot(HazardCause::RuleB1);
    GroupScanResult {
        end_i: j,
        end_hi: None,
        hot_cause,
        has_unstable: true,
        unstable_witness,
        literal_only: false,
        piece_pp_mask: 0,
        all_pieces_end_pp_number: false,
        stopped_early: true,
    }
}

/// Checks whether a `paste*` identifier at `events[idx - 1]` inside a mention
/// group is a closed Rule-P reference (literal-only paren groups with every
/// LHS-of-`##` argument ending in a `pp-number`, or bare with `!any_func_like`).
fn is_closed_mention_paste_ref(
    events: &[ScanEvent],
    mut idx: usize,
    any_func_like: bool,
    paste_lhs_params: u64,
    paste_lhs_all: bool,
) -> bool {
    if !matches!(events.get(idx), Some(ScanEvent::Punct { punct: Punct::LParen, .. })) {
        return !any_func_like;
    }
    let need_lhs = paste_lhs_all || paste_lhs_params != 0;
    let mut num_groups = 0u32;
    let mut first_pp_mask = 0u64;
    let mut first_all_pp = true;
    while matches!(events.get(idx), Some(ScanEvent::Punct { punct: Punct::LParen, .. })) {
        num_groups += 1;
        if need_lhs && num_groups > 1 {
            return false;
        }
        idx += 1;
        let mut depth = 1u32;
        let mut piece_idx = 0usize;
        let mut cur_last_pp = false;
        while idx < events.len() && depth > 0 {
            match &events[idx] {
                ScanEvent::Punct { punct: Punct::RParen, .. } => {
                    depth -= 1;
                    if depth == 0 && num_groups == 1 {
                        if cur_last_pp {
                            if piece_idx < 64 {
                                first_pp_mask |= 1u64 << piece_idx;
                            }
                        } else {
                            first_all_pp = false;
                        }
                    }
                }
                ScanEvent::Punct { punct: Punct::Comma, .. } => {
                    if num_groups == 1 {
                        if cur_last_pp {
                            if piece_idx < 64 {
                                first_pp_mask |= 1u64 << piece_idx;
                            }
                        } else {
                            first_all_pp = false;
                        }
                    }
                    piece_idx += 1;
                    cur_last_pp = false;
                }
                ScanEvent::PpNumber(_) => cur_last_pp = true,
                ScanEvent::Punct { punct: Punct::Plus | Punct::Minus, .. }
                | ScanEvent::CharLit
                | ScanEvent::StringTok { .. } => cur_last_pp = false,
                _ => return false,
            }
            idx += 1;
        }
        if depth != 0 {
            return false;
        }
    }
    if paste_lhs_all {
        first_all_pp
    } else if paste_lhs_params != 0 {
        (first_pp_mask & paste_lhs_params) == paste_lhs_params
    } else {
        true
    }
}

/// Fails closed on any live macro expansion (non-empty or empty) in a user
/// instance whose macro name has no read definition in `NameTable`, except
/// fixed compiler dynamic builtins and `_Pragma`.
fn add_unclosed_live_expansion_hazards(
    sm: &SourceManager,
    interner: &Interner,
    opts: LexOptions,
    table: &NameTable,
    tu_system_instances: &FxHashSet<Loc>,
    instances: &mut FxHashMap<Loc, InstanceScan>,
) {
    let mut dirty_bases: FxHashSet<Loc> = FxHashSet::default();

    for entry in sm.expansion_entries(0) {
        let ExpansionKind::Macro { name } = entry.info.kind else {
            continue;
        };
        let exp_lo = sm.expansion_loc(entry.info.base);
        let Some((inst_base, _)) = sm.entry_bounds(exp_lo) else { continue };
        if tu_system_instances.contains(&inst_base) {
            continue;
        }
        let Some(inst) = instances.get_mut(&inst_base) else { continue };
        let sp_lo = sm.spelling_loc(name.lo);
        let sp_hi = sm.spelling_loc(name.hi);
        let name_known = sm
            .same_entry_distance(sp_lo, sp_hi)
            .and_then(|_| sm.span_text(Span::new(sp_lo, sp_hi)))
            .is_some_and(|raw| {
                let cleaned_owned;
                let s = if raw.contains('\\') || (opts.trigraphs && raw.contains("??")) {
                    cleaned_owned = kiln_lex::clean(raw, TokKind::Other('a'), opts.trigraphs);
                    cleaned_owned.as_str()
                } else {
                    raw
                };
                if is_fixed_builtin_macro(s) {
                    return true;
                }
                let sym = interner.intern(s);
                table.entries.get(&sym).is_some_and(NameEntry::has_def)
            });
        if !name_known {
            let exp_hi = opening_edge(sm, entry.info.base, true).max(exp_lo);
            inst.hazards.push(Hazard { at: exp_lo, witness: None, cause: HazardCause::Other });
            inst.mentions.push(MentionRecord {
                lo: exp_lo,
                hi: exp_hi,
                unstable: true,
                witness: None,
            });
            dirty_bases.insert(inst_base);
        }
    }

    for raw in sm.empty_macro_invocations() {
        let exp_lo = sm.expansion_loc(raw.lo);
        let Some((inst_base, _)) = sm.entry_bounds(exp_lo) else { continue };
        if tu_system_instances.contains(&inst_base) {
            continue;
        }
        let Some(inst) = instances.get_mut(&inst_base) else { continue };
        let name_known = sm.offset_of(exp_lo).and_then(|(f, off)| {
            let len = sm.file_len(f)?;
            let mut lx = Lexer::new_in_range(sm, interner, f, off..len, inst_base, opts);
            match lx.next().kind {
                TokKind::Identifier(sym) => {
                    let s = interner.as_str(sym);
                    Some(
                        is_fixed_builtin_macro(s)
                            || table.entries.get(&sym).is_some_and(NameEntry::has_def),
                    )
                }
                _ => Some(false),
            }
        });
        if name_known != Some(true) {
            let exp_hi = opening_edge(sm, raw.hi, true).max(exp_lo);
            inst.hazards.push(Hazard { at: exp_lo, witness: None, cause: HazardCause::Other });
            inst.mentions.push(MentionRecord {
                lo: exp_lo,
                hi: exp_hi,
                unstable: true,
                witness: None,
            });
            dirty_bases.insert(inst_base);
        }
    }

    for base in dirty_bases {
        if let Some(inst) = instances.get_mut(&base) {
            inst.hazards.sort_unstable_by_key(|h| h.at);
            inst.mentions.sort_unstable_by_key(|m| m.lo);
        }
    }
}

/// Fixed compiler dynamic builtin macros (`kiln_pp::builtin`) and `_Pragma`
/// that never expand to braces or scope heads.
fn is_fixed_builtin_macro(name: &str) -> bool {
    matches!(
        name,
        "_Pragma"
            | "__LINE__"
            | "__FILE__"
            | "__DATE__"
            | "__TIME__"
            | "__COUNTER__"
            | "__FLT_EVAL_METHOD__"
            | "__has_cpp_attribute"
            | "__has_c_attribute"
            | "__BASE_FILE__"
            | "__INCLUDE_LEVEL__"
            | "__TIMESTAMP__"
            | "__FILE_NAME__"
            | "__has_feature"
            | "__has_extension"
            | "__has_builtin"
            | "__has_constexpr_builtin"
            | "__has_attribute"
            | "__has_declspec_attribute"
            | "__has_embed"
            | "__has_include"
            | "__has_include_next"
            | "__has_warning"
            | "__is_identifier"
            | "__is_target_arch"
            | "__is_target_vendor"
            | "__is_target_os"
            | "__is_target_environment"
            | "__is_target_variant_os"
            | "__is_target_variant_environment"
            | "__building_module"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use kiln_diag::{DiagEngine, DiagOptions, MemorySink};
    use kiln_lex::Std;
    use kiln_pp::{PpOptions, PpRecordScope, Preprocessor};

    #[test]
    #[allow(clippy::too_many_lines)]
    fn conditional_row_mismatch_refuses_instance() {
        let src = "#ifdef ALT\nvoid a();\n#endif\nvoid b();\n";
        let sm = SourceManager::new();
        let interner = Interner::new();
        let main = sm.add_virtual("mismatch.cpp", src.to_owned()).unwrap();
        let engine = DiagEngine::new(&sm, &DiagOptions::default(), MemorySink::new());
        let mut opts = PpOptions::new(Std::Cxx20);
        opts.pp_record = true;
        opts.pp_record_scope = PpRecordScope::Structure;
        let mut pp = Preprocessor::new(&sm, &engine, &interner, opts);
        pp.enter_main_file(main);
        while !pp.next().is_eof() {}
        let rec = pp.take_record().unwrap();

        let base = sm.loc(main, 0);
        let lex_opts = LexOptions::new(Std::Cxx20);
        let all_conds: Vec<CondIx> = (0..rec.conds().len()).map(CondIx::from_index).collect();
        assert_eq!(all_conds.len(), 2);

        // Matching rows succeed.
        let mut t_ok = NameTable::new();
        let mut d_ok = Pass1Deferred::default();
        let raw_ok = lex_user_instance(
            &sm,
            &rec,
            &Interner::new(),
            main,
            base,
            lex_opts,
            false,
            None,
            None,
            &all_conds,
            &mut t_ok,
            &mut d_ok,
        );
        assert!(!raw_ok.row_mismatch);

        // Truncated expected rows (missing `#endif`) -> row mismatch!
        let mut t_short = NameTable::new();
        let mut d_short = Pass1Deferred::default();
        let raw_short = lex_user_instance(
            &sm,
            &rec,
            &Interner::new(),
            main,
            base,
            lex_opts,
            false,
            None,
            None,
            &all_conds[..1],
            &mut t_short,
            &mut d_short,
        );
        assert!(raw_short.row_mismatch);

        // Swapped row order (wrong kind/hash) -> row mismatch!
        let mut t_swap = NameTable::new();
        let mut d_swap = Pass1Deferred::default();
        let raw_swap = lex_user_instance(
            &sm,
            &rec,
            &Interner::new(),
            main,
            base,
            lex_opts,
            false,
            None,
            None,
            &[all_conds[1], all_conds[0]],
            &mut t_swap,
            &mut d_swap,
        );
        assert!(raw_swap.row_mismatch);

        // Refused instance rejects every offset, including offset 0.
        let mut instances = FxHashMap::default();
        instances.insert(
            base,
            InstanceScan {
                row_mismatch: true,
                hazards: Vec::new(),
                unterminated: Vec::new(),
                dirs: Vec::new(),
                cond_rows: Vec::new(),
                cond_boundary: FxHashMap::default(),
                closed_chains: Vec::new(),
                mentions: Vec::new(),
                entered_children: Vec::new(),
                entered_sys_children: Vec::new(),
                skipped_guard_children: Vec::new(),
                ends_at_boundary: false,
                top_brace_depth: 0,
                top_brace_min: 0,
                has_opaque_top_hot: false,
                sound_guard_opener: None,
                shield_at: None,
                dead_ifndef_guard: None,
                macro_ops: Vec::new(),
                assumptions: Vec::new(),
                all_assumptions: PlacementAssumptions::NONE,
            },
        );
        let cs = ConfigScopeIndex {
            has_bmi_image: false,
            defined_in_macro: DefinedInMacro::Absent,
            instances,
            tu_system_instances: FxHashSet::default(),
            system_includes_user: FxHashSet::default(),
            prefix_bases: FxHashSet::default(),
            prefix_order: Vec::new(),
            inc_sites: Vec::new(),
            known_entered_bases: FxHashSet::default(),
            file_ends_at_boundary: FxHashMap::default(),
            file_assumptions: FxHashMap::default(),
            file_live_shielded_instances: FxHashMap::default(),
            rule_e_skipped_assumptions: Vec::new(),
            all_unstable: false,
            pragma_pushed_or_popped: FxHashSet::default(),
            pure_split_openers: FxHashMap::default(),
            pure_split_closers: FxHashMap::default(),
        };
        assert_eq!(
            check_instance_before(&cs, base, base),
            Err((PlacementReason::UnknownText, HazardCause::Other))
        );
        assert_eq!(
            check_instance_before(&cs, base, base.with_offset(src.len() as u32)),
            Err((PlacementReason::UnknownText, HazardCause::Other))
        );
    }

    #[test]
    fn first_hazard_in_preserves_earliest_witness_before_unterminated() {
        let sm = SourceManager::new();
        let f = sm.add_virtual("order.cpp", " ".repeat(64)).unwrap();
        let base = sm.loc(f, 0);
        let early_at = base.with_offset(10);
        let unterm_at = base.with_offset(30);
        let query_at = base.with_offset(50);

        let early_w = (CondIx::from_index(0), CondIx::from_index(0));
        let unterm_w = (CondIx::from_index(2), CondIx::from_index(2));
        let early = Hazard { at: early_at, witness: Some(early_w), cause: HazardCause::RuleB1 };
        let unterm = Hazard { at: unterm_at, witness: Some(unterm_w), cause: HazardCause::Other };

        let scan = InstanceScan {
            row_mismatch: false,
            hazards: vec![early, unterm],
            unterminated: vec![unterm],
            dirs: Vec::new(),
            cond_rows: Vec::new(),
            cond_boundary: FxHashMap::default(),
            closed_chains: Vec::new(),
            mentions: Vec::new(),
            entered_children: Vec::new(),
            entered_sys_children: Vec::new(),
            skipped_guard_children: Vec::new(),
            ends_at_boundary: true,
            top_brace_depth: 0,
            top_brace_min: 0,
            has_opaque_top_hot: false,
            sound_guard_opener: None,
            shield_at: None,
            dead_ifndef_guard: None,
            macro_ops: Vec::new(),
            assumptions: Vec::new(),
            all_assumptions: PlacementAssumptions::NONE,
        };

        // At TU scope (`lo == base`), the earlier ordinary hazard wins over a
        // later unterminated conditional (preserving `placement_admissible`'s
        // witness order).
        let got_tu = scan.first_hazard_in(base, query_at).unwrap();
        assert_eq!(got_tu.at, early_at);
        assert_eq!(got_tu.witness, Some(early_w));

        // When `lo` skips past `early_at`, the unterminated conditional is
        // still reported even if `lo > unterm_at`.
        let got_after_early = scan.first_hazard_in(base.with_offset(20), query_at).unwrap();
        assert_eq!(got_after_early.at, unterm_at);
        assert_eq!(got_after_early.witness, Some(unterm_w));

        let got_after_unterm = scan.first_hazard_in(base.with_offset(40), query_at).unwrap();
        assert_eq!(got_after_unterm.at, unterm_at);
        assert_eq!(got_after_unterm.witness, Some(unterm_w));

        // Before `early_at`, no hazard applies.
        assert!(scan.first_hazard_in(base, early_at).is_none());
    }
}
