//! WP-5518: aggregate stringized-literal holder enumeration, exactness, and
//! whole-literal verdict over a translation unit.
use std::collections::{HashMap, HashSet};

use kiln_ast::decl::{TlsKind, VarStorage};
use kiln_ast::expr::{ExprKind as E, OffsetofComponent, OffsetofStep};
use kiln_ast::ids::{AttrId, DeclId, ExprId, ListId, StmtId};
use kiln_ast::stmt::StmtKind as S;
use kiln_ast::templates::{PatternMemInitArgs, Requirement};
use kiln_ast::{Ast, RawId};
use kiln_source::Loc;

use super::{
    RequalSession, StringizedKind, classify_holder, ensure_holder_index, evaluate_holder_use,
    is_function_holder_kind,
};

/// One direct function-like definition holding a string literal and its
/// own-use [`StringizedKind`] judgement (WP-5518).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StringizedHolder {
    /// The defining redeclaration of the function-like entity (ordinary
    /// function, template pattern, specialization, member function, or lambda
    /// call operator).
    pub holder: DeclId,
    /// Own-use judgement for the literal directly in `holder`'s body (never
    /// folded through a lexically nested lambda).
    pub kind: StringizedKind,
}

/// Why [`StringizedHolders::exact`] is `false` (WP-5518).
///
/// When multiple causes apply to one literal, the first in this documented
/// priority order is reported:
/// 1. [`Self::InvalidOrNonStringLiteral`]
/// 2. [`Self::ImportedUnit`]
/// 3. [`Self::DuplicateDeliveredLoc`]
/// 4. [`Self::DisallowedHolder`]
/// 5. [`Self::NonBodyOccurrence`]
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HoldersInexactReason {
    /// Out-of-range `ExprId`, unreachable/orphan expression, non-`StringLiteral`
    /// expression, plain non-macro string literal (all tokens file-spelled), or
    /// unmatched delivered location (for [`stringized_literal_holders_at`]).
    InvalidOrNonStringLiteral,
    /// The literal or any declaration holding it belongs to an imported unit
    /// (named module or header unit) whose BMI image may omit non-inline
    /// bodies: either owned by an imported unit or a function-template
    /// specialization whose primary template is owned by an imported unit
    /// (members of explicit class specializations, member-template
    /// specializations created in the importing unit, and partial
    /// specializations defined in the importing unit are judged by their own
    /// owning unit).
    ImportedUnit,
    /// More than one reachable `StringLiteral` expression carries the same
    /// delivered macro token location as the queried literal.
    DuplicateDeliveredLoc,
    /// The literal occurs directly inside a function-like definition refused by
    /// `classify_holder` (`constexpr`/`consteval`/immediate, `INVALID`, local
    /// class member, lambda in a `requires`-expression, lambda with a
    /// disallowed owner, or a lambda in an expression form or statement
    /// position not walked for child-lambda discovery).
    DisallowedHolder,
    /// The literal occurs outside any function-like definition's direct body
    /// (variable or static-member initializer, range-for range initializer
    /// belonging to the implicit `__range` variable, default argument, default
    /// member initializer, constructor mem-initializer,
    /// `noexcept`/`explicit`/`requires` clause, template argument,
    /// `static_assert`, attribute, annotation, array bound, or other non-body
    /// AST root).
    NonBodyOccurrence,
}

/// Aggregate stringized-literal answer over all direct holders in a unit
/// (WP-5518, WP-5527).
///
/// # Proof statement
///
/// When `exact == true` and `verdict == StringizedKind::Decays`:
/// - **Ordinary (non-template) function** (single holder `[fn: Decays]`): proves
///   that `literal` is a reachable, macro-delivered ordinary `StringLiteral`
///   with a unique delivered token location in this unit, not from an imported
///   unit, with no disallowed holder and no non-body occurrence, and that every
///   path from `fn`'s direct body to `literal` is covered by a single proven
///   decaying runtime argument use under one of:
///   - *D1 / D3 / R2 / R3 (non-overloaded callees)*: a non-`constexpr`,
///     non-format-position, non-overloaded callee — specifically a sole free
///     function of that name in the unit taking `const char*` / `const void*`
///     or a variadic `...` position (D1, requiring plain arguments when
///     unqualified), a sole user-declared constructor on a direct temporary
///     taking `const char*` with no friend declaration naming the class's
///     constructor (D3), or a sole canonical `operator()` across a complete
///     non-dependent non-lambda class hierarchy with no surrogate conversion
///     functions or conversion templates and no friend declaration naming
///     `operator()` on the class or any base (R2 non-template taking
///     `const char*`, or R3 unconstrained member template taking a fixed
///     non-dependent `const char*` parameter with no explicit template
///     arguments). Because no competing overload or literal-deduced template
///     parameter exists, changing `literal`'s array length cannot alter overload
///     resolution, deduction, a type, a `sizeof`/array-reference binding, or
///     constant-expression evaluation anywhere in this translation unit.
///   - *D2 (standard narrow stream inserter, overloaded `operator<<`)*: an infix
///     `<<` on a `std::basic_ostream<char, std::char_traits<char>>` lvalue (with
///     at most one `DerivedToBase` implicit cast) whose right operand decays
///     directly (`ArrayToPointerDecay` on `StringLiteral`) to `const char*` for
///     a non-`constexpr` specialization of a system-header `::std::operator<<`
///     function template that is not an explicit specialization
///     (`SpecKind != ExplicitSpecialization`, allowing implicit instantiations
///     and explicit instantiation declarations), taking
///     `basic_ostream<char, char_traits<char>>&` and `const char*`, AND every
///     `operator<<` declaration and every function-targeting `Friend`
///     declaration naming `operator<<` anywhere in the translation unit resides
///     under top-level `::std` in a system header at both expansion and spelling
///     locations (excluding all user-defined `operator<<` overloads, templates,
///     hidden friends, and non-`std` or user-macro-spelled friend declarations).
///     A friend is trusted like the standard library, whatever attributes it
///     carries, when its class is enclosed at any depth by top-level namespace
///     `std` (a member of `std` or of an inline or nested namespace of it, a
///     nested class, a local class of a function there, or a specialization,
///     also when defined from outside `namespace std { }`) and its befriended
///     name lies in a system header at both its expansion and its spelling
///     location.
///     Although `[ostream.rvalue]` (`operator<<(Ostream&&, const T&)`) passes
///     the all-in-`::std` screen and deduces `T = char[N]`, D2 checks that the
///     stream operand is an lvalue (`ValueCategory::LValue`), for which
///     `Ostream` deduces to an lvalue reference and fails its rvalue-stream
///     constraint regardless of `N`, so `[ostream.rvalue]` is never viable for
///     an lvalue stream whatever the literal's bound is, while
///     `[ostream.inserters.character]` inserters take `const char*`. Therefore
///     changing `literal`'s array length cannot alter overload resolution,
///     template deduction, a type, a `sizeof`/array-reference binding, or
///     constant-expression evaluation anywhere in this translation unit.
///   - *WP-5543 (uniform static member overload set)*: a qualified call with no
///     explicit template arguments to a non-`constexpr` static member function
///     or static member function template of a non-template class whose uniform
///     overload set takes exact non-dependent `const char*` at that position
///     with no explicit specialization of any member template of that name, no
///     disallowed or parameter attributes across the set, and no function friend
///     declaration anywhere in the unit naming that class's member (whole name,
///     selected or not; or with a dependent/unresolvable class qualifier).
///     Changing `literal`'s array length cannot alter overload resolution,
///     template deduction, a type, a `sizeof`/array-reference binding, or
///     constant-expression evaluation anywhere in this translation unit.
/// - **Templates**: `verdict == Decays` with `exact == true` occurs only when
///   `holders` is non-empty and every listed holder (including any pattern)
///   answers `Decays` (never when any holder is `Deferred`). When
///   `exact == true` and `verdict == Deferred`, `holders` is non-empty and every
///   listed holder answers `Decays` or `Deferred` with at least one `Deferred`
///   (for example, a template pattern or an uncalled generic lambda inside an
///   instantiated template — even when no holder decays in this unit), and no
///   holder observes the array bound or answers `Unknown`; unseen instantiations
///   in other translation units and uncalled generic-lambda specializations are
///   not checked.
/// - **What this does NOT prove**: (1) runtime inspection of the literal's
///   characters/content through the decayed `const char*` pointer; (2) other
///   macro landings of the same source edit (e.g. a macro expanding `#x` twice
///   produces two distinct `StringLiteral` nodes, where one may answer
///   `exact == true, Decays` while the second binds `const char (&)[N]`, or
///   another landing uses `x` outside `literal`) — use
///   [`crate::stringized_argument_certificate`] (or check all `fates_of_made`)
///   to certify an edit across every landing; (3) uses in other translation
///   units; (4) units parsed with errors — the certificate is defined only for
///   translation units parsed without errors (in an errored unit a friend
///   declaration or overload candidate may be missing from the AST).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StringizedHolders {
    /// Direct function-like definitions accepted by `classify_holder` whose own
    /// body holds the literal, each with its own-use [`StringizedKind`], in
    /// `DeclId` order (the order in which kiln created the declarations):
    /// deterministic for a unit and its options; a specialization created by a
    /// use before the pattern's definition precedes the pattern; a caller must
    /// not read meaning into the position. When [`Self::exact`] is `false`,
    /// this list is a lower bound (classified holders that are present are
    /// still listed).
    pub holders: Vec<StringizedHolder>,
    /// `true` only when [`Self::holders`] covers every place in this
    /// translation unit where the literal is evaluated or observed.
    pub exact: bool,
    /// Named cause when [`Self::exact`] is `false`; `None` when `true`.
    pub inexact_reason: Option<HoldersInexactReason>,
    /// Whole-literal verdict derived from [`Self::holders`] and [`Self::exact`]:
    /// - [`StringizedKind::LengthObserved`] if any listed holder answers it;
    /// - else [`StringizedKind::Unknown`] if `!exact`, `holders` is empty, or
    ///   any holder answers [`StringizedKind::Unknown`];
    /// - else [`StringizedKind::Deferred`] if at least one holder answers
    ///   [`StringizedKind::Deferred`] and the rest answer
    ///   [`StringizedKind::Decays`];
    /// - else [`StringizedKind::Decays`].
    pub verdict: StringizedKind,
}

impl StringizedHolders {
    fn invalid() -> Self {
        Self {
            holders: Vec::new(),
            exact: false,
            inexact_reason: Some(HoldersInexactReason::InvalidOrNonStringLiteral),
            verdict: StringizedKind::Unknown,
        }
    }

    fn from_parts(
        holders: Vec<StringizedHolder>,
        inexact_reason: Option<HoldersInexactReason>,
    ) -> Self {
        let exact = inexact_reason.is_none();
        let verdict = compute_verdict(&holders, exact);
        Self { holders, exact, inexact_reason, verdict }
    }
}

fn compute_verdict(holders: &[StringizedHolder], exact: bool) -> StringizedKind {
    if holders.iter().any(|h| h.kind == StringizedKind::LengthObserved) {
        return StringizedKind::LengthObserved;
    }
    if !exact || holders.is_empty() || holders.iter().any(|h| h.kind == StringizedKind::Unknown) {
        return StringizedKind::Unknown;
    }
    if holders.iter().any(|h| h.kind == StringizedKind::Deferred) {
        StringizedKind::Deferred
    } else {
        StringizedKind::Decays
    }
}

/// Enumerate every direct function-like holder of `literal` in this unit,
/// determine whether the list is exact, and compute the aggregate
/// [`StringizedKind`] verdict (WP-5518).
///
/// Built lazily once per [`RequalSession`] on first call; sessions that never
/// call this query or [`stringized_literal_holders_at`] pay nothing.
pub fn stringized_literal_holders(
    session: &RequalSession<'_, '_>,
    literal: ExprId,
) -> StringizedHolders {
    let ast = session.ast;
    if u32::try_from(ast.exprs.len()).is_ok_and(|n| literal.index() > n) {
        return StringizedHolders::invalid();
    }
    if ast.exprs.get(literal).kind() != E::StringLiteral {
        return StringizedHolders::invalid();
    }
    let index = session.landing.holders.get_or_init(|| Box::new(LiteralHoldersIndex::new(session)));
    let Some(entry) = index.by_literal.get(&literal) else {
        return StringizedHolders::invalid();
    };
    entry.to_result()
}

/// By-location twin of [`stringized_literal_holders`]: looks up the reachable
/// macro-delivered `StringLiteral` carrying token location `at` in the same
/// lazy index (WP-5518).
pub fn stringized_literal_holders_at(
    session: &RequalSession<'_, '_>,
    at: Loc,
) -> StringizedHolders {
    if at.is_file() || !at.is_valid() {
        return StringizedHolders::invalid();
    }
    let index = session.landing.holders.get_or_init(|| Box::new(LiteralHoldersIndex::new(session)));
    let Some(lits) = index.by_loc.get(&at) else {
        return StringizedHolders::invalid();
    };
    match lits.as_slice() {
        [] => StringizedHolders::invalid(),
        [only] => index
            .by_literal
            .get(only)
            .map_or_else(StringizedHolders::invalid, LiteralEntry::to_result),
        many => {
            // Multiple reachable `StringLiteral` nodes share delivered `Loc`
            // `at`: union classified holders in `DeclId` creation order so
            // `LengthObserved` still wins if any holder observes the bound.
            let mut merged: HashMap<DeclId, StringizedKind> = HashMap::new();
            let mut imported = false;
            for lit in many {
                if let Some(e) = index.by_literal.get(lit) {
                    imported |= e.inexact_bits & INEXACT_IMPORTED != 0;
                    for h in &e.holders {
                        merged
                            .entry(h.holder)
                            .and_modify(|prev| {
                                *prev = merge_holder_kind(*prev, h.kind);
                            })
                            .or_insert(h.kind);
                    }
                }
            }
            let mut holders: Vec<StringizedHolder> = merged
                .into_iter()
                .map(|(holder, kind)| StringizedHolder { holder, kind })
                .collect();
            holders.sort_by_key(|h| h.holder.index());
            let reason = if imported {
                HoldersInexactReason::ImportedUnit
            } else {
                HoldersInexactReason::DuplicateDeliveredLoc
            };
            StringizedHolders::from_parts(holders, Some(reason))
        }
    }
}

fn merge_holder_kind(a: StringizedKind, b: StringizedKind) -> StringizedKind {
    if a == StringizedKind::LengthObserved || b == StringizedKind::LengthObserved {
        StringizedKind::LengthObserved
    } else if a == b {
        a
    } else {
        StringizedKind::Unknown
    }
}

const INEXACT_IMPORTED: u8 = 1 << 0;
const INEXACT_DUP_LOC: u8 = 1 << 1;
const INEXACT_DISALLOWED: u8 = 1 << 2;
const INEXACT_NON_BODY: u8 = 1 << 3;

#[derive(Default)]
struct LiteralEntry {
    holders: Vec<StringizedHolder>,
    inexact_bits: u8,
}

impl LiteralEntry {
    fn inexact_reason(&self) -> Option<HoldersInexactReason> {
        if self.inexact_bits & INEXACT_IMPORTED != 0 {
            Some(HoldersInexactReason::ImportedUnit)
        } else if self.inexact_bits & INEXACT_DUP_LOC != 0 {
            Some(HoldersInexactReason::DuplicateDeliveredLoc)
        } else if self.inexact_bits & INEXACT_DISALLOWED != 0 {
            Some(HoldersInexactReason::DisallowedHolder)
        } else if self.inexact_bits & INEXACT_NON_BODY != 0 {
            Some(HoldersInexactReason::NonBodyOccurrence)
        } else {
            None
        }
    }

    fn to_result(&self) -> StringizedHolders {
        StringizedHolders::from_parts(self.holders.clone(), self.inexact_reason())
    }
}

pub(in crate::requal::landing) struct LiteralHoldersIndex {
    by_literal: HashMap<ExprId, LiteralEntry>,
    by_loc: HashMap<Loc, Vec<ExprId>>,
}

impl LiteralHoldersIndex {
    #[allow(
        clippy::too_many_lines,
        reason = "two-phase AST attribution over bodies and non-body roots"
    )]
    fn new(session: &RequalSession<'_, '_>) -> Self {
        let ast = session.ast;
        let reachable = ast.reachable_exprs();

        // Collect all reachable macro-delivered `StringLiteral` nodes and detect
        // any delivered token location carried by more than one reachable literal.
        let mut by_literal: HashMap<ExprId, LiteralEntry> = HashMap::new();
        let mut by_loc: HashMap<Loc, Vec<ExprId>> = HashMap::new();
        for (idx, &is_reach) in reachable.iter().enumerate().take(ast.exprs.len() + 1).skip(1) {
            if !is_reach {
                continue;
            }
            let Ok(raw) = u32::try_from(idx) else { break };
            let lit = ExprId::new(raw);
            if ast.exprs.get(lit).kind() != E::StringLiteral {
                continue;
            }
            let mut has_macro_loc = false;
            for loc in ast.string_token_locs(lit).filter(|l| !l.is_file() && l.is_valid()) {
                has_macro_loc = true;
                let slot = by_loc.entry(loc).or_default();
                if !slot.contains(&lit) {
                    slot.push(lit);
                }
            }
            if has_macro_loc {
                by_literal.insert(lit, LiteralEntry::default());
            }
        }
        if by_literal.is_empty() {
            return Self { by_literal, by_loc };
        }
        for lits in by_loc.values() {
            if lits.len() > 1 {
                for lit in lits {
                    if let Some(entry) = by_literal.get_mut(lit) {
                        entry.inexact_bits |= INEXACT_DUP_LOC;
                    }
                }
            }
        }

        // Phase 1: walk every function-like definition in `DeclId` creation
        // order and attribute direct body occurrences to that definition (never
        // folding nested lambdas into their enclosing function).
        let mut body_owned_local_vars: HashSet<DeclId> = HashSet::new();
        let mut body_non_body_roots: Vec<(bool, ExprId)> = Vec::new();
        let mut body_lits: HashSet<ExprId> = HashSet::new();
        for d in ast.decls.ids() {
            if !is_function_holder_kind(ast.decls.get(d).kind()) {
                continue;
            }
            // Member templates of class template specializations are redeclared without a body; skip bodyless declarations.
            let Some(body) = ast.decls.function(d).and_then(|f| f.body) else {
                continue;
            };
            let d_imported = is_decl_from_imported_unit(ast, d);
            body_lits.clear();
            collect_direct_body_lits(
                ast,
                body,
                &by_literal,
                &mut body_owned_local_vars,
                &mut body_lits,
                &mut body_non_body_roots,
                d_imported,
            );
            if body_lits.is_empty() {
                continue;
            }
            if d_imported {
                for &lit in &body_lits {
                    if let Some(entry) = by_literal.get_mut(&lit) {
                        entry.inexact_bits |= INEXACT_IMPORTED;
                    }
                }
            }
            if let Some(mode) = classify_holder(session, d) {
                let _ = ensure_holder_index(session, d);
                let map = session.landing.per_holder.borrow();
                let idx = &map[&d];
                for &lit in &body_lits {
                    let kind = evaluate_holder_use(session, mode, idx.own_uses.get(&lit).copied());
                    if let Some(entry) = by_literal.get_mut(&lit) {
                        entry.holders.push(StringizedHolder { holder: d, kind });
                    }
                }
            } else {
                for &lit in &body_lits {
                    if let Some(entry) = by_literal.get_mut(&lit) {
                        entry.inexact_bits |= INEXACT_DISALLOWED;
                    }
                }
            }
        }

        // Phase 2: walk every non-body AST root (variables outside direct
        // function bodies, static/constexpr local variables, default arguments,
        // default member initializers, constructor mem-initializers, constraints,
        // requires/noexcept/explicit/template arguments, static_asserts,
        // attributes, annotations, types, and non-body subtrees collected from
        // bodies in Phase 1).
        collect_non_body_lits(ast, &body_owned_local_vars, &body_non_body_roots, &mut by_literal);

        // Fail-closed safety net: every entry in `by_literal` is reachable via
        // `ast.reachable_exprs()`; if neither Phase 1 nor Phase 2 attributed it,
        // treat it as a non-body occurrence rather than falsely claiming exact.
        for entry in by_literal.values_mut() {
            if entry.holders.is_empty()
                && entry.inexact_bits & (INEXACT_DISALLOWED | INEXACT_NON_BODY) == 0
            {
                entry.inexact_bits |= INEXACT_NON_BODY;
            }
        }

        Self { by_literal, by_loc }
    }
}

fn is_decl_from_imported_unit(ast: &Ast, d: DeclId) -> bool {
    if ast.modules.owner(d).unit != 0 {
        return true;
    }
    if let Some((_, spec)) = ast.spec_info(d)
        && ast.modules.owner(spec.template).unit != 0
    {
        return true;
    }
    false
}

fn is_body_owned_local_var(ast: &Ast, d: DeclId) -> bool {
    let Some(v) = ast.decls.var(d) else {
        return false;
    };
    !v.spec.is_constexpr()
        && !v.spec.is_constinit()
        && matches!(v.spec.storage(), VarStorage::None | VarStorage::Register)
        && v.spec.tls() == TlsKind::None
}

/// Collects every reachable macro-delivered `StringLiteral` occurring directly
/// inside `body`. Never enters nested `LambdaExpr` bodies, `CXXDefaultArgExpr`
/// defaults, or `CXXDefaultInitExpr` defaults. Pushes non-body subtrees inside
/// `body` (types, template args, `noexcept(...)`, `requires { ... }`, statement
/// attributes) into `non_body_roots`.
#[allow(clippy::too_many_lines, reason = "exhaustive walk of StmtKind and ExprKind")]
fn collect_direct_body_lits(
    ast: &Ast,
    body: StmtId,
    macro_lits: &HashMap<ExprId, LiteralEntry>,
    body_owned_local_vars: &mut HashSet<DeclId>,
    found: &mut HashSet<ExprId>,
    non_body_roots: &mut Vec<(bool, ExprId)>,
    d_imported: bool,
) {
    let mut stmt_stack: Vec<StmtId> = vec![body];
    let mut expr_stack: Vec<ExprId> = Vec::new();
    let mut seen_stmts: HashSet<StmtId> = HashSet::new();
    let mut seen_exprs: HashSet<ExprId> = HashSet::new();
    let mut kids: Vec<ExprId> = Vec::new();
    let mut written: Vec<ExprId> = Vec::new();

    let stmts = &ast.stmts;
    let lists = &ast.lists;

    while !stmt_stack.is_empty() || !expr_stack.is_empty() {
        while let Some(s) = stmt_stack.pop() {
            if !seen_stmts.insert(s) {
                continue;
            }
            match stmts.get(s).kind() {
                S::CompoundStmt => {
                    for c in lists.iter::<StmtId>(stmts.compound_body(s)) {
                        stmt_stack.push(c);
                    }
                }
                S::ExprStmt => expr_stack.push(stmts.expr_stmt_expr(s)),
                S::ReturnStmt => {
                    if let Some(e) = stmts.return_value(s) {
                        expr_stack.push(e);
                    }
                }
                S::IfStmt => {
                    let i = *stmts.if_data(s);
                    if let Some(st) = i.init {
                        stmt_stack.push(st);
                    }
                    if let Some(cv) = i.cond_var
                        && is_body_owned_local_var(ast, cv)
                    {
                        body_owned_local_vars.insert(cv);
                        if let Some(init) = ast.decls.var(cv).and_then(|v| v.init) {
                            expr_stack.push(init);
                        }
                    }
                    if let Some(e) = i.cond {
                        expr_stack.push(e);
                    }
                    if let Some(st) = i.then {
                        stmt_stack.push(st);
                    }
                    if let Some(st) = i.els {
                        stmt_stack.push(st);
                    }
                }
                S::SwitchStmt => {
                    let w = *stmts.switch_data(s);
                    if let Some(st) = w.init {
                        stmt_stack.push(st);
                    }
                    if let Some(cv) = w.cond_var
                        && is_body_owned_local_var(ast, cv)
                    {
                        body_owned_local_vars.insert(cv);
                        if let Some(init) = ast.decls.var(cv).and_then(|v| v.init) {
                            expr_stack.push(init);
                        }
                    }
                    expr_stack.push(w.cond);
                    stmt_stack.push(w.body);
                }
                S::CaseStmt => {
                    let c = *stmts.case_data(s);
                    non_body_roots.push((d_imported, c.lhs));
                    if let Some(e) = c.rhs {
                        non_body_roots.push((d_imported, e));
                    }
                    stmt_stack.push(c.sub);
                }
                S::DefaultStmt => stmt_stack.push(stmts.default_sub(s)),
                S::LabelStmt => stmt_stack.push(stmts.sub_stmt(s)),
                S::AttributedStmt => {
                    written.clear();
                    for a in lists.iter::<AttrId>(stmts.stmt_attrs(s)) {
                        ast.attr_written_exprs(a, &mut written);
                    }
                    for &e in &written {
                        non_body_roots.push((d_imported, e));
                    }
                    stmt_stack.push(stmts.sub_stmt(s));
                }
                S::WhileStmt | S::ForStmt | S::DoStmt => {
                    let l = *stmts.loop_data(s);
                    if let Some(st) = l.init {
                        stmt_stack.push(st);
                    }
                    if let Some(cv) = l.cond_var
                        && is_body_owned_local_var(ast, cv)
                    {
                        body_owned_local_vars.insert(cv);
                        if let Some(init) = ast.decls.var(cv).and_then(|v| v.init) {
                            expr_stack.push(init);
                        }
                    }
                    if let Some(e) = l.cond {
                        expr_stack.push(e);
                    }
                    if let Some(e) = l.inc {
                        expr_stack.push(e);
                    }
                    if let Some(st) = l.body {
                        stmt_stack.push(st);
                    }
                }
                S::DeclStmt => {
                    for decl in lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                        if is_body_owned_local_var(ast, decl) {
                            body_owned_local_vars.insert(decl);
                            if let Some(init) = ast.decls.var(decl).and_then(|v| v.init) {
                                expr_stack.push(init);
                            }
                        }
                    }
                }
                S::CXXForRangeStmt => {
                    let r = *stmts.range_for_data(s);
                    if let Some(st) = r.init {
                        stmt_stack.push(st);
                    }
                    if let Some(e) = r.cond {
                        expr_stack.push(e);
                    }
                    if let Some(e) = r.inc {
                        expr_stack.push(e);
                    }
                    stmt_stack.push(r.body);
                }
                S::CXXExpansionStmt => {
                    let x = *stmts.expansion_data(s);
                    if let Some(st) = x.init {
                        stmt_stack.push(st);
                    }
                    for e in lists.iter::<ExprId>(x.exprs) {
                        expr_stack.push(e);
                    }
                    if let Some(e) = x.range_init {
                        expr_stack.push(e);
                    }
                    stmt_stack.push(x.body);
                    for st in lists.iter::<StmtId>(x.prelude) {
                        stmt_stack.push(st);
                    }
                    for st in lists.iter::<StmtId>(x.expansions) {
                        stmt_stack.push(st);
                    }
                }
                S::IndirectGotoStmt => expr_stack.push(stmts.indirect_goto_target(s)),
                S::ContractAssertStmt => non_body_roots.push((d_imported, stmts.contract_cond(s))),
                S::CoreturnStmt => {
                    if let Some(e) = stmts.coreturn_operand(s) {
                        expr_stack.push(e);
                    }
                    if let Some(e) = stmts.coreturn_promise_call(s) {
                        expr_stack.push(e);
                    }
                }
                S::CoroutineBodyStmt => {
                    let c = *stmts.coroutine_body(s);
                    stmt_stack.push(c.body);
                    stmt_stack.push(c.promise_stmt);
                    expr_stack.push(c.init_suspend);
                    expr_stack.push(c.final_suspend);
                    if let Some(st) = c.on_exception {
                        stmt_stack.push(st);
                    }
                    if let Some(st) = c.on_fallthrough {
                        stmt_stack.push(st);
                    }
                    expr_stack.push(c.allocate);
                    expr_stack.push(c.deallocate);
                    expr_stack.push(c.return_value);
                    if let Some(st) = c.return_stmt {
                        stmt_stack.push(st);
                    }
                    if let Some(st) = c.return_on_alloc_failure {
                        stmt_stack.push(st);
                    }
                    for m in lists.iter::<StmtId>(c.param_moves) {
                        stmt_stack.push(m);
                    }
                }
                S::GCCAsmStmt => {
                    for op in stmts.asm_operands(s) {
                        expr_stack.push(op.expr);
                    }
                }
                S::CXXTryStmt => {
                    stmt_stack.push(stmts.try_block(s));
                    for h in lists.iter::<StmtId>(stmts.try_handlers(s)) {
                        stmt_stack.push(h);
                    }
                }
                S::CXXCatchStmt => stmt_stack.push(stmts.catch_block(s)),
                S::NullStmt | S::BreakStmt | S::ContinueStmt | S::GotoStmt => {}
            }
        }

        while let Some(e) = expr_stack.pop() {
            if !seen_exprs.insert(e) {
                continue;
            }
            if macro_lits.contains_key(&e) {
                found.insert(e);
            }
            let n = *ast.exprs.get(e);
            written.clear();
            push_expr_type_non_body_roots(ast, e, &mut written);
            for &we in &written {
                non_body_roots.push((d_imported, we));
            }
            match n.kind() {
                // `noexcept(...)` and `requires { ... }` are unevaluated
                // non-body observer contexts; do not attribute them to a
                // runtime body or descend into their children as body uses.
                E::CXXNoexceptExpr => {
                    kids.clear();
                    ast.exprs.children_into(e, lists, &mut kids);
                    for &k in &kids {
                        non_body_roots.push((d_imported, k));
                    }
                    continue;
                }
                E::RequiresExpr => {
                    if let Some(rd) = ast.requires_of(e) {
                        for &req in ast.templates.requirements(rd) {
                            match req {
                                Requirement::Simple(x) | Requirement::Nested(x) => {
                                    non_body_roots.push((d_imported, x));
                                }
                                Requirement::Type(t, _) => {
                                    written.clear();
                                    ast.types.written_exprs(t, &mut written);
                                    for &we in &written {
                                        non_body_roots.push((d_imported, we));
                                    }
                                }
                                Requirement::Compound { expr, constraint, .. } => {
                                    non_body_roots.push((d_imported, expr));
                                    if let Some(c) = constraint {
                                        non_body_roots.push((d_imported, c));
                                    }
                                }
                            }
                        }
                    }
                    continue;
                }
                // `LambdaExpr`: `children_into` yields only capture initializers
                // (evaluated in the enclosing function). Never enter `LambdaExpr.body`.
                E::LambdaExpr => {
                    kids.clear();
                    ast.exprs.children_into(e, lists, &mut kids);
                    for &k in &kids {
                        expr_stack.push(k);
                    }
                    continue;
                }
                // `CXXDefaultArgExpr` and `CXXDefaultInitExpr` reference shared
                // defaults owned by `ParmVar` / `Field` (walked in Phase 2).
                E::CXXDefaultArgExpr | E::CXXDefaultInitExpr => continue,
                E::StmtExpr => {
                    stmt_stack.push(ast.exprs.stmt_expr_body(e));
                }
                E::PackIndexingExpr => {
                    if let Some(a) = ExprId::from_raw(n.a()) {
                        expr_stack.push(a);
                    }
                    if let Some(b) = ExprId::from_raw(n.b()) {
                        expr_stack.push(b);
                    }
                }
                E::OpaqueValueExpr => {
                    if let Some(src) = ast.exprs.opaque_source(e) {
                        expr_stack.push(src);
                    }
                }
                E::CXXRewrittenBinaryOperator => {
                    let (_, w) = ast.exprs.rewritten_written(e);
                    for item in lists.iter::<ExprId>(w) {
                        expr_stack.push(item);
                    }
                }
                E::CoawaitExpr | E::CoyieldExpr => {
                    for item in lists.iter::<ExprId>(ListId::new(n.a())) {
                        expr_stack.push(item);
                    }
                }
                E::InitListExpr => {
                    if let Some(syn) = ast.exprs.syntactic_list(e) {
                        expr_stack.push(syn);
                    }
                }
                E::ArrayTypeTraitExpr => {
                    if let Some(extra) = ast.exprs.cold.array_trait.get(e)
                        && let Some(dim) = extra.dim
                    {
                        non_body_roots.push((d_imported, dim));
                    }
                }
                E::GenericSelectionExpr => {
                    for assoc in ast.exprs.generic_assocs(e, lists) {
                        expr_stack.push(assoc.expr);
                    }
                }
                _ => {}
            }
            if let Some((_, comps)) = ast.exprs.offsetof_pattern(e) {
                for comp in comps {
                    if let OffsetofComponent::Index { index, .. } = *comp {
                        non_body_roots.push((d_imported, index));
                    }
                }
            }
            if let Some(steps) = ast.exprs.offsetof_layout(e) {
                for step in steps {
                    if let OffsetofStep::Index { index, .. } = *step {
                        non_body_roots.push((d_imported, index));
                    }
                }
            }
            if let Some(&orig) = ast.templates.pack_index_origin.get(e) {
                expr_stack.push(orig);
            }
            if let Some(&w) = ast.templates.pack_index_written.get(e) {
                expr_stack.push(w);
            }
            kids.clear();
            ast.exprs.children_into(e, lists, &mut kids);
            for &k in &kids {
                expr_stack.push(k);
            }
        }
    }
}

#[allow(
    clippy::too_many_lines,
    reason = "one arm per expression kind with type/template/NNS operands"
)]
pub(super) fn push_expr_type_non_body_roots(ast: &Ast, e: ExprId, out: &mut Vec<ExprId>) {
    use kiln_ast::expr::{GenericControl, TypeidOperand};
    use kiln_ast::ids::{NnsId, QualType};

    let x = ast.exprs.get(e);
    let k = x.kind();
    match k {
        E::CXXNewExpr => {
            ast.types.written_exprs(ast.exprs.new_extra(e).allocated_ty, out);
            if let Some(t) = ast.exprs.cast_written_type(e) {
                ast.types.written_exprs(t, out);
            }
        }
        E::UnaryExprOrTypeTraitExpr => {
            if let Some(t) = ast.exprs.trait_type_arg(e) {
                ast.types.written_exprs(t, out);
            }
        }
        E::CXXTypeidExpr => {
            if let TypeidOperand::Type(t) = ast.exprs.typeid_operand(e) {
                ast.types.written_exprs(t, out);
            }
        }
        E::TypeTraitExpr => {
            for t in ast.lists.iter::<QualType>(ast.exprs.type_trait_args(e)) {
                ast.types.written_exprs(t, out);
            }
        }
        E::ArrayTypeTraitExpr => {
            ast.types.written_exprs(ast.exprs.array_trait_type(e), out);
        }
        E::CompoundLiteralExpr => {
            ast.types.written_exprs(ast.exprs.compound_literal_written_type(e), out);
        }
        E::CXXUnresolvedConstructExpr => {
            ast.types.written_exprs(ast.exprs.unresolved_construct_type(e), out);
        }
        E::CStyleCastExpr
        | E::CXXTemporaryObjectExpr
        | E::CXXScalarValueInitExpr
        | E::VAArgExpr
        | E::ConvertVectorExpr
        | E::BuiltinBitCastExpr => {
            ast.types.written_exprs(ast.exprs.cast_written_type(e).unwrap_or(x.ty()), out);
        }
        E::OffsetOfExpr => {
            if let Some((ty, _)) = ast.exprs.offsetof_designator(e) {
                ast.types.written_exprs(ty, out);
            }
            if let Some((ty, _)) = ast.exprs.cold.offsetof_pattern.get(e) {
                ast.types.written_exprs(*ty, out);
            }
        }
        E::GenericSelectionExpr => {
            if let GenericControl::Type(t, _) = ast.exprs.generic_control(e, &ast.lists) {
                ast.types.written_exprs(t, out);
            }
            for a in ast.exprs.generic_assocs(e, &ast.lists) {
                if let Some(t) = a.ty {
                    ast.types.written_exprs(t, out);
                }
            }
        }
        E::CXXPseudoDestructorExpr => {
            let (_, _, dty) = ast.exprs.pseudo_destructor(e);
            ast.types.written_exprs(dty, out);
            if let Some(&(first_ty, _)) = ast.templates.pseudo_dtor_first.get(e) {
                ast.types.written_exprs(first_ty, out);
            }
        }
        E::MemberExpr => {
            if let Some(t) = ast.exprs.dtor_written_type(e) {
                ast.types.written_exprs(t, out);
            }
        }
        k if k.is_cast() && k != E::ImplicitCastExpr => {
            ast.types.written_exprs(ast.exprs.cast_written_type(e).unwrap_or(x.ty()), out);
        }
        _ => {
            if let Some(t) = ast.exprs.cast_written_type(e) {
                ast.types.written_exprs(t, out);
            }
        }
    }
    if let Some(l) = match k {
        E::ConceptSpecializationExpr => ast.exprs.concept_spec_args(e),
        E::DeclRefExpr | E::MemberExpr => ast
            .member_access_name(e)
            .and_then(|m| m.template_args)
            .or_else(|| ast.exprs.decl_ref_extra(e).and_then(|x| x.template_args)),
        _ => ast.templates.expr_targs.get(e).copied(),
    } {
        ast.types.written_arg_exprs(l, out);
    }
    if let Some(&l) = ast.exprs.cold.splice_args.get(e) {
        ast.types.written_arg_exprs(l, out);
    }
    if let Some(t) = ast.exprs.conv_written_type(e) {
        ast.types.written_exprs(t, out);
    }
    if let Some(&l) = ast.templates.size_of_pack_partial.get(e) {
        ast.types.written_arg_exprs(l, out);
    }
    if let Some(q) = match k {
        E::DeclRefExpr | E::MemberExpr => ast
            .member_access_name(e)
            .and_then(|m| m.qualifier)
            .or_else(|| ast.exprs.decl_ref_extra(e).and_then(|x| x.qualifier)),
        E::DependentScopeDeclRefExpr => NnsId::try_new(x.a()),
        _ => ast.templates.expr_nns.get(e).copied(),
    } {
        ast.types.written_nns_exprs(q, out);
    }
}

#[allow(clippy::too_many_lines, reason = "visits every non-body declaration root")]
fn collect_non_body_lits(
    ast: &Ast,
    body_owned_local_vars: &HashSet<DeclId>,
    extra_roots: &[(bool, ExprId)],
    by_literal: &mut HashMap<ExprId, LiteralEntry>,
) {
    let mut expr_stack: Vec<(bool, ExprId)> = extra_roots.to_vec();
    let mut stmt_stack: Vec<(bool, StmtId)> = Vec::new();
    let mut buf: Vec<ExprId> = Vec::new();

    for d in ast.decls.ids() {
        let imp = is_decl_from_imported_unit(ast, d);
        buf.clear();
        ast.decl_written_exprs(d, &mut buf);
        if let Some(ty) = ast.decls.get(d).ty() {
            ast.types.written_exprs(ty, &mut buf);
        }
        if let Some(&e) = ast.decls.cold.delete_message.get(d) {
            buf.push(e);
        }
        if let Some(&e) = ast.decls.cold.dtor_delete_this.get(d) {
            buf.push(e);
        }
        if let Some(&e) = ast.decls.cold.binding_expr.get(d) {
            buf.push(e);
        }
        if let Some(&e) = ast.decls.cold.compound_literal.get(d) {
            buf.push(e);
        }
        if let Some(&cs) = ast.decls.cold.contracts.get(d) {
            for s in ast.lists.iter::<StmtId>(cs) {
                stmt_stack.push((imp, s));
            }
        }
        for ci in ast.ctor_inits(d) {
            buf.push(ci.init);
        }
        if !body_owned_local_vars.contains(&d)
            && let Some(v) = ast.decls.var(d)
            && let Some(init) = v.init
        {
            buf.push(init);
        }
        if let Some(p) = ast.decls.param(d) {
            if let Some(e) = p.default_arg {
                buf.push(e);
            }
            if let Some(t) = p.original_ty {
                ast.types.written_exprs(t, &mut buf);
            }
        }
        if let Some(f) = ast.decls.field(d) {
            if let Some(e) = f.bit_width {
                buf.push(e);
            }
            if let Some(e) = f.init {
                buf.push(e);
            }
        }
        if let Some(e) = ast.decls.enumerator(d)
            && let Some(init) = e.init
        {
            buf.push(init);
        }
        if let Some(sa) = ast.decls.static_assert(d) {
            buf.push(sa.cond);
            if let Some(m) = sa.message {
                buf.push(m);
            }
        }
        if let Some(e) = ast.file_scope_asm_string(d) {
            buf.push(e);
        }
        if let Some(info) = ast.template_info(d) {
            if let Some(c) = info.constraint {
                buf.push(c);
            }
            if let Some(r) = ast.templates.param_list(info.params).requires {
                buf.push(r);
            }
        }
        if let Some(parm) = ast.template_parm(d) {
            if let Some(c) = parm.constraint {
                buf.push(c);
            }
            if let Some(p) = parm.params
                && let Some(r) = ast.templates.param_list(p).requires
            {
                buf.push(r);
            }
        }
        if let Some((_, spec)) = ast.spec_info(d) {
            ast.types.written_arg_exprs(spec.args, &mut buf);
        }
        if let Some((_, ps)) = ast.partial_spec_info(d) {
            ast.types.written_arg_exprs(ps.args, &mut buf);
            if let Some(r) = ast.templates.param_list(ps.params).requires {
                buf.push(r);
            }
        }
        if let Some(&r) = ast.templates.trailing_requires.get(d) {
            buf.push(r);
        }
        if let Some(&def) = ast.templates.defaults.get(d) {
            ast.types.written_arg_expr(def, &mut buf);
        }
        if let Some(pmis) = ast.templates.pattern_mem_inits.get(d) {
            for pmi in &pmis.inits {
                match &pmi.init {
                    PatternMemInitArgs::Paren { args, .. } => buf.extend(args.iter().copied()),
                    PatternMemInitArgs::List(e) => buf.push(*e),
                }
            }
        }
        for &e in &buf {
            expr_stack.push((imp, e));
        }
    }

    let mut seen_exprs: HashSet<(bool, ExprId)> = HashSet::new();
    let mut seen_stmts: HashSet<(bool, StmtId)> = HashSet::new();
    let mut kids: Vec<ExprId> = Vec::new();
    let lists = &ast.lists;
    let stmts = &ast.stmts;

    while !expr_stack.is_empty() || !stmt_stack.is_empty() {
        while let Some((imp, s)) = stmt_stack.pop() {
            if !seen_stmts.insert((imp, s)) {
                continue;
            }
            match stmts.get(s).kind() {
                S::CompoundStmt => {
                    for c in lists.iter::<StmtId>(stmts.compound_body(s)) {
                        stmt_stack.push((imp, c));
                    }
                }
                S::ExprStmt => expr_stack.push((imp, stmts.expr_stmt_expr(s))),
                S::ReturnStmt => {
                    if let Some(e) = stmts.return_value(s) {
                        expr_stack.push((imp, e));
                    }
                }
                S::IfStmt => {
                    let i = *stmts.if_data(s);
                    if let Some(st) = i.init {
                        stmt_stack.push((imp, st));
                    }
                    if let Some(e) = i.cond {
                        expr_stack.push((imp, e));
                    }
                    if let Some(st) = i.then {
                        stmt_stack.push((imp, st));
                    }
                    if let Some(st) = i.els {
                        stmt_stack.push((imp, st));
                    }
                }
                S::SwitchStmt => {
                    let w = *stmts.switch_data(s);
                    if let Some(st) = w.init {
                        stmt_stack.push((imp, st));
                    }
                    expr_stack.push((imp, w.cond));
                    stmt_stack.push((imp, w.body));
                }
                S::CaseStmt => {
                    let c = *stmts.case_data(s);
                    expr_stack.push((imp, c.lhs));
                    if let Some(e) = c.rhs {
                        expr_stack.push((imp, e));
                    }
                    stmt_stack.push((imp, c.sub));
                }
                S::DefaultStmt => stmt_stack.push((imp, stmts.default_sub(s))),
                S::LabelStmt => stmt_stack.push((imp, stmts.sub_stmt(s))),
                S::AttributedStmt => {
                    buf.clear();
                    for a in lists.iter::<AttrId>(stmts.stmt_attrs(s)) {
                        ast.attr_written_exprs(a, &mut buf);
                    }
                    for &e in &buf {
                        expr_stack.push((imp, e));
                    }
                    stmt_stack.push((imp, stmts.sub_stmt(s)));
                }
                S::WhileStmt | S::ForStmt | S::DoStmt => {
                    let l = *stmts.loop_data(s);
                    if let Some(st) = l.init {
                        stmt_stack.push((imp, st));
                    }
                    if let Some(e) = l.cond {
                        expr_stack.push((imp, e));
                    }
                    if let Some(e) = l.inc {
                        expr_stack.push((imp, e));
                    }
                    if let Some(st) = l.body {
                        stmt_stack.push((imp, st));
                    }
                }
                S::ContractAssertStmt => expr_stack.push((imp, stmts.contract_cond(s))),
                S::DeclStmt => {
                    for decl in lists.iter::<DeclId>(stmts.decl_stmt_decls(s)) {
                        if let Some(v) = ast.decls.var(decl)
                            && let Some(init) = v.init
                        {
                            expr_stack.push((imp, init));
                        }
                    }
                }
                S::CXXTryStmt => {
                    stmt_stack.push((imp, stmts.try_block(s)));
                    for h in lists.iter::<StmtId>(stmts.try_handlers(s)) {
                        stmt_stack.push((imp, h));
                    }
                }
                S::CXXCatchStmt => stmt_stack.push((imp, stmts.catch_block(s))),
                S::GCCAsmStmt => {
                    for op in stmts.asm_operands(s) {
                        expr_stack.push((imp, op.expr));
                    }
                }
                S::IndirectGotoStmt => expr_stack.push((imp, stmts.indirect_goto_target(s))),
                S::CoreturnStmt => {
                    if let Some(e) = stmts.coreturn_operand(s) {
                        expr_stack.push((imp, e));
                    }
                    if let Some(e) = stmts.coreturn_promise_call(s) {
                        expr_stack.push((imp, e));
                    }
                }
                S::CXXForRangeStmt => {
                    let r = *stmts.range_for_data(s);
                    if let Some(st) = r.init {
                        stmt_stack.push((imp, st));
                    }
                    if let Some(e) = r.cond {
                        expr_stack.push((imp, e));
                    }
                    if let Some(e) = r.inc {
                        expr_stack.push((imp, e));
                    }
                    stmt_stack.push((imp, r.body));
                }
                S::CXXExpansionStmt => {
                    let x = *stmts.expansion_data(s);
                    if let Some(st) = x.init {
                        stmt_stack.push((imp, st));
                    }
                    for e in lists.iter::<ExprId>(x.exprs) {
                        expr_stack.push((imp, e));
                    }
                    if let Some(e) = x.range_init {
                        expr_stack.push((imp, e));
                    }
                    stmt_stack.push((imp, x.body));
                }
                S::CoroutineBodyStmt => {
                    let c = *stmts.coroutine_body(s);
                    stmt_stack.push((imp, c.body));
                    stmt_stack.push((imp, c.promise_stmt));
                }
                S::NullStmt | S::BreakStmt | S::ContinueStmt | S::GotoStmt => {}
            }
        }

        while let Some((imp, e)) = expr_stack.pop() {
            if !seen_exprs.insert((imp, e)) {
                continue;
            }
            if let Some(entry) = by_literal.get_mut(&e) {
                entry.inexact_bits |= INEXACT_NON_BODY;
                if imp {
                    entry.inexact_bits |= INEXACT_IMPORTED;
                }
            }
            let n = *ast.exprs.get(e);
            buf.clear();
            ast.expr_written_exprs(e, &mut buf);
            for &we in &buf {
                expr_stack.push((imp, we));
            }
            // Do not descend into `LambdaExpr.body`: a lambda's body is walked
            // as its own call-operator definition in Phase 1 (where its owner
            // determines whether it is an admitted or disallowed holder).
            if n.kind() == E::LambdaExpr {
                kids.clear();
                ast.exprs.children_into(e, lists, &mut kids);
                for &k in &kids {
                    expr_stack.push((imp, k));
                }
                continue;
            }
            match n.kind() {
                E::StmtExpr => stmt_stack.push((imp, ast.exprs.stmt_expr_body(e))),
                E::RequiresExpr => {
                    if let Some(rd) = ast.requires_of(e) {
                        for &req in ast.templates.requirements(rd) {
                            match req {
                                Requirement::Simple(x) | Requirement::Nested(x) => {
                                    expr_stack.push((imp, x));
                                }
                                Requirement::Type(t, _) => {
                                    buf.clear();
                                    ast.types.written_exprs(t, &mut buf);
                                    for &we in &buf {
                                        expr_stack.push((imp, we));
                                    }
                                }
                                Requirement::Compound { expr, constraint, .. } => {
                                    expr_stack.push((imp, expr));
                                    if let Some(c) = constraint {
                                        expr_stack.push((imp, c));
                                    }
                                }
                            }
                        }
                    }
                }
                E::PackIndexingExpr => {
                    if let Some(a) = ExprId::from_raw(n.a()) {
                        expr_stack.push((imp, a));
                    }
                    if let Some(b) = ExprId::from_raw(n.b()) {
                        expr_stack.push((imp, b));
                    }
                }
                E::OpaqueValueExpr => {
                    if let Some(src) = ast.exprs.opaque_source(e) {
                        expr_stack.push((imp, src));
                    }
                }
                E::CXXRewrittenBinaryOperator => {
                    let (_, w) = ast.exprs.rewritten_written(e);
                    for item in lists.iter::<ExprId>(w) {
                        expr_stack.push((imp, item));
                    }
                }
                E::CoawaitExpr | E::CoyieldExpr => {
                    for item in lists.iter::<ExprId>(ListId::new(n.a())) {
                        expr_stack.push((imp, item));
                    }
                }
                E::InitListExpr => {
                    if let Some(syn) = ast.exprs.syntactic_list(e) {
                        expr_stack.push((imp, syn));
                    }
                }
                E::ArrayTypeTraitExpr => {
                    if let Some(extra) = ast.exprs.cold.array_trait.get(e)
                        && let Some(dim) = extra.dim
                    {
                        expr_stack.push((imp, dim));
                    }
                }
                E::GenericSelectionExpr => {
                    for assoc in ast.exprs.generic_assocs(e, lists) {
                        expr_stack.push((imp, assoc.expr));
                    }
                }
                E::CXXDefaultArgExpr | E::CXXDefaultInitExpr => continue,
                _ => {}
            }
            if let Some((_, comps)) = ast.exprs.offsetof_pattern(e) {
                for comp in comps {
                    if let OffsetofComponent::Index { index, .. } = *comp {
                        expr_stack.push((imp, index));
                    }
                }
            }
            if let Some(steps) = ast.exprs.offsetof_layout(e) {
                for step in steps {
                    if let OffsetofStep::Index { index, .. } = *step {
                        expr_stack.push((imp, index));
                    }
                }
            }
            if let Some(&orig) = ast.templates.pack_index_origin.get(e) {
                expr_stack.push((imp, orig));
            }
            if let Some(&w) = ast.templates.pack_index_written.get(e) {
                expr_stack.push((imp, w));
            }
            kids.clear();
            ast.exprs.children_into(e, lists, &mut kids);
            for &k in &kids {
                expr_stack.push((imp, k));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_table_and_inexact_priority_order() {
        let d1 = DeclId::new(1);
        let d2 = DeclId::new(2);
        let decays = StringizedHolder { holder: d1, kind: StringizedKind::Decays };
        let deferred = StringizedHolder { holder: d2, kind: StringizedKind::Deferred };
        let observed = StringizedHolder { holder: d2, kind: StringizedKind::LengthObserved };
        let unknown = StringizedHolder { holder: d2, kind: StringizedKind::Unknown };

        assert_eq!(compute_verdict(&[decays], true), StringizedKind::Decays);
        assert_eq!(compute_verdict(&[deferred, decays], true), StringizedKind::Deferred);
        assert_eq!(compute_verdict(&[deferred], true), StringizedKind::Deferred);
        assert_eq!(compute_verdict(&[decays, unknown], true), StringizedKind::Unknown);
        assert_eq!(compute_verdict(&[decays, observed], true), StringizedKind::LengthObserved);
        assert_eq!(compute_verdict(&[unknown, observed], false), StringizedKind::LengthObserved);
        assert_eq!(compute_verdict(&[decays], false), StringizedKind::Unknown);
        assert_eq!(compute_verdict(&[], true), StringizedKind::Unknown);

        let mut e = LiteralEntry {
            holders: vec![decays],
            inexact_bits: INEXACT_IMPORTED
                | INEXACT_DUP_LOC
                | INEXACT_DISALLOWED
                | INEXACT_NON_BODY,
        };
        assert_eq!(e.inexact_reason(), Some(HoldersInexactReason::ImportedUnit));
        e.inexact_bits &= !INEXACT_IMPORTED;
        assert_eq!(e.inexact_reason(), Some(HoldersInexactReason::DuplicateDeliveredLoc));
        e.inexact_bits &= !INEXACT_DUP_LOC;
        assert_eq!(e.inexact_reason(), Some(HoldersInexactReason::DisallowedHolder));
        e.inexact_bits &= !INEXACT_DISALLOWED;
        assert_eq!(e.inexact_reason(), Some(HoldersInexactReason::NonBodyOccurrence));
        e.inexact_bits &= !INEXACT_NON_BODY;
        assert_eq!(e.inexact_reason(), None);
    }

    #[test]
    fn duplicate_delivered_loc_marks_inexact_and_preserves_length_observed() {
        let at = Loc::from_raw(1 << 31);
        let l1 = ExprId::new(1);
        let l2 = ExprId::new(2);
        let d1 = DeclId::new(10);
        let d2 = DeclId::new(20);

        let mut by_literal = HashMap::new();
        by_literal.insert(
            l1,
            LiteralEntry {
                holders: vec![StringizedHolder { holder: d1, kind: StringizedKind::Decays }],
                inexact_bits: INEXACT_DUP_LOC,
            },
        );
        by_literal.insert(
            l2,
            LiteralEntry {
                holders: vec![StringizedHolder {
                    holder: d2,
                    kind: StringizedKind::LengthObserved,
                }],
                inexact_bits: INEXACT_DUP_LOC,
            },
        );
        let r1 = by_literal[&l1].to_result();
        assert!(!r1.exact);
        assert_eq!(r1.inexact_reason, Some(HoldersInexactReason::DuplicateDeliveredLoc));
        assert_eq!(r1.verdict, StringizedKind::Unknown);
        assert_eq!(r1.holders, vec![StringizedHolder { holder: d1, kind: StringizedKind::Decays }]);

        let r2 = by_literal[&l2].to_result();
        assert!(!r2.exact);
        assert_eq!(r2.inexact_reason, Some(HoldersInexactReason::DuplicateDeliveredLoc));
        assert_eq!(r2.verdict, StringizedKind::LengthObserved);

        // Merging multiple colliding literals at the same delivered `Loc`
        // keeps `DuplicateDeliveredLoc` and lets `LengthObserved` win.
        let mut by_loc = HashMap::new();
        by_loc.insert(at, vec![l1, l2]);
        let index = LiteralHoldersIndex { by_literal, by_loc };
        let lits = &index.by_loc[&at];
        let mut merged: HashMap<DeclId, StringizedKind> = HashMap::new();
        for lit in lits {
            for h in &index.by_literal[lit].holders {
                merged
                    .entry(h.holder)
                    .and_modify(|prev| *prev = merge_holder_kind(*prev, h.kind))
                    .or_insert(h.kind);
            }
        }
        let mut holders: Vec<StringizedHolder> =
            merged.into_iter().map(|(holder, kind)| StringizedHolder { holder, kind }).collect();
        holders.sort_by_key(|h| h.holder.index());
        let res = StringizedHolders::from_parts(
            holders,
            Some(HoldersInexactReason::DuplicateDeliveredLoc),
        );
        assert!(!res.exact);
        assert_eq!(res.inexact_reason, Some(HoldersInexactReason::DuplicateDeliveredLoc));
        assert_eq!(res.verdict, StringizedKind::LengthObserved);
        assert_eq!(res.holders.len(), 2);
    }
}
