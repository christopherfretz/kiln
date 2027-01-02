//! What a recording key scope skipped (spec/ast.md §18.14.15, WP-5745).
//!
//! The places that stop early note it on the scope as an event: an arm of a
//! constraint, the rest of a requires-expression, the elements of a pack
//! expansion after the one that failed. When the key commits, every entry of
//! its region that no row, no enclosing binding and no empty expansion
//! explains is classified here: skipped, or looked up without a row.

use std::collections::BTreeMap;

use kiln_ast::decl::{DeclKind, EnumData, ParamData};
use kiln_ast::expr::{ExprDeps, ExprKind};
use kiln_ast::ids::RawId;
use kiln_ast::templates::Requirement;
use kiln_ast::types::{ArgView, TemplateArg, TypeFlags, TypeView};
use kiln_ast::written_refs::{
    DeductionExtra, DeductionStep, ExemptReach, ExemptReason, FailReason, QualLink, REF_BUILTIN,
    REF_DEPENDENT, REF_UNRESOLVED, RefRole, RegionPart, RegionSpan, SPEC_BUILTIN, SUBST_NO_ACCOUNT,
    SkipReason, SkipStop, SkippedName, SubstDelegation, SubstFail, SubstKeyId, SubstKind,
    SubstOutcome, WrittenRef, WrittenRefId, WrittenRefs,
};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::{ExpansionKind, FileId, Loc, Span};

use super::{KeyAccount, KeyScope, KeyScopeId, KeyScopeMark, ScopeEvent, is_qualifying_subst_row};
use crate::Sema;
use crate::templ::written::token_cmp;

/// A token of a template argument ([`Sema::written_args_depend`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArgToken {
    /// A template parameter, or a function parameter of a dependent type;
    /// whether its type is dependent as well (or it is a type).
    Param(bool),
    /// The name of a template.
    Template,
    /// A template template parameter.
    ParamTemplate,
    /// Any other name.
    Name,
    /// `sizeof`, `alignof`, `decltype`: only the type of the operand counts.
    Unevaluated,
    /// `const`, `volatile`, `typename`.
    Qualifier,
    /// `template`.
    TemplateWord,
    /// `.`, `->`, `::`.
    Access,
    /// `*`, `&`, `&&`.
    Pointer,
    /// `++`, `--`.
    Step,
    Ellipsis,
    /// An opening bracket; whether it is `[`.
    Open(bool),
    Close,
    /// Something the reader does not know.
    Unknown,
    Other,
}

impl ArgToken {
    fn of(p: kiln_lex::Punct) -> ArgToken {
        use kiln_lex::Punct as P;
        match p {
            P::Period | P::Arrow | P::ColonColon => ArgToken::Access,
            P::Star | P::Amp | P::AmpAmp => ArgToken::Pointer,
            P::PlusPlus | P::MinusMinus => ArgToken::Step,
            P::Ellipsis => ArgToken::Ellipsis,
            _ => ArgToken::Other,
        }
    }
}

/// How many tokens of `t` the bracket group at its start has.
fn group_len(t: &[ArgToken]) -> Option<usize> {
    let mut depth = 0u32;
    for (i, t) in t.iter().enumerate() {
        match t {
            ArgToken::Open(_) => depth += 1,
            ArgToken::Close => depth = depth.checked_sub(1)?,
            _ => {}
        }
        if depth == 0 {
            return Some(i + 1);
        }
    }
    None
}

/// Whether template argument `t` is dependent for certain: a parameter in it
/// stands outside of every unevaluated operand, or such an operand has a
/// dependent type.
fn arg_is_dependent(t: &[ArgToken]) -> bool {
    let mut found = false;
    let mut i = 0;
    while let Some(&now) = t.get(i) {
        match now {
            ArgToken::Unknown => return false,
            // A lambda.
            ArgToken::Open(true)
                if matches!(t[..i], [] | [.., ArgToken::Open(_) | ArgToken::Qualifier]) =>
            {
                return false;
            }
            ArgToken::Param(_) | ArgToken::ParamTemplate => found = true,
            ArgToken::Unevaluated => {
                // `sizeof...(Ts)`
                let count = t.get(i + 1) == Some(&ArgToken::Ellipsis);
                i += 1 + usize::from(count);
                let Some(ArgToken::Open(false)) = t.get(i) else { return false };
                let Some(len) = group_len(&t[i..]) else { return false };
                found |= count || is_type_dependent(&t[i + 1..i + len - 1]);
                i += len;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// Whether operand `t` is a parameter of dependent type, with `*`, `&`, `++`,
/// `--` and qualifiers around it, its members, calls and subscripts behind it.
/// The type of any other expression can be known (`static_cast<int>(t)`,
/// `sizeof(T)`).
fn is_type_dependent(t: &[ArgToken]) -> bool {
    let around =
        |t: &ArgToken| matches!(t, ArgToken::Pointer | ArgToken::Step | ArgToken::Qualifier);
    let start = t.iter().position(|t| !around(t)).unwrap_or(t.len());
    let Some((ArgToken::Param(true), mut rest)) = t[start..].split_first().map(|(a, b)| (*a, b))
    else {
        return false;
    };
    loop {
        rest = match rest {
            [ArgToken::Access, ArgToken::Name, rest @ ..] | [ArgToken::Step, rest @ ..] => rest,
            [ArgToken::Open(_), ..] => match group_len(rest) {
                Some(n) => &rest[n..],
                None => return false,
            },
            _ => return rest.iter().all(around),
        };
    }
}

/// A requires-expression whose check ended, for [`Sema::attribute_to_stops`].
struct End {
    /// The `requires`.
    start: Loc,
    /// The failed requirement, by its first token and number.
    stop: SkipStop,
    /// The end of the expression.
    hi: Loc,
    /// The stop's number in the key's list, 0 while no place has it.
    number: u16,
    /// The one in front of it in the list that it may stand in.
    around: Option<usize>,
}

/// The skipped places of a committing key (what [`super::SkipCommit`]
/// borrows).
#[derive(Default)]
pub(super) struct KeySkipAccount {
    pub(super) names: Vec<SkippedName>,
    pub(super) stops: Vec<SkipStop>,
    pub(super) unrecorded: u32,
    pub(super) charged: u16,
}

/// The misses of a key scope before a trait, a requirement or an atomic
/// constraint is evaluated ([`Sema::miss_watch`]).
#[derive(Clone, Copy)]
pub(crate) struct MissWatch {
    scope: KeyScopeId,
    serial: u32,
    misses: u16,
    undelivered: u32,
    repeats: u32,
    events: usize,
}

/// What the events of a scope say about one entry.
#[derive(Clone, Copy, Default)]
struct Seen {
    reaches: u32,
    credits: u32,
    /// Carried on still dependent at least once: no lookup.
    carried: bool,
    /// An element of a pack expansion lacks it.
    short: bool,
    not_reached: bool,
}

impl Seen {
    /// Whether the scope looked the entry up each time it came to it.
    fn looked(self) -> bool {
        self.reaches != 0 && !self.carried && !self.short
    }
}

impl Sema<'_, '_> {
    /// Notes on the recording key scope that operand `e` of its pattern was
    /// left out because of `reason`. `whole`: all of `e` was, so it counts
    /// even without a dependent name of its own; otherwise only a part
    /// behind the place that failed.
    pub(crate) fn note_skipped_operand(&mut self, e: ExprId, reason: SkipReason, whole: bool) {
        let Some(id) = self.written_key_scope() else { return };
        self.key_scopes.scopes[id.0 as usize].events.push(ScopeEvent::Skipped(e, reason, whole));
    }

    /// Notes that all of operand `e` of a nested requirement's pattern was
    /// left out because the one before it decides ([temp.constr.op]/2, /3):
    /// on the recording key scope, and, where the names of `e` have their rows
    /// under a specialization (a member's declared type, a function body), as
    /// a miss of each (spec/ast.md §18.9.4 "Misses").
    pub(crate) fn note_undecided_operand(&mut self, e: ExprId) {
        let keyed = self.written_key_scope().is_some();
        if keyed {
            self.note_skipped_operand(e, SkipReason::Unknown, true);
        }
        if !self.ast.written_refs.records_pattern_nodes() || !self.rows_go_to_a_specialization() {
            return;
        }
        let range = self.whole_range(e);
        let sm = self.diags.sm();
        let filed = range.lo.is_file() && range.hi.is_file();
        let within = |at: Loc| {
            if filed && at.is_file() {
                range.lo <= at && at < range.hi
            } else {
                !token_cmp(sm, at, range.lo).is_lt() && token_cmp(sm, at, range.hi).is_lt()
            }
        };
        let names: Vec<Loc> = self
            .ast
            .written_refs
            .iter()
            .map(|(_, r)| r)
            .filter(|r| r.flags & REF_DEPENDENT != 0 && within(r.range.lo))
            .map(|r| r.range.lo)
            .collect();
        for at in names {
            self.note_written_spec_miss(at, !keyed);
        }
    }

    /// Notes on the recording key scope that requires-expression `e` failed
    /// at requirement `failed` (its number from 1, 0 for a parameter; none
    /// when every requirement passed and an access check failed). `left`:
    /// requirements stand behind it.
    pub(crate) fn note_skipped_requirements(&mut self, e: ExprId, failed: Option<u32>, left: bool) {
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        let from =
            failed.and_then(|n| self.requirement(e, n)).map(|r| self.requirement_begin(r, false));
        let events = &mut self.key_scopes.scopes[id.0 as usize].events;
        events.extend(from.map(ScopeEvent::SkipFrom));
        events.extend(failed.map(ScopeEvent::RequiresStop));
        events.push(ScopeEvent::Skipped(e, SkipReason::Unknown, left));
    }

    /// Watches the recording key scope for a miss it takes until
    /// [`Self::end_miss_watch`].
    #[inline]
    pub(crate) fn miss_watch(&self) -> Option<MissWatch> {
        if self.key_scopes.scopes.is_empty() {
            return None;
        }
        self.miss_watch_of(self.written_key_scope()?)
    }

    /// [`Self::miss_watch`] for scope `scope`.
    pub(super) fn miss_watch_of(&self, scope: KeyScopeId) -> Option<MissWatch> {
        let s = self.key_scopes.scopes.get(scope.0 as usize)?;
        Some(MissWatch {
            scope,
            serial: s.serial,
            misses: s.misses,
            undelivered: s.undelivered_misses,
            repeats: s.repeat_misses,
            events: s.events.len(),
        })
    }

    /// Notes the part of the pattern from the first to the last location of
    /// `at` (`None`: its end is not known) as a place of a miss the watched
    /// scope took since, whatever else is noted for that miss. A value that
    /// the part evaluated gives it a place only when it stands outside of it.
    /// A part that cannot be printed ([`Self::miss_files`]) leaves the value
    /// to the next part around it.
    #[inline]
    pub(crate) fn end_miss_watch(
        &mut self,
        watch: Option<MissWatch>,
        reason: SkipReason,
        at: impl FnOnce(&Self) -> (Loc, Option<Loc>),
    ) {
        let Some(w) = watch else { return };
        let Some(s) = self.key_scopes.scopes.get(w.scope.0 as usize) else { return };
        let Some(events) = s.events.get(w.events..).filter(|_| s.serial == w.serial) else {
            return;
        };
        // Charged again although it had one before: that miss stands here
        // as well.
        let charged = s.misses > w.misses
            || s.undelivered_misses > w.undelivered
            || s.repeat_misses > w.repeats;
        let value = |e: &ScopeEvent| match *e {
            ScopeEvent::ConstexprLookup(e) => Some(e),
            _ => None,
        };
        if !charged && !events.iter().any(|e| value(e).is_some()) {
            return;
        }
        let (at, end) = at(self);
        if !self.miss_is_printed(at, &self.miss_files(s.template)) {
            return;
        }
        let outside = events.iter().filter_map(value).any(|e| !self.value_is_in(e, at, end));
        let own = u32::try_from(events.len()).unwrap_or(u32::MAX);
        let events = &mut self.key_scopes.scopes[w.scope.0 as usize].events;
        if outside {
            events.push(ScopeEvent::ValueIn { at, end, reason, own });
        }
        if charged {
            events.push(ScopeEvent::MissAt(at, reason));
        }
    }

    /// Notes where the closing scope `s` evaluated each of `missed`, whose
    /// values gave it a miss: at the expression, and at the innermost part of
    /// the pattern that evaluated it ([`ScopeEvent::ValueIn`]).
    pub(super) fn note_value_misses(&self, s: &mut KeyScope, missed: &[ExprId]) {
        if missed.is_empty() {
            return;
        }
        let mut places: Vec<ScopeEvent> = missed
            .iter()
            .map(|&e| ScopeEvent::MissAt(self.begin_loc(e), SkipReason::MissInValue))
            .collect();
        for (i, ev) in s.events.iter().enumerate() {
            let ScopeEvent::ConstexprLookup(e) = *ev else { continue };
            if !missed.contains(&e) {
                continue;
            }
            // The first one behind the event that has it among its own.
            let part = s.events[i + 1..].iter().zip(i + 1..).find_map(|(ev, j)| match *ev {
                ScopeEvent::ValueIn { at, end, reason, own }
                    if j.saturating_sub(own as usize) <= i && !self.value_is_in(e, at, end) =>
                {
                    Some(ScopeEvent::MissAt(at, reason))
                }
                _ => None,
            });
            places.extend(part);
        }
        s.events.extend(places);
    }

    /// Whether `e` begins between `at` and `end`; no when `end` is not known.
    /// No program is known in which a value behind `end` needs the test for it.
    fn value_is_in(&self, e: ExprId, at: Loc, end: Option<Loc>) -> bool {
        let l = self.begin_loc(e);
        end.is_some_and(|end| self.miss_is_behind(l, at) && self.miss_is_behind(end, l))
    }

    /// Whether `l` stands at `at` or behind it in the same file.
    fn miss_is_behind(&self, l: Loc, at: Loc) -> bool {
        let sm = self.diags.sm();
        l.is_file()
            && sm
                .offset_of(l)
                .zip(sm.offset_of(at))
                .is_some_and(|((f, l), (of, at))| f == of && l >= at)
    }

    /// Whether every carrier can print `l`: `files` are [`Self::miss_files`].
    fn miss_is_printed(&self, l: Loc, files: &[FileId]) -> bool {
        self.miss_file(l).is_some_and(|f| files.contains(&f))
    }

    /// The file `l` is written in; `None` in a macro expansion.
    fn miss_file(&self, l: Loc) -> Option<FileId> {
        let of = self.diags.sm().offset_of(l).filter(|_| l.is_file());
        of.map(|(file, _)| file)
    }

    /// The files that declare the template of a key, by declaration. A place of a miss is
    /// printed only there: every carrier of the key can.
    fn miss_files(&self, template: DeclId) -> Vec<FileId> {
        let ast = &self.ast;
        let written = WrittenRefs::subst_written_decl(ast, template);
        // The latest declaration comes first.
        let mut files: Vec<FileId> = ast
            .redecls_of(template)
            .chain(ast.redecls_of(written))
            .filter_map(|d| self.miss_file(ast.decls.get(d).loc()))
            .collect();
        files.reverse();
        files
    }

    /// The places of the counted misses of `s` that every carrier of the key
    /// can print, by file in the order of [`Self::miss_files`] and by offset:
    /// the order of raw locations depends on the carrier.
    fn miss_places(&self, s: &KeyScope) -> Vec<SkippedName> {
        if s.misses == 0 {
            return Vec::new();
        }
        let files = self.miss_files(s.template);
        let mut places: Vec<SkippedName> = s
            .events
            .iter()
            .filter_map(|e| match *e {
                ScopeEvent::MissAt(at, reason) if self.miss_is_printed(at, &files) => {
                    Some(SkippedName::operand(at, reason))
                }
                _ => None,
            })
            .collect();
        // One word for a read, the more specific one; two reads can begin at
        // one token.
        let order = |p: &SkippedName| {
            let (file, off) = self.diags.sm().offset_of(p.at).unzip();
            (files.iter().position(|&f| Some(f) == file), off, p.reason.is_miss_part(), *p)
        };
        places.sort_by_cached_key(order);
        places.dedup_by(|b, a| a.at == b.at && (a.reason == b.reason || b.reason.is_miss_part()));
        places
    }

    /// Where the first token of requirement `r` stands, behind `requires` or
    /// `{`. Without `object`, one that begins with the object of a dependent
    /// member access begins at the member's name: a lookup there needed the
    /// object.
    pub(crate) fn requirement_begin(&self, r: Requirement, object: bool) -> Loc {
        let ast = &self.ast;
        let mut e = match r {
            Requirement::Simple(x) | Requirement::Nested(x) => x,
            Requirement::Compound { expr, .. } => expr,
            Requirement::Type(_, loc) => return loc,
        };
        let mut lo = self.begin_loc(e);
        while object && let Some(first) = ast.exprs.first_child(e, &ast.lists) {
            e = first;
            let at = self.begin_loc(e);
            if self.is_written_before(at, lo) {
                lo = at;
            }
        }
        lo
    }

    /// Requirement `n` (from 1) of requires-expression `e`.
    fn requirement(&self, e: ExprId, n: u32) -> Option<Requirement> {
        let rq = self.ast.requires_of(e)?;
        self.ast.templates.requirements(rq).get((n as usize).checked_sub(1)?).copied()
    }

    /// Whether `a` stands before `b` in the text after macro expansion. The
    /// answer is the same in a unit that has the places from a module image:
    /// that keeps where each expansion is and what it is spelled from, but
    /// not the order in which the expansions were made.
    fn is_written_before(&self, a: Loc, b: Loc) -> bool {
        let sm = self.diags.sm();
        // The invocation in the file, then the place in the text of each
        // macro down to the token itself.
        let path = |mut at: Loc| {
            let mut out = vec![at];
            while at.is_macro()
                && let Some(x) = sm.expansion_info(at)
            {
                at = x.expansion.lo;
                out.push(at);
            }
            out.reverse();
            out
        };
        let (mut a, mut b) = (a, b);
        loop {
            if !a.is_valid() || !b.is_valid() {
                return false;
            }
            if a.is_file() && b.is_file() || sm.expansion_loc(a) != sm.expansion_loc(b) {
                return kiln_ast::exact_map::is_before_in_tu(sm, a, b);
            }
            let (pa, pb) = (path(a), path(b));
            let Some((&x, &y)) = pa.iter().zip(&pb).find(|(x, y)| x != y) else {
                return pa.len() < pb.len();
            };
            match (sm.expansion_info(x), sm.expansion_info(y)) {
                // Two pieces of the argument for one parameter: they stand in
                // the order in which that argument was written.
                (Some(p), Some(q))
                    if p.base != q.base
                        && p.kind == ExpansionKind::MacroArg
                        && q.kind == ExpansionKind::MacroArg =>
                {
                    (a, b) = (p.spelling, q.spelling);
                }
                _ => return x < y,
            }
        }
    }

    /// The number of the first failed requirement of each requires-expression
    /// (by its place) that was checked under key `s`, 0 for a parameter: the
    /// least when several evaluations ended, each at its own.
    fn requires_ends(&self, s: &KeyScope) -> Vec<(ExprId, u32)> {
        let mut out: Vec<(ExprId, u32)> = Vec::new();
        let mut by_place: FxHashMap<Loc, usize> = FxHashMap::default();
        let mut failed = None;
        for &ev in &s.events {
            match ev {
                ScopeEvent::RequiresStop(n) => failed = Some(n),
                ScopeEvent::Skipped(e, ..) => {
                    let Some(n) = failed.take() else { continue };
                    let i = *by_place.entry(self.ast.exprs.get(e).loc()).or_insert(out.len());
                    match out.get_mut(i) {
                        Some(x) => x.1 = x.1.min(n),
                        None => out.push((e, n)),
                    }
                }
                _ => {}
            }
        }
        out
    }

    /// Notes that `part` of the signature of the open deduction (parameter
    /// `index`) failed.
    #[cold]
    pub(crate) fn note_failed_part(&mut self, part: RegionPart, index: u16) {
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        let s = &mut self.key_scopes.scopes[id.0 as usize];
        if s.kind == SubstKind::Deduction {
            s.events.push(ScopeEvent::FailedPart(part, index));
        }
    }

    /// Notes that arm `e` of the constraint of the open satisfaction key was
    /// decided without: `conjunct` for the right of an unsatisfied `&&`,
    /// else of a satisfied `||`.
    pub(crate) fn note_skipped_arm(&mut self, e: ExprId, conjunct: bool) {
        if self.key_scopes.scopes.is_empty() {
            return;
        }
        let Some(id) = self.written_key_scope() else { return };
        let s = &self.key_scopes.scopes[id.0 as usize];
        if s.kind != SubstKind::Satisfaction {
            return;
        }
        let (template, region) = (s.template, s.region_decl);
        let reason = if self.arm_is_skipped_whole(e, template, region, conjunct) {
            if conjunct { SkipReason::Conjunct } else { SkipReason::Disjunct }
        } else {
            SkipReason::Unknown
        };
        self.key_scopes.scopes[id.0 as usize].events.push(ScopeEvent::Skipped(e, reason, true));
    }

    /// Whether no compiler substitutes any part of a short-circuited arm `e`
    /// of the constraints of `region`. Not so for a fold in it, nor for a
    /// part that depends on no parameter (completed at the definition), at
    /// any depth of the named concepts, nor under the arguments of an
    /// enclosing template (substituted before satisfaction is checked).
    ///
    /// Behind a true `||` (no `conjunct`) not for a concept-id with an
    /// argument other than a plain template parameter either. Behind a false
    /// `&&` no compiler forms the parameter mapping of the arm (WP-6254).
    fn arm_is_skipped_whole(
        &self,
        e: ExprId,
        template: DeclId,
        region: DeclId,
        conjunct: bool,
    ) -> bool {
        let plain = |a: &TemplateArg| match a.view() {
            ArgView::Type(t) => matches!(
                self.ast.types.view(t.ty()),
                TypeView::TemplateTypeParm(_) | TypeView::CanonTemplateTypeParm { .. }
            ),
            _ => false,
        };
        if self.in_enclosing_template(template)
            || !self.ast.exprs.get(self.ignore_parens(e)).is_instantiation_dependent()
            || !self.only_dependent_names(region, self.whole_range(e), conjunct)
        {
            return false;
        }
        let mut stack = vec![e];
        let mut seen = FxHashSet::default();
        while let Some(x) = stack.pop() {
            if !seen.insert(x) {
                continue;
            }
            let node = self.ast.exprs.get(x);
            if !node.is_instantiation_dependent()
                && !matches!(
                    node.kind(),
                    ExprKind::IntegerLiteral
                        | ExprKind::CharacterLiteral
                        | ExprKind::CXXBoolLiteralExpr
                        | ExprKind::ImplicitCastExpr
                        | ExprKind::ParenExpr
                        | ExprKind::ConstantExpr
                )
            {
                return false;
            }
            match node.kind() {
                ExprKind::CXXFoldExpr => return false,
                ExprKind::ConceptSpecializationExpr => {
                    let args = self.ast.exprs.concept_spec_args(x);
                    if !conjunct && !args.is_some_and(|l| self.ast.types.args(l).iter().all(plain))
                    {
                        return false;
                    }
                    let concept = DeclId::from_raw(node.a());
                    let body =
                        concept.and_then(|d| self.ast.template_info(d)).and_then(|i| i.constraint);
                    let (Some(d), Some(c)) = (concept, body) else { return false };
                    let literal = conjunct
                        && matches!(
                            self.ast.exprs.get(self.ignore_parens(c)).kind(),
                            ExprKind::CXXBoolLiteralExpr
                        );
                    if !literal && !self.only_dependent_names(d, self.whole_range(c), conjunct) {
                        return false;
                    }
                    stack.push(c);
                }
                ExprKind::RequiresExpr => {
                    // `{ x } -> C` checks `C` for the type of `x`.
                    let plain_type = |r: &Requirement| match *r {
                        Requirement::Compound { expr, constraint: Some(_), .. } => {
                            !self.ast.exprs.get(expr).deps().contains(ExprDeps::TYPE)
                        }
                        _ => false,
                    };
                    let rq = self.ast.requires_of(x);
                    if rq.is_none_or(|r| self.ast.templates.requirements(r).iter().any(plain_type))
                    {
                        return false;
                    }
                }
                _ => self.ast.exprs.children_into(x, &self.ast.lists, &mut stack),
            }
        }
        true
    }

    /// Whether the constraints of `d` can be substituted with the arguments
    /// of an enclosing template, outside a satisfaction check with its own:
    /// a friend, or a member of a templated class.
    fn in_enclosing_template(&self, d: DeclId) -> bool {
        let ast = &self.ast;
        if ast.decls.get(d).kind() == DeclKind::Concept {
            return false;
        }
        if ast.redecls_of(d).any(|r| kiln_ast::ns_lookup::is_friend_decl(ast, r)) {
            return true;
        }
        let mut cur = ast.decls.get(d).ctx();
        while let Some(c) = cur {
            if ast.spec_info(c).is_some()
                || ast.described_template(c).is_some()
                || ast.partial_spec_info(c).is_some()
            {
                return true;
            }
            cur = ast.decls.get(c).ctx();
        }
        false
    }

    /// Whether `e` is an enumeration with a definition, and no member of a
    /// class template or its specializations at any depth.
    fn is_enum_outside_templates(&self, e: DeclId) -> bool {
        let complete = |e| {
            let e = self.ast.decls.enumeration(e);
            e.is_some_and(|e| e.flags & EnumData::COMPLETE != 0)
        };
        !self.in_enclosing_template(e) && self.ast.redecls_of(e).any(complete)
    }

    /// Whether every name written in `range`, a
    /// part of the constraints of `region`, depends on a template parameter
    /// or cannot complete a class by itself. A template name counts as
    /// dependent only when an argument written behind it is
    /// ([`Self::written_args_depend`]); an alias template never does (it can
    /// drop the parameter). Any other resolved name, a macro, or a range without
    /// names says no: a compiler completes such a part at the definition.
    ///
    /// Behind a false `&&` (`conjunct`) five more names are fine: a concept
    /// without an argument list (the constraint of a requirement's type), an
    /// alias template of a dependent type with each of its arguments dependent
    /// and no other parameter in use ([`Self::fills_parameters`]), a variable
    /// of a builtin type or, as the object of a call, of a class that is no
    /// specialization, a function parameter (of a requires-expression) of a
    /// builtin type or a pointer to one, and a complete enumeration that no
    /// template surrounds, with its enumerators.
    fn only_dependent_names(&self, region: DeclId, range: Span, conjunct: bool) -> bool {
        use DeclKind as K;
        let sm = self.diags.sm();
        let refs = &self.ast.written_refs;
        let Some(region) = self.written_key_pattern_region(region, SubstKind::Satisfaction) else {
            return false;
        };
        if !range.lo.is_file() || !range.hi.is_file() || sm.span_text(range).is_none() {
            return false;
        }
        // A folded operand can end at its first token: nothing the expression
        // continues with may stand behind the range.
        let next = sm.offset_of(range.hi).and_then(|(f, o)| {
            sm.text(f).as_bytes()[o as usize..]
                .iter()
                .copied()
                .find(|c| !c.is_ascii_whitespace() && *c != b')')
        });
        if !next.is_some_and(|c| matches!(c, b'&' | b'|' | b';' | b',') || c.is_ascii_alphabetic())
        {
            return false;
        }
        let entries: Vec<_> = refs
            .subst_region_spans(region)
            .iter()
            .filter(|p| p.part.belongs_to(SubstKind::Satisfaction))
            .flat_map(|p| refs.iter_from(p.lo as usize).take((p.hi - p.lo) as usize))
            .filter(|(_, r)| range.lo <= r.range.lo && r.range.hi <= range.hi)
            .collect();
        let names: Vec<_> = entries.iter().map(|x| x.1).collect();
        let kind = |d: Option<DeclId>| d.map(|d| self.ast.decls.get(d).kind());
        let dependent = |t: QualType| self.ast.types.qflags(t).contains(TypeFlags::DEPENDENT);
        let is_param = |d: Option<DeclId>| match kind(d) {
            Some(K::TemplateTypeParm | K::TemplateTemplateParm) => true,
            Some(K::NonTypeTemplateParm) => d.is_some_and(|d| {
                let t = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
                dependent(t) || matches!(self.ast.types.view(t.ty()), TypeView::Builtin(_))
            }),
            Some(K::ParmVar) => {
                d.is_some_and(|d| self.ast.decls.get(d).ty().is_some_and(dependent))
            }
            _ => false,
        };
        let names_param =
            |at: Loc| self.written_args_depend(&names, at).is_some_and(|args| args.contains(&true));
        // `f<int[sizeof(N)]>` of a function template: the lookup is held, and
        // clang 22 substitutes the arguments at the definition.
        let known_function = |id: WrittenRefId, r: &WrittenRef| {
            r.flags & REF_DEPENDENT != 0
                && refs.found_at_definition(id).is_some_and(|f| {
                    f.decls.iter().any(|d| kind(Some(d.decl)) == Some(K::FunctionTemplate))
                })
                && self.has_written_list(r.range.hi)
                && !names_param(r.range.hi)
        };
        !names.is_empty()
            && !entries.iter().any(|&(id, r)| known_function(id, r))
            && names.iter().all(|r| {
                r.flags & (REF_DEPENDENT | REF_BUILTIN) != 0
                    || r.would_be_dependent()
                    || is_param(r.entity)
                    || conjunct && self.is_known_name_left_alone(r, &names)
                    || match kind(r.entity) {
                        Some(K::Namespace | K::NamespaceAlias) => true,
                        Some(K::ClassTemplate | K::VarTemplate | K::Concept) => {
                            names_param(r.range.hi)
                        }
                        _ => false,
                    }
            })
    }

    /// Whether `r`, a name in the operand behind a false `&&` that is not
    /// dependent by itself, is one of the five that instantiate nothing
    /// ([`Self::only_dependent_names`]); `names` are all names of the operand.
    fn is_known_name_left_alone(&self, r: &WrittenRef, names: &[&WrittenRef]) -> bool {
        use DeclKind as K;
        let kind = |d: Option<DeclId>| d.map(|d| self.ast.decls.get(d).kind());
        let dependent = |t: QualType| self.ast.types.qflags(t).contains(TypeFlags::DEPENDENT);
        let builtin = |t: QualType| matches!(self.ast.types.view(t.ty()), TypeView::Builtin(_));
        let at = r.range.hi;
        match (kind(r.entity), r.entity) {
            (Some(K::Concept), _) => !self.has_written_list(at),
            (Some(K::TypeAliasTemplate), Some(d)) => {
                self.ast
                    .template_info(d)
                    .and_then(|i| self.ast.decls.get(i.pattern?).ty())
                    .is_some_and(dependent)
                    && self.written_args_depend(names, at).is_some_and(|args| {
                        args.iter().all(|&a| a) && self.fills_parameters(d, args.len())
                    })
            }
            // `var<sizeof(N)>` names a specialization made at the
            // definition, or the pattern of the template (no program is known
            // that needs the test for the pattern).
            (Some(K::Var), Some(d)) => {
                self.ast.described_template(d).is_none()
                    && self.ast.spec_info(d).is_none()
                    && self.ast.decls.get(d).ty().is_some_and(|t| {
                        let of = self.ast.types.canonical(t);
                        match self.ast.types.view(of.ty()) {
                            // A conversion of the object can instantiate a
                            // function; as the object of a call it has none.
                            TypeView::Record(c) => {
                                self.ast.spec_info(c).is_none() && self.is_followed_by(at, '(')
                            }
                            _ => builtin(of),
                        }
                    })
            }
            (Some(K::ParmVar), Some(d)) => self.ast.decls.get(d).ty().is_some_and(|t| {
                let of = self.ast.types.canonical(t);
                match self.ast.types.view(of.ty()) {
                    TypeView::Pointer(p) => builtin(p),
                    _ => builtin(of),
                }
            }),
            (Some(K::Enum), Some(d)) => self.is_enum_outside_templates(d),
            (Some(K::EnumConstant), Some(d)) => {
                let of = self.ast.decls.get(d).ctx();
                of.is_some_and(|e| self.is_enum_outside_templates(e))
            }
            _ => false,
        }
    }

    /// Whether a `<` stands at `at`.
    fn has_written_list(&self, at: Loc) -> bool {
        self.is_followed_by(at, '<')
    }

    /// Whether `c` is the next character from `at` on that is no whitespace.
    fn is_followed_by(&self, at: Loc, c: char) -> bool {
        let sm = self.diags.sm();
        sm.offset_of(at).is_some_and(|(f, o)| sm.text(f)[o as usize..].trim_start().starts_with(c))
    }

    /// Notes that a pack expansion failed at one element. `starts` are the
    /// event positions where the elements began, the failed one last;
    /// `more`: elements are left after it, of a pattern that stands there,
    /// cut for `reason`.
    pub(crate) fn note_pack_cut(
        &mut self,
        mark: Option<KeyScopeMark>,
        starts: &[usize],
        more: Option<Loc>,
        reason: SkipReason,
    ) {
        let Some(m) = mark else { return };
        let (Some(&first), Some(&last)) = (starts.first(), starts.last()) else { return };
        let Some(s) = self.key_scopes.scopes.get_mut(m.index as usize) else { return };
        if s.serial != m.serial || last > s.events.len() {
            return;
        }
        // The list word is a claim about a deduction's own scope.
        let reason = if reason == SkipReason::PackElement && s.kind != SubstKind::Deduction {
            SkipReason::Unknown
        } else {
            reason
        };
        let touched = |evs: &[ScopeEvent]| -> FxHashSet<WrittenRefId> {
            evs.iter()
                .filter_map(|&ev| match ev {
                    ScopeEvent::Reach(w)
                    | ScopeEvent::Credit(w)
                    | ScopeEvent::Defer(w)
                    | ScopeEvent::FailedLookup(w)
                    | ScopeEvent::FailedSite(w) => Some(w),
                    _ => None,
                })
                .collect()
        };
        let here = touched(&s.events[last..]);
        let before = touched(&s.events[first..last]);
        let mut cut: Vec<(WrittenRefId, SkipReason)> = Vec::new();
        // What an earlier element looked up and the failed one did not.
        cut.extend(before.difference(&here).map(|&w| (w, SkipReason::Unknown)));
        if let Some(at) = more {
            if here.is_empty() {
                s.events.push(ScopeEvent::SkippedAt(at, reason));
            }
            cut.extend(here.iter().map(|&w| (w, reason)));
        }
        cut.sort_unstable();
        s.events.extend(cut.into_iter().map(|(w, r)| ScopeEvent::Cut(w, r)));
    }

    /// Notes on `parent` the places a substitution left out whose key is not
    /// written and to which `parent` gets no edge: nothing else would show
    /// them.
    pub(super) fn pass_skips_to(&mut self, parent: KeyScopeId, s: &KeyScope) {
        let places: Vec<Loc> = s
            .events
            .iter()
            .filter_map(|&e| match e {
                ScopeEvent::Skipped(e, ..) => Some(self.whole_range(e).lo),
                ScopeEvent::SkippedAt(at, _) => Some(at),
                _ => None,
            })
            .collect();
        if places.is_empty() || !self.key_scope_records(parent) {
            return;
        }
        self.key_scopes.scopes[parent.0 as usize]
            .events
            .extend(places.into_iter().map(|at| ScopeEvent::SkippedAt(at, SkipReason::Unknown)));
    }

    /// Classifies what key `s` did not look up, or looked up without leaving
    /// a row, and says how much of it `account` does not count yet.
    #[expect(
        clippy::too_many_lines,
        reason = "the events and the entries of one key are matched in one pass"
    )]
    pub(super) fn compute_key_skips(
        &mut self,
        s: &KeyScope,
        outcome: SubstOutcome,
        account: &KeyAccount,
        failure: Option<SubstFail>,
    ) -> KeySkipAccount {
        let mut out = KeySkipAccount::default();
        if account.unaccounted == SUBST_NO_ACCOUNT {
            return out;
        }
        let failed = matches!(outcome, SubstOutcome::Failed | SubstOutcome::Rejected);
        let noted = |e: &ScopeEvent| {
            matches!(e, ScopeEvent::Skipped(..) | ScopeEvent::SkippedAt(..) | ScopeEvent::Cut(..))
        };
        if account.unaccounted == 0 && !failed && !s.events.iter().any(noted) {
            return out;
        }
        let mut open: Vec<(WrittenRefId, bool)> =
            account.after_failure.iter().map(|&w| (w, false)).collect();
        if s.kind == SubstKind::Deduction && failed {
            open.extend(self.open_deduction_entries(s, failure));
        }
        self.drop_looked_up_around(s, &mut open);
        let refs = &self.ast.written_refs;
        let mut seen: FxHashMap<WrittenRefId, Seen> = FxHashMap::default();
        let mut resolved = 0usize;
        for &ev in &s.events {
            match ev {
                ScopeEvent::Reach(w) => seen.entry(w).or_default().reaches += 1,
                ScopeEvent::Credit(w) => seen.entry(w).or_default().credits += 1,
                ScopeEvent::Carried(w) => seen.entry(w).or_default().carried = true,
                ScopeEvent::ReachShort(w) => seen.entry(w).or_default().short = true,
                ScopeEvent::NotReached(w) => seen.entry(w).or_default().not_reached = true,
                ScopeEvent::Unrecorded => resolved += 1,
                _ => {}
            }
        }
        let seen_of = |w: WrittenRefId| seen.get(&w).copied().unwrap_or_default();
        let failing = failure.and_then(|f| f.entry);

        // Entry -> its reason and whether the account counts it already.
        let mut names: BTreeMap<WrittenRefId, (SkipReason, bool)> = BTreeMap::new();
        // Whether the failure is on record: a row of the key binds the name
        // that failed, or the key it failed through is in the table.
        let recorded = failed
            && failure.is_some_and(|f| match f.entry {
                Some(w) => s.rows.iter().any(|r| r.entry == w),
                None => s
                    .delegations
                    .get(usize::from(f.child))
                    .and_then(|&d| refs.subst_delegation_key(d))
                    .is_some_and(|k| refs.subst_fail(k).is_some()),
            });
        let origin = if recorded { self.failure_origin(s, failure) } else { None };
        let origin = origin.and_then(|f| f.reason.diag());
        let ends_pack = origin.is_some_and(ends_a_pack);
        let mut gap: FxHashSet<WrittenRefId> = FxHashSet::default();
        let mut put = |w: WrittenRefId, counted: bool| {
            if seen_of(w).looked() {
                gap.insert(w);
            } else {
                names.entry(w).or_insert((SkipReason::Unknown, counted));
            }
        };
        account.reach_short.iter().for_each(|&w| put(w, true));
        account.silent_entries.iter().for_each(|&w| put(w, true));
        let mut later: FxHashSet<WrittenRefId> = FxHashSet::default();
        for (w, is_later) in open {
            put(w, false);
            if is_later {
                later.insert(w);
            }
        }
        for (w, slot) in names.iter_mut().filter(|(w, _)| later.contains(w)) {
            debug_assert!(!seen_of(*w).looked());
            slot.0 = SkipReason::RestOfDeclaration;
        }

        // What needs the operand that failed.
        let around = if origin.is_some_and(|d| ends_a_pack(d) || is_deleted_call(d))
            && (names.values().any(|(_, counted)| !counted)
                || s.events.iter().any(|e| matches!(e, ScopeEvent::Skipped(..))))
        {
            self.operators_around_failure(s, failure)
        } else {
            FxHashSet::default()
        };
        let needs_failed = |w: WrittenRefId| {
            let r = refs.get(w);
            r.role == RefRole::Operator && around.contains(&r.range.lo)
        };
        let mut left: FxHashSet<WrittenRefId> = FxHashSet::default();
        for (&w, slot) in &mut names {
            if !slot.1 && slot.0 == SkipReason::Unknown && needs_failed(w) {
                slot.0 = SkipReason::NeedsFailedOperand;
                left.insert(w);
            }
        }

        // Elements after the failed one of a pack expansion.
        let mut cuts: BTreeMap<WrittenRefId, SkipReason> = BTreeMap::new();
        for &ev in &s.events {
            if let ScopeEvent::Cut(w, r) = ev {
                cuts.entry(w)
                    .and_modify(|x| {
                        if *x != r {
                            *x = SkipReason::Unknown;
                        }
                    })
                    .or_insert(r);
            }
        }
        for (w, r) in cuts {
            if names.contains_key(&w) {
                continue;
            }
            // The one lookup without a row is the failure itself, which the
            // key names: the count the account has for it stands for the
            // elements behind it.
            let st = seen_of(w);
            let is_failure = failing == Some(w) && st.reaches <= st.credits + 1;
            if is_failure {
                gap.remove(&w);
            }
            let counted = is_failure && account.reach_short.contains(&w);
            let claimed = r != SkipReason::PackElement || (ends_pack && !counted);
            names.insert(w, (if claimed { r } else { SkipReason::Unknown }, counted));
        }

        // Operands left out.
        let mut operands: Vec<SkippedName> = Vec::new();
        let mut assigned: FxHashSet<WrittenRefId> = FxHashSet::default();
        let mut done: FxHashSet<ExprId> = FxHashSet::default();
        let mut from: Option<Loc> = None;
        for &ev in &s.events {
            let (e, reason, whole) = match ev {
                ScopeEvent::Skipped(e, reason, whole) => (e, reason, whole),
                ScopeEvent::SkippedAt(at, reason) => {
                    let claimed = reason != SkipReason::PackElement || ends_pack;
                    let reason = if claimed { reason } else { SkipReason::Unknown };
                    if !operands.iter().any(|o| o.at == at) {
                        operands.push(SkippedName::operand(at, reason));
                    }
                    continue;
                }
                ScopeEvent::SkipFrom(at) => {
                    from = Some(at);
                    continue;
                }
                _ => continue,
            };
            let from = from.take();
            if !done.insert(e) {
                continue;
            }
            let range = self.whole_range(e);
            let within = |w: WrittenRefId| {
                let r = refs.get(w).range;
                range.lo <= r.lo && r.lo <= r.hi && r.hi <= range.hi
            };
            let mut any = false;
            if range.lo.is_file() && range.hi.is_file() {
                if s.kind == SubstKind::Deduction {
                    for w in self.unexplained_entries(s, within) {
                        if !seen_of(w).looked()
                            && !seen_of(w).not_reached
                            && !names.contains_key(&w)
                        {
                            let needs = needs_failed(w);
                            if needs {
                                left.insert(w);
                            }
                            let word = if needs {
                                SkipReason::NeedsFailedOperand
                            } else {
                                SkipReason::Unknown
                            };
                            names.insert(w, (word, false));
                        }
                    }
                }
                for (&w, slot) in names.iter_mut().filter(|(w, _)| within(**w) && !left.contains(w))
                {
                    any = true;
                    slot.0 = if assigned.insert(w) { reason } else { SkipReason::Unknown };
                }
            }
            if any {
                continue;
            }
            if whole {
                operands.push(SkippedName::operand(range.lo, reason));
            } else {
                // What a lookup that took place needed was substituted
                // before it, whatever the order of the rest is.
                let done = self.needed_by_lookups(s, &[e], Some(range), failure);
                let open = |w: WrittenRefId| {
                    let at = refs.get(w).range.lo;
                    !done.iter().any(|d| d.lo <= at && at < d.hi)
                };
                let names: Vec<WrittenRefId> = self
                    .region_names(s, |_, _| true)
                    .map(|x| x.0)
                    .filter(|&w| within(w) && open(w))
                    .collect();
                let from = from.filter(|&p| range.lo <= p && p <= range.hi);
                if let Some((at, word)) = self.left_in_requirement(s, e, from, &names) {
                    let reason = if word == SkipReason::Unknown { reason } else { word };
                    operands.push(SkippedName::operand(at, reason));
                }
            }
        }
        if failed && s.kind != SubstKind::Satisfaction {
            // An operand beside one that failed has its own place.
            let taken: FxHashSet<WrittenRefId> =
                names.keys().copied().filter(|w| !left.contains(w)).collect();
            operands.extend(self.plain_parts_behind(s, failure, &taken));
        }

        out.charged = u16::try_from(
            names.values().filter(|(r, counted)| !counted && r.counts()).count()
                + operands.iter().filter(|o| o.reason.counts()).count(),
        )
        .unwrap_or(u16::MAX);
        out.names = names.into_iter().map(|(w, (r, _))| SkippedName::entry(w, r)).collect();
        out.names.append(&mut operands);
        self.attribute_to_stops(s, &mut out);
        out.names.append(&mut self.miss_places(s));

        // The lookups without a row: the names above and the counted misses
        // of a place that had its result. Any other miss stays in the
        // account alone: it is no skip.
        let looked = (resolved + usize::from(s.uncovered_misses)).min(usize::from(s.misses));
        out.unrecorded = u32::try_from(gap.len() + looked).unwrap_or(u32::MAX);
        out
    }

    /// Gives each skipped place of `out` in a requires-expression whose check
    /// ended the failed requirement it belongs to or stands behind. In
    /// several such expressions that of the innermost, in whatever order they
    /// ended. Keeps the requirements with such a place.
    fn attribute_to_stops(&self, s: &KeyScope, out: &mut KeySkipAccount) {
        if out.names.is_empty() {
            return;
        }
        // In the order of the text. Not `sort_by`: that wants a total order,
        // which this cannot promise for locations that are not valid.
        let mut ends: Vec<End> = Vec::new();
        for (e, ordinal) in self.requires_ends(s) {
            let start = self.ast.exprs.get(e).loc();
            let at =
                self.requirement(e, ordinal).map_or(start, |r| self.requirement_begin(r, true));
            let hi = self.ast.exprs.end_loc(e).unwrap_or_else(|| self.whole_range(e).hi);
            let i = ends.partition_point(|x| !self.is_written_before(start, x.start));
            let stop = SkipStop { at, ordinal };
            ends.insert(i, End { start, stop, hi, number: 0, around: None });
        }
        // The expressions that are open at the start of each.
        let mut open: Vec<usize> = Vec::new();
        for i in 0..ends.len() {
            while let Some(&j) = open.last()
                && self.is_written_before(ends[j].hi, ends[i].start)
            {
                open.pop();
            }
            ends[i].around = open.last().copied();
            open.push(i);
        }
        let refs = &self.ast.written_refs;
        for n in &mut out.names {
            let place = n.entry.map_or(n.at, |w| refs.get(w).range.lo);
            if !place.is_valid() {
                continue;
            }
            // From the last one that starts at the place or in front of it
            // outwards.
            let mut inner =
                ends.partition_point(|x| !self.is_written_before(place, x.start)).checked_sub(1);
            while let Some(i) = inner {
                let x = &ends[i];
                // An operand at the start stands for all that is left.
                let whole = n.entry.is_none() && place == x.start;
                if whole
                    || !self.is_written_before(place, x.stop.at)
                        && !self.is_written_before(x.hi, place)
                {
                    break;
                }
                inner = x.around;
            }
            let Some(x) = inner.map(|i| &mut ends[i]) else { continue };
            if x.number == 0
                && let Ok(number) = u16::try_from(out.stops.len() + 1)
            {
                out.stops.push(x.stop);
                x.number = number;
            }
            n.stop = x.number;
        }
    }

    /// Drops the entries that the instantiation of a class around the
    /// template of `s` looked up: they depend on its arguments alone.
    fn drop_looked_up_around(&mut self, s: &KeyScope, open: &mut Vec<(WrittenRefId, bool)>) {
        if open.is_empty() {
            return;
        }
        let mut around: Vec<DeclId> = Vec::new();
        let mut cur = self.ast.decls.get(s.template).ctx();
        while let Some(c) = cur {
            if self.ast.spec_info(c).is_some() || self.ast.instantiated_from(c).is_some() {
                around.extend(self.ast.redecls_of(c));
            }
            cur = self.ast.decls.get(c).ctx();
        }
        let refs = &mut self.ast.written_refs;
        open.retain(|&(w, _)| {
            !around.iter().any(|&c| {
                refs.specs_at(w, c)
                    .any(|(_, row)| row.entity.is_some() || row.flags & SPEC_BUILTIN != 0)
            })
        });
    }

    /// The entries of the deduction region of `s` that satisfy `within` and
    /// that no row of the key binds.
    fn unexplained_entries(
        &self,
        s: &KeyScope,
        within: impl Fn(WrittenRefId) -> bool,
    ) -> Vec<WrittenRefId> {
        let decl = WrittenRefs::subst_written_decl(&self.ast, s.region_decl);
        let mut bound = FxHashSet::default();
        self.bound_in_deduction(s, &mut bound);
        self.ast
            .written_refs
            .subst_region_of(&self.ast, decl, SubstKind::Deduction)
            .map(|(w, _, _)| w)
            .filter(|w| !bound.contains(w) && within(*w))
            .collect()
    }

    /// The entries the rows of deduction `s` bind, with those of the keys of
    /// the same deduction it relies on (another explicit argument count, an
    /// earlier step).
    fn bound_in_deduction(&self, s: &KeyScope, out: &mut FxHashSet<WrittenRefId>) {
        let refs = &self.ast.written_refs;
        out.extend(s.rows.iter().filter(|r| is_bound_row(r)).map(|r| r.entry));
        let same = |d: &&SubstDelegation| {
            d.kind == SubstKind::Deduction && d.template == s.template && d.args == s.args
        };
        let mut work: Vec<SubstKeyId> = s
            .delegations
            .iter()
            .filter(same)
            .filter_map(|&d| refs.subst_delegation_key(d))
            .collect();
        let mut seen: FxHashSet<SubstKeyId> = FxHashSet::default();
        while let Some(k) = work.pop() {
            if !seen.insert(k) {
                continue;
            }
            out.extend(refs.subst_rows(k).iter().filter(|r| is_bound_row(r)).map(|r| r.entry));
            work.extend(
                refs.subst_delegations(k)
                    .iter()
                    .filter(same)
                    .filter_map(|&d| refs.subst_delegation_key(d)),
            );
        }
    }

    /// The entries of the parts of a function template that failed deduction
    /// `s` had not finished, without those it bound and the one that failed,
    /// and whether each stands in a part behind the one that failed.
    fn open_deduction_entries(
        &self,
        s: &KeyScope,
        failure: Option<SubstFail>,
    ) -> Vec<(WrittenRefId, bool)> {
        let Some(extra) = DeductionExtra::decode(s.extra) else { return Vec::new() };
        let decl = WrittenRefs::subst_written_decl(&self.ast, s.region_decl);
        let constraint = failure.is_some_and(|f| f.reason == FailReason::CONSTRAINT);
        let mut bound = FxHashSet::default();
        self.bound_in_deduction(s, &mut bound);
        bound.extend(failure.and_then(|f| f.entry));
        let explicit = u16::from(extra.explicit_count);
        let failed = failed_part(s);
        let stops = self.fails_everywhere(s, failure);
        self.ast
            .written_refs
            .subst_region_of(&self.ast, decl, SubstKind::Deduction)
            .filter(|&(w, part, index)| {
                !bound.contains(&w)
                    && self.deduction_part_open(part, index, extra, explicit, constraint)
            })
            .map(|(w, part, index)| {
                (w, stops && self.is_rest_of_declaration(decl, (part, index), extra, failed))
            })
            .collect()
    }

    /// The names written in the region of `s`, in parts `of`, with the part
    /// and its parameter.
    fn region_names<'a>(
        &'a self,
        s: &KeyScope,
        of: impl Fn(RegionPart, u16) -> bool + 'a,
    ) -> impl Iterator<Item = (WrittenRefId, RegionPart, u16)> + 'a {
        let refs = &self.ast.written_refs;
        let decl = self
            .written_key_pattern_region(s.region_decl, s.kind)
            .unwrap_or_else(|| WrittenRefs::subst_written_decl(&self.ast, s.region_decl));
        let kind = s.kind;
        let mut spans = refs.subst_spans_of(&self.ast, decl, kind);
        if kind == SubstKind::Deduction {
            // The type of a non-type parameter without a dependent name has
            // its span on the parameter alone, one of a template template
            // parameter's own list too.
            let params = |d: DeclId| {
                let own = self.ast.template_info(d).map(|i| i.params);
                own.or_else(|| self.ast.template_parm(d)?.params).map(|list| {
                    let list = self.ast.templates.param_list(list).params;
                    self.ast.lists.iter::<DeclId>(list)
                })
            };
            let mut work: Vec<(DeclId, Option<u16>)> =
                params(decl).into_iter().flatten().map(|p| (p, None)).collect();
            while let Some((p, of)) = work.pop() {
                for x in refs.subst_region_spans(p) {
                    if x.part != RegionPart::NttpType || spans.iter().any(|y| y.lo == x.lo) {
                        continue;
                    }
                    spans.push(match of {
                        Some(index) => RegionSpan { part: RegionPart::TtpParams, index, ..*x },
                        None => *x,
                    });
                }
                if self.ast.decls.get(p).kind() == DeclKind::TemplateTemplateParm {
                    let index = of.or_else(|| self.ast.template_parm(p).map(|i| i.index));
                    work.extend(params(p).into_iter().flatten().map(|q| (q, index)));
                }
            }
        }
        spans
            .into_iter()
            .filter(move |p| of(p.part, p.index))
            .flat_map(|p| (p.lo..p.hi).map(move |i| (p.part, p.index, i as usize)))
            .map(|(part, index, i)| (WrittenRefId::from_index(i), part, index))
    }

    /// The parts of the region of failed key `s` with text behind the place
    /// that failed that names a template parameter, but no dependent name
    /// (`B<T>`, `sizeof(T)`): no lookup was left out, and still the text was
    /// not substituted. One place per part; `taken` are the names listed
    /// already. A part with one of them gets no place, also when that name
    /// does not count (a known gap: spec/ast.md §18.14.15, "Known false certificates").
    fn plain_parts_behind(
        &self,
        s: &KeyScope,
        failure: Option<SubstFail>,
        taken: &FxHashSet<WrittenRefId>,
    ) -> Vec<SkippedName> {
        // The arguments of a partial specialization are substituted before
        // its constraints are checked.
        if s.kind == SubstKind::PartialMatch
            && failure.is_some_and(|f| f.reason == FailReason::CONSTRAINT)
        {
            return Vec::new();
        }
        let refs = &self.ast.written_refs;
        let end = failure.and_then(|f| self.failure_end(s, f));
        let extra =
            (s.kind == SubstKind::Deduction).then(|| DeductionExtra::decode(s.extra)).flatten();
        let constraint = failure.is_some_and(|f| f.reason == FailReason::CONSTRAINT);
        let open = |part, index| match extra {
            Some(x) => {
                self.deduction_part_open(part, index, x, u16::from(x.explicit_count), constraint)
            }
            None => s.kind != SubstKind::Deduction,
        };
        let mut parts: BTreeMap<(u8, u16), Vec<WrittenRefId>> = BTreeMap::new();
        for (w, part, index) in self.region_names(s, open) {
            parts.entry((part as u8, index)).or_default().push(w);
        }
        let decl = WrittenRefs::subst_written_decl(&self.ast, s.template);
        let own = self.template_param_depth(decl);
        let failed = failed_part(s);
        let stops = self.fails_everywhere(s, failure);
        // The given arguments went into the signature and what came after it
        // failed: the call does not match, or the constraints do not hold.
        let in_signature = failure.is_none_or(|f| f.reason == FailReason::CONSTRAINT);
        let guess = |at: Loc| failure.filter(|f| f.entry.is_none()).map(|_| at);
        let mut reorders: Option<bool> = None;
        let region = self
            .written_key_pattern_region(s.region_decl, s.kind)
            .unwrap_or_else(|| WrittenRefs::subst_written_decl(&self.ast, s.region_decl));
        let mut needed: Option<Vec<Span>> = None;
        let mut out = Vec::new();
        for ((part, index), names) in parts {
            if names.iter().any(|w| taken.contains(w)) {
                continue;
            }
            let later = extra
                .zip(RegionPart::from_u8(part))
                .is_some_and(|(x, p)| self.is_rest_of_declaration(decl, (p, index), x, failed));
            let from = if later {
                None
            } else {
                end.filter(|&at| {
                    let lo = names.iter().map(|&w| refs.get(w).range.lo).min();
                    let hi = names.iter().map(|&w| refs.get(w).range.hi).max();
                    lo.zip(hi).is_none_or(|(lo, hi)| {
                        at <= lo
                            || !(*reorders
                                .get_or_insert_with(|| self.reorders(s, region, guess(at)))
                                || self.order_is_reversed(lo, at.min(hi)))
                    })
                })
            };
            // The given arguments are in the signature already, unless that
            // substitution is what failed.
            let given = extra
                .filter(|x| {
                    x.step != DeductionStep::Explicit
                        && (x.step != DeductionStep::Deduce || in_signature)
                        && match RegionPart::from_u8(part) {
                            Some(RegionPart::ParamType) => true,
                            // A trailing one is left for the final step.
                            Some(RegionPart::ReturnType) => !self.returns_trailing(decl),
                            _ => false,
                        }
                })
                .map_or(0, |x| u16::from(x.explicit_count));
            let first = |names: &[WrittenRefId]| {
                self.parameter_behind(names.iter().copied(), Some((own, given)), from)
            };
            let Some(mut at) = first(&names) else { continue };
            // What a lookup needed is no open place, wherever it stands.
            let done = needed.get_or_insert_with(|| {
                self.needed_by_lookups(s, &self.pattern_exprs(region), None, failure)
            });
            if !done.is_empty() {
                let open = |w: &WrittenRefId| {
                    let at = refs.get(*w).range.lo;
                    !done.iter().any(|d| d.lo <= at && at < d.hi)
                };
                let left: Vec<WrittenRefId> = names.iter().copied().filter(open).collect();
                let Some(other) = first(&left) else { continue };
                at = other;
            }
            let reason = if RegionPart::from_u8(part)
                .is_some_and(|p| self.is_parameter_only(decl, p, index))
            {
                SkipReason::ParameterOnly
            } else if later && stops {
                SkipReason::RestOfDeclaration
            } else {
                SkipReason::Unknown
            };
            out.push(SkippedName::operand(at, reason));
        }
        out
    }

    /// Whether part `part` (of the parameter `index`) of function template
    /// `decl` is the declared type of a function parameter or the return
    /// type, and nothing but one of its template type parameters (or its expansion)
    /// with `const`, `volatile`, `*`, `&` and `&&` around it: substituting it
    /// looks up no name and instantiates nothing.
    fn is_parameter_only(&self, decl: DeclId, part: RegionPart, index: u16) -> bool {
        let ast = &self.ast;
        let own = self.template_param_depth(decl);
        let Some(pattern) = ast.template_info(decl).and_then(|i| i.pattern) else { return false };
        let ty = match part {
            RegionPart::ParamType => ast
                .decls
                .function(pattern)
                .and_then(|f| ast.lists.iter::<DeclId>(f.params).nth(usize::from(index)))
                .and_then(|p| ast.decls.get(p).ty()),
            RegionPart::ReturnType => {
                ast.decls.get(pattern).ty().and_then(|t| self.sugared_proto(t)).map(|p| p.ret())
            }
            _ => None,
        };
        let Some(mut q) = ty else { return false };
        if let TypeView::PackExpansion { pattern, .. } = ast.types.view(q.ty()) {
            q = pattern;
        }
        loop {
            if q.quals().is_restrict() {
                return false;
            }
            match ast.types.view(q.ty()) {
                TypeView::Pointer(x) | TypeView::LValueRef(x) | TypeView::RValueRef(x) => q = x,
                TypeView::TemplateTypeParm(p) => {
                    return ast.template_parm(p).is_some_and(|x| x.depth == own);
                }
                TypeView::CanonTemplateTypeParm { depth, .. } => return depth == u32::from(own),
                _ => return false,
            }
        }
    }

    /// Where the first of `names` stands that takes part in a use of a
    /// template parameter behind `from` (anywhere when that is not known):
    /// the template name in front of the parameter if there is one, else the
    /// parameter. `own`: only parameters of that template level, without
    /// that many given ones. Without it, a name that a class template declares
    /// stands for the parameters it depends on
    /// ([`Self::depends_by_declaration`]).
    pub(super) fn parameter_behind(
        &self,
        names: impl Iterator<Item = WrittenRefId>,
        own: Option<(u16, u16)>,
        from: Option<Loc>,
    ) -> Option<Loc> {
        let refs = &self.ast.written_refs;
        let is_param = |d: DeclId| match self.ast.decls.get(d).kind() {
            DeclKind::TemplateTypeParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::NonTypeTemplateParm => own.is_none_or(|(depth, given)| {
                self.ast
                    .template_parm(d)
                    .is_some_and(|x| x.depth == depth && (x.pack || x.index >= given))
            }),
            DeclKind::ParmVar => self.ast.decls.get(d).ty().is_some_and(|t| {
                self.ast.types.qflags(t).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            }),
            _ => own.is_none() && self.depends_by_declaration(d),
        };
        let mut template: Option<Loc> = None;
        let mut behind: Vec<WrittenRefId> =
            names.filter(|&w| from.is_none_or(|f| f <= refs.get(w).range.lo)).collect();
        behind.sort_unstable_by_key(|&w| refs.get(w).range.lo);
        for w in behind {
            let r = refs.get(w);
            let Some(d) = r.entity else { continue };
            if is_param(d) {
                return Some(template.unwrap_or(r.range.lo));
            }
            if self.ast.template_info(d).is_some() {
                template.get_or_insert(r.range.lo);
            }
        }
        None
    }

    /// Whether `d`, no template parameter, depends on one by its declaration:
    /// a class template's pattern itself, or a member of one (or of a class
    /// in one), and a type alias only when its type is dependent. No template
    /// parameter is written where such a name stands (`sizeof(In)` with
    /// `using In = X<T>`).
    fn depends_by_declaration(&self, d: DeclId) -> bool {
        let ast = &self.ast;
        let of_template =
            |c| ast.described_template(c).is_some() || ast.partial_spec_info(c).is_some();
        let decl = ast.decls.get(d);
        if matches!(decl.kind(), DeclKind::Typedef | DeclKind::TypeAlias) {
            return decl.ty().is_some_and(|t| {
                ast.types.qflags(t).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            });
        }
        let mut cur = if decl.kind() == DeclKind::CXXRecord { Some(d) } else { decl.ctx() };
        while let Some(c) = cur {
            if of_template(c) {
                return true;
            }
            cur = ast.decls.get(c).ctx();
        }
        false
    }

    /// The expressions written in pattern `region`, outside its body.
    fn pattern_exprs(&self, region: DeclId) -> Vec<ExprId> {
        let mut out = Vec::new();
        let info = self.ast.template_info(region);
        self.ast.decl_written_exprs(info.and_then(|i| i.pattern).unwrap_or(region), &mut out);
        let mut params = vec![region];
        for info in self.ast.redecls_of(region).filter_map(|r| self.ast.template_info(r)) {
            let list = self.ast.templates.param_list(info.params).params;
            params.extend(self.ast.lists.iter::<DeclId>(list));
        }
        for p in params {
            if self.ast.decls.get(p).kind() == DeclKind::NonTypeTemplateParm
                && let Some(ty) = self.ast.decls.get(p).ty()
            {
                self.ast.types.written_exprs(ty, &mut out);
            }
            if let Some(&arg) = self.ast.templates.defaults.get(p) {
                self.ast.types.written_arg_expr(arg, &mut out);
            }
        }
        out
    }

    /// The text of the expressions `roots` (in `range`, when one is given)
    /// that the lookups of `s` needed: the qualifier of a name, the object
    /// expression of a member, the operands of an operator, the arguments of
    /// a call by an unqualified name that no declaration was chosen for, of
    /// such a call by a qualified name in which no class can take part
    /// ([`Self::is_failed_call_without_class`]) and of the call whose
    /// overload resolution failed. No lookup can take
    /// place before they are substituted, so this does not rest on an order
    /// between other parts, which the language does not give (a conversion
    /// to a type, a trailing return type, the operand of a fold).
    fn needed_by_lookups(
        &self,
        s: &KeyScope,
        roots: &[ExprId],
        range: Option<Span>,
        failure: Option<SubstFail>,
    ) -> Vec<Span> {
        let refs = &self.ast.written_refs;
        let mut done = Vec::new();
        for row in &s.rows {
            let r = refs.get(row.entry);
            let missed = row.flags & REF_UNRESOLVED != 0;
            if (row.entity.is_none() && !missed)
                || range.is_some_and(|x| r.range.lo < x.lo || x.hi < r.range.hi)
            {
                continue;
            }
            let mut lo = r.range.lo;
            let mut link = r.qualifier.link();
            while let QualLink::Entry(q) = link {
                lo = refs.get(q).range.lo;
                link = refs.get(q).qualifier.link();
            }
            let rejected = failure.is_some_and(|f| {
                f.entry == Some(row.entry) && f.reason.diag().is_some_and(is_failed_call)
            });
            let unqualified = r.role == RefRole::Expr
                && missed
                && lo == r.range.lo
                && self.template_args_end(r.range.hi).is_none();
            let node = match r.role {
                RefRole::Expr | RefRole::Member if rejected || unqualified => {
                    self.expr_naming(roots, r.range.lo, RefRole::Expr)
                }
                RefRole::Expr if missed => self
                    .expr_naming(roots, r.range.lo, RefRole::Expr)
                    .filter(|&call| self.is_failed_call_without_class(s, roots, call)),
                RefRole::Member | RefRole::Operator => self.expr_naming(roots, r.range.lo, r.role),
                _ => None,
            };
            // The arguments written behind a name are not among it: only
            // those of a type are substituted before its lookup.
            let mut hi = match r.role {
                RefRole::Type | RefRole::Template | RefRole::Nns => self.name_end(r.range),
                _ => r.range.hi,
            };
            if let Some(x) = node.map(|x| self.whole_range(x)) {
                lo = lo.min(x.lo);
                if r.role != RefRole::Member || rejected {
                    hi = hi.max(x.hi);
                }
            }
            if lo.is_file() && hi.is_file() {
                done.push(Span::new(lo, hi));
            }
        }
        done
    }

    /// The expression in `roots` whose lookup is the entry at `at`: the
    /// member access with that name, the operator with that token, the
    /// innermost call with that name in its callee (`role` [`RefRole::Expr`]).
    fn expr_naming(&self, roots: &[ExprId], at: Loc, role: RefRole) -> Option<ExprId> {
        let (exprs, lists) = (&self.ast.exprs, &self.ast.lists);
        let mut stack = roots.to_vec();
        let mut seen: FxHashSet<ExprId> = FxHashSet::default();
        let mut call: Option<(ExprId, Span)> = None;
        while let Some(e) = stack.pop() {
            if !seen.insert(e) {
                continue;
            }
            let n = exprs.get(e);
            let kids = exprs.children(e, lists);
            match (role, n.kind()) {
                (RefRole::Member, ExprKind::MemberExpr | ExprKind::CXXDependentScopeMemberExpr) => {
                    let base = kids.first().map(|&b| self.whole_range(b).hi);
                    if base.is_some_and(|hi| hi <= at) && at <= self.whole_range(e).hi {
                        return Some(e);
                    }
                }
                (
                    RefRole::Operator,
                    ExprKind::BinaryOperator
                    | ExprKind::CompoundAssignOperator
                    | ExprKind::UnaryOperator
                    | ExprKind::CXXOperatorCallExpr,
                ) if n.loc() == at => return Some(e),
                (RefRole::Expr, ExprKind::CallExpr | ExprKind::CXXMemberCallExpr) => {
                    if let Some(f) = kids.first().map(|&f| self.whole_range(f))
                        && f.lo <= at
                        && at < f.hi
                        && call.is_none_or(|(_, x)| f.hi < x.hi)
                    {
                        call = Some((e, f));
                    }
                }
                _ => {}
            }
            stack.extend(kids);
            self.ast.expr_written_exprs(e, &mut stack);
        }
        call.map(|x| x.0)
    }

    /// The end of the name at `range`, with the template argument list
    /// written behind it.
    fn name_end(&self, range: Span) -> Loc {
        self.template_args_end(range.hi).unwrap_or(range.hi)
    }

    /// Whether function template `decl` has a trailing return type.
    fn returns_trailing(&self, decl: DeclId) -> bool {
        self.ast
            .template_info(decl)
            .and_then(|i| i.pattern)
            .and_then(|f| self.ast.decls.get(f).ty())
            .and_then(|t| self.ast.types.proto_of(t.ty()))
            .is_none_or(|p| p.info().trailing_return())
    }

    /// Whether the text between `lo` and `at`, two places in one part of a
    /// signature, shows one of the forms of
    /// [`kiln_ast::Ast::pattern_reorders`], which is asked first: a second
    /// look, by the text alone, for a form that no walk of the tree reaches.
    /// `f()->x` reads as one too, which only counts more.
    fn order_is_reversed(&self, lo: Loc, at: Loc) -> bool {
        let sm = self.diags.sm();
        let (Some((file, a)), Some((other, b))) = (sm.offset_of(lo), sm.offset_of(at)) else {
            return true;
        };
        if file != other || b < a {
            return true;
        }
        let text: Vec<u8> = sm.text(file).as_bytes()[a as usize..b as usize]
            .iter()
            .copied()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        [&b")->"[..], b"][", b"__builtin_convertvector", b",...,"]
            .iter()
            .any(|p| text.windows(p.len()).any(|w| w == *p))
    }

    /// Where the text that failure `f` of key `s` had substituted ends.
    fn failure_end(&self, s: &KeyScope, f: SubstFail) -> Option<Loc> {
        let refs = &self.ast.written_refs;
        match f.entry {
            // Only the arguments behind a type's name are substituted
            // before its lookup.
            Some(w)
                if matches!(refs.get(w).role, RefRole::Type | RefRole::Template | RefRole::Nns) =>
            {
                Some(self.name_end(refs.get(w).range))
            }
            Some(w) => Some(refs.get(w).range.hi),
            None => {
                s.delegations.get(usize::from(f.child)).and_then(|d| self.child_site_end(s, *d))
            }
        }
    }

    /// Whether text in front of the failure in the region of `s`, which is
    /// the pattern `region`, can be substituted behind it. `guess` is the
    /// place of the failure when no name of the region is known to be it.
    fn reorders(&self, s: &KeyScope, region: DeclId, guess: Option<Loc>) -> bool {
        // The walk of the pattern does not enter an initializer. No program
        // gets here with one: only a failed key asks for the order, and the
        // scope of an initializer closes as `Substituted` or as aborted
        // (`Substituter::var_init`), since an error in it is a hard one.
        s.kind == SubstKind::VarInit
            || self.ast.pattern_reorders(region)
            || guess.is_some_and(|at| self.is_guess_open(s, region, at))
    }

    /// Whether the use that failed can stand in front of `at`, the place
    /// [`Self::child_site_end`] found for it: a template is named there that
    /// is not known before the substitution, a template template parameter or
    /// a member template of a dependent type (`typename T::template M<X>`).
    /// Asked only for `region` a partial specialization of a variable
    /// template; for the other patterns this is a known false certificate
    /// (spec/ast.md §18.14.15, point 3).
    fn is_guess_open(&self, s: &KeyScope, region: DeclId, at: Loc) -> bool {
        let pattern = self.ast.template_info(region).and_then(|i| i.pattern).unwrap_or(region);
        let refs = &self.ast.written_refs;
        let is_open = |r: &WrittenRef| match r.entity {
            Some(d) => self.ast.decls.get(d).kind() == DeclKind::TemplateTemplateParm,
            None => r.role == RefRole::Template,
        };
        self.ast.decls.var(pattern).is_some()
            && self
                .region_names(s, |_, _| true)
                .map(|(w, _, _)| refs.get(w))
                .any(|r| r.range.lo < at && is_open(r))
    }

    /// The end of the first template-id in the region of `s` that names the
    /// template of child key `d`. It need not be the use that failed
    /// (spec/ast.md §18.14.15, "Known false certificates").
    fn child_site_end(&self, s: &KeyScope, d: SubstDelegation) -> Option<Loc> {
        let refs = &self.ast.written_refs;
        let of = |t: DeclId| self.ast.first(WrittenRefs::subst_written_decl(&self.ast, t));
        let want = of(d.template);
        self.region_names(s, |_, _| true)
            .map(|(w, _, _)| refs.get(w))
            .filter(|r| r.entity.is_some_and(|e| of(e) == want))
            .map(|r| r.range)
            .min_by_key(|r| r.lo)
            .map(|r| self.name_end(r))
    }

    /// The end of the template argument list that starts at `at`, by its
    /// text. `None` when there is none, or it cannot be read plainly.
    fn template_args_end(&self, at: Loc) -> Option<Loc> {
        let sm = self.diags.sm();
        let (file, off) = sm.offset_of(at)?;
        let text = sm.text(file).as_bytes();
        let mut i = off as usize;
        while text.get(i).is_some_and(u8::is_ascii_whitespace) {
            i += 1;
        }
        if text.get(i) != Some(&b'<') {
            return None;
        }
        let (mut depth, mut paren) = (0u32, 0u32);
        while let Some(&c) = text.get(i) {
            match c {
                b'(' | b'[' | b'{' => paren += 1,
                b')' | b']' | b'}' if paren == 0 => return None,
                b')' | b']' | b'}' => paren -= 1,
                b'<' if paren == 0 => depth += 1,
                b'>' if paren == 0 => {
                    depth -= 1;
                    if depth == 0 {
                        let by = u32::try_from(i + 1).ok()?.checked_sub(off)?;
                        return Some(at.with_offset(by));
                    }
                }
                b'"' | b'\'' | b'/' | b';' => return None,
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// Whether each argument of the template argument list that starts at `at`
    /// is dependent for every compiler, by its tokens; `names` are the names
    /// recorded there. `None` when there is no list or the tokens do not show
    /// where it ends.
    ///
    /// A template parameter in an argument is not enough: with `int N`,
    /// `sizeof(N)` is 4 at the definition already. Any doubt says no.
    fn written_args_depend(&self, names: &[&WrittenRef], at: Loc) -> Option<Vec<bool>> {
        use kiln_lex::{Punct as P, TokKind};
        let (mut lexer, _) = self.lexer_at(at)?;
        let mut args = Vec::new();
        let mut arg: Vec<ArgToken> = Vec::new();
        let (mut angles, mut nested) = (0u32, 0u32);
        loop {
            let token = lexer.next();
            let punct = match token.kind {
                TokKind::Punct(p) => p,
                TokKind::Identifier(name) if angles > 0 => {
                    let known = names.iter().find(|r| r.range.lo == token.span.lo);
                    arg.push(self.arg_name(known.copied(), self.ast.symbols().as_str(name)));
                    continue;
                }
                TokKind::PpNumber | TokKind::CharLit(_) | TokKind::StringLit(_) if angles > 0 => {
                    arg.push(ArgToken::Other);
                    continue;
                }
                _ => return None,
            };
            match punct {
                P::Less if angles == 0 => angles = 1,
                _ if angles == 0 => return None,
                P::LParen | P::LSquare | P::LBrace => {
                    nested += 1;
                    arg.push(ArgToken::Open(punct == P::LSquare));
                }
                P::RParen | P::RSquare | P::RBrace => {
                    nested = nested.checked_sub(1)?;
                    arg.push(ArgToken::Close);
                }
                P::Semi | P::Hash | P::SpliceOpen => return None,
                _ if nested > 0 => arg.push(ArgToken::of(punct)),
                // Behind an operator `<` the tokens do not show where the
                // list ends.
                P::Less => {
                    if !matches!(
                        arg[..],
                        [.., ArgToken::Template | ArgToken::ParamTemplate]
                            | [.., ArgToken::TemplateWord, ArgToken::Name]
                    ) {
                        return None;
                    }
                    angles += 1;
                    arg.push(ArgToken::Other);
                }
                P::Greater | P::GreaterGreater => {
                    let by = if punct == P::Greater { 1 } else { 2 };
                    if angles <= by {
                        args.push(arg_is_dependent(&arg));
                        return Some(args);
                    }
                    angles -= by;
                    arg.push(ArgToken::Other);
                }
                P::Comma if angles == 1 => {
                    args.push(arg_is_dependent(&arg));
                    arg.clear();
                }
                _ => arg.push(ArgToken::of(punct)),
            }
        }
    }

    /// The token of an identifier `text` in a template argument: `known` is
    /// the name recorded there.
    fn arg_name(&self, known: Option<&WrittenRef>, text: &str) -> ArgToken {
        use DeclKind as K;
        let ast = &self.ast;
        if let Some(r) = known {
            let Some(d) = r.entity else { return ArgToken::Name };
            let ty = ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
            let of_dependent_type = ast.types.qflags(ty).contains(TypeFlags::DEPENDENT);
            return match ast.decls.get(d).kind() {
                K::TemplateTypeParm => ArgToken::Param(true),
                K::TemplateTemplateParm => ArgToken::ParamTemplate,
                K::NonTypeTemplateParm => ArgToken::Param(of_dependent_type),
                K::ParmVar if of_dependent_type => ArgToken::Param(true),
                K::ClassTemplate | K::TypeAliasTemplate | K::VarTemplate | K::Concept => {
                    ArgToken::Template
                }
                K::Var if ast.described_template(d).is_some() => ArgToken::Template,
                _ => ArgToken::Name,
            };
        }
        match text {
            "sizeof" | "alignof" | "decltype" => ArgToken::Unevaluated,
            "const" | "volatile" | "typename" => ArgToken::Qualifier,
            "template" => ArgToken::TemplateWord,
            "void" | "bool" | "char" | "wchar_t" | "char8_t" | "char16_t" | "char32_t"
            | "short" | "int" | "long" | "signed" | "unsigned" | "float" | "double" | "true"
            | "false" | "nullptr" | "static_cast" => ArgToken::Other,
            _ if text.starts_with("__is_") || text.starts_with("__has_") => ArgToken::Name,
            // A macro, also behind `.`, `->` or `::` (it can write a comma),
            // or an operator whose operand is not evaluated.
            _ => ArgToken::Unknown,
        }
    }

    /// Whether `written` arguments leave no parameter of template `d` to a
    /// default argument that can name a class of its own (any but another
    /// parameter of `d`, `class U = T`) nor a pack empty, and `d` has no
    /// parameter `auto V`: an argument `N` of type `int` is dependent, and
    /// `sizeof(V)` is not.
    fn fills_parameters(&self, d: DeclId, written: usize) -> bool {
        let ast = &self.ast;
        let Some(info) = ast.template_info(d) else { return false };
        let params: Vec<DeclId> =
            ast.lists.iter(ast.templates.param_list(info.params).params).collect();
        let deduced = |&p: &DeclId| {
            let d = ast.decls.get(p);
            d.kind() == DeclKind::NonTypeTemplateParm
                && d.ty().is_none_or(|t| {
                    ast.types.qflags(t).contains(TypeFlags::DEPENDENT)
                        || self.contains_undeduced_auto(t)
                        || matches!(
                            ast.types.view(ast.types.canonical(t).ty()),
                            TypeView::DeducedTemplateSpecialization { .. }
                        )
                })
        };
        if params.iter().any(deduced) {
            return false;
        }
        params.iter().skip(written).all(|&p| {
            let Some(own) = ast.template_parm(p) else { return false };
            // A pack has no default argument.
            self.template_default(p).is_some_and(|def| match def.view() {
                ArgView::Type(t) => matches!(
                    ast.types.view(ast.types.canonical(t).ty()),
                    TypeView::CanonTemplateTypeParm { depth, pack: false, .. }
                        if depth == u32::from(own.depth)
                ),
                _ => false,
            })
        })
    }

    /// Whether part `part` (of the parameter `index`) of function template
    /// `decl` stands behind the part that ended a deduction at `extra`, and
    /// is of a form every compiler leaves alone then. `failed` is the part
    /// of the signature that failed, when it is known. The rest of the part
    /// that failed is not told apart.
    fn is_rest_of_declaration(
        &self,
        decl: DeclId,
        (part, index): (RegionPart, u16),
        extra: DeductionExtra,
        failed: Option<(RegionPart, u16)>,
    ) -> bool {
        use LaterPart as L;
        // Explicit arguments are substituted into the signature before.
        if extra.explicit_count != 0 {
            return false;
        }
        let trailing = || {
            self.ast
                .template_info(decl)
                .and_then(|i| i.pattern)
                .and_then(|f| self.ast.decls.get(f).ty())
                .and_then(|t| self.sugared_proto(t))
                .is_none_or(|p| p.info().trailing_return())
        };
        let pack = || self.is_function_pack_param(decl, index);
        let form = match (extra.step, part) {
            (DeductionStep::Default, RegionPart::DefaultArg) if index > extra.index => L::Default,
            (DeductionStep::Default, RegionPart::NttpType) if index > extra.index => L::NttpType,
            (DeductionStep::Default, RegionPart::ParamType) if pack() => L::Pack,
            (DeductionStep::Default, RegionPart::ParamType) => L::Param,
            (DeductionStep::Default, RegionPart::ReturnType) if trailing() => L::TrailingReturn,
            (DeductionStep::Default, RegionPart::ReturnType) => L::LeadingReturn,
            (DeductionStep::Default, RegionPart::Constraint) => L::Constraint,
            (DeductionStep::Signature, _) => match (failed, part) {
                (Some(_), RegionPart::Constraint) => L::ConstraintAfterSignature,
                (Some((RegionPart::ReturnType, _)), RegionPart::ParamType) if !trailing() => {
                    if pack() { L::Pack } else { L::ParamAfterReturn }
                }
                (Some((RegionPart::ParamType, at)), RegionPart::ParamType) if index > at => {
                    if pack() { L::PackAfterParam } else { L::ParamAfterParam }
                }
                (Some((RegionPart::ParamType, _)), RegionPart::ReturnType) if trailing() => {
                    L::TrailingReturnAfterParam
                }
                _ => return false,
            },
            _ => return false,
        };
        form.every_compiler_stops()
    }

    /// Whether `failure` of `s`, followed down the keys it failed through, is
    /// of a kind at which every compiler stops: a missing nested type, the
    /// one of a disabled `enable_if` and one in a type that is no class
    /// included. An access failure, a deleted function or a narrowing
    /// argument is not: some compiler goes on into the text behind it. A
    /// failure whose origin is not in the table says no.
    fn fails_everywhere(&self, s: &KeyScope, failure: Option<SubstFail>) -> bool {
        let refs = &self.ast.written_refs;
        let missing_type = |f: SubstFail| match f.reason.diag() {
            Some(
                DiagId::sema_typename_nested_not_found
                | DiagId::sema_typename_nested_not_found_enable_if
                | DiagId::sema_typename_nested_not_found_requirement,
            ) => true,
            // `typename T::type` where `T` is no class; not `T::value`.
            Some(DiagId::sema_nested_name_spec_non_tag) => {
                f.entry.is_some_and(|w| refs.get(w).role == RefRole::Type)
            }
            _ => false,
        };
        self.failure_origin(s, failure).is_some_and(missing_type)
    }

    /// The origin of `failure` of `s`, followed down the keys it failed
    /// through; `None` when one of them is not in the table.
    fn failure_origin(&self, s: &KeyScope, failure: Option<SubstFail>) -> Option<SubstFail> {
        let refs = &self.ast.written_refs;
        let f = failure?;
        if f.child == SubstFail::NO_CHILD {
            return Some(f);
        }
        let mut next =
            s.delegations.get(usize::from(f.child)).and_then(|&d| refs.subst_delegation_key(d));
        for _ in 0..64 {
            let id = next?;
            let f = refs.subst_fail(id)?;
            if f.child == SubstFail::NO_CHILD {
                return Some(f);
            }
            next = refs.subst_fail_child_key(id);
        }
        None
    }

    /// [`Sema::expr_range`] of `e`, up to the end of its last operand: the
    /// `)` of `sizeof (x)` is not stored, and the range of the expression, or
    /// of one that ends with it, would stop at `sizeof`.
    fn whole_range(&self, e: ExprId) -> Span {
        let mut r = self.expr_range(e);
        let mut last = e;
        while self.ast.exprs.end_loc(last).is_none()
            && let Some(&kid) = self.ast.exprs.children(last, &self.ast.lists).last()
        {
            last = kid;
            let hi = self.expr_range(kid).hi;
            if r.hi.is_file() && hi.is_file() {
                r.hi = r.hi.max(hi);
            }
        }
        r
    }

    /// The operator tokens whose lookup cannot take place without the
    /// operand that failed: those of every expression with the failure of
    /// `s` inside one of its operands, at any depth. A closed list of
    /// expressions: a failure inside a lambda, a statement expression or a
    /// requires-expression does not end what is around it. Empty when there
    /// is no single place for the failure ([`Self::only_site_of`], which can
    /// name the wrong one). (The name of a call
    /// around the failure is not among them: it was looked up at the
    /// definition, and the account counts it.)
    fn operators_around_failure(&self, s: &KeyScope, failure: Option<SubstFail>) -> FxHashSet<Loc> {
        let mut out = FxHashSet::default();
        let refs = &self.ast.written_refs;
        let at = failure.and_then(|f| match f.entry {
            Some(w) => Some(refs.get(w).range.lo),
            None => s.delegations.get(usize::from(f.child)).and_then(|d| self.only_site_of(s, *d)),
        });
        let Some(at) = at.filter(|at| at.is_file()) else { return out };
        let region = self
            .written_key_pattern_region(s.region_decl, s.kind)
            .unwrap_or_else(|| WrittenRefs::subst_written_decl(&self.ast, s.region_decl));
        let mut roots = self.pattern_exprs(region);
        roots.extend(s.events.iter().filter_map(|&ev| match ev {
            ScopeEvent::Skipped(e, ..) => Some(e),
            _ => None,
        }));
        let (exprs, lists) = (&self.ast.exprs, &self.ast.lists);
        let holds = |e: ExprId| {
            let r = self.whole_range(e);
            r.lo <= at && at < r.hi.max(r.lo.with_offset(1))
        };
        let mut seen: FxHashSet<ExprId> = FxHashSet::default();
        // An expression around the failure, with the operators outside it. A
        // root can be part of another: the outer one comes first.
        roots.retain(|&e| holds(e));
        roots.sort_by_key(|&e| {
            let r = self.whole_range(e);
            (r.lo, std::cmp::Reverse(r.hi))
        });
        let mut work: Vec<(ExprId, Vec<Loc>)> =
            roots.into_iter().rev().map(|e| (e, Vec::new())).collect();
        while let Some((e, mut around)) = work.pop() {
            if !seen.insert(e) {
                continue;
            }
            let n = exprs.get(e);
            let mut inner: Vec<ExprId> = exprs.children(e, lists);
            self.ast.expr_written_exprs(e, &mut inner);
            inner.retain(|&k| holds(k));
            if inner.is_empty() {
                out.extend(around);
                continue;
            }
            match n.kind() {
                ExprKind::BinaryOperator
                | ExprKind::CompoundAssignOperator
                | ExprKind::UnaryOperator
                | ExprKind::CXXOperatorCallExpr => around.push(n.loc()),
                ExprKind::CallExpr
                | ExprKind::ParenExpr
                | ExprKind::ConditionalOperator
                | ExprKind::BinaryConditionalOperator
                | ExprKind::ArraySubscriptExpr
                | ExprKind::CXXMemberCallExpr
                | ExprKind::MemberExpr
                | ExprKind::CXXDependentScopeMemberExpr
                | ExprKind::UnresolvedMemberExpr
                | ExprKind::DependentScopeDeclRefExpr
                | ExprKind::UnresolvedLookupExpr
                | ExprKind::DeclRefExpr
                | ExprKind::ParenListExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::CStyleCastExpr
                | ExprKind::CXXFunctionalCastExpr
                | ExprKind::CXXStaticCastExpr
                | ExprKind::CXXConstCastExpr
                | ExprKind::CXXReinterpretCastExpr
                | ExprKind::CXXDynamicCastExpr
                | ExprKind::CXXUnresolvedConstructExpr
                | ExprKind::CXXConstructExpr
                | ExprKind::CXXTemporaryObjectExpr
                | ExprKind::CXXScalarValueInitExpr
                | ExprKind::InitListExpr
                | ExprKind::CXXNewExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::TypeTraitExpr
                | ExprKind::ConceptSpecializationExpr => {}
                _ => around.clear(),
            }
            work.extend(inner.into_iter().map(|k| (k, around.clone())));
        }
        out
    }

    /// Where the template of child key `d` is named in the region of `s`,
    /// when it is named there once. The failed use can be another one, through
    /// a template template parameter (spec/ast.md §18.14.15, "Known false certificates").
    fn only_site_of(&self, s: &KeyScope, d: SubstDelegation) -> Option<Loc> {
        let refs = &self.ast.written_refs;
        let of = |t: DeclId| self.ast.first(WrittenRefs::subst_written_decl(&self.ast, t));
        let want = of(d.template);
        let mut sites = self
            .region_names(s, |_, _| true)
            .map(|(w, _, _)| refs.get(w))
            .filter(|r| r.entity.is_some_and(|e| of(e) == want))
            .map(|r| r.range.lo);
        let first = sites.next()?;
        sites.all(|x| x == first).then_some(first)
    }

    /// Whether parameter `index` of function template `decl` is a pack.
    fn is_function_pack_param(&self, decl: DeclId, index: u16) -> bool {
        self.ast
            .template_info(decl)
            .and_then(|i| i.pattern)
            .and_then(|f| self.ast.decls.function(f))
            .and_then(|f| self.ast.lists.iter::<DeclId>(f.params).nth(usize::from(index)))
            .is_none_or(|p| self.ast.decls.param(p).is_none_or(|d| d.flags & ParamData::PACK != 0))
    }

    /// Whether a deduction that ended at `extra`, after `explicit` given
    /// arguments, had not finished part `part` (of the parameter
    /// `part_index`).
    fn deduction_part_open(
        &self,
        part: RegionPart,
        part_index: u16,
        extra: DeductionExtra,
        explicit: u16,
        constraint_failed: bool,
    ) -> bool {
        use DeductionStep as S;
        let step = extra.step;
        let next_param = match step {
            S::Explicit | S::Default => Some(extra.index),
            S::Deduce => Some(explicit),
            S::Signature | S::Post => None,
        };
        match part {
            RegionPart::NttpType | RegionPart::TtpParams | RegionPart::DefaultArg => {
                next_param.is_some_and(|n| part_index >= n)
            }
            RegionPart::ParamType | RegionPart::ReturnType => step != S::Post,
            RegionPart::Constraint => {
                !constraint_failed
                    && match step {
                        S::Explicit | S::Deduce | S::Default => true,
                        // Clang 22 checks the constraints before it
                        // substitutes the signature.
                        S::Signature => self.clang_compat < 22,
                        S::Post => false,
                    }
            }
            RegionPart::Explicit => true,
            // Not substituted by deduction ([temp.deduct.general]/7).
            _ => false,
        }
    }
}

/// A part of a function template's declaration written behind the part that
/// failed, by what failed and what is left: the forms a claim about other
/// compilers is made for (spec/ast.md §18.14.15).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LaterPart {
    /// After a failed template parameter: a later one's default argument.
    Default,
    /// After a failed template parameter: a later one's non-type type.
    NttpType,
    /// After a failed template parameter: a function parameter's type.
    Param,
    /// After a failed template parameter: the leading return type.
    LeadingReturn,
    /// After a failed template parameter: the trailing return type.
    TrailingReturn,
    /// After a failed template parameter: the constraints.
    Constraint,
    /// After a failed leading return type: a function parameter's type.
    ParamAfterReturn,
    /// After a failed function parameter: a later one's type.
    ParamAfterParam,
    /// After a failed function parameter: the trailing return type.
    TrailingReturnAfterParam,
    /// After a failed part of the signature: the constraints.
    ConstraintAfterSignature,
    /// After a failed function parameter: a function parameter pack's type.
    PackAfterParam,
    /// After another failure: a function parameter pack's type.
    Pack,
}

impl LaterPart {
    /// Whether g++ 13, 14 and 16.1 and clang 19 and 22 all leave the part
    /// alone after a failure of a kind [`fails_everywhere`] names, shown by
    /// a program each.
    const fn every_compiler_stops(self) -> bool {
        match self {
            LaterPart::Default
            | LaterPart::NttpType
            | LaterPart::Param
            | LaterPart::LeadingReturn
            | LaterPart::ParamAfterReturn
            | LaterPart::ParamAfterParam
            | LaterPart::TrailingReturn
            | LaterPart::TrailingReturnAfterParam
            | LaterPart::PackAfterParam => true,
            LaterPart::Constraint | LaterPart::ConstraintAfterSignature | LaterPart::Pack => false,
        }
    }
}

/// The part of the signature that failed in deduction `s`.
fn failed_part(s: &KeyScope) -> Option<(RegionPart, u16)> {
    s.events.iter().rev().find_map(|&e| match e {
        ScopeEvent::FailedPart(part, index) => Some((part, index)),
        _ => None,
    })
}

/// Whether `diag` says that overload resolution chose no usable function
/// for a call: its arguments were substituted by then.
fn is_failed_call(diag: DiagId) -> bool {
    matches!(
        diag,
        DiagId::sema_ovl_no_viable_function_in_call
            | DiagId::sema_ovl_no_viable_member_function_in_call
            | DiagId::sema_ovl_ambiguous_call
            | DiagId::sema_ovl_ambiguous_member_call
            | DiagId::sema_call_deleted_function
            | DiagId::sema_use_deleted_function
            | DiagId::sema_ovl_deleted_member_call
    )
}

/// Whether a failure with `diag` ends the expression or the pack expansion
/// it stands in for every supported compiler, a deleted function apart (clang
/// goes on behind one). A closed list, each kind shown by a program for each
/// compiler (spec/ast.md §18.14.15): a type, a name or an operator that is
/// not there and a call that no function, or no single one, takes. Not on it:
/// a name that is not accessible, a narrowing conversion, an array of size
/// zero.
fn ends_a_pack(diag: DiagId) -> bool {
    matches!(
        diag,
        DiagId::sema_typename_nested_not_found
            | DiagId::sema_typename_nested_not_found_enable_if
            | DiagId::sema_typename_nested_not_found_requirement
            | DiagId::sema_nested_name_spec_non_tag
            | DiagId::sema_no_member
            | DiagId::sema_undeclared_var_use
            | DiagId::sema_ovl_no_viable_function_in_call
            | DiagId::sema_ovl_ambiguous_call
            | DiagId::sema_ovl_ambiguous_member_call
            | DiagId::sema_call_too_few_args
            | DiagId::sema_indirection_requires_pointer
            | DiagId::sema_invalid_operands
            | DiagId::sema_no_subscript_operator
            | DiagId::sema_no_call_operator
    )
}

/// Whether `diag` says that a call chose a deleted function.
fn is_deleted_call(diag: DiagId) -> bool {
    matches!(
        diag,
        DiagId::sema_call_deleted_function
            | DiagId::sema_use_deleted_function
            | DiagId::sema_ovl_deleted_member_call
    )
}

/// Whether `r` binds its entry for concrete arguments.
fn is_bound_row(r: &kiln_ast::written_refs::SubstRef) -> bool {
    use kiln_ast::written_refs::{SUBST_DEPENDENT, SUBST_EXPANDED};
    r.flags & (SUBST_EXPANDED | SUBST_DEPENDENT) == 0 && is_qualifying_subst_row(r)
}

/// The substitutions a certificate leaves out: those made by the completion
/// of a class, for the condition of a `static_assert` of it or for the type
/// of a member alias (spec/ast.md §18.14.11).
impl Sema<'_, '_> {
    /// Marks that the type of a member alias (template) of a class being
    /// completed is substituted; ended with [`Self::end_member_alias`].
    pub(crate) fn begin_member_alias(&mut self) -> bool {
        let active = self.records_written_refs() && self.ast.written_refs.subst_keys_on();
        if active {
            self.key_scopes.member_aliases.push(self.inst.stack.len() as u32);
        }
        active
    }

    /// Ends what [`Self::begin_member_alias`] began.
    pub(crate) fn end_member_alias(&mut self, active: bool) {
        if active {
            let _ = self.key_scopes.member_aliases.pop();
        }
    }

    /// The innermost open key scope and why a substitution made now is
    /// exempt from its certificate. `None` when it is not exempt: no class
    /// member of either kind began since that scope opened.
    fn exempt_place(&self) -> Option<(usize, ExemptReason)> {
        let ks = &self.key_scopes;
        if ks.no_value_extents.is_empty() && ks.member_aliases.is_empty() {
            return None;
        }
        let (frame, scope) =
            self.inst.stack.frames.iter().enumerate().rev().find_map(|(i, f)| {
                let scope = f.key_scope.checked_sub(1)? as usize;
                (scope < ks.scopes.len()).then_some((i as u32, scope))
            })?;
        let assert = ks.no_value_extents.iter().any(|&len| {
            len.checked_sub(1)
                .and_then(|i| ks.extents.get(i as usize))
                .is_some_and(|e| e.depth > frame)
        });
        if assert {
            return Some((scope, ExemptReason::StaticAssert));
        }
        let alias = ks.member_aliases.iter().any(|&depth| depth > frame);
        alias.then_some((scope, ExemptReason::UnreadMember))
    }

    /// The substitution `target` was committed or used: it is noted when it
    /// happens at an exempt place. Around a scope that began at one, it is
    /// kept in case that scope closes without a key ([`Self::pass_exempt`]).
    pub(super) fn note_exempt_reach(&mut self, target: SubstDelegation) {
        let ks = &self.key_scopes;
        if ks.no_value_extents.is_empty() && ks.member_aliases.is_empty() {
            return;
        }
        if let Some((scope, reason)) = self.exempt_place() {
            self.key_scopes.scopes[scope].add_exempt(ExemptReach { target, reason });
        } else if let Some(s) = self.key_scopes.scopes.last_mut()
            && !s.keyless.contains(&target)
        {
            s.keyless.push(target);
        }
    }

    /// Scope `s` closed without a key: what it noted belongs to the scope
    /// around it, and at an exempt place everything `s` relied on does,
    /// itself or through further scopes without a key.
    pub(super) fn pass_exempt(&mut self, s: &KeyScope) {
        if s.exempt.is_empty()
            && self.key_scopes.no_value_extents.is_empty()
            && self.key_scopes.member_aliases.is_empty()
        {
            return;
        }
        let place = self.exempt_place();
        for &target in s.delegations.iter().chain(&s.keyless) {
            if let Some((scope, reason)) = place {
                self.key_scopes.scopes[scope].add_exempt(ExemptReach { target, reason });
            } else if let Some(around) = self.key_scopes.scopes.last_mut()
                && !around.keyless.contains(&target)
            {
                around.keyless.push(target);
            }
        }
        if let Some(around) = self.key_scopes.scopes.last_mut() {
            for &reach in &s.exempt {
                around.add_exempt(reach);
            }
        }
    }
}

impl KeyScope {
    fn add_exempt(&mut self, reach: ExemptReach) {
        if !self.exempt.contains(&reach) {
            self.exempt.push(reach);
        }
    }
}
