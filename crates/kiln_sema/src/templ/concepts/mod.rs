//! Concepts and constraints (spec/sema-templates.md §8; WP-073):
//! normalization and atomic-constraint identity ([`normal`]),
//! satisfaction with its caches and note chains ([`sat`]),
//! requires-expressions ([`requires`]) and subsumption ([`subsume`]).

pub mod normal;
pub mod requires;
pub mod sat;
mod sat_cache;
pub mod subsume;
mod used;

use kiln_ast::ids::ArgListId;
use kiln_ast::{DeclId, ExprId};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::fx::FxHashMap;

pub use normal::{NormId, NormNode, NormTable};

/// A recorded satisfaction (index into [`ConceptState::sats`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct SatId(u32);

/// The result of checking a constraint (§8.3): `records` explain a
/// failure, in clang's note order.
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub struct Satisfaction {
    /// Satisfied.
    pub ok: bool,
    /// Why not (empty when `ok`).
    pub records: Vec<SatRecord>,
}

/// One note of a §8.7 chain. Notes whose text starts with
/// "because"/"and" take the position flag as their first argument
/// (`select`); `nested` is a concept's own satisfaction printed after it.
#[derive(Clone, Debug, kiln_snap::Snap)]
pub struct SatRecord {
    /// The note.
    pub id: DiagId,
    /// Where.
    pub loc: Loc,
    /// The note takes the "and|because" selector first.
    pub select: bool,
    /// The remaining arguments.
    pub args: Vec<String>,
    /// The chain printed after this note.
    pub nested: Option<SatId>,
}

/// Counters for the instantiation report (§11.3).
#[derive(Clone, Copy, Debug, Default, kiln_snap::Snap)]
pub struct SatCounters {
    /// Satisfaction checks computed.
    pub count: u64,
    /// Satisfaction checks answered from the cache.
    pub cache_hits: u64,
    /// Subsumption checks computed.
    pub subsume: u64,
    /// Atomic constraints evaluated (§8.3 `atom_cache` misses).
    pub atoms: u64,
    /// Atomic constraints answered from the `atom_cache`.
    pub atom_hits: u64,
}

/// An `atom_cache` key: the atom and the canonical argument list of each
/// level.
pub(crate) type AtomKey = (ExprId, Vec<ArgListId>);

/// A requires-expression whose substitution a partial substitution (an
/// enclosing generic lambda's levels retained) stopped at its first
/// dependent requirement ([expr.prim.req.general]/5: substitution
/// proceeds in lexical order and stops at the requirement that decides
/// the result, so a later requirement is not substituted before the
/// earlier one is known; spec/sema-templates.md §8.5). The copy keeps
/// the pattern's requirements; the final substitution substitutes
/// `pattern` with `levels` (its retained levels replaced by the final
/// ones) and `locals` (composed with the final substitution's), for the
/// same element of an enclosing pack expansion.
#[derive(Clone, Debug, kiln_snap::Snap)]
pub struct DeferredRequires {
    pub(crate) pattern: ExprId,
    pub(crate) levels: crate::templ::args::MultiLevelArgs,
    pub(crate) locals: Vec<(DeclId, crate::templ::subst::DeclOrPack)>,
    pub(crate) pairs: Vec<(DeclId, DeclId)>,
    /// The element of an enclosing pack expansion being substituted, and
    /// the expansion's length: the deferred requirements name its packs
    /// unexpanded, for that element (a generic lambda in a fold;
    /// [temp.variadic]/7).
    pub(crate) pack: Option<(u32, u32)>,
}

/// The concept engine's state (§11.2).
#[derive(Debug, Default, kiln_snap::Snap)]
pub struct ConceptState {
    pub(crate) sats: Vec<Satisfaction>,
    /// `(entity or concept, canonical args) -> SatId`, sealed inside
    /// [`sat_cache::SealedSatCache`] so every hit or miss records its result
    /// into the active reader's `sat_digest` (`R-sat`).
    pub(crate) sat_cache: sat_cache::SealedSatCache,
    /// The satisfaction of a non-dependent `ConceptSpecializationExpr`
    /// or `RequiresExpr`, for the notes.
    pub(crate) expr_sat: FxHashMap<ExprId, SatId>,
    /// Concept-ids being checked (recursion, [temp.constr.normal]/1.4).
    pub(crate) checking: Vec<(DeclId, ArgListId)>,
    /// Normal forms (§8.2).
    pub(crate) norm: NormTable,
    pub(crate) normal_forms: FxHashMap<DeclId, Option<NormId>>,
    pub(crate) subsume_cache: FxHashMap<(NormId, NormId), bool>,
    /// The parameters of a depth an atom's expression names (§8.2,
    /// [temp.constr.atomic]/1), `None` when unknown.
    pub(crate) used_params: FxHashMap<(ExprId, u16), Option<u64>>,
    /// §8.3 `atom_cache`: (atom, canonical arguments) -> (satisfied, the
    /// records explaining a failure).
    pub(crate) atom_cache: FxHashMap<AtomKey, (bool, Vec<SatRecord>)>,
    /// A member of a class template specialization redeclared from a
    /// constrained member of the pattern (a member template, or a
    /// function with a trailing requires-clause): the pattern member and
    /// the specialization's levels. Its constraints stay the pattern's,
    /// unsubstituted, and are checked with these outer levels (clang
    /// keeps the pattern's clauses and checks them with the
    /// instantiation's `MultiLevelTemplateArgumentList`).
    pub(crate) member_constraints: FxHashMap<DeclId, (DeclId, crate::templ::args::MultiLevelArgs)>,
    /// Non-templated functions whose (ill-formed, diagnosed) trailing
    /// requires-clause is still checked with no template arguments
    /// ([dcl.decl.general]/5; clang keeps the clause and checks it
    /// during overload resolution and destructor selection).
    pub(crate) untemplated_requires: kiln_source::fx::FxHashSet<DeclId>,
    /// While the constraints of a class template partial specialization
    /// are checked for a match: `(partial, specialization)`. Its atoms
    /// check access from the specialization being matched, so a class
    /// that befriends `traits<It>` lets `requires It::private_flag` on
    /// `template <class I> struct traits<I>` see its members (clang
    /// accepts; libc++ 22's `__product_iterator_traits`, WP-446).
    pub(crate) partial_access: Option<(DeclId, DeclId)>,
    /// The type-constraint location of a variable or function declared
    /// with a constrained placeholder (`C auto x`, `C auto f()`), and its
    /// `auto` (the type-specifier; where an error in the type-constraint's
    /// list found at deduction points, WP-1610).
    pub(crate) placeholder_locs: FxHashMap<DeclId, (Loc, Loc)>,
    /// The locations of the written arguments of such a variable's
    /// type-constraint, where a list error found when a non-dependent
    /// initializer is deduced in a template points (WP-1629).
    pub(crate) placeholder_arg_locs: FxHashMap<DeclId, Vec<Loc>>,
    /// The `auto` / `decltype(auto)` location of a dependent `CXXNewExpr`
    /// with a constrained placeholder (`new C<T> auto(...)`), so template
    /// instantiation reports type-constraint argument-list errors at the
    /// placeholder keyword while satisfaction errors point at the
    /// type-constraint (`NewExtra::type_loc`).
    pub(crate) new_auto_locs: FxHashMap<ExprId, Loc>,
    /// The requires-expressions a partial substitution left as their
    /// pattern ([`DeferredRequires`]), by the copy it returned.
    pub(crate) deferred_requires: FxHashMap<ExprId, DeferredRequires>,
    /// While a concept's constraint is checked with a parameter mapping
    /// whose substitution failed for some parameters (§8.3): the concept
    /// and the failed parameters, one bit per index. An atom naming one is
    /// not satisfied ([temp.constr.atomic]/3). Transient, empty at a
    /// snapshot point.
    #[snap(skip)]
    pub(crate) poisoned: Vec<(DeclId, u64)>,
    /// While a lambda call operator's constraint is substituted: the
    /// lambdas (pattern and substituted) whose init-captures it names as
    /// the variables they declare, not as captures of the closure (P2036;
    /// clang types `f` in `requires requires { f(a); }` as the variable,
    /// without the call operator's `const`). Transient, empty at a
    /// snapshot point.
    #[snap(skip)]
    pub(crate) lambda_constraint: Vec<kiln_ast::ids::LambdaId>,
    /// While the atoms of a nested requirement are checked one by one
    /// after its constraint-expression failed to substitute as a whole
    /// ([`Sema::sat_nested_requirement`]): the requires-expression's body
    /// and what the substitution made of its locals (its parameters).
    /// An atom naming `t` of `requires(T& t)` is substituted with the
    /// substituted parameter, not left naming the pattern's (dependent)
    /// one. Transient, empty at a snapshot point.
    #[snap(skip)]
    pub(crate) nested_locals: Vec<(DeclId, Vec<(DeclId, crate::templ::subst::DeclOrPack)>)>,
    /// Counters.
    pub counters: SatCounters,
}

/// Snapshot of [`ConceptState`] expression-holding extents for guarded
/// scratch expression rollback (WP-5207).
#[derive(Clone, Copy, Debug)]
pub(crate) struct ConceptExprMark {
    norm_nodes: usize,
    used_params: usize,
    atom_cache: usize,
    deferred_requires: usize,
}

impl ConceptState {
    /// The satisfaction `id`.
    pub fn sat(&self, id: SatId) -> &Satisfaction {
        &self.sats[id.0 as usize]
    }

    /// Expression ids currently recorded in the expression-satisfaction table.
    pub fn expr_sat_keys(&self) -> impl Iterator<Item = ExprId> + '_ {
        self.expr_sat.keys().copied()
    }

    pub(crate) fn push(&mut self, s: Satisfaction) -> SatId {
        let id = SatId(u32::try_from(self.sats.len()).unwrap_or(u32::MAX));
        self.sats.push(s);
        id
    }

    pub(crate) fn expr_mark(&self) -> ConceptExprMark {
        ConceptExprMark {
            norm_nodes: self.norm.len(),
            used_params: self.used_params.len(),
            atom_cache: self.atom_cache.len(),
            deferred_requires: self.deferred_requires.len(),
        }
    }

    pub(crate) fn can_rollback_exprs(
        &self,
        mark: &ConceptExprMark,
        limit: u32,
        eval_replay_active: bool,
    ) -> bool {
        if self.norm.has_expr_after(mark.norm_nodes, limit) {
            return false;
        }
        if self.deferred_requires.len() != mark.deferred_requires
            && self
                .deferred_requires
                .iter()
                .any(|(k, v)| k.index() <= limit && v.pattern.index() > limit)
        {
            return false;
        }
        if eval_replay_active
            && self.atom_cache.len() != mark.atom_cache
            && self.atom_cache.keys().any(|(e, _)| e.index() > limit)
        {
            return false;
        }
        true
    }

    pub(crate) fn forget_expr_range(
        &mut self,
        mark: &ConceptExprMark,
        first: u32,
        last: u32,
        limit: u32,
    ) {
        for raw in first..=last {
            let e = ExprId::new(raw);
            if !self.expr_sat.is_empty() {
                self.expr_sat.remove(&e);
            }
            if !self.new_auto_locs.is_empty() {
                self.new_auto_locs.remove(&e);
            }
            if !self.deferred_requires.is_empty() {
                self.deferred_requires.remove(&e);
            }
        }
        if self.used_params.len() != mark.used_params {
            self.used_params.retain(|&(e, _), _| e.index() <= limit);
        }
        if self.atom_cache.len() != mark.atom_cache {
            self.atom_cache.retain(|(e, _), _| e.index() <= limit);
        }
    }

    /// Asserts no table on [`ConceptState`] retains a rolled-back [`ExprId`]
    /// above `limit` (WP-5207). Exhaustive over every field.
    #[cfg(debug_assertions)]
    pub(crate) fn assert_no_dangling_expr_ids(&self, limit: u32) {
        let Self {
            sats: _,
            sat_cache: _,
            expr_sat,
            checking: _,
            norm,
            normal_forms: _,
            subsume_cache: _,
            used_params,
            atom_cache,
            member_constraints: _,
            untemplated_requires: _,
            partial_access: _,
            placeholder_locs: _,
            placeholder_arg_locs: _,
            new_auto_locs,
            deferred_requires,
            poisoned: _,
            lambda_constraint: _,
            nested_locals: _,
            counters: _,
        } = self;
        for &e in expr_sat.keys() {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} > {limit} in ConceptState::expr_sat after rollback"
            );
        }
        for &(e, _) in used_params.keys() {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} > {limit} in ConceptState::used_params after rollback"
            );
        }
        for (e, _) in atom_cache.keys() {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} > {limit} in ConceptState::atom_cache after rollback"
            );
        }
        for &e in new_auto_locs.keys() {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} > {limit} in ConceptState::new_auto_locs after rollback"
            );
        }
        for (&e, dr) in deferred_requires {
            assert!(
                e.index() <= limit && dr.pattern.index() <= limit,
                "dangling ExprId ({e:?}, {:?}) > {limit} in ConceptState::deferred_requires",
                dr.pattern
            );
        }
        norm.assert_no_dangling_expr_ids(limit);
    }
}

impl crate::Sema<'_, '_> {
    /// A complete requires-clause `e` ([temp.pre]/9): one naming a pack
    /// outside any expansion (`requires Cs<T>` with a concept template
    /// parameter pack `Cs`, `requires Int<Ts>`) is ill-formed
    /// ([temp.variadic]/12), diagnosed at its begin as "requires clause
    /// contains unexpanded parameter pack" (clang's
    /// `ActOnRequiresClause`) and replaced by an error expression.
    ///
    /// In a lambda's declarator (its template-head's requires-clause or
    /// its trailing one, before the body opens) the packs the lambda
    /// declares are diagnosed so, and an enclosing scope's make the
    /// lambda-expression contain an unexpanded pack, expanded by a pack
    /// expansion around it ([temp.variadic]/5; clang's
    /// `DiagnoseUnexpandedParameterPacks` with the lambda's `LocalPacks`).
    pub fn act_on_requires_clause(&mut self, e: ExprId) -> Option<ExprId> {
        let in_declarator = self.lambdas.last().is_some_and(|top| !top.body_open);
        let unexpanded = if in_declarator {
            self.diagnose_unexpanded_lambda_declarator(e, "requires clause")
        } else {
            self.diagnose_unexpanded_written(e, "requires clause", None)
        };
        if unexpanded || self.has_errors_in(e) {
            return None;
        }
        Some(e)
    }

    /// Checks a constraint-expression where it is written (a concept's
    /// definition or a requires-clause operand; clang's
    /// `CheckConstraintExpression`, [temp.constr.atomic]/3): each atomic
    /// constraint that is not type-dependent must have type `bool`.
    /// Diagnoses at the atom and returns false when one does not.
    pub fn check_constraint_expression(&mut self, e: ExprId) -> bool {
        self.check_constraint_at(e, 0)
    }

    fn check_constraint_at(&mut self, e: ExprId, depth: u32) -> bool {
        use kiln_ast::expr::{BinaryOp, ExprKind};
        let e = self.ignore_paren_imp_casts(e);
        let n = *self.ast.exprs.get(e);
        if depth < 256 {
            match n.kind() {
                ExprKind::BinaryOperator
                    if matches!(self.ast.exprs.binary_op(e), BinaryOp::LAnd | BinaryOp::LOr) =>
                {
                    let [l, r] = self.ast.exprs.operands(e);
                    return self.check_constraint_at(l, depth + 1)
                        && self.check_constraint_at(r, depth + 1);
                }
                ExprKind::ExprWithCleanups => {
                    let o = self.ast.exprs.operand(e);
                    return self.check_constraint_at(o, depth + 1);
                }
                ExprKind::CXXFoldExpr if !self.check_constraint_fold(e) => return false,
                _ => {}
            }
        }
        if self.expr_is_type_dependent(e) || self.has_errors_in(e) {
            return true;
        }
        let ty = self.ety(e);
        if self.is_error_type(ty)
            || self.ast.types.builtin(self.ast.types.canonical(ty).without_quals())
                == Some(kiln_ast::types::BuiltinType::Bool)
        {
            return true;
        }
        let arg = self.ty_arg(ty);
        let d = self.diag(DiagId::sema_non_bool_atomic_constraint, n.loc()).arg(arg);
        self.emit(d);
        false
    }

    /// [temp.constr.normal]/1.5.3: a fold whose pattern contains an
    /// unexpanded concept template parameter pack shall not contain an
    /// unexpanded template parameter pack of another kind (Example 5;
    /// kiln follows the wording, clang 22 accepts, spec/sema-templates.md
    /// §8.2). Diagnosed where the constraint is written.
    fn check_constraint_fold(&mut self, e: ExprId) -> bool {
        use crate::templ::pack::PackOperand;
        use kiln_ast::ids::RawId;
        use kiln_ast::templates::TtpKind;
        let n = *self.ast.exprs.get(e);
        let mut packs = Vec::new();
        for k in [n.a(), n.b()].into_iter().filter_map(ExprId::from_raw) {
            packs.extend(self.unexpanded_packs(PackOperand::Expr(k)));
        }
        let concept = packs.iter().filter(|&&p| self.ttp_kind(p) == TtpKind::Concept).count();
        if concept == 0 || concept == packs.len() {
            return true;
        }
        let d = self.diag(DiagId::sema_fold_constraint_mixed_packs, n.loc());
        self.emit(d);
        false
    }
}
