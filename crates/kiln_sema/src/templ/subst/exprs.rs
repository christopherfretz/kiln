//! Substitution into expressions (spec/sema-templates.md §5.4): an
//! expression that is not type-, value- or instantiation-dependent and
//! has no unexpanded pack is shared with the pattern; otherwise the
//! implicit nodes semantic analysis added are stripped and the
//! expression is rebuilt through the Sema actions the parser calls.

use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{
    BinaryOp, CastKind, DeclRefExtra, ExprFlags, ExprKind, ExprNode, GenericAssoc, GenericControl,
    TypeidOperand, ValueCategory,
};
use kiln_ast::ids::{ArgListId, NnsId, RawId};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::reflect::Reflectee;
use kiln_ast::types::{ArgView, BuiltinType, Nns, TemplateArg, TypeFlags};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_source::Loc;

use super::shared::{ConstraintValue, SharedPlace, first_initializer};
use super::{SubstFail, SubstResult, Substituter};
use crate::class::{ObjectClassQualifier, PatternObject};
use crate::expr::CastStyle;
use crate::init::{InitItem, InitList, InitValue, Initializer};
use crate::templ::args::ArgLookup;
use crate::templ::concepts::sat::ConstraintStep;
use crate::written_refs::Target;

/// Outcome of expanding a `CXXDependentScopeMemberExpr`'s definition-time
/// found set (`TemplateTables::dependent_member_found`, WP-4869 / WP-4920).
enum ExpandedMemberFound {
    /// No recorded found set (or owner resolved to an explicit specialization):
    /// fall back to normal lookup.
    None,
    /// Instantiated definition-time found set.
    Found(crate::lookup::Found),
    /// Every recorded entry was a pack-expanded using-declaration that
    /// instantiated to an empty pack (`[namespace.udecl]`, `[temp.variadic]`).
    EmptyPack,
}

impl Substituter<'_, '_, '_> {
    /// Whether `e` must be rebuilt (§5.4). An expression with no type,
    /// value or instantiation dependence, no unexpanded pack, and no
    /// reference to a template-local declaration ([`kiln_ast::expr::ExprDeps::LOCAL`]) is
    /// shared with the pattern by id; this is the substituter's base case,
    /// so leaves need no rebuild arm (§3.3, §14 Q3).
    pub(crate) fn needs_rebuild(&self, e: ExprId) -> bool {
        self.sema.expr_needs_template_rebuild(e)
    }

    /// Whether `e` (possibly parenthesized and under `&`) is a non-dependent
    /// overload set the substituter forms again per specialization instead
    /// of sharing the pattern's node, carrying the same declarations
    /// ([`Self::clone_shared_overload_set`]):
    /// - one whose naming class is a templated class (`&D::m` in `D<X>`
    ///   naming a member template of a non-dependent base), in every mode:
    ///   the use resolving it checks access with the instantiated naming
    ///   class `D<int>` ([class.access.base]/5, [class.protected]; clang's
    ///   `TransformUnresolvedLookupExpr` transforms the naming class), not
    ///   the pattern's, which no specialization's member derives from;
    /// - one with an element found through a using-declaration of the
    ///   template (`using ns::f; R (*p)(T) = &f;`), in every mode: the use
    ///   resolving it names the instantiation's shadow (spec/ast.md §8.8,
    ///   WP-6763);
    /// - while written references are recorded, one whose written name the
    ///   pattern recorded `DEPENDENT`: a set resolved only by its use
    ///   against a dependent target (an argument of a dependent call, an
    ///   initializer, cast or return of a dependent type, a non-type
    ///   template argument for a dependent parameter; [over.over],
    ///   [temp.deduct.funcaddr]), so the use resolving it records its
    ///   `SpecRef`/`SubstRef` row with the pattern lookup's routes
    ///   (spec/ast.md §18.9.4, §18.16.1, WP-5109).
    pub(super) fn rebuilds_shared_overload_set(&self, e: ExprId) -> bool {
        use kiln_ast::written_refs::{PatternNode, REF_DEPENDENT};
        let x = self.sema.addr_operand(e);
        if self.sema.ast.exprs.get(x).kind() != ExprKind::UnresolvedLookupExpr
            || self.needs_rebuild(x)
        {
            return false;
        }
        if self
            .sema
            .ovl
            .ule_found
            .get(&x)
            .and_then(|f| f.naming)
            .is_some_and(|n| self.sema.in_dependent_class(n))
        {
            return true;
        }
        if self.finds_template_shadow(x) {
            return true;
        }
        let refs = &self.sema.ast.written_refs;
        refs.has_pattern_nodes()
            && refs
                .pattern_entry(PatternNode::Expr(x))
                .is_some_and(|w| refs.get(w).flags & REF_DEPENDENT != 0)
    }

    /// Whether the unresolved name `e` has an element found through a
    /// using-declaration of a template (one that an instantiation
    /// introduces again).
    fn finds_template_shadow(&self, e: ExprId) -> bool {
        self.sema
            .ast
            .unresolved_found_pairs(e)
            .filter_map(|p| p.1)
            .any(|s| self.sema.ast.decls.get(s).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX))
    }

    /// A copy of the non-dependent overload set `c` (see
    /// [`Self::rebuilds_shared_overload_set`]): the same declarations,
    /// qualifier, explicit arguments and lookup provenance, its naming
    /// class instantiated ([`Self::keep_ule_found`]).
    fn clone_shared_overload_set(&mut self, c: ExprId, n: &ExprNode) -> ExprId {
        let name = self.sema.ast.unresolved_name(c);
        let decls = self.sema.ast.unresolved_decls(c);
        let nns = self.sema.ast.templates.expr_nns.get(c).copied();
        let targs = self.sema.ast.templates.expr_targs.get(c).copied();
        self.rebuild_unresolved_lookup(c, name, &decls, n.aux() != 0, nns, targs, n.loc())
    }

    /// Substitutes into the unevaluated operand `e` of `sizeof`,
    /// `alignof`, `noexcept` or an expression trait ([expr.context]/1):
    /// rebuilt inside an unevaluated context, as the parser builds it, so
    /// the functions it names are not odr-used (and not instantiated).
    pub(crate) fn unevaluated_operand(&mut self, e: ExprId) -> SubstResult<ExprId> {
        self.sema.enter_unevaluated();
        let r = self.expr(e);
        self.sema.exit_unevaluated();
        r
    }

    /// Substitutes into a constraint-expression along its normalization
    /// spine ([temp.constr.normal]/1): parenthesized sub-expressions and
    /// `&&`/`||` combinators are rebuilt with
    /// [`crate::Sema::act_on_constraint_binary`] so no operator lookup or
    /// candidate set is recorded on the spine, while atomic constraints go
    /// through [`Self::expr`].
    ///
    /// Where the satisfaction is decided at once (a nested requirement), the
    /// operands are checked in order: what the second names is needed for
    /// constant evaluation only if the first does not decide
    /// ([temp.constr.op]/2, /3).
    pub(crate) fn constraint_expr(&mut self, e: ExprId) -> SubstResult<ExprId> {
        self.constraint_operand(e, false).map(|(x, _)| x)
    }

    /// [`Self::constraint_expr`] for `e` or an operand of its spine, with its
    /// value if `wanted` and its satisfaction is being decided.
    fn constraint_operand(
        &mut self,
        e: ExprId,
        wanted: bool,
    ) -> SubstResult<(ExprId, ConstraintValue)> {
        let deciding = self.sema.in_unevaluated() && self.sema.in_constant_expression();
        if !self.needs_rebuild(e) {
            if !deciding {
                return Ok((self.expr(e)?, ConstraintValue::Unknown));
            }
            let x = self.unevaluated_operand(e)?;
            let value = self.sema.note_shared_constraint(x, wanted);
            return Ok((x, value));
        }
        self.check_stack(|s| s.sema.ast.exprs.get(e).loc())?;
        let loc = self.sema.ast.exprs.get(e).loc();
        match self.sema.constraint_step(e) {
            ConstraintStep::Paren(o) => {
                let (o, value) = self.constraint_operand(o, wanted)?;
                let end = self.sema.ast.exprs.end_loc(e).unwrap_or(loc);
                let r = self.sema.act_on_paren(o, loc, end);
                self.inherit_written_extent(e, r);
                Ok((r, value))
            }
            // Made again with the requirement.
            ConstraintStep::Cast(o) => self.constraint_operand(o, wanted),
            ConstraintStep::Operator(op, l, r) => {
                let (l, first) = self.constraint_operand(l, true)?;
                let (r, value) = if deciding && !first.needs_second(op) {
                    (self.unevaluated_operand(r)?, first)
                } else {
                    self.constraint_operand(r, wanted)?
                };
                let x = self.sema.act_on_constraint_binary(op, l, r, loc);
                self.inherit_written_extent(e, x);
                if self.sema.is_err_expr(x) {
                    return Err(SubstFail);
                }
                Ok((x, value))
            }
            ConstraintStep::Atom => {
                let x = self.expr(e)?;
                let value = if deciding && wanted {
                    self.sema.atomic_constraint_value(x)
                } else {
                    ConstraintValue::Unknown
                };
                Ok((x, value))
            }
        }
    }

    /// Single written (non-default) argument of a non-list `CXXConstructExpr`,
    /// or `None` for any other expression.
    fn single_written_construct_arg(&self, e: ExprId) -> Option<ExprId> {
        let ast = &self.sema.ast;
        let ex = &ast.exprs;
        if ex.get(e).kind() != ExprKind::CXXConstructExpr || ex.construct_info(e).list {
            return None;
        }
        let mut it = ast
            .lists
            .iter::<ExprId>(ex.construct_args(e))
            .take_while(|&a| ex.get(a).kind() != ExprKind::CXXDefaultArgExpr);
        let arg = it.next()?;
        it.next().is_none().then_some(arg)
    }

    /// Whether `CXXBindTemporaryExpr` `e` binds a temporary produced by an
    /// implicit conversion or single-argument implicit construction that
    /// [`Self::strip_shared_implicit`] is stripping (as opposed to a written
    /// temporary such as `CXXTemporaryObjectExpr` or a `CallExpr`, which is
    /// shared as-is and must keep its temporary binding).
    fn is_shared_implicit_bind(&self, mut e: ExprId) -> bool {
        let ex = &self.sema.ast.exprs;
        while ex.get(e).kind() == ExprKind::CXXBindTemporaryExpr {
            e = ex.operand(e);
        }
        matches!(ex.get(e).kind(), ExprKind::ImplicitCastExpr | ExprKind::MaterializeTemporaryExpr)
            || self.single_written_construct_arg(e).is_some()
    }

    /// Strips implicit conversion, temporary-materialization, and single-arg
    /// implicit construction wrappers from a non-dependent pattern expression
    /// before sharing it, so a rebuilt enclosing action (initialization, call,
    /// operator, cast, `new`, `return`) re-analyzes the operand as written
    /// rather than an already-converted value (WP-4864).
    ///
    /// Keeps `ConstantExpr`, `ExprWithCleanups`, and `CXXBindTemporaryExpr`
    /// around written expressions intact, because the shared inner expression
    /// is not rebuilt to re-attach them.
    fn strip_shared_implicit(&self, mut e: ExprId) -> ExprId {
        let ex = &self.sema.ast.exprs;
        loop {
            match ex.get(e).kind() {
                ExprKind::ImplicitCastExpr => {
                    e = self.udc_object(e).unwrap_or_else(|| ex.operand(e));
                }
                ExprKind::MaterializeTemporaryExpr => {
                    e = ex.operand(e);
                }
                ExprKind::CXXBindTemporaryExpr if self.is_shared_implicit_bind(e) => {
                    e = ex.operand(e);
                }
                ExprKind::CXXConstructExpr => {
                    let Some(arg) = self.single_written_construct_arg(e) else {
                        return e;
                    };
                    e = arg;
                }
                _ => return e,
            }
        }
    }

    /// Where the shared expression `e`, which is `written` without its
    /// implicit conversions ([`Self::strip_shared_implicit`]), stands in the
    /// expression whose operands are being substituted.
    fn shared_place(&self, written: ExprId, e: ExprId) -> SharedPlace {
        let ex = &self.sema.ast.exprs;
        let parent = self.parent_expr;
        if ex.get(e).kind() != ExprKind::CXXBindTemporaryExpr {
            let callee = parent.is_some_and(|p| {
                matches!(ex.get(p).kind(), ExprKind::CallExpr | ExprKind::CXXMemberCallExpr)
                    && ex.callee(p) == written
            });
            return if callee { SharedPlace::Callee } else { SharedPlace::Initializer };
        }
        let mut m = written;
        // Whether a conversion takes the temporary as it is.
        let mut argument = false;
        while m != e {
            match ex.get(m).kind() {
                ExprKind::CXXConstructExpr => {
                    let Some(arg) = self.single_written_construct_arg(m) else {
                        return SharedPlace::Initializer;
                    };
                    argument = true;
                    m = arg;
                }
                ExprKind::MaterializeTemporaryExpr | ExprKind::CXXBindTemporaryExpr => {
                    m = ex.operand(m);
                }
                // A qualification or derived-to-base conversion.
                ExprKind::ImplicitCastExpr if self.udc_object(m).is_none() => {
                    argument = true;
                    m = ex.operand(m);
                }
                _ => return SharedPlace::Operand,
            }
        }
        let Some(parent) = parent else { return SharedPlace::Initializer };
        let kind = ex.get(parent).kind();
        // clang substitutes a list as it is written, without conversions.
        if argument && kind != ExprKind::InitListExpr {
            return SharedPlace::Initializer;
        }
        let mut kids = Vec::new();
        ex.children_into(parent, &self.sema.ast.lists, &mut kids);
        // The first child of an operator call is the operator function.
        let operands = first_initializer(kind) + usize::from(kind == ExprKind::CXXOperatorCallExpr);
        if kids.iter().take(operands).any(|&k| k == written) {
            SharedPlace::Operand
        } else {
            SharedPlace::Initializer
        }
    }

    /// Substitutes into `e`.
    #[allow(
        clippy::too_many_lines,
        reason = "handles shared fast path, FP scopes, and written-ref/attempt bookkeeping"
    )]
    pub fn expr(&mut self, e: ExprId) -> SubstResult<ExprId> {
        let written = e;
        let e = if self.needs_rebuild(e) { e } else { self.strip_shared_implicit(e) };
        // A non-dependent overloaded member access (`M(1).f` called with
        // dependent arguments) is formed again too: resolving its call
        // consumes the overload set it records, so the pattern's node
        // cannot be shared between specializations (clang's
        // `TransformUnresolvedMemberExpr`).
        if !self.needs_rebuild(e)
            && self.sema.member_overload_operand(e).is_none()
            && !self.dealiased_in_expansion(e)
            && !self.rebuilds_shared_overload_set(e)
        {
            if self.lambda_bodies > 0 {
                self.note_shared_captures(e);
            }
            // A temporary the pattern's declaration extended is copied
            // for the instantiated one (WP-3271).
            let e = match self.extending_init {
                0 => e,
                _ => self.sema.unshare_temporaries(e).unwrap_or(e),
            };
            let place = self.shared_place(written, e);
            self.sema.mark_shared_referenced(e, place);
            self.sema.note_shared_consteval_only(e);
            self.sema.note_shared_throws(e);
            self.sema.reissue_designator_warnings(e);
            self.sema.note_shared_temporaries(e);
            return Ok(e);
        }
        self.check_stack(|s| s.sema.ast.exprs.get(e).loc())?;
        // The rest of an expression whose computation failed quietly: what
        // it would instantiate must not depend on the failure.
        if self.sema.trait_computation_void() {
            return Err(SubstFail);
        }
        self.sema.subst_expr_depth += 1;
        // An operation keeps its pattern's rounding mode and FP environment
        // (clang's `TreeTransform` sets `CurFPFeatures` from the pattern node).
        let exprs = &mut self.sema.ast.exprs;
        let round = exprs.round_scope;
        let fp_env = exprs.fp_env_scope;
        let scoped = (round.is_some()
            || fp_env
            || !exprs.cold.fp_round.is_empty()
            || !exprs.cold.fp_env.is_empty())
            && exprs.get(e).kind().may_fp_env();
        if scoped {
            exprs.round_scope = exprs.fp_round(e);
            exprs.fp_env_scope = exprs.fp_env(e);
        }
        // A dependent name's resolution in this specialization (spec/ast.md
        // §18.9): one test of the switch while nothing is recorded.
        let written = self.sema.written_spec_errors();
        let carry_mark = if written.is_some() {
            self.sema.attempt_carry_mark()
        } else {
            crate::written_specs::CarryLookupMark::default()
        };
        let saved_expr_nns = if written.is_some() { self.subst_expr_nns.take() } else { None };
        let saved_callee_noted = self.callee_noted.take();
        let saved_parent = self.parent_expr.replace(e);
        let saved_arrow = std::mem::take(&mut self.sema.written_walk_prov.applied_arrow);
        let saved_root = self.sema.written_walk_prov.relooked_root.take();
        let r = if self.written_locs && self.writes_template_args(e) {
            // Its template arguments are written after its name, inside
            // it (spec/sema-templates.md §5.8).
            let at = self.sema.ast.exprs.get(e).loc();
            let from = self.sema.ast.templates.expr_begin.get(e).copied().unwrap_or(at);
            self.written_expr_scope_from(e, (at, from), |s| s.expr_node(e))
        } else {
            self.expr_node(e)
        };
        let expr_nns = if written.is_some() {
            let n = self.subst_expr_nns.take().filter(|(p, _)| *p == e).map(|(_, n)| n);
            self.subst_expr_nns = saved_expr_nns;
            n
        } else {
            None
        };
        // Put the caller's note back, not `Unapplied`: a member access applies
        // its `->` before its class is complete, and instantiating that class
        // comes here for the expressions in it (WP-6033).
        let arrow = std::mem::replace(&mut self.sema.written_walk_prov.applied_arrow, saved_arrow);
        let oper_ops = self.oper_operands.take().filter(|(p, _, _)| *p == e);
        if let Ok(r) = r {
            self.inherit_written_extent(e, r);
            if r != e
                && self.sema.ast.written_refs.subst_keys_on()
                && self.sema.in_template()
                && !self.sema.is_err_expr(r)
                && self
                    .sema
                    .ast
                    .written_refs
                    .pattern_entry(kiln_ast::written_refs::PatternNode::ExprRow(r))
                    .is_none()
                && let Some((src_node, entry)) = self
                    .sema
                    .ast
                    .written_refs
                    .pattern_entry(kiln_ast::written_refs::PatternNode::ExprRow(e))
                    .map(|id| (kiln_ast::written_refs::PatternNode::ExprRow(e), id))
                    .or_else(|| {
                        self.sema
                            .ast
                            .written_refs
                            .pattern_entry(kiln_ast::written_refs::PatternNode::Expr(e))
                            .map(|id| (kiln_ast::written_refs::PatternNode::Expr(e), id))
                    })
                    .or_else(|| {
                        self.sema
                            .ast
                            .written_refs
                            .pattern_entry(kiln_ast::written_refs::PatternNode::Oper(e, 0))
                            .map(|id| (kiln_ast::written_refs::PatternNode::Oper(e, 0), id))
                    })
            {
                let dst = kiln_ast::written_refs::PatternNode::ExprRow(r);
                self.sema.ast.written_refs.note_pattern_node(dst, entry);
                let head = self
                    .sema
                    .ast
                    .written_refs
                    .pattern_head(src_node)
                    .unwrap_or_else(|| self.sema.ast.exprs.get(e).loc());
                if head.is_valid() {
                    self.sema.ast.written_refs.note_pattern_head(dst, head);
                }
            }
            if r != e
                && self.sema.ast.written_refs.subst_keys_on()
                && self.sema.in_template()
                && !self.sema.is_err_expr(r)
                && self
                    .sema
                    .ast
                    .written_refs
                    .pattern_entry(kiln_ast::written_refs::PatternNode::ExprType(r))
                    .is_none()
                && let Some(entry) = self
                    .sema
                    .ast
                    .written_refs
                    .pattern_entry(kiln_ast::written_refs::PatternNode::ExprType(e))
            {
                let dst = kiln_ast::written_refs::PatternNode::ExprType(r);
                self.sema.ast.written_refs.note_pattern_node(dst, entry);
                if let Some(head) = self
                    .sema
                    .ast
                    .written_refs
                    .pattern_head(kiln_ast::written_refs::PatternNode::ExprType(e))
                {
                    self.sema.ast.written_refs.note_pattern_head(dst, head);
                }
            }
        }
        if scoped {
            self.sema.ast.exprs.round_scope = round;
            self.sema.ast.exprs.fp_env_scope = fp_env;
        }
        self.sema.subst_expr_depth -= 1;
        // `callee` noted this node's rebuild already (an uncalled name that
        // stayed an overload set): one substitution is one reach (WP-5126).
        self.parent_expr = saved_parent;
        let noted = std::mem::replace(&mut self.callee_noted, saved_callee_noted);
        if let Some(errors) = written {
            if let Ok(r) = r {
                let dup = noted == Some((e, r));
                let kept_expr =
                    !dup && self.sema.note_written_spec_expr(e, r, expr_nns, carry_mark);
                let ops = oper_ops.as_ref().map(|(_, buf, n)| &buf[..*n as usize]);
                let kept_oper =
                    !dup && self.sema.note_written_spec_oper(e, r, ops, arrow, carry_mark);
                let mut leftover = self.sema.take_expr_attempts(r);
                // A `->` chain re-formed for a non-dependent access (no
                // operator pattern node took it above).
                let chain = self.sema.take_arrow_chain_attempts(r);
                self.sema.merge_attempts(&mut leftover, chain);
                if !leftover.is_empty() {
                    if self.sema.has_local_attempt_sink() {
                        self.sema.propagate_selection_attempts(leftover);
                    } else if let Some(place) = self.sema.expr_row_performer(e) {
                        self.sema.attach_selection_attempts(place, leftover);
                    } else {
                        self.sema.propagate_selection_attempts(leftover);
                    }
                }
                self.sema.finish_carry_node(carry_mark, kept_expr || kept_oper);
            } else {
                self.sema.note_written_spec_failed(e, errors);
                self.sema.finish_carry_node(carry_mark, false);
            }
        }
        self.sema.written_walk_prov.relooked_root = saved_root;
        let r = r?;
        self.sema.note_inst_consteval_only(e, r);
        if self.sema.is_err_expr(r) {
            return Err(SubstFail);
        }
        self.keep_template_kw(e, r);
        Ok(r)
    }

    /// Rebuilds pattern call `e` with `build`, noting it in
    /// `recovered_call` when it fails where clang builds a `RecoveryExpr`
    /// (spec/sema.md §1.2).
    fn recovering_call(&mut self, e: ExprId, build: impl FnOnce(&mut Self) -> ExprId) -> ExprId {
        let outer = self.sema.call_recovery.take();
        let r = build(self);
        let depth = self.sema.inst.stack.len();
        if self.sema.call_recovery.is_some_and(|(d, _)| d == depth) {
            if self.sema.is_err_expr(r) {
                self.recovered_call = Some(e);
            }
        } else {
            self.sema.call_recovery = outer;
        }
        r
    }

    /// `C<X>::m` (a `DependentScopeDeclRefExpr` with qualifier `nns`) while
    /// rebuilding in the current instantiation ([`Substituter::ci_rebuild`]):
    /// rebuilds `nns` via [`Sema::rebuild_ci_nns_info`]. When `nns` resolves
    /// to an entered current instantiation or a concrete (non-dependent)
    /// class/enumeration and lookup there finds `m`, builds the id-expression
    /// (or member template-id via [`Substituter::ci_member_template_id`]) the
    /// class itself would form ([temp.dep.type]/1, /6). When `nns` rebuilds to
    /// a still-dependent qualifier (for example an unentered dependent member
    /// class `C<T>::In::` or a member alias `C<T>::TrD::`), keeps a
    /// `DependentScopeDeclRefExpr` on the rebuilt qualifier so it matches the
    /// in-class declaration and preserves its written-reference link. `None`
    /// when `nns` neither resolves nor changes.
    fn ci_member_ref(
        &mut self,
        e: ExprId,
        qual: DeclId,
        nns: NnsId,
        name: DeclName,
        (begin, loc): (Loc, Loc),
        callee: bool,
    ) -> SubstResult<Option<ExprId>> {
        let Some(ci) = self.sema.rebuild_ci_nns_info(nns, qual, begin, true, 0) else {
            return Ok(None);
        };
        match ci {
            crate::decl::CiNns::Lookup(ctx, rebuilt_nns) => {
                let found =
                    self.sema.lookup_qualified_dn(ctx, name, crate::lookup::LookupKind::Ordinary);
                if !found.decls.is_empty() {
                    if let Some(l) = self.sema.ast.templates.expr_targs.get(e).copied() {
                        if let Some(t) = found.decls.iter().find_map(|&x| self.sema.template_of(x))
                            && let Some(r) = self.ci_member_template_id(
                                e,
                                (ctx, rebuilt_nns),
                                (t, name),
                                l,
                                (begin, loc),
                                callee,
                            )
                        {
                            return Ok(Some(r));
                        }
                    } else {
                        let q = crate::using::Qualifier { ctx, nns: rebuilt_nns, loc: begin };
                        return Ok(Some(self.sema.act_on_id_expression_dn(name, loc, Some(q))));
                    }
                }
                if rebuilt_nns == nns {
                    return Ok(None);
                }
                let targs = match self.sema.ast.templates.expr_targs.get(e).copied() {
                    Some(l) => Some(self.args(l, loc)?),
                    None => None,
                };
                let r = self.sema.act_dependent_scope_ref(rebuilt_nns, name, targs, begin, loc);
                self.keep_template_kw(e, r);
                Ok(Some(r))
            }
            crate::decl::CiNns::Dependent(rebuilt_nns) => {
                let targs = match self.sema.ast.templates.expr_targs.get(e).copied() {
                    Some(l) => Some(self.args(l, loc)?),
                    None => None,
                };
                let r = self.sema.act_dependent_scope_ref(rebuilt_nns, name, targs, begin, loc);
                self.keep_template_kw(e, r);
                Ok(Some(r))
            }
            crate::decl::CiNns::Error => Err(SubstFail),
        }
    }

    /// `pack...[index]` while rebuilding in the current instantiation
    /// ([`Substituter::ci_rebuild`], [expr.prim.pack.index]): no pack is
    /// expanded; the index is rebuilt (`Ns...[D<Ns...>::M]` as
    /// `Ns...[M]`, [temp.over.link]/5). As clang, whose rebuilt index
    /// stays instantiation-dependent through its qualifier and so is not
    /// converted, an index the rebuild leaves value-independent
    /// (`Ns...[D<Ns...>::K]` with `K = 1`) keeps the pack index as
    /// written, which then matches no in-class `Ns...[K]` (WP-1169).
    fn ci_pack_indexing_expr(&mut self, e: ExprId, loc: Loc, end: Loc) -> SubstResult<ExprId> {
        let n = *self.sema.ast.exprs.get(e);
        let pattern = ExprId::from_raw(n.a()).ok_or(SubstFail)?;
        let old = ExprId::from_raw(n.b()).ok_or(SubstFail)?;
        let index = self.expr(old)?;
        if index == old || !self.ci_index_value_dependent(index) {
            return Ok(e);
        }
        Ok(self.sema.act_pack_indexing(pattern, loc, index, end))
    }

    /// Whether rebuilt pack index `e` is value-dependent other than
    /// through the written `C<X>::` qualifiers it keeps as sugar: a
    /// `sizeof`/`alignof` of a type whose canonical type is not dependent
    /// (`sizeof(typename D<Ns...>::T)` with `T = int`) is not, as clang's
    /// elaborated type is only instantiation-dependent there
    /// ([`Substituter::ci_pack_indexing_expr`]).
    fn ci_index_value_dependent(&self, e: ExprId) -> bool {
        let n = *self.sema.ast.exprs.get(e);
        let sub = |r: u32| ExprId::from_raw(r);
        match n.kind() {
            ExprKind::UnaryExprOrTypeTraitExpr if n.has(ExprFlags::ARG_IS_TYPE) => {
                self.sema.ast.exprs.trait_type_arg(e).is_none_or(|t| {
                    let c = self.sema.ast.types.canonical(t);
                    self.sema.is_dependent_type(c)
                })
            }
            ExprKind::BinaryOperator => {
                [n.a(), n.b()].into_iter().filter_map(sub).any(|x| self.ci_index_value_dependent(x))
            }
            ExprKind::ParenExpr | ExprKind::ImplicitCastExpr => {
                sub(n.a()).is_none_or(|x| self.ci_index_value_dependent(x))
            }
            _ => self.sema.expr_is_value_dependent(e),
        }
    }

    /// `C<X>::template f<A>` (`e`, with written arguments `l`) naming the
    /// member template `t` of the current instantiation `ctx`, rebuilt
    /// in it ([temp.dep.type]/1, [temp.names]/5): the arguments rebuilt,
    /// then the template-id the parser forms for `C::template f<A>`
    /// inside the class -- a variable template's value, or a function
    /// template's overload set (with the name's other overloads, resolved
    /// to its one specialization when not called) keeping the qualifier
    /// `nns`. Its profile is then the in-class qualified template-id's,
    /// and differs from the unqualified `f<A>`'s, which keeps no
    /// qualifier ([temp.over.link]/5; clang's
    /// `CurrentInstantiationRebuilder` over
    /// `TransformDependentScopeDeclRefExpr`, WP-1169). `None` when the
    /// rebuild fails: the name stays dependent.
    fn ci_member_template_id(
        &mut self,
        e: ExprId,
        (ctx, nns): (DeclId, NnsId),
        (t, name): (DeclId, DeclName),
        l: ArgListId,
        (begin, loc): (Loc, Loc),
        callee: bool,
    ) -> Option<ExprId> {
        let id = name.as_ident()?;
        let l = self.args(l, loc).ok()?;
        let args = self.sema.ast.types.args(l).to_vec();
        let tn = self.sema.template_name_for(t);
        let x = match self.sema.act_template_id(tn, &args, loc, loc) {
            Ok(crate::templ::actions::TemplateIdRef::Value(x)) => {
                if self.sema.kind_of(t) == DeclKind::VarTemplate {
                    self.sema.note_var_template_id_shadow(x, id, Some(ctx), t);
                }
                x
            }
            Ok(crate::templ::actions::TemplateIdRef::Overload(x)) => {
                let x = self.sema.widen_function_template_id(x, id, Some(ctx));
                self.sema.set_template_id_begin(x, begin, loc);
                self.sema.set_template_id_qualifier(x, nns);
                self.keep_template_kw(e, x);
                return Some(if callee { x } else { self.sema.resolve_single_template_id(x) });
            }
            _ => return None,
        };
        self.sema.set_template_id_begin(x, begin, loc);
        self.sema.set_template_id_qualifier(x, nns);
        Some(x)
    }

    /// A name written `N::template x<A>` that is still unresolved after
    /// substitution keeps its `template` keyword (clang's
    /// `TransformDependentScopeDeclRefExpr` / `TransformUnresolvedLookupExpr`
    /// pass the `TemplateKWLoc` on); a resolved `DeclRefExpr` does not
    /// (WP-308).
    fn keep_template_kw(&mut self, e: ExprId, r: ExprId) {
        if r != e
            && let Some(&kw) = self.sema.ast.templates.template_kw.get(e)
            && matches!(
                self.sema.ast.exprs.get(r).kind(),
                ExprKind::UnresolvedLookupExpr | ExprKind::DependentScopeDeclRefExpr
            )
        {
            let _ = self.sema.ast.templates.template_kw.insert(r, kw);
        }
    }

    /// Substitutes into an optional expression.
    pub fn opt_expr(&mut self, e: Option<ExprId>) -> SubstResult<Option<ExprId>> {
        e.map(|e| self.expr(e)).transpose()
    }

    /// Substitutes into the expressions of list `l` (default arguments
    /// of a call are dropped: the rebuilt call adds its own).
    fn expr_list(&mut self, l: kiln_ast::ids::ListId) -> SubstResult<Vec<ExprId>> {
        let mut v: Vec<ExprId> = self.sema.ast.lists.iter::<ExprId>(l).collect();
        if let Some(i) =
            v.iter().position(|&x| self.sema.ast.exprs.get(x).kind() == ExprKind::CXXDefaultArgExpr)
        {
            v.truncate(i);
        }
        self.expand_exprs(&v)
    }

    /// The arguments of a call: a braced-init-list argument becomes a
    /// braced argument again ([`crate::Sema::act_on_braced_arg`]), which
    /// the call list-initializes its parameter from (a dependent call
    /// keeps it as written, [`crate::Sema::dependent_init_list`]).
    fn call_arg_list(&mut self, l: kiln_ast::ids::ListId) -> SubstResult<Vec<ExprId>> {
        let v: Vec<ExprId> = self.sema.ast.lists.iter::<ExprId>(l).collect();
        if !v.iter().any(|&x| self.braced_source(x).is_some() || self.braced_pattern(x).is_some()) {
            return self.expr_list(l);
        }
        self.braced_args(v)
    }

    /// The written initializers of the parenthesized aggregate
    /// initialization `p` (clang `getUserSpecifiedInitExprs`), braced ones
    /// braced arguments again, as [`Self::call_arg_list`]. The trailing
    /// subobjects the initialization filled are implicit
    /// ([dcl.init.general]/16.6.2.2): a `CXXDefaultInitExpr` (the default
    /// member initializer) or an `ImplicitValueInitExpr`, never a written
    /// argument, which the rebuilt initialization fills again in its own
    /// context (the source-location builtins of a default member
    /// initializer name the instantiation's function).
    fn paren_list_args(&mut self, p: ExprId) -> SubstResult<Vec<ExprId>> {
        let l = self.sema.ast.exprs.paren_list_inits(p);
        let mut v: Vec<ExprId> = self.sema.ast.lists.iter::<ExprId>(l).collect();
        while v.last().is_some_and(|&x| {
            matches!(
                self.sema.ast.exprs.get(x).kind(),
                ExprKind::CXXDefaultInitExpr | ExprKind::ImplicitValueInitExpr
            )
        }) {
            v.pop();
        }
        if !v.iter().any(|&x| self.braced_source(x).is_some() || self.braced_pattern(x).is_some()) {
            return self.expand_exprs(&v);
        }
        self.braced_args(v)
    }

    /// The rebuild of [`Self::call_arg_list`] for an argument list holding a
    /// braced argument (or a braced pack expansion), up to the first
    /// `CXXDefaultArgExpr`.
    fn braced_args(&mut self, v: Vec<ExprId>) -> SubstResult<Vec<ExprId>> {
        let mut out = Vec::with_capacity(v.len());
        for x in v {
            if self.sema.ast.exprs.get(x).kind() == ExprKind::CXXDefaultArgExpr {
                break;
            }
            if let Some(p) = self.braced_pattern(x) {
                let ellipsis = self.sema.ast.exprs.get(x).loc();
                match self.expand_expr_pattern(p, Some(ellipsis), false, |s| s.init_list(p))? {
                    crate::templ::pack::Expansion::Elements(ls) => {
                        out.extend(ls.into_iter().map(|il| self.sema.act_on_braced_arg(il)));
                    }
                    crate::templ::pack::Expansion::Unexpanded(il) => {
                        let e = self.sema.act_on_braced_arg(il);
                        out.push(self.sema.act_pack_expansion(e, ellipsis));
                    }
                }
                continue;
            }
            match self.braced_source(x) {
                Some(b) => {
                    let il = self.braced_list(b)?;
                    out.push(self.sema.act_on_braced_arg(il));
                }
                None => out.extend(self.expand_exprs(&[x])?),
            }
        }
        Ok(out)
    }

    /// The braced-init-list pattern of `x` when `x` is the pack expansion
    /// `{a, b}...` ([temp.variadic]/5.4: the pattern of an
    /// initializer-list expansion is an *initializer-clause*).
    fn braced_pattern(&self, x: ExprId) -> Option<ExprId> {
        crate::templ::pack::expr_pattern(self.sema, x)
            .filter(|&p| self.sema.ast.exprs.get(p).kind() == ExprKind::InitListExpr)
    }

    /// The node that keeps the braced-init-list an analyzed operand `x` was
    /// initialized from ([`crate::Sema::list_source`]). The rebuilt operand
    /// is that list again, initialized anew (clang `TransformInitializer`
    /// reverting to the syntactic form).
    pub(crate) fn braced_source(&self, x: ExprId) -> Option<ExprId> {
        self.sema.list_source(x)
    }

    /// The braced-init-list of [`Self::braced_source`] result `b`.
    pub(crate) fn braced_list(&mut self, b: ExprId) -> SubstResult<InitList> {
        let ex = &self.sema.ast.exprs;
        if ex.get(b).kind() == ExprKind::CXXConstructExpr {
            let at = ex.get(b).loc();
            let end = ex.end_loc(b).unwrap_or(at);
            return self.construct_list(b, at, end);
        }
        if ex.is_braced_element(b) {
            let (lbrace, x) = (ex.get(b).loc(), ex.operand(b));
            let rbrace = ex.end_loc(b).unwrap_or(lbrace);
            let items = self.init_items(&[x])?;
            return Ok(InitList { items, lbrace, rbrace, kept: true });
        }
        self.init_list(b)
    }

    /// A parenthesized aggregate initialization `T(a, b)` ([dcl.init.general]
    /// /16.6.2.2, P0960) as an operand: formed again as the explicit type
    /// conversion of `ty` from the substituted explicit initializers
    /// ([expr.type.conv]/2), which redoes the initialization (the
    /// resolved one is not reused: an instantiation-dependent operand may
    /// convert differently).
    fn paren_list_init(
        &mut self,
        p: ExprId,
        ty: QualType,
        loc: Loc,
        end: Loc,
        cast_place: Option<crate::performer::Performer>,
    ) -> SubstResult<ExprId> {
        let begin = self.sema.ast.templates.expr_begin.get(p).copied();
        let open = begin.unwrap_or(Loc::INVALID);
        let args = self.paren_list_args(p)?;
        let r = self.sema.with_selection_place(cast_place, |s| match args.as_slice() {
            [a] if !s.is_braced_arg(*a) => s.act_on_cast(CastStyle::Functional, ty, *a, loc, end),
            _ => s.act_on_paren_list_cast(ty, &args, loc, open, end),
        });
        Ok(match begin {
            Some(b) => self.sema.keep_paren_list_begin(r, b),
            None => r,
        })
    }

    #[allow(clippy::too_many_lines, reason = "one arm per expression kind, as TreeTransform")]
    fn expr_node(&mut self, e: ExprId) -> SubstResult<ExprId> {
        fn ex<'x>(s: &'x Substituter<'_, '_, '_>) -> &'x kiln_ast::expr::ExprArena {
            &s.sema.ast.exprs
        }
        let n = *self.sema.ast.exprs.get(e);
        let loc = n.loc();
        let end = self.sema.ast.exprs.end_loc(e).unwrap_or(loc);
        let k = n.kind();
        match k {
            // An implicit user-defined conversion through a conversion
            // function is redone from its object (clang
            // `CastExpr::getSubExprAsWritten`): the call names a
            // specialization of a conversion function template by the
            // pattern's `operator T`, whose `T` is the member template's
            // own parameter, not the enclosing instantiation's
            // ([temp.deduct.conv]; WP-563).
            ExprKind::ImplicitCastExpr if let Some(o) = self.udc_object(e) => self.expr(o),
            // Implicit nodes are rebuilt by the actions (§5.4).
            ExprKind::ImplicitCastExpr
            | ExprKind::ConstantExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::ExprWithCleanups => {
                let o = ex(self).operand(e);
                self.expr(o)
            }
            ExprKind::SubstNonTypeTemplateParmExpr => {
                let r = ex(self).subst_replacement(e);
                self.expr(r)
            }
            ExprKind::DeclRefExpr => self.subst_decl_ref_expr(e, n, loc),
            // Named in the instantiated context (clang
            // `TransformPredefinedExpr`).
            ExprKind::SourceLocExpr => {
                let kind = ex(self).source_loc_kind(e);
                Ok(self.sema.act_on_source_loc_expr(kind, loc, end))
            }
            ExprKind::PredefinedExpr => {
                let kind = ex(self).predefined_kind(e);
                Ok(self.sema.act_on_predefined_expr(kind, loc))
            }
            ExprKind::ParenExpr => {
                let o = ex(self).operand(e);
                let o = self.expr(o)?;
                Ok(self.sema.act_on_paren(o, loc, end))
            }
            ExprKind::UnaryOperator => {
                let op = ex(self).unary_op(e);
                let o = ex(self).operand(e);
                let callee = std::mem::take(&mut self.as_callee);
                // `&C::m` stays the qualified name, not `this->C::m`
                // (`Sema::act_on_id_expression_in`).
                let addr = op == kiln_ast::expr::UnaryOp::AddrOf
                    && match self.sema.ast.exprs.get(o).kind() {
                        ExprKind::DeclRefExpr => {
                            ex(self).decl_ref_extra(o).is_some_and(|x| x.qualifier.is_some())
                        }
                        // `&C<T>::template f<U>`, `&B::f<T>`: a pointer to
                        // member once resolved ([class.protected]).
                        ExprKind::DependentScopeDeclRefExpr => true,
                        ExprKind::UnresolvedLookupExpr => {
                            self.sema.ast.templates.expr_nns.get(o).is_some()
                        }
                        // `&D::m` naming a member from a dependent
                        // using-declarator (`using T::m;`).
                        ExprKind::CXXDependentScopeMemberExpr => {
                            ExprId::from_raw(self.sema.ast.exprs.get(o).a()).is_none()
                                && self.sema.ast.templates.expr_nns.get(o).is_some()
                        }
                        _ => false,
                    };
                let pat_o = o;
                let saved = std::mem::replace(&mut self.sema.address_operand, addr);
                // Forward `as_callee` through one unary `&` (e.g. `(&t<T>)(x)`
                // or `(&C::template sf<T>)(x)`), not through nested unary ops.
                let pass_callee = callee
                    && op == kiln_ast::expr::UnaryOp::AddrOf
                    && self.sema.ast.exprs.get(self.sema.ignore_parens(o)).kind()
                        != ExprKind::UnaryOperator;
                let saved_callee = std::mem::replace(&mut self.as_callee, pass_callee);
                let o = self.expr(o);
                self.as_callee = saved_callee;
                self.sema.address_operand = saved;
                let o = o?;
                let place = self.sema.expr_row_performer(e).or_else(|| {
                    (op == kiln_ast::expr::UnaryOp::AddrOf)
                        .then(|| self.sema.expr_row_performer(pat_o))
                        .flatten()
                });
                self.sema.oper_override = self.oper_rebuild_set(e);
                let trapped = self.sema.sfinae_errors();
                let r = self.sema.with_selection_place(place, |s| s.act_on_unary(op, o, loc));
                self.sema.oper_override = None;
                if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(r) {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                self.note_oper_operands(e, &[o]);
                Ok(r)
            }
            ExprKind::BinaryOperator => {
                let op = ex(self).binary_op(e);
                let [l, r] = ex(self).operands(e);
                self.binary(e, op, l, r, loc)
            }
            ExprKind::CompoundAssignOperator => {
                let op = ex(self).binary_op(e);
                let l = ExprId::new(n.a());
                let r = ex(self).compound_assign(e).rhs;
                self.binary(e, op, l, r, loc)
            }
            ExprKind::ConditionalOperator => {
                let c = ExprId::new(n.a());
                let [t, f] = ex(self).cond_arms(e);
                let c = self.expr(c)?;
                let t = self.expr(t)?;
                let f = self.expr(f)?;
                Ok(self.sema.act_on_conditional(c, t, f, loc))
            }
            // GNU `x ?: y` (clang `TransformBinaryConditionalOperator`):
            // the common operand and the false arm, built again.
            ExprKind::BinaryConditionalOperator => {
                let [common, _, _, f] =
                    self.sema.ast.exprs.binary_conditional_operands(e, &self.sema.ast.lists);
                let common = self.expr(common)?;
                let f = self.expr(f)?;
                Ok(self.sema.act_on_binary_conditional(common, f, loc, loc))
            }
            // GNU `({ ... })` (clang `TransformStmtExpr`): the body is
            // rebuilt in a block scope of its own and its last expression
            // statement yields the value again.
            ExprKind::StmtExpr => {
                let body = ex(self).stmt_expr_body(e);
                let rparen = self.sema.ast.exprs.end_loc(e).unwrap_or(loc);
                let scope = self.sema.act_on_start_stmt_expr();
                let result = self.sema.stmt_expr_result(body);
                let saved = std::mem::replace(&mut self.stmt_expr_result, result);
                self.sema.push_scope(crate::scope::ScopeKind::Block);
                let b = self.body(body);
                self.sema.pop_scope();
                self.stmt_expr_result = saved;
                Ok(self.sema.act_on_stmt_expr(scope, b, loc, rparen))
            }
            // GNU `&&label` (clang `TransformAddrLabelExpr`): the label is
            // looked up again by name in the instantiated body, without the
            // parser's extension warning.
            ExprKind::AddrLabelExpr => {
                let l = ex(self).addr_label(e);
                let name = self.sema.ast.decls.get(l).name().as_ident().ok_or(SubstFail)?;
                let at = self.sema.ast.exprs.end_loc(e).unwrap_or(loc);
                let l = self.sema.act_on_asm_goto_label(name, at);
                let ty = self.sema.ast.types.pointer_to(QualType::VOID);
                Ok(self.sema.builder().addr_label(l, ty, loc, at))
            }
            ExprKind::ArraySubscriptExpr => {
                let [b, i] = ex(self).operands(e);
                let b = self.expr(b)?;
                let i = self.expr(i)?;
                let trapped = self.sema.sfinae_errors();
                let r = self.sema.act_on_subscript(b, i, loc);
                if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(r) {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                if let Some(end) = self.sema.ast.exprs.end_loc(e) {
                    self.sema.builder().set_subscript_end(r, end);
                }
                Ok(r)
            }
            ExprKind::CallExpr | ExprKind::CXXMemberCallExpr => {
                let pat_callee = ex(self).callee(e);
                let args = ex(self).call_args(e);
                let callee = self.callee(pat_callee)?;
                let callee_place = {
                    let p = self.sema.ignore_parens(pat_callee);
                    self.sema
                        .expr_row_performer(p)
                        .or_else(|| self.sema.expr_row_performer(pat_callee))
                };
                let callee_peeled = self.sema.written_target_peeled(callee);
                let watched = self.sema.records_written_refs()
                    && self.sema.ast.written_refs.preserve_spec_last(callee_peeled);
                let args = match self.call_arg_list(args) {
                    Ok(args) => args,
                    Err(err) => {
                        if watched {
                            self.sema.ast.written_refs.unwatch_spec_last(callee_peeled);
                        }
                        return Err(err);
                    }
                };
                self.sema.use_shared_member_template(pat_callee, callee);
                // A call of an explicit object member function (`o.f(x)`
                // built as `f(o, x)`, P0847) is rebuilt as one.
                let named = self.sema.ignore_parens(callee);
                if ex(self).get(named).kind() == ExprKind::DeclRefExpr
                    && !args.is_empty()
                    && self.sema.has_explicit_object(ex(self).decl(named))
                {
                    let m = ex(self).decl(named);
                    let at = ex(self).get(named).loc();
                    let lparen = self.sema.begin_loc(callee);
                    let trapped = self.sema.sfinae_errors();
                    let r = self.recovering_call(e, |s| {
                        s.sema.with_selection_place(callee_place, |sema| {
                            sema.rebuild_explicit_object_call(m, at, &args, lparen, end)
                        })
                    });
                    if watched {
                        self.sema.ast.written_refs.unwatch_spec_last(callee_peeled);
                    }
                    if self.sema.sfinae_errors() > trapped {
                        self.sema.note_written_call_attempt_failure(e, pat_callee);
                    }
                    return Ok(r);
                }
                // clang `TransformCallExpr`: the "fake" `(` is where the
                // callee begins.
                let lparen = self.sema.begin_loc(callee);
                let trapped = self.sema.sfinae_errors();
                let r = self.recovering_call(e, |s| {
                    s.sema.with_selection_place(callee_place, |sema| {
                        sema.act_on_call(callee, &args, lparen, end)
                    })
                });
                if watched {
                    self.sema.ast.written_refs.unwatch_spec_last(callee_peeled);
                }
                if self.sema.sfinae_errors() > trapped {
                    self.sema.note_written_call_attempt_failure(e, pat_callee);
                }
                Ok(r)
            }
            ExprKind::AtomicExpr => {
                // clang `TransformAtomicExpr`: the operands in source
                // order, rebuilt (and re-checked) as the builtin call.
                let op = ex(self).atomic_op(e);
                let subs: Vec<ExprId> =
                    self.sema.ast.lists.iter::<ExprId>(ex(self).atomic_subs(e)).collect();
                let Some(form) = kiln_ast::decl::builtin::atomic::form(op) else {
                    unreachable!(
                        "an AtomicExpr is built only by `builtin_atomic_op`, after `atomic::form` \
                         gave its operation's form"
                    );
                };
                let mut args = Vec::with_capacity(subs.len());
                for &s in form.arg_to_sub() {
                    args.push(self.expr(subs[s])?);
                }
                match self.sema.builtin_atomic_op(loc, op, &args, end) {
                    Some(r) => Ok(r),
                    None => Err(SubstFail),
                }
            }
            ExprKind::CXXOperatorCallExpr => self.subst_operator_call_expr(e, loc, end),
            // [over.match.oper]/3.4, /8: a comparison rewritten to `==`
            // or `<=>` (P2468's `==`/`!=` rules included) is formed again
            // from the operator and the two operands as written, so the
            // candidates, rewritten and synthesized, are looked up and
            // ranked again for the substituted operands.
            ExprKind::CXXRewrittenBinaryOperator => {
                let (op, list) = ex(self).rewritten_written(e);
                let written: Vec<ExprId> = self.sema.ast.lists.iter::<ExprId>(list).collect();
                let &[l, r] = written.as_slice() else {
                    unreachable!("a rewritten comparison keeps both written operands")
                };
                let l = self.expr(l)?;
                let r = self.expr(r)?;
                let trapped = self.sema.sfinae_errors();
                let x = self.sema.act_on_binary(op, l, r, loc);
                if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(x) {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                self.note_oper_operands(e, &[l, r]);
                Ok(x)
            }
            ExprKind::UnresolvedLookupExpr if self.sema.var_ttp_ref(e).is_some() => {
                // `V<args>` with `V` a variable template template
                // parameter (P2841R7).
                let p = self.sema.var_ttp_ref(e).ok_or(SubstFail)?;
                self.ttp_template_id(e, p, loc).unwrap_or(Err(SubstFail))
            }
            ExprKind::UnresolvedLookupExpr if self.rebuilds_shared_overload_set(e) => {
                Ok(self.clone_shared_overload_set(e, &n))
            }
            ExprKind::UnresolvedLookupExpr => {
                let addr = std::mem::take(&mut self.sema.address_operand);
                let callee = std::mem::take(&mut self.as_callee);
                match self.local_using_ref(e, false) {
                    Some(r) => Ok(r),
                    // A function template-id not called (`&f<T>`, `auto *p =
                    // f<T>;`) names its one specialization once the arguments
                    // are substituted, as the parser resolves a non-dependent
                    // one ([over.over]/3 via [temp.arg.explicit]/4).
                    None if !callee && self.sema.ast.templates.expr_targs.get(e).is_some() => {
                        let r = self.callee(e)?;
                        Ok(self.sema.resolve_single_template_id_in(r, addr))
                    }
                    None => self.callee(e),
                }
            }
            ExprKind::MemberExpr => {
                self.with_object_lookup(e, loc, |s| s.subst_member_expr(e, n, loc, end))
            }
            ExprKind::CXXPseudoDestructorExpr => {
                // The object expression's failure is its own sites' to
                // account, as for any member access (WP-5029).
                let (orig_base, arrow, _) = self.sema.ast.exprs.pseudo_destructor(e);
                let base = match self.member_base(orig_base) {
                    Ok(b) => b,
                    Err(err) => {
                        self.poison_req_only_key();
                        return Err(err);
                    }
                };
                let before = self.sema.active_attempt_evidence_mark();
                let r = self.with_object_lookup(e, loc, |s| {
                    s.note_site_object(loc, base, arrow);
                    s.pseudo_destructor_expr(e, base, loc)
                });
                if let Ok(x) = r
                    && self.sema.ast.exprs.get(x).kind() == ExprKind::CXXPseudoDestructorExpr
                {
                    // On a scalar, or still dependent: written as `e` was
                    // (spec/ast.md §18.11.1). On a class `x` is a `MemberExpr`.
                    self.sema.ast.written_refs.copy_pseudo_dtor_link(e, x);
                }
                match r {
                    Err(_) => {
                        if self.sema.active_attempt_has_new_evidence(before) {
                            self.poison_req_only_key();
                        } else {
                            self.poison_req_key();
                        }
                    }
                    Ok(x) if self.sema.is_err_expr(x) => {
                        let nns = self.subst_expr_nns.filter(|(p, _)| *p == e).map(|(_, n)| n);
                        if self.sema.has_unresolved_expr_evidence(e, x, nns)
                            || self.pseudo_destructor_failed_attempt_accounted(e, base, arrow)
                        {
                            self.poison_req_only_key();
                        } else {
                            self.poison_req_key();
                        }
                    }
                    Ok(_) => {}
                }
                r
            }
            ExprKind::CXXDependentScopeMemberExpr => {
                self.with_object_lookup(e, loc, |s| s.subst_dependent_scope_member_expr(e, n, loc))
            }
            ExprKind::DependentScopeDeclRefExpr => {
                self.subst_dependent_scope_decl_ref_expr(e, n, loc)
            }
            ExprKind::CXXThisExpr => {
                let implicit = ex(self).this_is_implicit(e);
                Ok(self.this_expr(implicit, loc))
            }
            ExprKind::CStyleCastExpr
            | ExprKind::CXXFunctionalCastExpr
            | ExprKind::CXXStaticCastExpr
            | ExprKind::CXXConstCastExpr
            | ExprKind::CXXReinterpretCastExpr
            | ExprKind::CXXDynamicCastExpr => {
                let style = match k {
                    ExprKind::CStyleCastExpr => CastStyle::CStyle,
                    ExprKind::CXXFunctionalCastExpr => CastStyle::Functional,
                    ExprKind::CXXStaticCastExpr => CastStyle::Static,
                    ExprKind::CXXConstCastExpr => CastStyle::Const,
                    ExprKind::CXXReinterpretCastExpr => CastStyle::Reinterpret,
                    _ => CastStyle::Dynamic,
                };
                // The type as written: the cast's type, a reference for
                // a glvalue result ([expr.cast]/1).
                let t = n.ty();
                let written = match n.value_category() {
                    ValueCategory::LValue
                        if style != CastStyle::Functional
                            || self.sema.ast.types.is_reference(t) =>
                    {
                        self.sema.ast.types.lvalue_ref_to(t)
                    }
                    ValueCategory::XValue => self.sema.ast.types.rvalue_ref_to(t),
                    _ => t,
                };
                let written = if n.value_category() == ValueCategory::LValue
                    && style == CastStyle::Functional
                {
                    self.sema.ast.types.lvalue_ref_to(t)
                } else {
                    written
                };
                let ty = self.written_expr_ty(written, e, loc)?;
                let cast_place = Some(self.sema.expr_type_performer(e).unwrap_or(
                    crate::performer::Performer::unswept(crate::performer::SiteKind::TypeHead),
                ));
                let o = ex(self).operand(e);
                // `A(a, b)` of an aggregate `A`: the no-op functional cast
                // over the parenthesized aggregate initialization.
                if style == CastStyle::Functional {
                    let mut p = o;
                    while ex(self).get(p).kind() == ExprKind::CXXBindTemporaryExpr {
                        p = ex(self).operand(p);
                    }
                    if ex(self).get(p).kind() == ExprKind::CXXParenListInitExpr {
                        return self.paren_list_init(p, ty, loc, end, cast_place);
                    }
                }
                // `T{...}` of an aggregate with a non-trivial destructor
                // binds the list's temporary under the cast.
                let mut p = o;
                while ex(self).get(p).kind() == ExprKind::CXXBindTemporaryExpr {
                    p = ex(self).operand(p);
                }
                if self.sema.ast.exprs.get(p).kind() == ExprKind::InitListExpr {
                    let l = self.init_list(p)?;
                    return Ok(self
                        .sema
                        .with_selection_place(cast_place, |s| s.act_on_list_cast(ty, &l, loc)));
                }
                let braced = self.sema.ast.exprs.elided_list_element(e).is_some();
                let written = self.expr(o)?;
                if !braced && matches!(style, CastStyle::CStyle | CastStyle::Functional) {
                    self.sema.use_cast_defaults(o);
                }
                Ok(self.sema.with_selection_place(cast_place, |s| {
                    if !braced {
                        return s.act_on_cast(style, ty, written, loc, end);
                    }
                    // `T{y}` that is `y` itself is written with braces.
                    let item = InitItem { designator: Vec::new(), value: InitValue::Expr(written) };
                    s.act_on_list_cast(
                        ty,
                        &InitList { items: vec![item], lbrace: loc, rbrace: end, kept: false },
                        loc,
                    )
                }))
            }
            ExprKind::CompoundLiteralExpr => {
                // WP-180: clang's `TransformCompoundLiteralExpr` rebuilds
                // through `BuildCompoundLiteralExpr` with the instantiated
                // type and list.
                // An analyzed literal of a non-dependent type over
                // instantiation-dependent elements goes back to its list:
                // a class's list construction (`(S){x, 1}`) or a single
                // element initializing the class ([dcl.init.list]/3.2).
                let o = ex(self).compound_literal_init(e);
                let p = self.peel_initializer(o);
                // The type as written (`T[]` for a list-completed bound,
                // spec/ast.md §5.11): its sugar reaches the instance.
                let ty = self.written_expr_ty(ex(self).compound_literal_written_type(e), e, loc)?;
                let l = match ex(self).get(p).kind() {
                    ExprKind::InitListExpr => self.init_list(p)?,
                    ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr
                        if ex(self).construct_info(p).list =>
                    {
                        self.construct_list(p, loc, end)?
                    }
                    _ => {
                        let x = self.expr(p)?;
                        let value = InitValue::Expr(x);
                        let items = vec![InitItem { designator: Vec::new(), value }];
                        InitList { items, lbrace: loc, rbrace: end, kept: false }
                    }
                };
                let lit_place = Some(self.sema.expr_type_performer(e).unwrap_or(
                    crate::performer::Performer::unswept(crate::performer::SiteKind::TypeHead),
                ));
                Ok(self
                    .sema
                    .with_selection_place(lit_place, |s| s.act_on_compound_literal(ty, &l, loc)))
            }
            ExprKind::BuiltinBitCastExpr => {
                // WP-074: `__builtin_bit_cast(T, e)` (a dependent one keeps
                // `T` as its type and `e` unmaterialized).
                let ty = self.written_expr_ty(n.ty(), e, loc)?;
                let cast_place = Some(self.sema.expr_type_performer(e).unwrap_or(
                    crate::performer::Performer::unswept(crate::performer::SiteKind::TypeHead),
                ));
                let o = self.expr(ex(self).operand(e))?;
                Ok(self.sema.with_selection_place(cast_place, |s| {
                    s.act_on_builtin_bit_cast(ty, o, loc, end)
                }))
            }
            ExprKind::VAArgExpr => {
                // WP-171: clang's `TransformVAArgExpr` rebuilds through
                // `BuildVAArgExpr` (the checks run on the instantiated type).
                let (list, written, ty_loc) = ex(self).va_arg(e);
                let ty = self.written_expr_ty(written, e, ty_loc)?;
                let list = self.expr(list)?;
                let place = self.sema.expr_type_performer(e);
                Ok(self.sema.act_on_va_arg(list, ty, ty_loc, place, loc, end))
            }
            // clang `TransformChooseExpr`: all three operands, then
            // `ActOnChooseExpr` again.
            ExprKind::ChooseExpr => {
                let [c, l, r] = ex(self).choose_operands(e);
                let c = self.expr(c)?;
                let l = self.expr(l)?;
                let r = self.expr(r)?;
                Ok(self.sema.act_on_choose_expr(loc, c, l, r, end))
            }
            // clang `TransformGenericSelectionExpr`: the controlling
            // operand (unevaluated), each association type and
            // expression, then `CreateGenericSelectionExpr` again.
            ExprKind::GenericSelectionExpr => {
                let lists = &self.sema.ast.lists;
                let ctrl = ex(self).generic_control(e, lists);
                let assocs = ex(self).generic_assocs(e, lists);
                let ctrl = match ctrl {
                    GenericControl::Expr(c) => GenericControl::Expr(self.unevaluated_operand(c)?),
                    GenericControl::Type(t, l) => GenericControl::Type(self.ty(t, l)?, l),
                };
                let mut out = Vec::with_capacity(assocs.len());
                for a in assocs {
                    let ty = match a.ty {
                        Some(t) => Some(self.ty(t, a.ty_loc)?),
                        None => None,
                    };
                    out.push(GenericAssoc { ty, ty_loc: a.ty_loc, expr: self.expr(a.expr)? });
                }
                Ok(self.sema.act_on_generic_selection(loc, ctrl, &out, end))
            }
            // clang `TransformExtVectorElementExpr`: the base, then the
            // member access again (`RebuildExtVectorElementExpr`).
            ExprKind::ExtVectorElementExpr => {
                let b = self.expr(ex(self).operand(e))?;
                let name = ex(self).ext_vector_accessor(e);
                let arrow = n.has(ExprFlags::ARROW);
                Ok(self.sema.act_on_member(b, name, loc, loc, arrow))
            }
            // clang `TransformOffsetOfExpr`: the operand type and the
            // index expressions, then `BuildBuiltinOffsetOf` again.
            ExprKind::OffsetOfExpr => {
                let Some((operand, comps)) = ex(self).offsetof_pattern(e) else {
                    return Ok(e);
                };
                let comps = comps.to_vec();
                let operand = self.written_expr_ty(operand, e, loc)?;
                let mut out = Vec::with_capacity(comps.len());
                for c in comps {
                    out.push(match c {
                        crate::OffsetofComponent::Index { index, start, end } => {
                            let index = self.expr(index)?;
                            crate::OffsetofComponent::Index { index, start, end }
                        }
                        f @ crate::OffsetofComponent::Field { .. } => f,
                    });
                }
                let place = self.sema.expr_type_performer(e);
                Ok(self.sema.rebuild_builtin_offsetof(loc, operand, place, &out, end))
            }
            ExprKind::ShuffleVectorExpr => {
                // clang `TransformShuffleVectorExpr`: the operands, rebuilt
                // (and re-checked) as the builtin call.
                let subs: Vec<ExprId> =
                    self.sema.ast.lists.iter::<ExprId>(ex(self).shuffle_subs(e)).collect();
                let mut args = Vec::with_capacity(subs.len());
                for s in subs {
                    args.push(self.expr(s)?);
                }
                Ok(self.sema.act_on_shufflevector(&args, loc, end))
            }
            ExprKind::ConvertVectorExpr => {
                let ty = self.written_expr_ty(n.ty(), e, loc)?;
                let o = self.expr(ex(self).operand(e))?;
                Ok(self.sema.act_on_convert_vector(o, ty, loc, end))
            }
            ExprKind::CXXUnresolvedConstructExpr => {
                self.subst_unresolved_construct_expr(e, n, loc, end)
            }
            ExprKind::UnaryExprOrTypeTraitExpr => {
                let kind = ex(self).trait_kind(e);
                let fixed = ex(self).fixed_alignof(e);
                let new = if let Some(t) = ex(self).trait_type_arg(e) {
                    let t_sub = self.written_expr_ty(t, e, loc)?;
                    let place = self.sema.expr_type_performer(e);
                    self.sema.rebuild_trait_type(kind, t_sub, loc, end, place)
                } else {
                    let pat_o = ExprId::new(n.a());
                    let o = self.unevaluated_operand(pat_o)?;
                    self.sema.act_on_trait_expr(kind, o, loc)
                };
                // The value at the place where the pattern is written.
                if let Some(v) = fixed
                    && ex(self).get(new).kind() == ExprKind::UnaryExprOrTypeTraitExpr
                {
                    self.sema.ast.exprs.fix_alignof(new, v);
                }
                Ok(new)
            }
            // [expr.typeid]: rebuilt by the parser's action. As clang's
            // `TransformCXXTypeidExpr`, an expression operand is first
            // substituted as an unevaluated operand and substituted again,
            // potentially evaluated, if it turns out to be a glvalue of
            // polymorphic class type (/3). In a braced-init-list of an
            // unevaluated operand only its variables are needed again:
            // clang leaves the operand unevaluated there.
            ExprKind::CXXTypeidExpr => {
                let pat_op = ex(self).typeid_operand(e);
                match pat_op {
                    TypeidOperand::Type(t) => {
                        let t_sub = self.written_expr_ty(t, e, loc)?;
                        let place = self.sema.expr_type_performer(e);
                        Ok(self.sema.act_on_typeid_with_place(Err(t_sub), loc, end, place))
                    }
                    TypeidOperand::Expr(o) => {
                        self.sema.enter_typeid_operand();
                        let u = self.expr(o);
                        self.sema.exit_typeid_operand();
                        let u = u?;
                        let operand = if self.sema.is_polymorphic_glvalue(u) {
                            // The unevaluated form is discarded.
                            self.sema.drop_typeid_invocations(u);
                            if self.sema.in_unevaluated_list() {
                                self.sema.name_typeid_operand_again(u);
                                Ok(u)
                            } else {
                                Ok(self.expr(o)?)
                            }
                        } else {
                            Ok(u)
                        };
                        Ok(self.sema.act_on_typeid(operand, loc, end))
                    }
                }
            }
            // spec/sema-templates.md §9.1, §9.4: rebuilt through the
            // parser's builder, which warns about a deprecated spelling again
            // under the instantiation note (clang's `BuildTypeTrait`).
            ExprKind::TypeTraitExpr => {
                let t = ex(self).type_trait(e);
                let tys: Vec<QualType> =
                    self.sema.ast.lists.iter::<QualType>(ex(self).type_trait_args(e)).collect();
                let rhs = ex(self).type_trait_rhs_loc(e).unwrap_or(loc);
                // In written order, each the next occurrence (§5.8).
                let tys = self.written_expr_scope(e, loc, |s| s.expand_types(&tys, loc))?;
                let place = self.sema.expr_type_performer(e);
                let args: Vec<(QualType, Loc)> = tys
                    .iter()
                    .enumerate()
                    .map(|(i, &q)| (q, if i == 1 { rhs } else { loc }))
                    .collect();
                Ok(self.sema.act_type_trait_with_place(t, &args, loc, end, place))
            }
            // spec/reflection-repr.md §2: `^^T` reflects the substituted
            // type; a declaration of the pattern its instantiation; a
            // template template parameter its argument.
            ExprKind::CXXReflectExpr => {
                let before = self.sema.active_attempt_evidence_mark();
                let mut accounted = false;
                let r = match ex(self).reflect_operand(e) {
                    Reflectee::Type(q) => {
                        // A type's failure is its own sites' to account, as
                        // in any other type-id.
                        accounted = true;
                        let q = self.expansion_dealias(q);
                        let q = self.written_expr_ty(q, e, loc);
                        q.map(|q| self.sema.act_on_reflect_type_substituted(q, loc, end))
                    }
                    Reflectee::Decl(d) | Reflectee::Namespace(d) | Reflectee::NamespaceAlias(d) => {
                        let conv_written = self.subst_conv_written_type(e, loc);
                        conv_written.and_then(|conv_written| {
                            self.find_instantiated_decl(d, loc).map(|d| {
                                let r = self.sema.reflect_entity(d, loc, loc, end);
                                if let Some(w) = conv_written {
                                    self.sema.note_conv_written_type(r, w);
                                }
                                r
                            })
                        })
                    }
                    Reflectee::Template(n) => self.template_name(n, loc).map(|n| {
                        let n = self.sema.ast.types.canonical_template_name(n);
                        // `^^TT` reads the argument's declaration, as `^^C`
                        // written in its place does.
                        if let Some(d) = self.sema.ast.types.template_decl(n) {
                            self.sema.probe_reflect_operand(Target::Decl(d, None));
                        }
                        self.sema.make_reflect_expr(Reflectee::Template(n), loc, end)
                    }),
                    _ => {
                        // So is the failure of a template-id found in the
                        // pattern, as for the same one without `^^`.
                        accounted = ex(self).reflect_dependent_name(e).is_some_and(|x| {
                            ex(self).get(x).kind() == ExprKind::UnresolvedLookupExpr
                        });
                        self.reflect_dependent_name(e, loc, end)
                    }
                };
                if r.is_err() || r.is_ok_and(|x| self.sema.is_err_expr(x)) {
                    // The key's header prints the operand as `...`: other
                    // attempts can share it, so this one commits none.
                    if self.pack.found.is_none() {
                        self.sema.note_failed_reflection();
                    }
                    self.account_reflect_failure(before, accounted, loc);
                }
                r
            }
            // spec/reflection.md §5: a dependent splice resolves once its
            // operand (and object) are substituted.
            ExprKind::CXXSpliceExpr => {
                let op = ex(self).splice_operand(e);
                let base = ex(self).splice_base(e);
                let targs = ex(self).splice_template_args(e);
                let op = self.constant_operand(op)?;
                if let Some(list) = targs {
                    let list = self.args(list, loc)?;
                    let v = self.sema.ast.types.args(list).to_vec();
                    if let Some((b, arrow)) = base {
                        let b = self.expr(b)?;
                        let a = Some(&v[..]);
                        return Ok(self
                            .sema
                            .act_on_member_template_splice(b, op, a, loc, end, loc, arrow));
                    }
                    return Ok(self.sema.act_on_splice_template_expr(op, &v, loc, end));
                }
                let kw = ex(self).splice_template_kw(e);
                Ok(match base {
                    None => self.sema.act_on_splice_expr(op, kw, loc, end),
                    Some((b, arrow)) => {
                        let b = self.expr(b)?;
                        if kw {
                            self.sema
                                .act_on_member_template_splice(b, op, None, loc, end, loc, arrow)
                        } else {
                            self.sema.act_on_member_splice(b, op, loc, end, loc, arrow)
                        }
                    }
                })
            }
            ExprKind::ArrayTypeTraitExpr => {
                let t = ex(self).type_trait(e);
                let q = ex(self).array_trait_type(e);
                let dim = ex(self).array_trait(e).dim;
                let q = self.written_expr_ty(q, e, loc)?;
                let dim = self.opt_expr(dim)?;
                Ok(self.sema.build_array_type_trait(t, q, dim, loc, end))
            }
            ExprKind::ExpressionTraitExpr => {
                let t = ex(self).type_trait(e);
                let o = ex(self).expression_trait_operand(e);
                let o = self.unevaluated_operand(o)?;
                Ok(self.sema.build_expression_trait(t, o, loc, end))
            }
            ExprKind::IntegerPackExpr => self.integer_pack(e, loc, end),
            ExprKind::CXXNoexceptExpr => {
                let o = ex(self).noexcept_operand(e);
                self.sema.enter_noexcept_expr();
                let o = self.expr(o);
                self.sema.exit_noexcept_expr();
                Ok(self.sema.act_on_noexcept_expr(o?, loc, end))
            }
            ExprKind::CXXThrowExpr => {
                let o = ex(self).throw_operand(e);
                let o = self.opt_expr(o)?;
                Ok(self.sema.act_on_throw(o, loc))
            }
            // [expr.await], [expr.yield]: rebuilt from the operand as
            // written (clang `TransformDependentCoawaitExpr`,
            // `TransformCoyieldExpr`); the coroutine is built in the
            // instantiation's body.
            ExprKind::DependentCoawaitExpr | ExprKind::CoawaitExpr => {
                let ord = self
                    .sema
                    .ast
                    .templates
                    .oper_lookups
                    .set_of(e)
                    .map(|id| self.remap_oper_set(id));
                let o = ex(self).coawait_operand(e, &self.sema.ast.lists);
                let o = self.expr(o)?;
                let trapped = self.sema.sfinae_errors();
                let r = self.sema.build_coawait_with_ord(o, loc, ord);
                if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(r) {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                self.note_oper_operands(e, &[o]);
                Ok(r)
            }
            ExprKind::CoyieldExpr => {
                let ord = self
                    .sema
                    .ast
                    .templates
                    .oper_lookups
                    .set_of(e)
                    .map(|id| self.remap_oper_set(id));
                let o = ex(self).coawait_operand(e, &self.sema.ast.lists);
                let o = match self.braced_source(o) {
                    Some(b) => {
                        let l = self.braced_list(b)?;
                        self.sema.act_on_braced_arg(l)
                    }
                    None => self.expr(o)?,
                };
                Ok(self.sema.build_coyield_with_ord(o, loc, ord))
            }
            ExprKind::CXXFoldExpr => self.fold(e, loc, end),
            ExprKind::SizeOfPackExpr => self.size_of_pack(e, loc, end),
            ExprKind::PackIndexingExpr if self.ci_rebuild.is_some() => {
                self.ci_pack_indexing_expr(e, loc, end)
            }
            ExprKind::PackIndexingExpr => self.pack_indexing_expr(e, loc, end),
            ExprKind::SubstNonTypeTemplateParmPackExpr => self.subst_nttp_pack(e, loc),
            ExprKind::FunctionParmPackExpr => self.subst_parm_pack(e, loc),
            // `D<Ns...>` in a signature rebuilt in the current
            // instantiation: nothing is expanded; the pattern is rebuilt
            // (WP-1169).
            ExprKind::PackExpansionExpr if self.ci_rebuild.is_some() => {
                let pattern = ExprId::from_raw(self.sema.ast.exprs.get(e).a()).ok_or(SubstFail)?;
                let p = self.expr(pattern)?;
                Ok(if p == pattern { e } else { self.sema.act_pack_expansion(p, loc) })
            }
            // A pack expansion met outside a list being expanded (the
            // lists expand theirs in place, `expand_exprs`): its pattern
            // substituted with the substituted packs kept, the expansion
            // rebuilt (clang's `TransformPackExpansionExpr`, §7.2).
            ExprKind::PackExpansionExpr => {
                let pattern = ExprId::from_raw(self.sema.ast.exprs.get(e).a()).ok_or(SubstFail)?;
                let p = self.kept_pack_pattern(|s| s.expr(pattern))?;
                Ok(self.sema.act_pack_expansion(p, loc))
            }
            ExprKind::ConceptSpecializationExpr => self.concept_id_expr(e, loc),
            ExprKind::RequiresExpr => self.requires_expr(e, loc),
            ExprKind::LambdaExpr => self.lambda_expr(e, loc),
            ExprKind::CXXConstructExpr => self.construct_expr(e, loc),
            ExprKind::CXXTemporaryObjectExpr => {
                // `T(a, b)` / `T()` / `T{...}` ([expr.type.conv]/2): rebuilt
                // as written (clang `TransformCXXTemporaryObjectExpr`).
                let ty = self.written_expr_ty(n.ty(), e, loc)?;
                let temp_place = Some(self.sema.expr_type_performer(e).unwrap_or(
                    crate::performer::Performer::unswept(crate::performer::SiteKind::TypeHead),
                ));
                if ex(self).construct_info(e).list {
                    let l = self.construct_list(e, loc, end)?;
                    return Ok(self
                        .sema
                        .with_selection_place(temp_place, |s| s.act_on_list_cast(ty, &l, loc)));
                }
                let args = self.call_arg_list(ex(self).construct_args(e))?;
                Ok(self.sema.with_selection_place(temp_place, |s| match args.as_slice() {
                    [] => s.act_on_value_init_cast(ty, loc, Loc::INVALID, end),
                    [a] if !s.is_braced_arg(*a) => {
                        s.act_on_cast(CastStyle::Functional, ty, *a, loc, end)
                    }
                    _ => s.act_on_paren_list_cast(ty, &args, loc, Loc::INVALID, end),
                }))
            }
            ExprKind::CXXNewExpr => self.new_expr(e, loc, end),
            ExprKind::CXXDeleteExpr => {
                // [expr.delete], rebuilt from the operand as written (clang
                // `TransformCXXDeleteExpr`).
                let o = ex(self).delete_operand(e);
                let o = self.expr(o)?;
                let global = n.has(ExprFlags::GLOBAL);
                let array = n.has(ExprFlags::ARRAY_AS_WRITTEN);
                let cxx26 = self.sema.delete_cxx26;
                let trapped = self.sema.sfinae_errors();
                let r = self.sema.act_on_cxx_delete(global, array, loc, o, cxx26);
                if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(r) {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                Ok(r)
            }
            ExprKind::RecoveryExpr => self.recovery_expr(e, loc),
            ExprKind::CXXExpansionSelectExpr => self.expansion_select(e),
            ExprKind::CXXParenListInitExpr => {
                let ty = self.ty(n.ty(), loc)?;
                let place = self.sema.expr_type_performer(e);
                self.paren_list_init(e, ty, loc, end, place)
            }
            // `std::initializer_list<E>` over its backing array
            // ([dcl.init.list]/5): the list initializes the (substituted)
            // `std::initializer_list` type again.
            ExprKind::CXXStdInitializerListExpr => {
                let ty = self.ty(n.ty(), loc)?;
                let b = self.braced_source(e).ok_or(SubstFail)?;
                let l = self.braced_list(b)?;
                Ok(self.sema.init_from_list_at(ty, &l, Some(l.lbrace)))
            }
            // A braced-init-list template argument (P2308R1): substituted
            // and kept as written until it initializes the parameter.
            ExprKind::InitListExpr if n.ty() == QualType::VOID => {
                let l = self.init_list(e)?;
                Ok(self.sema.act_on_braced_template_arg(&l))
            }
            // A semantic braced-init-list reached outside an initializer
            // the substitution rebuilds itself: an element of a
            // `RecoveryExpr` over an initialization that failed when the
            // pattern was parsed (`E e{N}` of an enumeration `E`).
            // As clang's `TransformInitListExpr`, the instantiation is the
            // written list again, kept unanalyzed: the error was diagnosed
            // in the definition, and the enclosing `RecoveryExpr` is never
            // analyzed again.
            ExprKind::InitListExpr => {
                let l = self.init_list(e)?;
                Ok(self.sema.dependent_init_list(&l))
            }
            // The default member initializer of a field an initialization
            // used (clang `TransformCXXDefaultInitExpr`), reached as an
            // element of a `RecoveryExpr` over a failed initialization:
            // the instantiated field's default member initializer, used
            // again in the instantiation's context ([class.mem.general]/11,
            // [dcl.init.aggr]/5.1).
            ExprKind::CXXDefaultInitExpr => {
                let f = self.sema.ast.exprs.default_init_field(e);
                let f = self.find_instantiated_decl(f, loc)?;
                Ok(self.sema.field_filler(f, loc))
            }
            // `T()` of a non-class type `T` (clang
            // `TransformCXXScalarValueInitExpr`): the value-initialization
            // ([expr.type.conv]/2, [dcl.init.general]/9) of the substituted
            // type, formed again. The pattern's node is rebuilt only when
            // its type is instantiation-dependent without being dependent:
            // a variable length array bound naming a local entity of the
            // template (`using P = int (*)[n]; P()`), whose bound each
            // specialization evaluates for its own `n`.
            ExprKind::CXXScalarValueInitExpr => {
                let ty = self.written_expr_ty(n.ty(), e, loc)?;
                Ok(self.sema.act_on_value_init_cast(ty, loc, Loc::INVALID, end))
            }
            // The value-initialization filling an implicit subobject (clang
            // `TransformImplicitValueInitExpr`): the same initialization
            // of the substituted type. Only the semantic member
            // initializers of an aggregate initialization that failed in
            // the pattern hold one outside a braced list (the elements of
            // its `RecoveryExpr`, `init.rs`), whose type is rebuilt only
            // when it is instantiation-dependent.
            ExprKind::ImplicitValueInitExpr => {
                let ty = self.ty(n.ty(), loc)?;
                Ok(self.sema.builder().implicit_value_init(ty))
            }
            // The remaining kinds never need a rebuild ([`Self::expr`]
            // shares a node whose dependence has none of
            // `TYPE | VALUE | INSTANTIATION | UNEXPANDED_PACK`), or are
            // consumed by the node that holds them; each arm names the
            // invariant (WP-1740).
            ExprKind::IntegerLiteral
            | ExprKind::FloatingLiteral
            | ExprKind::CharacterLiteral
            | ExprKind::StringLiteral
            | ExprKind::CXXBoolLiteralExpr
            | ExprKind::CXXNullPtrLiteralExpr
            | ExprKind::ImaginaryLiteral
            | ExprKind::GNUNullExpr => unreachable!(
                "{k:?} rebuilt: a literal has no children and the dependence of its \
                 concrete type (kiln_ast builder `type_deps`; `__null` has none), so \
                 `Substituter::expr` shares it"
            ),
            ExprKind::UserDefinedLiteral | ExprKind::EmbedExpr | ExprKind::UnresolvedMemberExpr => {
                unreachable!(
                    "{k:?} rebuilt: kiln_ast's builder has no constructor for it (a \
                     user-defined literal is a `CallExpr`, `#embed` expands to integer literals, an \
                     overloaded member access is a `MemberExpr` of overload type)"
                )
            }
            ExprKind::ParenListExpr => unreachable!(
                "ParenListExpr rebuilt outside an initializer: Sema builds it only as the \
                 dependent initializer of a variable, init-capture or new-expression, which \
                 `Substituter::initializer` / `new_initializer` take apart"
            ),
            ExprKind::DesignatedInitExpr => unreachable!(
                "DesignatedInitExpr rebuilt outside a braced list: it is only a clause of \
                 a written list (`Sema::dependent_init_list`, a semantic list's syntactic \
                 form), whose clauses `Substituter::init_items` takes apart"
            ),
            ExprKind::NoInitExpr | ExprKind::DesignatedInitUpdateExpr => unreachable!(
                "{k:?} rebuilt: it is only in the semantic form of a designated list, \
                 which `Substituter::init_list` rebuilds from its syntactic form (clang's \
                 `TreeTransform` is unreachable for it too)"
            ),
            ExprKind::CXXDefaultArgExpr => unreachable!(
                "CXXDefaultArgExpr rebuilt: it is only an argument of a call or \
                 construction, whose argument lists the substitution cuts at the first \
                 default argument (`expr_list`, `call_arg_list`, `braced_args`, \
                 `construct_list`, `new_expr`), and no `RecoveryExpr` holds one"
            ),
            ExprKind::ArrayInitLoopExpr | ExprKind::ArrayInitIndexExpr => unreachable!(
                "{k:?} rebuilt: only a structured binding's or array capture's initializer \
                 (taken apart by `Substituter::initializer`) or an implicit special \
                 member's body (never a pattern) holds one"
            ),
            ExprKind::OpaqueValueExpr => unreachable!(
                "OpaqueValueExpr rebuilt: a bound one is reached only through its binder \
                 (`?:`, co_await, array init loop, synthesized `<=>`), each rebuilt from \
                 the source operand; an unbound one (`opaque_value_of`) has no dependence"
            ),
            ExprKind::PseudoObjectExpr | ExprKind::CXXInheritedCtorInitExpr => unreachable!(
                "{k:?} rebuilt: it is only in the body of a defaulted comparison or an \
                 inheriting constructor, defined for a complete non-dependent class, \
                 never a template pattern"
            ),
        }
    }

    #[inline(never)]
    fn subst_decl_ref_expr(&mut self, e: ExprId, n: ExprNode, loc: Loc) -> SubstResult<ExprId> {
        let addr = std::mem::take(&mut self.sema.address_operand);
        let d = self.sema.ast.exprs.decl(e);
        if self.sema.kind_of(d) == DeclKind::NonTypeTemplateParm {
            return self.nttp_ref(e, d, loc);
        }
        if let Some(r) = self.kept_parm_pack(e, d, loc) {
            return r;
        }
        if let Some((template, args)) = self.sema.var_ref_args_to_substitute(e) {
            return self.subst_resolved_var_template_id(e, template, args, loc, addr);
        }
        if let Some(q) = self.sema.ast.exprs.decl_ref_extra(e).and_then(|x| x.qualifier)
            && self.in_dependent_specialization(d, loc)?
        {
            // `X<A...>::name` with the substituted class still
            // dependent: looked up again later.
            let begin = self.sema.ast.templates.expr_begin.get(e).copied().unwrap_or(loc);
            let nns = self.written_expr_scope_from(e, (loc, begin), |s| s.nns(q, loc))?;
            let name = self.sema.ast.decls.get(d).name();
            let (name, conv_written) = self.expr_member_name(e, name, loc)?;
            let r = self.sema.act_dependent_scope_ref(nns, name, None, begin, loc);
            if let Some(w) = conv_written {
                self.sema.note_conv_written_type(r, w);
            }
            return Ok(r);
        }
        // An unqualified member of a class template pattern this
        // substitution leaves dependent (`B(A1<X>, V)` in the guide
        // of alias `U<T> = B<T, 1>`): `B<T, 1>::X`, a member of an
        // unknown specialization ([temp.dep.type]/6, /7), looked up
        // again when the guide is substituted.
        if self.sema.ast.exprs.decl_ref_extra(e).and_then(|x| x.qualifier).is_none()
            && let Some((nns, name)) = self.dependent_member_ref(d, loc)?
        {
            let name = DeclName::ident(name);
            return Ok(self.sema.act_dependent_scope_ref(nns, name, None, loc, loc));
        }
        // The qualifier as written survives ([temp.inst]; clang's
        // `TransformDeclRefExpr` transforms the qualifier loc).
        let nns = match self.sema.ast.exprs.decl_ref_extra(e).and_then(|x| x.qualifier) {
            Some(q) => Some(self.written_qualifier(e, q, loc)?),
            None => None,
        };
        let conv_written = self.subst_conv_written_type(e, loc)?;
        if let Some(r) = self.respecialized_member_template(d, nns, loc, addr)? {
            if let Some(w) = conv_written {
                self.sema.note_conv_written_type(r, w);
            }
            return Ok(r);
        }
        let i = self.find_instantiated_decl(d, loc)?;
        let saved_addr = std::mem::replace(&mut self.sema.address_operand, addr);
        // The new reference names a specialization and has no written
        // arguments. An alias argument at 19 must still see that they held
        // a pack (`Sema::named_args_hold_pack`, WP-6028).
        let pack_args = self
            .sema
            .ast
            .exprs
            .decl_ref_extra(e)
            .and_then(|x| x.template_args)
            .filter(|_| self.sema.clang_compat < 22 && self.sema.named_args_hold_pack(e));
        let r = if pack_args.is_some() {
            let extra = DeclRefExtra { qualifier: nns, template_args: pack_args, found_decl: None };
            self.sema.build_decl_ref_extra(i, loc, Some(extra))
        } else {
            self.sema.build_decl_ref_qualified(i, loc, None, nns)
        };
        self.sema.address_operand = saved_addr;
        if let Some(w) = conv_written {
            self.sema.note_conv_written_type(r, w);
        }
        if n.has(ExprFlags::IMMEDIATE_ESCALATING)
            && self.sema.ast.exprs.get(r).kind() == ExprKind::DeclRefExpr
        {
            self.sema.ast.exprs.set_immediate_escalating(r);
        }
        if nns.is_some()
            && let Some(b) = self.sema.ast.templates.expr_begin.get(e).copied()
            && self.sema.ast.exprs.get(r).kind() == ExprKind::DeclRefExpr
        {
            let _ = self.sema.ast.templates.expr_begin.insert(r, b);
        }
        if let Some(&ule) = self.sema.ovl.template_id_refs.get(&e)
            && !self.sema.is_err_expr(r)
        {
            let name = self.sema.ast.unresolved_name(ule);
            let decls = self.sema.ast.unresolved_decls(ule);
            let targs = self.sema.ast.templates.expr_targs.get(ule).copied();
            let adl = self.sema.ast.exprs.get(ule).aux() != 0;
            let sub_ule = self.rebuild_unresolved_lookup(ule, name, &decls, adl, nns, targs, loc);
            if let Some(b) = self.sema.ast.templates.expr_begin.get(ule).copied() {
                let _ = self.sema.ast.templates.expr_begin.insert(sub_ule, b);
            }
            let _ = self.sema.ovl.template_id_refs.insert(r, sub_ule);
        }
        Ok(r)
    }

    fn subst_resolved_var_template_id(
        &mut self,
        e: ExprId,
        template: DeclId,
        args: ArgListId,
        loc: Loc,
        addr: bool,
    ) -> SubstResult<ExprId> {
        let extra = *self.sema.ast.exprs.decl_ref_extra(e).unwrap();
        let nns = extra.qualifier.map(|q| self.written_qualifier(e, q, loc)).transpose()?;
        let template = self.find_instantiated_decl(template, loc)?;
        let begin = self.sema.ast.templates.expr_begin.get(e).copied().unwrap_or(loc);
        let list = self.written_expr_scope_from(e, (loc, begin), |s| s.args(args, loc))?;
        let args = self.sema.ast.types.args(list).to_vec();
        let name = self.sema.template_name_for(template);
        let place = self.sema.expr_row_performer(e);
        let saved_addr = std::mem::replace(&mut self.sema.address_operand, addr);
        let rebuilt =
            self.sema.with_selection_place(place, |s| s.act_template_id(name, &args, loc, loc));
        self.sema.address_operand = saved_addr;
        let Ok(crate::templ::actions::TemplateIdRef::Value(r)) = rebuilt else {
            return Err(SubstFail);
        };
        if let Some(q) = nns {
            self.sema.set_template_id_qualifier(r, q);
        }
        if let Some(shadow) =
            extra.found_decl.filter(|&d| self.sema.kind_of(d) == DeclKind::UsingShadow)
        {
            let shadow =
                if self.sema.ast.decls.get(shadow).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX) {
                    self.instantiated_shadow(shadow, template)
                } else {
                    Some(shadow)
                };
            if let Some(shadow) = shadow {
                let naming = nns.and_then(|q| self.sema.nns_last_context(q));
                self.sema.apply_var_template_shadow(r, shadow, naming);
            }
        }
        Ok(r)
    }

    #[inline(never)]
    #[allow(
        clippy::too_many_lines,
        reason = "extracted from expr_node to keep its recursive stack frame small"
    )]
    fn subst_operator_call_expr(&mut self, e: ExprId, loc: Loc, end: Loc) -> SubstResult<ExprId> {
        use crate::overload::oper::{binary_of, unary_of};
        use kiln_ast::names::OverloadedOperator as OO;
        let op = self.sema.ast.exprs.operator_call_op(e);
        let args = self.sema.ast.exprs.call_args(e);
        // `x = {…}` through an assignment operator function
        // ([expr.assign]/8, [over.match.oper]): the list is
        // assigned again.
        if let Some(b) = binary_of(op).filter(|b| b.is_assignment())
            && let [l, r] = self.sema.ast.lists.iter::<ExprId>(args).collect::<Vec<_>>()[..]
            && let Some(src) = self.braced_source(r)
        {
            let l = self.expr(l)?;
            let il = self.braced_list(src)?;
            let trapped = self.sema.sfinae_errors();
            let x = self.sema.act_on_assign_list(b, l, &il, loc);
            if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(x) {
                self.sema.note_written_oper_attempt_failure(e);
            }
            self.note_oper_operands(e, &[l]);
            return Ok(x);
        }
        // A braced argument of `f(…)` or `a[…]` ([expr.call]/7,
        // [over.sub]) is a braced argument again.
        let args = if matches!(op, OO::Call | OO::Subscript) {
            self.call_arg_list(args)?
        } else {
            self.expr_list(args)?
        };
        match (op, args.as_slice()) {
            (OO::Call, [f, rest @ ..]) => {
                let lparen = self.sema.begin_loc(*f);
                let trapped = self.sema.sfinae_errors();
                let x = self.sema.act_on_call(*f, rest, lparen, end);
                if self.sema.sfinae_errors() > trapped {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                Ok(x)
            }
            (OO::Subscript, [b, rest @ ..]) => {
                let trapped = self.sema.sfinae_errors();
                let x = self.sema.act_on_subscript_args(*b, rest, loc, end);
                if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(x) {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                Ok(x)
            }
            // One link of a `->` chain outside a member access
            // (the access itself re-forms the whole chain from the
            // class object, [over.ref]/1): `operator->` selected
            // again for the substituted object.
            (OO::Arrow, &[a]) => {
                let trapped = self.sema.sfinae_errors();
                let r = self.sema.rebuild_operator_arrow(a, loc).ok_or(SubstFail);
                if self.sema.sfinae_errors() > trapped {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                r
            }
            // The `operator co_await` call of an await-expression
            // ([expr.await]/3.3, [over.match.oper]/2): looked up
            // again for the substituted operand.
            (OO::Coawait, &[a]) => {
                let trapped = self.sema.sfinae_errors();
                let x = self.sema.operator_coawait(a, loc);
                if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(x) {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                self.note_oper_operands(e, &[a]);
                Ok(x)
            }
            // [over.oper.unary], [over.inc]: a one-operand call
            // (a postfix `++`/`--` has the extra `0`) of a unary
            // operator function.
            (_, &[a]) | (OO::PlusPlus | OO::MinusMinus, &[a, _]) => {
                let Some(u) = unary_of(op, args.len() == 2) else {
                    // Overload resolution forms a one-operand call
                    // only of the operators above: `new`/`delete`
                    // operator functions are never a
                    // `CXXOperatorCallExpr` (a new- or
                    // delete-expression, or a call `operator new(n)`
                    // of a named function), and a binary-only
                    // operator has two operands ([over.oper]/8).
                    unreachable!("a one-operand call of operator {op:?}")
                };
                self.sema.oper_override = self.oper_rebuild_set(e);
                let trapped = self.sema.sfinae_errors();
                let r = self.sema.act_on_unary(u, a, loc);
                self.sema.oper_override = None;
                if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(r) {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                self.note_oper_operands(e, &[a]);
                Ok(r)
            }
            // [over.binary]: every two-operand call (the arms
            // above took `()`, `[]` and postfix `++`/`--`) is of a
            // binary operator function, `->*` and `,` included,
            // and names a built-in binary operator.
            (_, &[l, r]) => {
                let Some(b) = binary_of(op) else {
                    unreachable!("a two-operand call of operator {op:?}")
                };
                self.sema.oper_override = self.oper_rebuild_set(e);
                let trapped = self.sema.sfinae_errors();
                let x = self.sema.act_on_binary(b, l, r, loc);
                self.sema.oper_override = None;
                if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(x) {
                    self.sema.note_written_oper_attempt_failure(e);
                }
                self.note_oper_operands(e, &[l, r]);
                Ok(x)
            }
            // Only `()` and `[]` take other operand counts
            // ([over.call], [over.sub]), and the arms above took
            // them.
            (_, ops) => unreachable!("a {}-operand call of operator {op:?}", ops.len()),
        }
    }

    #[inline(never)]
    #[allow(
        clippy::too_many_lines,
        reason = "extracted from expr_node to keep its recursive stack frame small"
    )]
    fn subst_member_expr(
        &mut self,
        e: ExprId,
        n: ExprNode,
        loc: Loc,
        end: Loc,
    ) -> SubstResult<ExprId> {
        let orig_base = self.sema.ast.exprs.operand(e);
        let m = self.sema.ast.exprs.decl(e);
        let arrow = n.has(ExprFlags::ARROW);
        // `x->m` through `operator->`: the chain is formed again
        // from the substituted `x` ([over.ref]/1).
        let base = if arrow { self.sema.arrow_chain_object(orig_base) } else { orig_base };
        let (base, this_at) = self.member_base_deferred(base)?;
        self.note_site_object(loc, base, arrow);
        // A member splice `x.[: r :]` resolved in the pattern
        // designates its member ([expr.ref]/7, [expr.prim.splice]):
        // the access is formed again from the substituted object
        // and the (instantiated) member, with no lookup of its
        // name (a hidden member, one of several `_`, one function
        // of an overload set) and no access check.
        if n.has(ExprFlags::SPLICED) {
            let d = self.find_instantiated_decl(m, loc)?;
            let r = self.sema.make_reflect_expr(Reflectee::Decl(d), loc, end);
            let op = self.sema.ast.templates.member_op_loc.get(e).copied().unwrap_or(loc);
            let x = self.sema.act_on_member_splice(base, r, loc, end, op, arrow);
            self.note_deferred_this(Some(x), this_at);
            return Ok(x);
        }
        let name = self.sema.ast.decls.get(m).name();
        if name.is_empty() && self.sema.kind_of(m) == DeclKind::Field {
            // The unnamed object of an anonymous struct or union
            // (`x.u` through an injected `IndirectField`): it has
            // no name to look up. The object's conversions, which
            // the substitution dropped with the other implicit
            // nodes, are formed again (WP-2060: a pointer
            // parameter's lvalue-to-rvalue conversion, a
            // derived-to-base cast).
            let f = self.find_instantiated_decl(m, loc)?;
            self.note_deferred_this(None, this_at);
            return Ok(self.sema.anonymous_object_access(base, f, arrow, loc));
        }
        if self.sema.kind_of(m) == DeclKind::CXXDestructor {
            // `p->~C()` / `p->B::~B()` resolved in the pattern
            // ([expr.ref]/4, [class.dtor]/16): formed again from
            // the substituted object as a destructor access to
            // the (instantiated) class the destructor belongs to.
            let Some(cls) = self.sema.ast.decls.get(m).ctx() else {
                return Err(SubstFail);
            };
            let cls = self.find_instantiated_decl(cls, loc)?;
            let ty = match self.sema.ast.exprs.dtor_written_type(e) {
                Some(wt) => self.subst_dtor_written_type(wt, cls, loc)?,
                None => self.sema.tag_type(cls),
            };
            let qualified =
                self.sema.ast.exprs.decl_ref_extra(e).and_then(|x| x.qualifier).is_some();
            let op = self.sema.ast.templates.member_op_loc.get(e).copied().unwrap_or(loc);
            self.note_deferred_this(None, this_at);
            // `p->~decltype(e)()` / `x.~typename [: r :]()`: a computed
            // destroyed type has no member row in the pattern; refused as
            // the parse refuses it (`rebuild_member_destructor_unswept`).
            let dtor_place = Some(self.sema.expr_row_performer(e).unwrap_or(
                crate::performer::Performer::unswept(crate::performer::SiteKind::TypeHead),
            ));
            return Ok(self.sema.with_selection_place(dtor_place, |s| {
                s.rebuild_member_destructor(base, ty, qualified, loc, op, arrow)
            }));
        }
        // `this->B::f()` keeps its qualifier (no virtual call).
        let q = self
            .sema
            .ast
            .exprs
            .decl_ref_extra(e)
            .and_then(|x| x.qualifier)
            .or_else(|| self.sema.ovl.members.get(&e).and_then(|m| m.nns));
        let qual = match q {
            Some(q) => Some(self.member_qualifier(e, q, base, arrow, loc)?),
            None => None,
        };
        let orig_name = name;
        let (name, conv_written) = self.expr_member_name(e, name, loc)?;
        // A member template-id `x.f<args>` (§6.4): the arguments
        // as written, kept on the resolved access too (the pattern
        // may have selected the specialization at the definition,
        // `throw_error<X>()` through an implicit `this` in a class
        // template). Arguments the pattern only deduced are not
        // written again: with them every member template of the
        // name would take them explicitly, and a substitution
        // failure in the overload set would become a hard error
        // (`ss.str("")` naming libc++'s `str<char[1]>(const
        // SAlloc&)` would instantiate `basic_string<char, traits,
        // char[1]>` for `str(const basic_string<C, T, SAlloc>&)`;
        // clang `TreeTransform::TransformMemberExpr` passes the
        // explicit arguments only when written).
        let written = self.sema.ast.exprs.decl_ref_extra(e).and_then(|x| x.template_args);
        let targs = match self.sema.ovl.members.get(&e).and_then(|m| m.targs).or(written) {
            Some(l) => Some(self.args(l, loc)?),
            None => None,
        };
        let op = self.sema.ast.templates.member_op_loc.get(e).copied().unwrap_or(loc);
        let shadow = self.sema.ast.exprs.decl_ref_extra(e).and_then(|x| x.found_decl);
        // [temp.dep.type]: an unqualified member name that bound to a
        // member of a non-dependent base class stays bound to that base
        // across single and multi-level (member template / generic
        // lambda) substitutions instead of re-looking up across
        // dependent bases (WP-4802).
        let ovl_bound_owner = if qual.is_none()
            && arrow
            && let Some(ovl) = self.sema.ovl.members.get(&e)
            && ovl.implicit
        {
            self.sema.single_inherited_base_owner(ovl.def, &ovl.found)
        } else {
            None
        };
        let single_bound_owner =
            if qual.is_none() && arrow && !self.sema.ovl.members.contains_key(&e) {
                self.implicit_inherited_base_owner(orig_base, m, shadow)
            } else {
                None
            };
        let base_inner = self.sema.ignore_paren_casts(orig_base);
        let mem_place =
            self.sema.expr_row_performer(e).or_else(|| self.sema.expr_row_performer(base_inner));
        let r = if let Some(owner) = ovl_bound_owner {
            let owner = self.find_instantiated_decl(owner, loc)?;
            let owner = self.sema.ast.definition(owner).unwrap_or(owner);
            self.sema.pattern_member_access = true;
            let r = self.sema.with_selection_place(mem_place, |s| {
                s.act_on_template_member_bound(
                    base,
                    Some(owner),
                    name,
                    targs,
                    false,
                    loc,
                    op,
                    arrow,
                )
            });
            self.sema.pattern_member_access = false;
            r
        } else if let Some(owner) = single_bound_owner {
            if targs.is_none()
                && self.sema.kind_of(m) != DeclKind::VarTemplate
                && self.sema.ast.spec_info(m).is_none()
            {
                self.rebuild_implicit_bound_member(base, m, shadow, loc, op, arrow)?
            } else {
                let owner = self.find_instantiated_decl(owner, loc)?;
                let owner = self.sema.ast.definition(owner).unwrap_or(owner);
                self.sema.pattern_member_access = true;
                let r = self.sema.with_selection_place(mem_place, |s| {
                    s.act_on_template_member_bound(
                        base,
                        Some(owner),
                        name,
                        targs,
                        false,
                        loc,
                        op,
                        arrow,
                    )
                });
                self.sema.pattern_member_access = false;
                r
            }
        } else {
            if self.check_member_access_dep_base_lookup_changed(
                (orig_base, q, orig_name),
                (base, qual, name),
                arrow,
                loc,
            ) {
                self.note_deferred_this(None, this_at);
                return Ok(self.sema.recover_err(&[base], loc));
            }
            self.sema.pattern_member_access = true;
            let r = self.sema.with_selection_place(mem_place, |s| {
                s.act_on_template_member_q(base, qual, name, targs, false, loc, op, arrow)
            });
            self.sema.pattern_member_access = false;
            r
        };
        if let Some(w) = conv_written {
            self.sema.note_conv_written_type(r, w);
        }
        self.note_deferred_this(Some(r), this_at);
        Ok(r)
    }

    #[inline(never)]
    #[allow(
        clippy::too_many_lines,
        reason = "extracted from expr_node to keep its recursive stack frame small"
    )]
    fn subst_dependent_scope_member_expr(
        &mut self,
        e: ExprId,
        n: ExprNode,
        loc: Loc,
    ) -> SubstResult<ExprId> {
        let Some(orig_base) = ExprId::from_raw(n.a()) else {
            return self.implicit_dependent_member(e, loc);
        };
        let mut arrow = n.aux() & 1 != 0;
        let relook = self.pattern_object_dependent(orig_base, arrow);
        let (mut base, this_at) = self.member_base_deferred(orig_base)?;
        self.note_site_object(loc, base, arrow);
        let orig_q = self.sema.ast.templates.expr_nns.get(e).copied();
        let qual = match orig_q {
            Some(q) => {
                let at = self.sema.ast.templates.expr_begin.get(e).copied().unwrap_or(loc);
                let saved_nns = self.take_failed_nns();
                let relooks = self.relook_applies(relook, base, arrow);
                // A first name that the definition did not find is looked up
                // in the class of the object, also of `c->` with an
                // `operator->` of the current instantiation (WP-5817).
                if relooks || self.rooted_in_member(q) {
                    match self.member_object_for_qualifier(e, base, arrow, loc) {
                        Ok(v) => (base, arrow) = v,
                        Err(r) => {
                            self.failed_nns = saved_nns;
                            self.note_deferred_this(None, this_at);
                            return Ok(r);
                        }
                    }
                }
                let relooked = if relooks {
                    match self.relook_member_root(e, q, base, arrow, at) {
                        Ok(RelookedRoot::Other(v)) => Some(v),
                        Ok(RelookedRoot::Same(c)) => {
                            // A dependent object's (`T`) is recorded when
                            // the class names something else.
                            if matches!(relook, PatternObject::Class) {
                                self.sema.note_written_spec_root_in_class(e, c);
                            }
                            None
                        }
                        Ok(RelookedRoot::NotInClass) => None,
                        Err(RelookStop { .. }) => {
                            self.failed_nns = saved_nns;
                            self.poison_req_key();
                            self.sema.poison_failed_lookup_prefix();
                            return Err(SubstFail);
                        }
                    }
                } else {
                    None
                };
                let res = match relooked {
                    Some((ctx, nns)) => Ok(crate::using::Qualifier { ctx, nns, loc: at }),
                    None => self.member_qualifier(e, q, base, arrow, at),
                };
                match res {
                    Ok(qual) => {
                        self.failed_nns = saved_nns;
                        Some(qual)
                    }
                    Err(err) => {
                        self.flush_failed_nns(
                            kiln_ast::written_refs::PatternNode::Expr(e),
                            saved_nns,
                        );
                        return Err(err);
                    }
                }
            }
            None => None,
        };
        let orig_name = self.sema.ast.dependent_member_name(e);
        let (name, conv_written) = match self.expr_member_name(e, orig_name, loc) {
            Ok(v) => v,
            Err(err) => {
                if let Some(q) = qual
                    && self.pack.found.is_none()
                {
                    self.sema.note_written_spec_nns_failed(
                        kiln_ast::written_refs::PatternNode::Expr(e),
                        None,
                        Some(q.nns),
                        false,
                        None,
                    );
                }
                if self.sema.ast.templates.expr_nns.get(e).is_some() {
                    self.poison_req_only_key();
                }
                return Err(err);
            }
        };
        let targs = match self.sema.ast.templates.expr_targs.get(e).copied() {
            Some(l) => match self.args(l, loc) {
                Ok(l) => Some(l),
                Err(err) => {
                    if let Some(q) = qual
                        && self.pack.found.is_none()
                    {
                        self.sema.note_written_spec_nns_failed(
                            kiln_ast::written_refs::PatternNode::Expr(e),
                            None,
                            Some(q.nns),
                            false,
                            None,
                        );
                    }
                    return Err(err);
                }
            },
            None => None,
        };
        if let Some(q) = qual
            && self.sema.ast.written_refs.has_pattern_nodes()
        {
            self.subst_expr_nns = Some((e, q.nns));
        }
        let kw = n.aux() & 2 != 0;
        let op = self.sema.ast.templates.member_op_loc.get(e).copied().unwrap_or(loc);
        let bound_owner = if qual.is_none()
            && let Some(owner) = self.sema.ast.templates.dependent_using_owner.get(e).copied()
        {
            let owner = self.find_instantiated_decl(owner, loc)?;
            Some(self.sema.ast.definition(owner).unwrap_or(owner))
        } else {
            None
        };
        let pre_found =
            self.expand_dependent_member_found(e, qual.map(|q| q.ctx).or(bound_owner), loc)?;
        let mem_place = self.sema.expr_row_performer(e);
        let trapped = self.sema.sfinae_errors();
        let r = match pre_found {
            ExpandedMemberFound::EmptyPack => {
                self.diagnose_empty_pack_using(Some(base), name, true, loc)
            }
            ExpandedMemberFound::Found(found) => {
                let prev = std::mem::replace(&mut self.sema.pattern_member_access, true);
                let r = self.sema.with_selection_place(mem_place, |s| {
                    s.act_on_template_member_found(
                        base,
                        qual,
                        bound_owner,
                        found,
                        name,
                        targs,
                        kw,
                        loc,
                        op,
                        arrow,
                    )
                });
                self.sema.pattern_member_access = prev;
                r
            }
            ExpandedMemberFound::None if bound_owner.is_some() => {
                let prev = std::mem::replace(&mut self.sema.pattern_member_access, true);
                let r = self.sema.with_selection_place(mem_place, |s| {
                    s.act_on_template_member_bound(
                        base,
                        bound_owner,
                        name,
                        targs,
                        kw,
                        loc,
                        op,
                        arrow,
                    )
                });
                self.sema.pattern_member_access = prev;
                r
            }
            ExpandedMemberFound::None => {
                if self.check_member_access_dep_base_lookup_changed(
                    (orig_base, orig_q, orig_name),
                    (base, qual, name),
                    arrow,
                    loc,
                ) {
                    // No row for the `->` of this refusal (spec/ast.md
                    // §18.14.12), though its `operator->` was called above.
                    self.sema.written_walk_prov.applied_arrow =
                        crate::lookup::AppliedArrow::Unapplied;
                    self.note_deferred_this(None, this_at);
                    return Ok(self.sema.recover_err(&[base], loc));
                }
                self.sema.with_selection_place(mem_place, |s| {
                    s.act_on_template_member_q(base, qual, name, targs, kw, loc, op, arrow)
                })
            }
        };
        if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(r) {
            self.sema.note_written_expr_attempt_failure(e);
        }
        if let Some(w) = conv_written {
            self.sema.note_conv_written_type(r, w);
        }
        self.note_deferred_this(Some(r), this_at);
        Ok(r)
    }

    #[inline(never)]
    #[allow(
        clippy::too_many_lines,
        reason = "extracted from expr_node to keep its recursive stack frame small"
    )]
    fn subst_dependent_scope_decl_ref_expr(
        &mut self,
        e: ExprId,
        n: ExprNode,
        loc: Loc,
    ) -> SubstResult<ExprId> {
        let addr = std::mem::take(&mut self.sema.address_operand);
        let callee = std::mem::take(&mut self.as_callee);
        let Some(orig_nns) = NnsId::try_new(n.a()) else {
            return Err(SubstFail);
        };
        let nns = orig_nns;
        let orig_name = self.sema.ast.dependent_scope_ref_name(e);
        let name = orig_name;
        let begin = self.sema.ast.templates.expr_begin.get(e).copied().unwrap_or(loc);
        if let Some(qual) = self.ci_rebuild {
            let (name, conv_written) = self.expr_member_name(e, name, loc)?;
            if let Some(r) = self.ci_member_ref(e, qual, nns, name, (begin, loc), callee)? {
                if let Some(w) = conv_written {
                    self.sema.note_conv_written_type(r, w);
                }
                return Ok(r);
            }
            if let Some(l) = self.sema.ast.templates.expr_targs.get(e).copied() {
                let nl = self.args(l, loc)?;
                if nl != l {
                    let r = self.sema.act_dependent_scope_ref(nns, name, Some(nl), begin, loc);
                    if let Some(w) = conv_written {
                        self.sema.note_conv_written_type(r, w);
                    }
                    self.keep_template_kw(e, r);
                    return Ok(r);
                }
            }
            return Ok(e);
        }
        // The qualifier is written inside this expression: its
        // written occurrences are the ones from `begin` to its end
        // (spec/sema.md §18.9.4).
        let saved_nns = self.take_failed_nns();
        let nns = match self.with_nns_entry(kiln_ast::written_refs::PatternNode::Expr(e), |s| {
            s.written_expr_scope(e, begin, |s| s.nns(nns, begin))
        }) {
            Ok(nns) => {
                self.failed_nns = saved_nns;
                nns
            }
            Err(err) => {
                self.flush_failed_nns(kiln_ast::written_refs::PatternNode::Expr(e), saved_nns);
                return Err(err);
            }
        };
        if self.sema.ast.written_refs.has_pattern_nodes() {
            self.subst_expr_nns = Some((e, nns));
        }
        let (name, conv_written) = match self.expr_member_name(e, name, loc) {
            Ok(v) => v,
            Err(err) => {
                if self.pack.found.is_none() {
                    self.sema.note_written_spec_nns_failed(
                        kiln_ast::written_refs::PatternNode::Expr(e),
                        None,
                        Some(nns),
                        false,
                        None,
                    );
                }
                self.poison_req_only_key();
                return Err(err);
            }
        };
        if self.nns_still_dependent(nns) || self.sema.is_dependent_conversion_name(name) {
            // Substituted with dependent arguments (an alias
            // template named in a template): still dependent.
            let targs = match self.sema.ast.templates.expr_targs.get(e).copied() {
                Some(l) => match self.args(l, loc) {
                    Ok(l) => Some(l),
                    Err(err) => {
                        if self.pack.found.is_none() {
                            self.sema.note_written_spec_nns_failed(
                                kiln_ast::written_refs::PatternNode::Expr(e),
                                None,
                                Some(nns),
                                false,
                                None,
                            );
                        }
                        return Err(err);
                    }
                },
                None => None,
            };
            let r = self.sema.act_dependent_scope_ref(nns, name, targs, begin, loc);
            if let Some(w) = conv_written {
                self.sema.note_conv_written_type(r, w);
            }
            return Ok(r);
        }
        // Resolve the qualifier's context early only when the pattern can be
        // a `[temp.dep.type]/6` case: completing any other qualifier here
        // (`B<X>::f()` in a requirement, with `B<int>` failing its own
        // instantiation) would report the failure, and a second attempt
        // below would then find the invalid class and add a lookup error.
        let nns_loc = self.written(crate::templ::written::WrittenKey::Nns(orig_nns), begin);
        let nns_head = self.nns_component_head(orig_nns, nns_loc);
        if self.dep_base_inherited_final_candidate(orig_nns, orig_name) {
            let nns_place = self.sema.pattern_qualifier_performer(
                kiln_ast::written_refs::PatternNode::Expr(e),
                nns_head,
                loc,
            );
            let Ok(ctx) = self.nns_context_with_place(nns, begin, nns_place) else {
                if self.pack.found.is_none() {
                    self.sema.note_written_spec_expr_unresolved(e, Some(nns), None);
                }
                return Err(SubstFail);
            };
            if let Some(pat_class) =
                self.dep_base_inherited_final_class_for(orig_nns, orig_name, ctx)
                && self.diagnose_dep_base_lookup_changed(pat_class, orig_name, ctx, name, loc)
            {
                if self.pack.found.is_none() {
                    self.sema.note_written_spec_expr_unresolved(e, Some(nns), None);
                }
                return Err(SubstFail);
            }
        }
        // `T::template x<args>` ([temp.names]/5, /6): the member
        // template the name finds after substitution.
        if let Some(l) = self.sema.ast.templates.expr_targs.get(e).copied() {
            // An operator function template-id too (`T::template
            // operator-<double>`, [temp.names]/1).
            let t = match self.with_nns_entry(kiln_ast::written_refs::PatternNode::Expr(e), |s| {
                s.member_template_named_dn_found(nns, name, loc)
            }) {
                Ok(t) => t,
                Err(found_decl) => {
                    if self.pack.found.is_none() {
                        self.sema.note_written_spec_expr_unresolved(e, Some(nns), found_decl);
                    }
                    return Err(SubstFail);
                }
            };
            // `C<T>::template v<A>`: the variable template's name
            // is access-checked as the parser checks `C::v<A>`.
            let mut var_ctx = None;
            if self.sema.kind_of(t) == DeclKind::VarTemplate
                && let Some(id) = name.as_ident()
            {
                let nns_place = self.sema.pattern_qualifier_performer(
                    kiln_ast::written_refs::PatternNode::Expr(e),
                    nns_head,
                    loc,
                );
                let Ok(ctx) = self.nns_context_with_place(nns, begin, nns_place) else {
                    if self.pack.found.is_none() {
                        self.sema.note_written_spec_expr_unresolved(e, Some(nns), None);
                    }
                    return Err(SubstFail);
                };
                var_ctx = Some((id, ctx));
                let trapped = self.sema.sfinae_errors();
                self.sema.check_var_template_name_access(id, ctx, t, loc);
                if self.sema.sfinae_errors() > trapped {
                    self.sema.note_written_expr_attempt_failure(e);
                }
            }
            let l = match self.args(l, loc) {
                Ok(l) => l,
                Err(err) => {
                    if self.pack.found.is_none() {
                        self.sema.note_written_spec_nns_failed(
                            kiln_ast::written_refs::PatternNode::Expr(e),
                            None,
                            Some(nns),
                            false,
                            None,
                        );
                    }
                    return Err(err);
                }
            };
            let args = self.sema.ast.types.args(l).to_vec();
            let tn = self.sema.template_name_for(t);
            let tid_place = self.sema.expr_row_performer(e);
            return match self
                .sema
                .with_selection_place(tid_place, |s| s.act_template_id(tn, &args, loc, loc))
            {
                Ok(crate::templ::actions::TemplateIdRef::Value(x)) => {
                    if let Some((id, ctx)) = var_ctx {
                        self.sema.note_var_template_id_shadow(x, id, Some(ctx), t);
                    }
                    // Printed with its substituted qualifier.
                    self.sema.set_template_id_begin(x, begin, loc);
                    self.sema.set_template_id_qualifier(x, nns);
                    Ok(x)
                }
                // Not called, a function template-id names its
                // one specialization, as for an unresolved
                // lookup (above): `return D<I>::template f<F>;`
                // with a deduced return type (libc++ variant's
                // `__make_dispatch`, [over.over]/3,
                // [temp.arg.explicit]/4).
                Ok(crate::templ::actions::TemplateIdRef::Overload(x)) => {
                    // With the other overloads of the name and its
                    // qualifier, as the parser forms `C::f<A>`.
                    let nns_place = self.sema.pattern_qualifier_performer(
                        kiln_ast::written_refs::PatternNode::Expr(e),
                        nns_head,
                        loc,
                    );
                    let ctx = self.nns_context_with_place(nns, begin, nns_place)?;
                    let x = self.sema.widen_function_template_id_dn(x, name, Some(ctx));
                    self.sema.set_template_id_begin(x, begin, loc);
                    self.sema.set_template_id_qualifier(x, nns);
                    Ok(if callee { x } else { self.sema.resolve_single_template_id_in(x, addr) })
                }
                // `T::template X<A>()` with `X` a class or alias
                // template once instantiated: a template-id after
                // `template` in an expression names a function or
                // variable template ([temp.names]/6,
                // [temp.res.general]/4), as clang's
                // `BuildQualifiedTemplateIdExpr` diagnoses it.
                Ok(crate::templ::actions::TemplateIdRef::Type(_)) => {
                    Ok(self.type_template_id_expr(t, nns, name, l, (begin, loc), callee))
                }
                Err(()) => {
                    if self.pack.found.is_none() {
                        self.sema.note_written_spec_expr_unresolved(e, Some(nns), None);
                    }
                    Err(SubstFail)
                }
            };
        }
        let nns_place = self.sema.pattern_qualifier_performer(
            kiln_ast::written_refs::PatternNode::Expr(e),
            nns_head,
            loc,
        );
        let Ok(ctx) = self.nns_context_with_place(nns, begin, nns_place) else {
            if self.pack.found.is_none() {
                self.sema.note_written_spec_expr_unresolved(e, Some(nns), None);
            }
            return Err(SubstFail);
        };
        // A dependent qualified-id written without `typename`
        // that names a type once instantiated ([temp.res.general]/4:
        // `T::N()`, `L::N()` for a local class `L` of a template;
        // clang's err_typename_missing, at the qualifier).
        if let Some(id) = name.as_ident()
            && let crate::decl::NameClass::Type(_, ty_decl) = self.sema.classify_name(id, Some(ctx))
        {
            let text = format!("{}{}", self.sema.nns_str(nns), self.sema.ast.symbols().as_str(id));
            let d = self.sema.diag(kiln_diag::DiagId::parse_missing_typename, begin).arg(text);
            self.sema.emit(d);
            let found_decl = if self.sema.ast.written_refs.subst_keys_on()
                && self.sema.in_failed_attempt_scope()
            {
                let f = self.sema.lookup_qualified(ctx, id, crate::lookup::LookupKind::Ordinary);
                f.found.first().copied().unwrap_or(ty_decl)
            } else {
                ty_decl
            };
            return Ok(self.sema.recover_unusable_decl(&[], loc, found_decl));
        }
        let q = crate::using::Qualifier { ctx, nns, loc: begin };
        let trapped = self.sema.sfinae_errors();
        let r = self.sema.act_on_id_expression_dn_in(name, loc, Some(q), addr);
        if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(r) {
            self.sema.note_written_expr_attempt_failure(e);
        }
        if let Some(w) = conv_written {
            self.sema.note_conv_written_type(r, w);
        }
        Ok(r)
    }

    #[inline(never)]
    fn subst_unresolved_construct_expr(
        &mut self,
        e: ExprId,
        n: ExprNode,
        loc: Loc,
        end: Loc,
    ) -> SubstResult<ExprId> {
        let written = self.sema.ast.exprs.unresolved_construct_type(e);
        let ty = self.written_expr_ty(written, e, loc)?;
        let construct_place =
            Some(self.sema.expr_type_performer(e).unwrap_or(crate::performer::Performer::unswept(
                crate::performer::SiteKind::TypeHead,
            )));
        let open = self.sema.ast.exprs.unresolved_construct_open_loc(e).unwrap_or(Loc::INVALID);
        let l = kiln_ast::ids::ListId::new(n.a());
        if n.aux() != 0 {
            let pushed = self.sema.push_selection_place(construct_place);
            let bad = self.invalid_class_braced_cast(ty, loc);
            self.sema.pop_selection_place(pushed);
            if bad {
                return Err(SubstFail);
            }
        }
        if n.aux() != 0 {
            let items: Vec<ExprId> = self.sema.ast.lists.iter::<ExprId>(l).collect();
            // `T{...}` keeps its braced list as the one argument.
            if let [x] = items[..]
                && self.sema.ast.exprs.get(x).kind() == ExprKind::InitListExpr
            {
                let il = self.init_list(x)?;
                let trapped = self.sema.sfinae_errors();
                let r = self
                    .sema
                    .with_selection_place(construct_place, |s| s.act_on_list_cast(ty, &il, loc));
                if self.sema.sfinae_errors() > trapped {
                    self.written_expr_scope(e, loc, |s| {
                        let at = s.written(crate::templ::written::WrittenKey::Type(written), loc);
                        s.note_spec_type_failure(written, at);
                    });
                }
                return Ok(r);
            }
            let out = self.init_items(&items)?;
            let lbrace = if open.is_valid() { open } else { loc };
            let il = InitList { items: out, lbrace, rbrace: end, kept: false };
            let trapped = self.sema.sfinae_errors();
            let r = self
                .sema
                .with_selection_place(construct_place, |s| s.act_on_list_cast(ty, &il, loc));
            if self.sema.sfinae_errors() > trapped {
                self.written_expr_scope(e, loc, |s| {
                    let at = s.written(crate::templ::written::WrittenKey::Type(written), loc);
                    s.note_spec_type_failure(written, at);
                });
            }
            return Ok(r);
        }
        // `T(a, {b})`: a braced operand is a placeholder again.
        let args = self.call_arg_list(l)?;
        let trapped = self.sema.sfinae_errors();
        let r = self.sema.with_selection_place(construct_place, |s| match args.as_slice() {
            [] => s.act_on_value_init_cast(ty, loc, open, end),
            [a] if !s.is_braced_arg(*a) => {
                let r = s.act_on_cast(CastStyle::Functional, ty, *a, loc, end);
                s.keep_unresolved_construct_open(r, open)
            }
            _ => s.act_on_paren_list_cast(ty, &args, loc, open, end),
        });
        if self.sema.sfinae_errors() > trapped {
            self.written_expr_scope(e, loc, |s| {
                let at = s.written(crate::templ::written::WrittenKey::Type(written), loc);
                s.note_spec_type_failure(written, at);
            });
        }
        Ok(r)
    }

    /// An erroneous expression of the pattern (spec/ast.md §5.3): the
    /// error was diagnosed when the pattern was parsed, so the
    /// instantiation is a fresh `RecoveryExpr` over the substituted
    /// children and is never diagnosed again (clang
    /// `TreeTransform::TransformRecoveryExpr`). Its `ERROR` dependence
    /// suppresses follow-on diagnostics in the enclosing expressions. The
    /// type is kept when it was known and substitutes cleanly; otherwise
    /// it is the error type (never dependent after instantiation).
    fn recovery_expr(&mut self, e: ExprId, loc: Loc) -> SubstResult<ExprId> {
        let n = self.sema.ast.exprs.get(e);
        let (ty, l, vk) = (n.ty(), kiln_ast::ids::ListId::new(n.a()), n.value_category());
        let kids: Vec<ExprId> = self.sema.ast.lists.iter::<ExprId>(l).collect();
        let mut out = Vec::with_capacity(kids.len());
        for k in kids {
            out.push(self.expr(k)?);
        }
        let ty = if self.sema.is_error_type(ty)
            || self.sema.ast.types.builtin(ty) == Some(BuiltinType::Dependent)
        {
            QualType::ERROR
        } else {
            match self.ty(ty, loc) {
                Ok(t) if !self.sema.is_dependent_type(t) => t,
                _ => QualType::ERROR,
            }
        };
        Ok(self.sema.builder().recovery(Some(ty), vk, &out, loc))
    }

    /// A new-expression ([expr.new]) rebuilt from the allocated type, the
    /// first bound, the placement arguments and the initializer as
    /// written (clang `TransformCXXNewExpr`), then analyzed again by
    /// [`crate::Sema::act_on_cxx_new`]. A dependent one was kept as
    /// written; an analyzed one (a non-dependent type over
    /// instantiation-dependent operands, `new S[2]{{x}, {x, 1}}`) goes
    /// back to its written form: the placement arguments before their
    /// conversions and the initializer before its initialization
    /// ([`Self::new_initializer`]), so the allocation function is looked
    /// up and the initialization done anew.
    fn new_expr(&mut self, e: ExprId, loc: Loc, end: Loc) -> SubstResult<ExprId> {
        use crate::declspec::{Chunk, Declarator, DeclaratorContext};
        use crate::new_delete::{NewPlacement, NewTypeId};
        let n = *self.sema.ast.exprs.get(e);
        let x = *self.sema.ast.exprs.new_extra(e);
        let placement = match x.placement {
            // Only default arguments: no new-placement was written.
            Some(l)
                if self.sema.ast.lists.iter::<ExprId>(l).next().is_some_and(|a| {
                    self.sema.ast.exprs.get(a).kind() == ExprKind::CXXDefaultArgExpr
                }) =>
            {
                None
            }
            // The allocation function's default arguments are added again.
            Some(l) => {
                Some(NewPlacement { args: self.call_arg_list(l)?, lparen: loc, rparen: loc })
            }
            None => None,
        };
        let base = self.written_expr_ty(x.allocated_ty, e, x.type_loc)?;
        let new_place = self.sema.expr_type_performer(e);
        let mut declarator = Declarator::new(DeclaratorContext::TypeName, x.type_loc);
        declarator.site = crate::declspec::DeclSite::New;
        if n.has(ExprFlags::ARRAY_FORM) {
            let size = self.opt_expr(x.array_size)?;
            declarator.chunks.push(Chunk::Array { size, loc: x.type_loc });
        }
        let auto_loc =
            self.sema.inst.concepts.new_auto_locs.get(&e).copied().unwrap_or(Loc::INVALID);
        let tid = NewTypeId {
            base,
            declarator,
            loc: x.type_loc,
            auto_loc,
            constraint_arg_locs: Vec::new(),
            parenthesized: false,
        };
        let init = self.new_initializer(e, x.init, loc)?;
        let global = n.has(ExprFlags::GLOBAL);
        let trapped = self.sema.sfinae_errors();
        let r = self.sema.act_on_cxx_new(global, loc, placement, tid, init, end, new_place);
        if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(r) {
            self.sema.note_written_oper_attempt_failure(e);
        }
        Ok(r)
    }

    /// The written new-initializer of new-expression `e` from its stored
    /// initializer `init` ([expr.new]/23): a dependent one is the
    /// `ParenListExpr` or braced list as written; an analyzed one is
    /// mapped back through [`Self::initializer`], its style (parentheses
    /// or braces) kept, a value-initialization `new T()` being the empty
    /// parentheses.
    fn new_initializer(
        &mut self,
        e: ExprId,
        init: Option<ExprId>,
        loc: Loc,
    ) -> SubstResult<crate::new_delete::NewInit> {
        use crate::new_delete::NewInit;
        use kiln_ast::decl::InitStyle;
        use kiln_ast::expr::NewInitStyle;
        let style = self.sema.ast.exprs.new_init_style(e);
        let braces = style == NewInitStyle::Braces;
        let empty = |braces: bool| {
            if braces {
                NewInit::List(InitList { items: Vec::new(), lbrace: loc, rbrace: loc, kept: false })
            } else {
                NewInit::Paren(Vec::new(), loc, loc)
            }
        };
        let Some(i) = init.filter(|_| style != NewInitStyle::None) else {
            return Ok(if style == NewInitStyle::None { NewInit::None } else { empty(braces) });
        };
        let node = *self.sema.ast.exprs.get(i);
        match node.kind() {
            ExprKind::ParenListExpr => {
                let l = kiln_ast::ids::ListId::new(node.a());
                let args = self.call_arg_list(l)?;
                let r = self.sema.ast.exprs.end_loc(i).unwrap_or(node.loc());
                return Ok(NewInit::Paren(args, node.loc(), r));
            }
            ExprKind::InitListExpr if braces => return Ok(NewInit::List(self.init_list(i)?)),
            _ => {}
        }
        // `new T()`: the value-initialization of the analyzed form.
        if self.sema.ast.exprs.get(self.peel_initializer(i)).kind()
            == ExprKind::ImplicitValueInitExpr
        {
            return Ok(empty(braces));
        }
        let written = if braces { InitStyle::List } else { InitStyle::Call };
        Ok(match (self.initializer(i, written)?, braces) {
            (None, b) => empty(b),
            (Some(Initializer::List(l)), true) => NewInit::List(l),
            (Some(Initializer::Paren(v, l, r)), false) => NewInit::Paren(v, l, r),
            (Some(Initializer::Expr(x)), false) => NewInit::Paren(vec![x], loc, loc),
            (Some(Initializer::Expr(x)), true) => {
                let items = vec![InitItem { designator: Vec::new(), value: InitValue::Expr(x) }];
                NewInit::List(InitList { items, lbrace: loc, rbrace: loc, kept: false })
            }
            // `new T[n](a, {b})` (P0960) analyzed into a list: the
            // elements as parenthesized arguments.
            (Some(Initializer::List(l)), false) => {
                let args = l
                    .items
                    .into_iter()
                    .map(|it| match it.value {
                        InitValue::Expr(x) => x,
                        InitValue::List(n) => self.sema.act_on_braced_arg(n),
                    })
                    .collect();
                NewInit::Paren(args, l.lbrace, l.rbrace)
            }
            (Some(Initializer::Paren(v, l, r)), true) => {
                let items = v
                    .into_iter()
                    .map(|x| InitItem { designator: Vec::new(), value: InitValue::Expr(x) })
                    .collect();
                NewInit::List(InitList { items, lbrace: l, rbrace: r, kept: false })
            }
        })
    }

    /// The object expression of a member access: an implicit `this` is
    /// rebuilt implicit.
    /// The member name `name` of a member access, substituted: the target
    /// type of a conversion-function-id is rebuilt (`t.operator T()`,
    /// [temp.dep.type]); identifiers and operator names are kept.
    /// `^^nns name` with a dependent `nns` (spec/reflection-repr.md §2,
    /// WP-519): the entity the qualified-id names once `nns` is
    /// substituted, reflected as the parser reflects a non-dependent one
    /// (the name is not looked up again by its spelling: the
    /// `DependentScopeDeclRefExpr` keeps the `DeclName`).
    fn reflect_dependent_name(&mut self, r: ExprId, loc: Loc, end: Loc) -> SubstResult<ExprId> {
        let Some(e) = self.sema.ast.exprs.reflect_dependent_name(r) else { return Ok(r) };
        // `^^ns::f<T>`, `^^operator==<T>`: the function template-id with
        // its arguments substituted names one specialization
        // ([over.over]/3), as a non-dependent one does.
        if self.sema.ast.exprs.get(e).kind() == ExprKind::UnresolvedLookupExpr {
            let name_loc = self.sema.ast.exprs.get(e).loc();
            let x = self.callee(e)?;
            let x = crate::templ::actions::TemplateIdRef::Overload(x);
            return Ok(self.sema.act_on_reflect_template_id(x, name_loc, loc, end));
        }
        let errors = self.sema.written_spec_errors();
        let carry_mark = if errors.is_some() {
            self.sema.attempt_carry_mark()
        } else {
            crate::written_specs::CarryLookupMark::default()
        };
        let res = self.reflect_dependent_scope_name(e, loc, end);
        if let Some(errors) = errors {
            let kept = if let Ok((r, target, nns)) = res {
                self.sema.note_written_spec_reflect(e, r, target, Some(nns), carry_mark)
            } else {
                self.sema.note_written_spec_failed(e, errors);
                false
            };
            self.sema.finish_carry_node(carry_mark, kept);
        }
        res.map(|(r, _, _)| r)
    }

    /// The `^^` operand at `loc` failed to substitute; `before` marks the
    /// failure evidence of the attempt scope until then. An attempt commits
    /// its key as `Failed` with what the operand recorded, like any other
    /// failed name (spec/ast.md §18.14.12). One that recorded nothing
    /// charges a miss, unless its parts account for themselves
    /// (`accounted`). Outside an attempt the scope is poisoned.
    #[inline(never)]
    fn account_reflect_failure(
        &mut self,
        before: Option<(crate::written_keys::KeyScopeId, u32, usize, u16, bool)>,
        accounted: bool,
        loc: Loc,
    ) {
        if before.is_none() || !self.sema.inst.stack.is_sfinae() {
            self.poison_req_key();
        } else if !accounted
            && self.pack.found.is_none()
            && !self.sema.active_attempt_has_new_evidence(before)
        {
            self.sema.note_failed_sfinae_lookup_miss(loc);
        }
    }

    /// The operand `e` of a `^^` failed after its qualifier `nns` was
    /// substituted and before its name was looked up: its attempt's rows
    /// for the qualifier (as [`Self::subst_dependent_scope_decl_ref_expr`]
    /// records them).
    fn note_reflect_prefix_failed(&mut self, e: ExprId, nns: NnsId) {
        if self.pack.found.is_none() {
            let node = kiln_ast::written_refs::PatternNode::Expr(e);
            self.sema.note_written_spec_nns_failed(node, None, Some(nns), false, None);
        }
    }

    /// The name of the `^^` operand `e` does not resolve in its substituted
    /// qualifier `nns`; `found` is an unusable declaration lookup reached.
    fn note_reflect_name_failed(&mut self, e: ExprId, nns: NnsId, found: Option<DeclId>) {
        if self.pack.found.is_none() {
            self.sema.note_written_spec_expr_unresolved(e, Some(nns), found);
        }
    }

    /// The class or namespace the substituted qualifier `nns` of the `^^`
    /// operand `e` names, completed for the qualifier component `head`.
    fn reflect_operand_context(
        &mut self,
        e: ExprId,
        nns: NnsId,
        head: Loc,
        (begin, name_loc): (Loc, Loc),
    ) -> SubstResult<DeclId> {
        let node = kiln_ast::written_refs::PatternNode::Expr(e);
        let place = self.sema.pattern_qualifier_performer(node, head, name_loc);
        let r = self.nns_context_with_place(nns, begin, place);
        if r.is_err() {
            self.note_reflect_name_failed(e, nns, None);
        }
        r
    }

    /// The reflection the dependent qualified operand `e` (a
    /// `DependentScopeDeclRefExpr`) of a `^^` gives once substituted, what
    /// its last name names, and its substituted qualifier. Rows, places and
    /// failures are recorded as for the same name without `^^`
    /// ([`Self::subst_dependent_scope_decl_ref_expr`]).
    fn reflect_dependent_scope_name(
        &mut self,
        e: ExprId,
        loc: Loc,
        end: Loc,
    ) -> SubstResult<(ExprId, Target, NnsId)> {
        let Some(orig_nns) = NnsId::try_new(self.sema.ast.exprs.get(e).a()) else {
            return Err(SubstFail);
        };
        let node = kiln_ast::written_refs::PatternNode::Expr(e);
        let name = self.sema.ast.dependent_scope_ref_name(e);
        let name_loc = self.sema.ast.exprs.get(e).loc();
        let begin = self.sema.ast.templates.expr_begin.get(e).copied().unwrap_or(name_loc);
        let template_kw = self.sema.ast.templates.template_kw.get(e).copied();
        let targs = self.sema.ast.templates.expr_targs.get(e).copied();
        let saved_nns = self.take_failed_nns();
        let nns = match self
            .with_nns_entry(node, |s| s.written_expr_scope(e, begin, |s| s.nns(orig_nns, begin)))
        {
            Ok(nns) => {
                self.failed_nns = saved_nns;
                nns
            }
            Err(err) => {
                self.flush_failed_nns(node, saved_nns);
                return Err(err);
            }
        };
        // A destructor name keeps its (substituted) type to check against
        // the class the qualifier names.
        let parts = if let DeclNameView::Destructor(t) = self.sema.ast.names.view(name) {
            self.ty(QualType::unqual(t), name_loc).map(|t| {
                let canon = self.sema.ast.types.canonical(t).ty();
                (self.sema.ast.names.destructor(canon), Some(t), None)
            })
        } else {
            self.expr_member_name(e, name, name_loc).map(|(name, conv)| (name, None, conv))
        };
        let (name, destroyed, conv_written) =
            parts.inspect_err(|_| self.note_reflect_prefix_failed(e, nns))?;
        if self.nns_still_dependent(nns) {
            let targs = match targs {
                Some(l) => Some(self.reflect_operand_args(e, nns, l, loc)?),
                None => None,
            };
            let r = self.sema.act_on_reflect_dependent(
                (nns, begin),
                name,
                targs,
                template_kw,
                None,
                name_loc,
                loc,
                end,
            );
            if let Some(w) = conv_written {
                self.sema.note_conv_written_type(r, w);
            }
            return Ok((r, self.sema.reflect_dependent_target(r), nns));
        }
        let nns_loc = self.written(crate::templ::written::WrittenKey::Nns(orig_nns), begin);
        let head = self.nns_component_head(orig_nns, nns_loc);
        // `^^T::template m<args>` ([temp.names]/5): the member template's
        // specialization, as `^^C::m<args>` reflects it.
        if let Some(l) = targs {
            let at = (begin, name_loc, loc);
            let (res, ctx) = self.reflect_member_template_id(e, (nns, head), name, l, at)?;
            let (r, target) = self.sema.reflect_template_id(res, name_loc, loc, end);
            let r = self.sema.check_reflect_dependent_kind(r, ctx, name, true, name_loc, loc);
            return Ok((r, target, nns));
        }
        let ctx = self.reflect_operand_context(e, nns, head, (begin, name_loc))?;
        if let Some(t) = destroyed {
            let class = self.sema.ast.types.as_record(t);
            if class.map(|c| self.sema.ast.first(c)) != Some(self.sema.ast.first(ctx)) {
                let r = self.sema.reflect_bad_operand(name_loc, loc);
                return Ok((r, Target::Unresolved, nns));
            }
            let (r, target) = self.sema.reflect_destructor_of(ctx, name_loc, loc, end);
            return Ok((r, target, nns));
        }
        let q = crate::using::Qualifier { ctx, nns, loc: begin };
        let (r, target, _) = self.sema.reflect_dn(Some(q), name, None, name_loc, loc, end);
        let template_kw = template_kw.is_some();
        let r = self.sema.check_reflect_dependent_kind(r, ctx, name, template_kw, name_loc, loc);
        if let Some(w) = conv_written {
            self.sema.note_conv_written_type(r, w);
        }
        Ok((r, target, nns))
    }

    /// The template arguments `l` of the `^^` operand `e`, substituted.
    fn reflect_operand_args(
        &mut self,
        e: ExprId,
        nns: NnsId,
        l: ArgListId,
        loc: Loc,
    ) -> SubstResult<ArgListId> {
        self.args(l, loc).inspect_err(|_| self.note_reflect_prefix_failed(e, nns))
    }

    /// The template-id `T::template m<l>` (`e`, its name `name` substituted)
    /// that a `^^` operand names in the class or namespace its substituted
    /// qualifier `nns` names (returned too): a variable template's
    /// specialization with the using-shadow the name finds, or a function
    /// template's overload set with the name's other overloads. An operator-
    /// or literal-operator-id too (`^^T::template operator()<int>`,
    /// [temp.names]/1).
    fn reflect_member_template_id(
        &mut self,
        e: ExprId,
        (nns, head): (NnsId, Loc),
        name: DeclName,
        l: ArgListId,
        (begin, name_loc, loc): (Loc, Loc, Loc),
    ) -> SubstResult<(crate::templ::actions::TemplateIdRef, DeclId)> {
        use crate::templ::actions::TemplateIdRef;
        let node = kiln_ast::written_refs::PatternNode::Expr(e);
        let Some(id) = name.as_ident() else {
            let ctx = self.reflect_operand_context(e, nns, head, (begin, name_loc))?;
            let l = self.reflect_operand_args(e, nns, l, loc)?;
            let args = self.sema.ast.types.args(l).to_vec();
            let x = self.sema.act_on_operator_template_id(name, &args, name_loc, Some(ctx), false);
            self.sema.set_template_id_begin(x, begin, name_loc);
            self.sema.set_template_id_qualifier(x, nns);
            return Ok((TemplateIdRef::Overload(x), ctx));
        };
        let t = self
            .with_nns_entry(node, |s| s.member_template_named_found(nns, id, name_loc))
            .map_err(|found| {
                self.note_reflect_name_failed(e, nns, found);
                SubstFail
            })?;
        let l = self.reflect_operand_args(e, nns, l, loc)?;
        let args = self.sema.ast.types.args(l).to_vec();
        let tn = self.sema.template_name_for(t);
        let place = self.sema.expr_row_performer(e);
        let res = self
            .sema
            .with_selection_place(place, |s| s.act_template_id(tn, &args, name_loc, name_loc))
            .map_err(|()| {
                self.note_reflect_name_failed(e, nns, None);
                SubstFail
            })?;
        let ctx = self.reflect_operand_context(e, nns, head, (begin, name_loc))?;
        let (x, res) = match res {
            TemplateIdRef::Value(x) => {
                self.sema.note_var_template_id_shadow(x, id, Some(ctx), t);
                (x, TemplateIdRef::Value(x))
            }
            TemplateIdRef::Overload(x) => {
                let x = self.sema.widen_function_template_id(x, id, Some(ctx));
                (x, TemplateIdRef::Overload(x))
            }
            TemplateIdRef::Type(_) => return Ok((res, ctx)),
        };
        self.sema.set_template_id_begin(x, begin, name_loc);
        self.sema.set_template_id_qualifier(x, nns);
        Ok((res, ctx))
    }

    /// Substitutes the written conversion target type carried in
    /// [`kiln_ast::expr::ColdExprData::conv_written_type`] on `e`, if any,
    /// returning the substituted written type when it remains
    /// instantiation-dependent (nested template partial substitution).
    fn subst_conv_written_type(&mut self, e: ExprId, loc: Loc) -> SubstResult<Option<QualType>> {
        let Some(written) = self.sema.ast.exprs.conv_written_type(e) else {
            return Ok(None);
        };
        let t = self.written_expr_scope(e, loc, |s| s.ty(written, loc))?;
        Ok(self.sema.is_instantiation_dependent_type(t).then_some(t))
    }

    /// Substitutes member/qualified-id name `name` of expression `e`, using
    /// `ColdExprData::conv_written_type(e)` when present so written pattern
    /// nodes and SFINAE on aliases (`operator void_t<...>*`) are preserved
    /// while `DeclNameView::Conversion` stays canonical (WP-4704).
    fn expr_member_name(
        &mut self,
        e: ExprId,
        name: DeclName,
        loc: Loc,
    ) -> SubstResult<(DeclName, Option<QualType>)> {
        if let Some(written) = self.sema.ast.exprs.conv_written_type(e) {
            let t = self.written_expr_scope(e, loc, |s| s.ty(written, loc))?;
            let c = self.sema.ast.types.canonical(t);
            let still_written = self.sema.is_instantiation_dependent_type(t).then_some(t);
            return Ok((self.sema.ast.names.conversion(c), still_written));
        }
        let name = self.written_expr_scope(e, loc, |s| s.member_name(name, loc))?;
        Ok((name, None))
    }

    pub(super) fn member_name(&mut self, name: DeclName, loc: Loc) -> SubstResult<DeclName> {
        match self.sema.ast.names.view(name) {
            DeclNameView::Conversion(t) => {
                let t = self.ty(t, loc)?;
                let t = self.sema.ast.types.canonical(t);
                Ok(self.sema.ast.names.conversion(t))
            }
            // A special member's name names the substituted class
            // ([class.ctor.general]/1, [class.dtor]/1; clang's
            // `TransformDeclarationNameInfo`).
            DeclNameView::Destructor(t) => {
                let t = self.ty(QualType::unqual(t), loc)?;
                let canon = self.sema.ast.types.canonical(t).ty();
                Ok(self.sema.ast.names.destructor(canon))
            }
            DeclNameView::Constructor(t) => {
                let t = self.ty(QualType::unqual(t), loc)?;
                let canon = self.sema.ast.types.canonical(t).ty();
                Ok(self.sema.ast.names.constructor(canon))
            }
            _ => Ok(name),
        }
    }

    /// The substituted qualifier of a member access on the substituted
    /// object `base`: a leading dependent `name::` (not found where the
    /// template was defined) is looked up in the object's class now
    /// ([basic.lookup.qual.general]/2, WP-121).
    ///
    /// The completion of the qualifier's class (`p->C<T>::m` completes
    /// `C<A>`) is performed by the pattern access `e`'s qualifier entry
    /// ([`Sema::member_qualifier_performer`], spec/ast.md §18.14.12).
    fn member_qualifier(
        &mut self,
        e: ExprId,
        n: NnsId,
        base: ExprId,
        arrow: bool,
        loc: Loc,
    ) -> SubstResult<crate::using::Qualifier> {
        let place = self.member_qualifier_place(e, n, loc);
        let node = kiln_ast::written_refs::PatternNode::Expr(e);
        let (ctx, nns) = self.member_nns(node, n, base, arrow, loc, place)?;
        Ok(crate::using::Qualifier { ctx, nns, loc })
    }

    /// The performer of the qualifier `n` of pattern member access `e`
    /// substituted at anchor `loc`: its head is the qualifier's written
    /// occurrence (peeked, not consumed, so [`Self::nns`] still takes it),
    /// read from the occurrence table. A non-dependent qualifier records no
    /// occurrence and is refused (spec/ast.md §18.14.12).
    fn member_qualifier_place(
        &self,
        e: ExprId,
        n: NnsId,
        loc: Loc,
    ) -> Option<crate::performer::Performer> {
        if !self.sema.ast.written_refs.subst_keys_on() {
            return None;
        }
        let dependent =
            self.sema.ast.types.nns_flags(n).intersects(TypeFlags::DEPENDENT_INSTANTIATION);
        let nns_head = if dependent {
            let at = self.occurrence(crate::templ::written::WrittenKey::Nns(n), loc, false);
            self.nns_component_head(n, at)
        } else {
            Loc::INVALID
        };
        self.sema.member_qualifier_performer(e, nns_head, loc)
    }

    /// The type of the object of a member access on a base of type `bt`:
    /// for `arrow` what it points to, or the element type of an array.
    fn arrow_object(&self, bt: QualType, arrow: bool) -> Option<QualType> {
        let t = &self.sema.ast.types;
        if arrow { t.pointee(bt).or_else(|| t.element(bt)) } else { Some(bt) }
    }

    /// The substituted qualifier `n` of a member access, written before the
    /// name of the pattern node `node` (see
    /// [`Self::member_qualifier`]); `place` performs the completion of its
    /// final class component.
    fn member_nns(
        &mut self,
        node: kiln_ast::written_refs::PatternNode,
        n: NnsId,
        base: ExprId,
        arrow: bool,
        loc: Loc,
        place: Option<crate::performer::Performer>,
    ) -> SubstResult<(DeclId, NnsId)> {
        // `u.Base::get()` whose object is still dependent (a generic
        // lambda of the template being instantiated): `Base` is looked
        // up in the object's class at the instantiation that makes it one
        // ([basic.lookup.qual.general]/2, [temp.dep.type]/6).
        if self.rooted_in_member(n) {
            let bt = self.sema.ety(base);
            let obj = self.arrow_object(bt, arrow);
            if self.sema.ast.types.is_dependent(obj.unwrap_or(bt)) {
                return Ok((self.sema.decltype_scope_marker(), n));
            }
        }
        match self.sema.ast.types.nns_view(n) {
            Nns::Identifier { prefix: None, name } => {
                let bt = self.sema.ety(base);
                let obj = self.arrow_object(bt, arrow);
                let Some(rec) = obj.and_then(|o| self.sema.ast.types.as_record(o)) else {
                    let d = self
                        .sema
                        .diag(kiln_diag::DiagId::sema_undeclared_var_use, loc)
                        .arg(self.sema.ast.symbols().as_str(name).to_owned());
                    self.sema.emit(d);
                    return Err(SubstFail);
                };
                let def = self.sema.ast.definition(rec).unwrap_or(rec);
                let found = self.sema.lookup_in_class(def, name, crate::lookup::LookupKind::Nested);
                self.sema.note_relooked_root(node, Some(def));
                let Some((c, spelled)) = self.sema.nested_name_from_found(None, name, &found, loc)
                else {
                    let at = self.occurrence(crate::templ::written::WrittenKey::Nns(n), loc, false);
                    self.note_failed_nns_found(at, None, found.decls.first().copied());
                    return Err(SubstFail);
                };
                let n = self.sema.nns_component(None, c, spelled);
                self.note_relooked(n);
                Ok((c, n))
            }
            Nns::Identifier { prefix: Some(p), name } if self.rooted_in_member(p) => {
                let (pc, pn) = self.member_nns(node, p, base, arrow, loc, None)?;
                let nl = self.written(crate::templ::written::WrittenKey::Nns(n), loc);
                let pat_nl = if self.written_locs {
                    nl
                } else {
                    self.occurrence(crate::templ::written::WrittenKey::Nns(n), loc, false)
                };
                self.sema.key_scopes.last_failed_nns_found = None;
                let trapped = self.sema.sfinae_errors();
                let Some((c, spelled)) = self.sema.act_on_nested_name_spelled(Some(pc), name, nl)
                else {
                    let found_decl = self.sema.key_scopes.last_failed_nns_found.take();
                    self.note_failed_nns_found(pat_nl, Some(pn), found_decl);
                    return Err(SubstFail);
                };
                if self.sema.sfinae_errors() > trapped && !self.guessed(pat_nl) {
                    self.sema.note_written_attempt_failure_at_loc(pat_nl);
                }
                let n = self.sema.nns_component(Some(pn), c, spelled);
                self.note_relooked(n);
                Ok((c, n))
            }
            _ => {
                let q = self.nns(n, loc)?;
                // Still dependent (`u.B<decltype(u)>::get()` in a generic
                // lambda of the template being instantiated): the access
                // stays a member of an unknown specialization
                // ([temp.dep.type]/6, [temp.dep.expr]/5), named through
                // the dependent-scope context.
                if self.nns_still_dependent(q) {
                    return Ok((self.sema.decltype_scope_marker(), q));
                }
                let ctx = match place {
                    Some(p) => self.nns_context_with_place(q, loc, Some(p)),
                    None => self.nns_context(q, loc),
                };
                let Ok(c) = ctx else {
                    self.note_failed_nns_terminal(Some(q));
                    return Err(SubstFail);
                };
                // The injected-class-name of the class template being
                // instantiated (`this->S::f()` in `S<A>`) names the
                // pattern: map it to the instantiation (§5.6).
                let c = if self.sema.kind_of(c) == DeclKind::CXXRecord {
                    self.find_instantiated_decl(c, loc)?
                } else {
                    c
                };
                Ok((c, q))
            }
        }
    }

    /// Whether the first component of the qualifier of a member access on
    /// pattern object `base` (`arrow`: `base->`) is looked up in the
    /// object's class again ([`Self::relook_member_root`]): the object is
    /// type-dependent and no class was known at the definition
    /// ([`Sema::begin_member_qualifier`]'s `MemberScope::Dependent`).
    /// [`PatternObject::Spec`] when the object is a `C<...>` written out,
    /// the current instantiation if the instantiated function is a member
    /// or a friend of the specialization the object becomes
    /// (`this->acme::B::f()`, `p->...` with `p` a `C<T *> *` in the partial
    /// specialization `C<T *>`: the class was known at the definition,
    /// looked up there, and its qualifier stands, as clang's
    /// `BuildCXXNestedNameSpecifier` with the current instantiation as
    /// the lookup context).
    fn pattern_object_dependent(&self, base: ExprId, arrow: bool) -> PatternObject {
        self.sema.pattern_object(self.sema.ety(base), arrow)
    }

    /// Whether the qualifier of a member access whose pattern object was
    /// `relook` is looked up again on substituted object `base`: not for
    /// a known class, nor when the pattern's object was the current
    /// instantiation: the class of `base` encloses the function being
    /// instantiated (or the friend's definition) and is instantiated from
    /// what the pattern's type names.
    fn relook_applies(&self, relook: PatternObject, base: ExprId, arrow: bool) -> bool {
        let t = &self.sema.ast.types;
        let bt = self.sema.ety(base);
        // `x` itself for `x->` on a class, before its `operator->`.
        let obj = match t.pointee(bt).or_else(|| t.element(bt)) {
            Some(o) if arrow => o,
            _ => bt,
        };
        let Some(rec) = t.as_record(obj) else {
            return !matches!(relook, PatternObject::Known);
        };
        let rec = self.sema.ast.definition(rec).unwrap_or(rec);
        match relook {
            PatternObject::Known => false,
            PatternObject::Dependent => true,
            PatternObject::Class | PatternObject::ArrowClass => {
                !self.sema.encloses(rec, self.sema.ctx)
            }
            PatternObject::Spec(ty) => {
                !(self.sema.encloses_with_friends(rec) && self.names_pattern_of(ty, rec))
            }
        }
    }

    /// Whether pattern type `ty`, a class template specialization written
    /// out (`C<T>`, `C<T *>`), names the template or partial specialization
    /// that `rec`, which `ty` became, was instantiated from
    /// ([temp.dep.type]/1.2, /1.3).
    fn names_pattern_of(&self, ty: QualType, rec: DeclId) -> bool {
        use kiln_ast::types::TypeView;
        let ast = &self.sema.ast;
        let t = &ast.types;
        let spec_args = |q: QualType| match t.view(q.ty()) {
            TypeView::TemplateSpecialization { args, alias: false, .. } => Some(args),
            _ => None,
        };
        let Some(p) = self.pattern_of_inst_class(rec) else { return false };
        if let Some((_, partial)) = ast.partial_spec_info(p) {
            // The canonical type has the default arguments that `ty` omits
            // (`Sema::dependent_class_spec_type`).
            let flat = |l: ArgListId| {
                t.args(l).iter().flat_map(|a| match a.view() {
                    ArgView::Pack(l) => t.args(l),
                    _ => std::slice::from_ref(a),
                })
            };
            let canon = |&a: &TemplateArg| t.canonical_arg(a);
            return spec_args(t.canonical(ty))
                .is_some_and(|args| flat(args).map(canon).eq(flat(partial.args).map(canon)));
        }
        let mut q = ty;
        while spec_args(q).is_none() {
            let next = t.desugar_once(q);
            if next == q {
                return false;
            }
            q = next;
        }
        let own = ast.described_template(p);
        spec_args(q).zip(own).is_some_and(|(args, own)| self.sema.names_own_args(own, args))
    }

    /// The object of member access `e`, substituted as `base`, before the
    /// access's qualifier is looked up in its class (clang
    /// `ActOnStartCXXMemberReference`): the `operator->` calls of `x->N::m`
    /// on a class `x` are applied ([over.ref]/1), and the object's class
    /// (for `x->` on an array, its elements' class: the array decays),
    /// which must be complete ([expr.ref]/4), is instantiated as
    /// `Sema::member_object` does it after the qualifier. The object and
    /// whether the access is still an arrow; `Err` carries the recovery
    /// expression after the diagnostic. A class with no definition is
    /// diagnosed by the member access.
    fn member_object_for_qualifier(
        &mut self,
        e: ExprId,
        base: ExprId,
        arrow: bool,
        loc: Loc,
    ) -> Result<(ExprId, bool), ExprId> {
        if self.sema.ast.types.is_dependent(self.sema.ety(base)) {
            return Ok((base, arrow));
        }
        let op = self.sema.ast.templates.member_op_loc.get(e).copied().unwrap_or(loc);
        let place = self.sema.expr_row_performer(e);
        self.sema.with_selection_place(place, |s| {
            // Here, for the access is then formed on the result of the
            // `operator->` calls (`note_applied_arrow` keeps the first).
            s.note_applied_arrow(base, arrow);
            let (base, arrow) = s.member_arrow_base(base, loc, op, arrow)?;
            let bt = s.ety(base);
            let t = &s.ast.types;
            let obj = if arrow { t.pointee(bt).or_else(|| t.element(bt)) } else { Some(bt) };
            if let Some(obj) = obj
                && s.ast.types.as_record(obj).is_some_and(|r| s.ast.definition(r).is_none())
                && s.instantiation_fails_no_base_read(obj, op)
            {
                return Err(s.recover_err(&[base], loc));
            }
            Ok((base, arrow))
        })
    }

    /// The qualifier `N::...::` of the member access `e` on substituted object
    /// `base` whose pattern object was type-dependent
    /// ([`Self::pattern_object_dependent`]) and whose first component `N`
    /// the definition context found: `N` is looked up in the object's
    /// class first, the definition's `N` used only if nothing is found
    /// there ([basic.lookup.qual.general]/2; clang's
    /// `FirstQualifierInScope`). When the class has an `N` naming
    /// something else, the specifier is formed again from it, each later
    /// component looked up in what the one before it now names. Otherwise
    /// the definition's specifier stands: the same entity, or nothing
    /// looked up or found (no `N` in the class, a first component that is
    /// a template-id or `::`, an object that is not a class or still
    /// dependent).
    fn relook_member_root(
        &mut self,
        e: ExprId,
        n: NnsId,
        base: ExprId,
        arrow: bool,
        loc: Loc,
    ) -> Result<RelookedRoot, RelookStop> {
        let mut chain = vec![n];
        let mut cur = n;
        while let Some(p) = self.sema.ast.types.nns_prefix(cur) {
            if chain.len() > 64 {
                return Ok(RelookedRoot::NotInClass);
            }
            chain.push(p);
            cur = p;
        }
        chain.reverse();
        let root = chain[0];
        let Some(name) = self.sema.nns_component_name(root) else {
            return Ok(RelookedRoot::NotInClass);
        };
        if !chain[1..].iter().all(|&c| self.later_component_kind(c).is_some()) {
            return Ok(RelookedRoot::NotInClass);
        }
        let bt = self.sema.ety(base);
        let Some(obj) = self.arrow_object(bt, arrow) else { return Ok(RelookedRoot::NotInClass) };
        let class = self.sema.ast.types.as_record(obj);
        let (entity, found) = match self.sema.lookup_substituted_object_qualifier(obj, name) {
            ObjectClassQualifier::NotFound | ObjectClassQualifier::NotKnown => {
                return Ok(RelookedRoot::NotInClass);
            }
            ObjectClassQualifier::Found { entity, found } => (Some(entity), found),
            // Diagnosed below.
            ObjectClassQualifier::Ambiguous(found) => (None, found),
        };
        // The definition's context of `N`: kept when the class's `N`
        // names it too (`t.Base::f()` with `Base` a base class).
        let was = match self.sema.ast.types.nns_view(root) {
            Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => Some(ns),
            Nns::Type { ty, .. } => {
                let t = &self.sema.ast.types;
                t.as_record(ty)
                    .or_else(|| t.as_enum(ty))
                    .map(|r| self.sema.ast.definition(r).unwrap_or(r))
            }
            _ => None,
        };
        let node = kiln_ast::written_refs::PatternNode::Expr(e);
        self.sema.note_relooked_root(node, class);
        let trapped = self.sema.sfinae_errors();
        let Some((c, spelled)) = self.sema.nested_name_from_found(None, name, &found, loc) else {
            return Err(RelookStop { done: None, found: found.decls.first().copied() });
        };
        // `N` is private there: the failure is its own.
        if self.sema.sfinae_errors() > trapped {
            self.sema.note_relooked_root_failure();
        }
        let first = |d: DeclId| self.sema.ast.first(d);
        if was.map(first) == entity.map(first) {
            return Ok(RelookedRoot::Same(self.sema.nns_component(None, c, spelled)));
        }
        let mut q = (c, self.sema.nns_component(None, c, spelled));
        self.note_relooked(q.1);
        for &comp in &chain[1..] {
            q = self.relook_member_component(q, comp, loc)?;
            self.note_relooked(q.1);
        }
        Ok(RelookedRoot::Other(q))
    }

    /// What a later component of a member qualifier is looked up as when
    /// [`Self::relook_member_root`] forms the qualifier again: a name
    /// (`B::`, a dependent `x::`) or a template-id's template name with its
    /// arguments (`template X<int>::`). `None` for anything else.
    fn later_component_kind(&self, comp: NnsId) -> Option<LaterComponent> {
        let t = &self.sema.ast.types;
        if let Some(name) = self.sema.nns_component_name(comp) {
            return Some(LaterComponent::Name(name));
        }
        match t.nns_view(comp) {
            Nns::Identifier { name, .. } => Some(LaterComponent::Name(name)),
            Nns::Type { ty, template_kw, .. } => match t.view(ty.ty()) {
                kiln_ast::types::TypeView::TemplateSpecialization { name, args, .. } => {
                    let td = t.template_decl(name)?;
                    let id = self.sema.ast.decls.get(td).name().as_ident()?;
                    Some(LaterComponent::TemplateId(id, args, template_kw))
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// A later component `comp` of a member qualifier formed again by
    /// [`Self::relook_member_root`], after `prefix`: its name (a
    /// template-id's template name, its arguments substituted) looked up
    /// in what `prefix` names.
    fn relook_member_component(
        &mut self,
        (pc, pn): (DeclId, NnsId),
        comp: NnsId,
        loc: Loc,
    ) -> Result<(DeclId, NnsId), RelookStop> {
        let stop = |found| RelookStop { done: Some(pn), found };
        match self.later_component_kind(comp) {
            Some(LaterComponent::Name(name)) => {
                let Some((c, spelled)) = self.sema.act_on_nested_name_spelled(Some(pc), name, loc)
                else {
                    return Err(stop(None));
                };
                if !self.sema.require_complete_nns_ctx(c, loc) {
                    return Err(stop(Some(c)));
                }
                Ok((c, self.sema.nns_component(Some(pn), c, spelled)))
            }
            // `t.acme::template X<int>::f()`.
            Some(LaterComponent::TemplateId(id, args, template_kw)) => {
                let found = self.sema.lookup_qualified(pc, id, crate::lookup::LookupKind::Nested);
                let tmpl = found.decls.iter().copied().find(|&d| {
                    matches!(
                        self.sema.kind_of(d),
                        DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate
                    )
                });
                let Some(tmpl) = tmpl else {
                    // Diagnosed as the lookup of a plain name is.
                    let _ = self.sema.act_on_nested_name_spelled(Some(pc), id, loc);
                    return Err(stop(None));
                };
                let l = self.args(args, loc).map_err(|SubstFail| stop(Some(tmpl)))?;
                let list = self.sema.ast.types.args(l).to_vec();
                let tn = self.sema.template_name_for(tmpl);
                let Ok(crate::templ::actions::TemplateIdRef::Type(t)) =
                    self.sema.act_template_id(tn, &list, loc, loc)
                else {
                    return Err(stop(Some(tmpl)));
                };
                self.sema
                    .act_on_nested_name_template_id(Some(pn), tmpl, t, template_kw, loc, true)
                    .ok_or_else(|| stop(Some(tmpl)))
            }
            // Ruled out by `relook_member_root`.
            None => Err(stop(None)),
        }
    }

    /// Records `n` as formed by [`Self::relook_member_root`] for the
    /// written-reference table (spec/ast.md §18.9.1).
    fn note_relooked(&mut self, n: NnsId) {
        if self.sema.records_written_refs() {
            let _ = self.sema.templ.relooked_nns.insert(n);
        }
    }

    /// A destructor-name type `Self::Inner` whose first component was
    /// not found at the definition (`p->Self::Inner::~Inner()`, `Self`
    /// a member of the object's class): the component is looked up in
    /// the object's class now, as for a member qualifier
    /// ([basic.lookup.qual.general]/2, WP-1173), diagnosed at `root_at`
    /// (the qualifier), the rest of the type at `loc`.
    fn member_rooted_type(
        &mut self,
        q: QualType,
        base: ExprId,
        arrow: bool,
        (root_at, loc): (Loc, Loc),
    ) -> SubstResult<QualType> {
        use kiln_ast::types::TypeView;
        // Still dependent (`q->Self::Inner::~Inner()` in a generic lambda
        // of a template being instantiated): kept for the next
        // instantiation, the template arguments substituted (WP-1192).
        let bt = self.sema.ety(base);
        let obj = if arrow { self.sema.ast.types.pointee(bt) } else { Some(bt) };
        let dependent = self.sema.ast.types.is_dependent(obj.unwrap_or(bt));
        match self.sema.ast.types.view(q.ty()) {
            TypeView::DependentName { keyword, nns, name } if self.rooted_in_member(nns) => {
                if dependent {
                    return Ok(q);
                }
                let n = self.member_rooted_scope((q, loc), nns, base, arrow, root_at)?;
                let t = self.sema.ast.types.dependent_name(keyword, n, name);
                self.alias_pattern_type(q, loc, t);
                self.relooked_ty(t, loc)
            }
            // `Self::template TI<int>` (WP-1192).
            TypeView::DependentTemplateSpecialization { keyword, nns, name, args }
                if self.rooted_in_member(nns) =>
            {
                if dependent {
                    let args = self.args(args, loc)?;
                    let t = &mut self.sema.ast.types;
                    return Ok(t.dependent_template_specialization(keyword, nns, name, args));
                }
                let n = self.member_rooted_scope((q, loc), nns, base, arrow, root_at)?;
                let t =
                    self.sema.ast.types.dependent_template_specialization(keyword, n, name, args);
                self.alias_pattern_type(q, loc, t);
                self.relooked_ty(t, loc)
            }
            _ => self.ty(q, loc),
        }
    }

    /// The qualifier `n` of [`Self::member_rooted_type`]'s type `q` at `at`. A
    /// failure in it is recorded for the name it stops at, as for a member's
    /// qualifier.
    fn member_rooted_scope(
        &mut self,
        (q, at): (QualType, Loc),
        n: NnsId,
        base: ExprId,
        arrow: bool,
        loc: Loc,
    ) -> SubstResult<NnsId> {
        let saved = self.take_failed_nns();
        let node = self.pattern_type_node(q, at);
        let r = self.member_nns(node, n, base, arrow, loc, None);
        if r.is_ok() {
            self.failed_nns = saved;
        } else {
            self.flush_failed_nns(node, saved);
        }
        r.map(|(_, n)| n)
    }

    /// The type `t`, a name `S::Q` whose `S` this access looked up in the class
    /// of its object just now ([`Substituter::relooked_name`]).
    fn relooked_ty(&mut self, t: QualType, loc: Loc) -> SubstResult<QualType> {
        let saved = self.relooked_name.replace(t.without_quals());
        let r = self.ty(t, loc);
        self.relooked_name = saved;
        r
    }

    /// True if specifier `n` starts with a dependent `name::` of a
    /// member access's object scope.
    fn rooted_in_member(&self, mut n: NnsId) -> bool {
        loop {
            match self.sema.ast.types.nns_view(n) {
                Nns::Identifier { prefix: None, .. } => return true,
                Nns::Identifier { prefix: Some(p), .. } => n = p,
                _ => return false,
            }
        }
    }

    /// If `orig_base` peels implicit casts to an implicit `CXXThisExpr` of
    /// class `C` and `m` (or its using-shadow `shadow`) belongs to a base
    /// `CXXRecord` `B` distinct from `C`, returns `Some(B)` (`[temp.dep.type]`,
    /// WP-4802). Does not require `C` to still have dependent bases so
    /// multi-level substitutions (e.g., generic lambdas inside an already
    /// instantiated class template specialization) preserve the base binding.
    fn implicit_inherited_base_owner(
        &self,
        mut orig_base: ExprId,
        m: DeclId,
        shadow: Option<DeclId>,
    ) -> Option<DeclId> {
        let exprs = &self.sema.ast.exprs;
        for _ in 0..16 {
            match exprs.get(orig_base).kind() {
                ExprKind::ImplicitCastExpr => orig_base = exprs.operand(orig_base),
                ExprKind::CXXThisExpr => {
                    if !exprs.this_is_implicit(orig_base) {
                        return None;
                    }
                    let bt = self.sema.ety(orig_base);
                    let obj = self.sema.pointee_sugared(bt)?;
                    let cls = self.sema.ast.types.as_record(obj)?;
                    return self.sema.single_inherited_base_owner(cls, &[shadow.unwrap_or(m)]);
                }
                _ => return None,
            }
        }
        None
    }

    /// Rebuilds an unqualified implicit-`this` member access that bound at
    /// template definition time to a member of a non-dependent base class
    /// (`[temp.dep.type]`, WP-4802) without re-running class member lookup
    /// across dependent bases.
    fn rebuild_implicit_bound_member(
        &mut self,
        base: ExprId,
        m: DeclId,
        shadow: Option<DeclId>,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> SubstResult<ExprId> {
        if self.sema.is_err_expr(base) {
            return Ok(self.sema.recover_err(&[base], loc));
        }
        let inst_m = self.find_instantiated_decl(m, loc)?;
        let inst_shadow = match shadow {
            Some(s) => Some(self.find_instantiated_decl(s, loc)?),
            None => None,
        };
        // No `note_applied_arrow`: `implicit_inherited_base_owner` admits only
        // an implicit `this`, so no `->` is written here.
        self.sema.pattern_member_access = true;
        let obj = self.sema.member_object(base, loc, op_loc, arrow);
        self.sema.pattern_member_access = false;
        let (b, obj_ty, def) = match obj {
            Ok(x) => x,
            Err(err) => return Ok(err),
        };
        let via = inst_shadow.unwrap_or(inst_m);
        self.sema.check_member_access(via, def, Some(def), loc);
        self.sema.diagnose_deprecated(inst_m, loc);
        self.sema.check_sve_use(inst_m, loc);
        let _ = self.sema.check_long_double_use(inst_m, loc);
        let r = self.sema.member_of_object(b, obj_ty, def, arrow, inst_m, inst_shadow, None, loc);
        self.sema.note_last_naming(r, def);
        Ok(r)
    }

    fn member_base(&mut self, base: ExprId) -> SubstResult<ExprId> {
        let b = *self.sema.ast.exprs.get(base);
        if b.kind() == ExprKind::CXXThisExpr && self.needs_rebuild(base) {
            let implicit = self.sema.ast.exprs.this_is_implicit(base);
            return Ok(self.this_expr(implicit, b.loc()));
        }
        self.expr(base)
    }

    /// A member named by a dependent using-declarator with no object
    /// (`using B<T>::m; ... m`, `Sema::act_on_id_expression_dn`): the
    /// instantiated class now has the using-declaration's shadows, so
    /// the name is looked up again from the instantiation context and
    /// becomes an implicit member access or a static member reference
    /// (clang's `TransformUnresolvedLookupExpr` over the
    /// `UnresolvedUsingValueDecl`, then `BuildPossibleImplicitMemberExpr`).
    /// `nns::template name<l>` in an expression naming the class or alias
    /// template `t` once substituted: clang's "is expected to be a non-type
    /// template, but instantiated to a class template" at the name; a
    /// called one is then "called object type `nns::template name<l>` is
    /// not a function or function pointer" at its start, as clang's
    /// recovery types the expression with the template-id.
    fn type_template_id_expr(
        &mut self,
        t: DeclId,
        nns: NnsId,
        name: DeclName,
        l: ArgListId,
        (begin, loc): (Loc, Loc),
        callee: bool,
    ) -> ExprId {
        let alias = u8::from(self.sema.kind_of(t) == DeclKind::TypeAliasTemplate);
        let shown = format!("{}template {}", self.sema.nns_str(nns), self.sema.decl_name_str(name));
        let note = self
            .sema
            .diag(kiln_diag::DiagId::note_referenced_type_template, self.sema.typo_note_loc(t))
            .arg(alias);
        let msg = self
            .sema
            .diag(kiln_diag::DiagId::sema_template_kw_refers_to_type_template, loc)
            .arg(shown)
            .arg(alias)
            .with_note(note);
        self.sema.emit(msg);
        if callee && let Some(id) = name.as_ident() {
            let ty = self.sema.ast.types.dependent_template_specialization(
                kiln_ast::types::TagKeyword::None,
                nns,
                id,
                l,
            );
            let msg = self
                .sema
                .diag(kiln_diag::DiagId::sema_call_not_function, begin)
                .arg(self.sema.ty_arg(ty));
            self.sema.emit(msg);
        }
        let found_decl =
            if self.sema.ast.written_refs.subst_keys_on() && self.sema.in_failed_attempt_scope() {
                name.as_ident()
                    .and_then(|id| {
                        let ctx = self.sema.written_nns_class(nns)?;
                        self.sema.written_template_shadow(id, Some(ctx), t)
                    })
                    .unwrap_or(t)
            } else {
                t
            };
        self.sema.recover_unusable_decl(&[], loc, found_decl)
    }

    /// Substitutes `ColdExprData::dtor_written_type` on a pattern `MemberExpr`
    /// naming a `CXXDestructor` (WP-4668). When `wt` carries written
    /// expressions (present regardless of written-reference flags) it uses
    /// normal type substitution; otherwise it maps member/local typedefs and
    /// aliases without mutating `DeclFlags::USED` so flags-on and flags-off
    /// declaration facts stay identical.
    fn subst_dtor_written_type(
        &mut self,
        wt: QualType,
        cls: DeclId,
        loc: Loc,
    ) -> SubstResult<QualType> {
        use kiln_ast::types::{TemplateName, TypeView};
        if self.sema.ast.types.has_written_exprs(wt) {
            return self.ty(wt, loc);
        }
        let quals = wt.quals_bits();
        let inner = match self.sema.ast.types.view(wt.ty()) {
            TypeView::Typedef { decl, .. } => {
                let ctx_is_record = self
                    .sema
                    .ast
                    .decls
                    .get(decl)
                    .ctx()
                    .is_some_and(|c| self.sema.kind_of(c) == DeclKind::CXXRecord);
                if ctx_is_record
                    || self.locals.contains_key(&decl)
                    || self.failed_locals.contains(&decl)
                {
                    let d = self.find_instantiated_decl(decl, loc)?;
                    if d != decl {
                        let t = self.decl_type(d);
                        return Ok(QualType::new(t.ty(), t.quals_bits() | quals));
                    }
                }
                wt
            }
            TypeView::Record(_) | TypeView::InjectedClassName { .. } => self.sema.tag_type(cls),
            TypeView::TemplateSpecialization { name, args, alias, .. } => {
                if let TemplateName::Template(t) = self.sema.ast.types.template_name_view(name)
                    && self
                        .sema
                        .ast
                        .decls
                        .get(t)
                        .ctx()
                        .is_some_and(|c| self.sema.kind_of(c) == DeclKind::CXXRecord)
                {
                    let d = self.find_instantiated_decl(t, loc)?;
                    if d != t {
                        let tn = self.sema.template_name_for(d);
                        let underlying = self.sema.tag_type(cls);
                        let t = self.sema.ast.types.template_specialization(
                            tn,
                            args,
                            Some(underlying),
                            alias,
                        );
                        return Ok(QualType::new(t.ty(), t.quals_bits() | quals));
                    }
                }
                wt
            }
            _ if !self.sema.is_dependent_type(wt) => wt,
            _ => self.sema.tag_type(cls),
        };
        Ok(QualType::new(inner.ty(), inner.quals_bits() | quals))
    }

    /// Whether a failed rebuild of pseudo-destructor `e` on the substituted
    /// object `base` can safely commit its failed attempt key instead of
    /// hitting the fail-closed poison backstop (WP-5029, WP-5030;
    /// spec/ast.md §18.14.12):
    ///
    /// - Non-late forms (`!pseudo_dtor_name`): the destroyed and first
    ///   type-names were bound at the definition or substituted, so with `.`
    ///   the failure is a type/destructor check and the `Failed` key is
    ///   complete; with `->` on a class object (`arrow_base` searched
    ///   `operator->`), committing requires `PatternNode::Oper(e, 0)`, the
    ///   entry `written_arrow_sels` records the `->` of the error expression
    ///   on (WP-5603).
    /// - Late `~Q` / `.T::~Q` / `.~C<args>` (`pseudo_dtor_name`): on a
    ///   non-class object with `.`, no class exists or is read and
    ///   `note_written_spec_expr` records `(unresolved)` for `Q` (complete
    ///   `Failed` key); with `->`, committing requires `PatternNode::Oper(e, 0)`
    ///   so `->` has its row. A late `~Q` on a class object with `.` stays
    ///   gated on `has_unresolved_expr_evidence` (`naming=<class>`).
    fn pseudo_destructor_failed_attempt_accounted(
        &self,
        e: ExprId,
        base: ExprId,
        arrow: bool,
    ) -> bool {
        let bt = self.sema.ety(base);
        let types = &self.sema.ast.types;
        if types.is_dependent(bt) {
            return false;
        }
        let late = self.sema.ast.templates.pseudo_dtor_name.contains(e);
        if arrow {
            if types.as_record(bt).is_some() || late {
                return self
                    .sema
                    .ast
                    .written_refs
                    .pattern_entry(kiln_ast::written_refs::PatternNode::Oper(e, 0))
                    .is_some();
            }
            return true;
        }
        if !late {
            return true;
        }
        types.as_record(bt).is_none()
            && self
                .sema
                .ast
                .written_refs
                .pattern_entry(kiln_ast::written_refs::PatternNode::Expr(e))
                .is_some()
    }

    /// Substitutes a `CXXPseudoDestructorExpr` on the substituted object
    /// `base`; failures inside a requirement poison the key scope
    /// (fail-closed, WP-4254).
    fn pseudo_destructor_expr(&mut self, e: ExprId, base: ExprId, loc: Loc) -> SubstResult<ExprId> {
        let (pattern_base, pattern_arrow, destroyed) = self.sema.ast.exprs.pseudo_destructor(e);
        let qualified = self.sema.ast.exprs.pseudo_destructor_qualified(e);
        let op = self.sema.ast.templates.member_op_loc.get(e).copied().unwrap_or(loc);
        // `p->~N()` whose `N` named no type at the definition: it is looked
        // up now, in the object's class (clang
        // `TransformCXXPseudoDestructorExpr` → `getDestructorName`).
        if let Some(&name) = self.sema.ast.templates.pseudo_dtor_name.get(e) {
            return self.pseudo_destructor_late_expr(e, base, pattern_arrow, name, loc, op);
        }
        let (base, arrow) =
            match self.pseudo_destructor_relooked(e, base, pattern_arrow, loc, op)? {
                RelookedDtor::Done(r) => return Ok(r),
                RelookedDtor::Object(base, arrow) => (base, arrow),
            };
        // `p->S::F::~Q<args>()`: `S::template Q<args>`, written without
        // `template`; a member-rooted `S` is looked up at the qualifier, and
        // a template-id's destructor member is diagnosed there, clang's
        // location of its type (WP-1192).
        let begin = self.sema.ast.templates.expr_begin.get(e).copied();
        // In `p->T::~T()` the qualifier adds a written location, not a
        // second lookup or substitution of T. Reuse the rebuilt name below.
        let repeated = self.sema.repeated_dtor_qualifier(e);
        let first = self
            .sema
            .ast
            .templates
            .pseudo_dtor_first
            .get(e)
            .copied()
            .filter(|_| repeated.is_none());
        let tid = matches!(
            self.sema.ast.types.view(destroyed.ty()),
            kiln_ast::types::TypeView::DependentTemplateSpecialization { .. }
        );
        // `p->T::F::~Q()`: substitute `F` in source order before `Q` (WP-1155, WP-4704).
        let first_sub = match first {
            Some((f, fl)) => {
                let scope = crate::templ::written::WrittenScope {
                    anchor: fl,
                    side: crate::templ::written::WrittenSide::After,
                    bound: fl,
                    limit: fl,
                };
                let f = self.with_written_expr_scope(scope, |s| {
                    s.member_rooted_type(f, base, arrow, (begin.unwrap_or(fl), fl))
                })?;
                Some((f, fl))
            }
            None => None,
        };
        self.dtor_template_name = first.is_some();
        let destroyed = self.written_expr_scope(e, loc, |s| {
            s.member_rooted_type(destroyed, base, arrow, (begin.unwrap_or(loc), loc))
        });
        self.dtor_template_name = false;
        let destroyed = destroyed?;
        let dtor_place = self.sema.expr_row_performer(e);
        if let Some((first, fl)) = first_sub {
            let at = if tid { begin.unwrap_or(loc) } else { loc };
            let r = self.sema.with_selection_place(dtor_place, |s| {
                s.rebuild_pseudo_destructor_first(base, (first, fl), destroyed, at, op, arrow)
            });
            // On a known object (w.T::~W()), check the substituted first
            // type against the object before recording the resolved member
            // qualifier. inherit_written_extent carries its start from e.
            if begin == Some(fl)
                && !self.sema.is_dependent_member_object(pattern_base, pattern_arrow)
                && let Some(nns) = self.sema.ast.member_access_name(r).and_then(|m| m.qualifier)
            {
                let _ = self.sema.ast.templates.expr_nns.insert(r, nns);
            }
            return Ok(r);
        }
        // `p->~decltype(e)()` / `x.~typename [: r :]()`: a computed destroyed
        // type has no member row in the pattern; refused as the parse refuses
        // it (`rebuild_member_destructor_unswept`).
        let dtor_place =
            Some(dtor_place.unwrap_or(crate::performer::Performer::unswept(
                crate::performer::SiteKind::TypeHead,
            )));
        let r = self.sema.with_selection_place(dtor_place, |s| {
            s.rebuild_member_destructor(base, destroyed, qualified, loc, op, arrow)
        });
        if let Some(fl) = repeated {
            let ast = &mut self.sema.ast;
            if ast.exprs.get(r).kind() == ExprKind::CXXPseudoDestructorExpr {
                let _ = ast.templates.pseudo_dtor_first.insert(r, (destroyed, fl));
            } else if let Some(nns) = ast.member_access_name(r).and_then(|m| m.qualifier) {
                let _ = ast.templates.expr_nns.insert(r, nns);
                let _ = ast.templates.expr_begin.insert(r, fl);
            }
        }
        Ok(r)
    }

    /// `p->S::F::~Q()` whose `S` the definition found where the expression
    /// is ([`Sema::note_dtor_qualifier`]): `S` is looked up in the class of
    /// the substituted object `base` first
    /// ([basic.lookup.qual.general]/2-3), and if it names something else
    /// there, `F` and `Q` are looked up in that (/4.2; clang's
    /// `TransformTypeInObjectScope`).
    fn pseudo_destructor_relooked(
        &mut self,
        e: ExprId,
        base: ExprId,
        arrow: bool,
        loc: Loc,
        op: Loc,
    ) -> SubstResult<RelookedDtor> {
        let kept = Ok(RelookedDtor::Object(base, arrow));
        let Some(nns) = self.sema.ast.templates.expr_nns.get(e).copied() else { return kept };
        let Some(scope) = self.sema.ast.types.nns_prefix(nns) else { return kept };
        let (orig_base, _, destroyed) = self.sema.ast.exprs.pseudo_destructor(e);
        let relook = self.pattern_object_dependent(orig_base, arrow);
        if !self.relook_applies(relook, base, arrow) {
            return kept;
        }
        let (base, arrow) = match self.member_object_for_qualifier(e, base, arrow, loc) {
            Ok(v) => v,
            Err(r) => return Ok(RelookedDtor::Done(r)),
        };
        let at = self.sema.ast.templates.expr_begin.get(e).copied().unwrap_or(loc);
        let root = self.relook_member_root(e, scope, base, arrow, at).map_err(|stop| {
            self.note_dtor_stop(|s| s.note_written_dtor_qualifier_stop(e, stop.done, stop.found));
            SubstFail
        })?;
        let s = match root {
            RelookedRoot::Other(s) => s,
            RelookedRoot::Same(c) => {
                self.sema.note_written_spec_root_in_class(e, c);
                return Ok(RelookedDtor::Object(base, arrow));
            }
            RelookedRoot::NotInClass => return Ok(RelookedDtor::Object(base, arrow)),
        };
        let q = self.sema.unelaborated(destroyed);
        let qn =
            self.sema.ast.types.nns(Nns::Type { prefix: Some(scope), ty: q, template_kw: false });
        // Defensive: a destructor name is an identifier or a template-id.
        if self.later_component_kind(qn).is_none() {
            return Ok(RelookedDtor::Object(base, arrow));
        }
        // Where `F` is written, and its type at the definition.
        let fl = self.sema.dtor_first_loc(e, nns);
        let Nns::Type { ty: f, .. } = self.sema.ast.types.nns_view(nns) else {
            return Ok(RelookedDtor::Object(base, arrow));
        };
        if self.sema.ast.written_refs.has_pattern_nodes() {
            self.subst_expr_nns = Some((e, s.1));
        }
        let place = self.sema.expr_row_performer(e);
        // `Q` before `F`, as clang does.
        let destroyed = self.relooked_type_name(e, s, qn, (q, loc))?;
        let first = self.relooked_type_name(e, s, nns, (f, fl))?;
        Ok(RelookedDtor::Done(self.sema.with_selection_place(place, |x| {
            x.rebuild_pseudo_destructor_first(base, (first, fl), destroyed, loc, op, arrow)
        })))
    }

    /// Notes a failed lookup of a destructor name in the written-reference
    /// tables, except in the sweeps that look for an unexpanded pack.
    fn note_dtor_stop(&mut self, note: impl FnOnce(&mut crate::Sema<'_, '_>)) {
        if self.pack.found.is_none() && self.sema.ast.written_refs.has_pattern_nodes() {
            note(self.sema);
        }
    }

    /// The type that `comp` (`F` or `Q` of the pseudo-destructor `e`,
    /// `p->S::F::~Q()`; type `was` at `loc` in the pattern) names in `s`,
    /// which the object's class supplied ([`Self::relook_member_root`]).
    fn relooked_type_name(
        &mut self,
        e: ExprId,
        s: (DeclId, NnsId),
        comp: NnsId,
        (was, loc): (QualType, Loc),
    ) -> SubstResult<QualType> {
        if let Some(name) = self.sema.nns_component_name(comp) {
            // The type `S::name`, looked up as a typename-specifier's.
            let kw = kiln_ast::types::TagKeyword::None;
            let t = self.sema.ast.types.dependent_name(kw, s.1, name);
            self.alias_pattern_type(was, loc, t);
            return self.relooked_ty(t, loc);
        }
        // `p->S::F<A>::~F<A>()`.
        let (_, n) = self.relook_member_component(s, comp, loc).map_err(|stop| {
            self.note_dtor_stop(|x| {
                x.note_written_dtor_template_id_stop(e, (was, loc), s.1, stop.found);
            });
            SubstFail
        })?;
        self.sema.note_written_spec_dtor_template_id(was, loc, n);
        match self.sema.ast.types.nns_view(n) {
            Nns::Type { ty, .. } => Ok(ty),
            _ => Err(SubstFail),
        }
    }

    fn pseudo_destructor_late_expr(
        &mut self,
        e: ExprId,
        base: ExprId,
        arrow: bool,
        name: kiln_source::symbol::Symbol,
        loc: Loc,
        op: Loc,
    ) -> SubstResult<ExprId> {
        // `p->NS::X<T>::~Q()`, `p.T::~Q()`: the qualifier and the first
        // type-name substituted (a member-rooted one looked up in the
        // object's class), then `Q` looked up as
        // [basic.lookup.qual.general]/4 says (WP-1737).
        let nns = self.sema.ast.templates.expr_nns.get(e).copied();
        let first = self.sema.ast.templates.pseudo_dtor_first.get(e).copied();
        if nns.is_some() || first.is_some() {
            let begin = self.sema.ast.templates.expr_begin.get(e).copied();
            let qual = match nns {
                Some(q) => {
                    let at = begin.unwrap_or(loc);
                    let saved_nns = self.take_failed_nns();
                    match self.member_qualifier(e, q, base, arrow, at) {
                        Ok(qual) => {
                            self.failed_nns = saved_nns;
                            Some(qual)
                        }
                        Err(err) => {
                            self.flush_failed_nns(
                                kiln_ast::written_refs::PatternNode::Expr(e),
                                saved_nns,
                            );
                            return Err(err);
                        }
                    }
                }
                None => None,
            };
            if let Some(q) = qual
                && self.sema.ast.written_refs.has_pattern_nodes()
            {
                self.subst_expr_nns = Some((e, q.nns));
            }
            let first = match first {
                Some((f, fl)) => {
                    match self.member_rooted_type(f, base, arrow, (begin.unwrap_or(fl), fl)) {
                        Ok(f) => Some((f, fl)),
                        Err(err) => {
                            if let Some(q) = qual
                                && self.pack.found.is_none()
                            {
                                self.sema.note_written_spec_nns_failed(
                                    kiln_ast::written_refs::PatternNode::Expr(e),
                                    None,
                                    Some(q.nns),
                                    false,
                                    None,
                                );
                            }
                            return Err(err);
                        }
                    }
                }
                None => None,
            };
            let dtor_place = self.sema.expr_row_performer(e);
            return Ok(self.sema.with_selection_place(dtor_place, |s| {
                s.act_on_dependent_destructor_name_late(base, qual, first, name, loc, op, arrow)
            }));
        }
        // `p->~C<args>()` (WP-1173).
        if let Some(&l) = self.sema.ast.templates.expr_targs.get(e) {
            let l = self.args(l, loc)?;
            let dtor_place = self.sema.expr_row_performer(e);
            return Ok(self.sema.with_selection_place(dtor_place, |s| {
                s.act_on_member_destructor_template_late(base, name, l, loc, op, arrow)
            }));
        }
        let dtor_place = self.sema.expr_row_performer(e);
        Ok(self.sema.with_selection_place(dtor_place, |s| {
            s.act_on_member_destructor_late(base, name, loc, op, arrow)
        }))
    }

    /// Resolves the enclosing class `owner` of an unqualified
    /// `UnresolvedUsingValue` reference ([temp.dep.general]/4, WP-4773) to its
    /// specialization in this instantiation.
    fn resolve_using_owner(&mut self, owner: DeclId, loc: Loc) -> SubstResult<DeclId> {
        let first_owner = self.sema.ast.first(owner);
        if let Some(&(_, i)) =
            self.pairs.iter().rev().find(|p| self.sema.ast.first(p.0) == first_owner)
        {
            return Ok(i);
        }
        let mut at = Some(self.sema.ctx);
        while let Some(x) = at {
            if self.sema.kind_of(x) == DeclKind::CXXRecord
                && self.instantiated_from_parent(x, first_owner)
            {
                return Ok(x);
            }
            at = self.sema.ast.decls.get(x).ctx();
        }
        self.find_instantiated_decl(owner, loc)
    }

    /// True when pack-expanded using-declaration `d` expands to an empty pack
    /// in the current substitution (`[namespace.udecl]`, `[temp.variadic]`,
    /// WP-4920).
    pub(super) fn using_decl_is_empty_pack(&mut self, d: DeclId, loc: Loc) -> bool {
        let mut pats = Vec::new();
        if let Some(pnns) = self.sema.ast.using_qualifier(d)
            && self.sema.ast.types.nns_flags(pnns).contains(TypeFlags::UNEXPANDED_PACK)
        {
            pats.push(crate::templ::pack_empty::PackPattern::Nns(pnns, loc));
        }
        if let DeclNameView::Conversion(t) =
            self.sema.ast.names.view(self.sema.ast.decls.get(d).name())
            && self.sema.has_unexpanded_pack(t)
        {
            pats.push(crate::templ::pack_empty::PackPattern::Type(t, loc));
        }
        !pats.is_empty()
            && matches!(
                self.precheck_patterns(&pats),
                crate::templ::pack_empty::PackPrecheck::Empty
            )
    }

    /// Diagnoses a reference whose definition-time found set consisted solely
    /// of pack-expanded using-declaration(s) that instantiated to an empty pack
    /// (clang `err_using_decl_empty_pack`, WP-4920).
    fn diagnose_empty_pack_using(
        &mut self,
        base: Option<ExprId>,
        name: DeclName,
        is_member: bool,
        loc: Loc,
    ) -> ExprId {
        let text = self.sema.decl_name_str(name);
        let msg = self
            .sema
            .diag(kiln_diag::DiagId::sema_using_decl_empty_pack, loc)
            .arg(u8::from(is_member))
            .arg(text);
        self.sema.emit(msg);
        let e = match base {
            Some(b) => self.sema.recover_err(&[b], loc),
            None => self.sema.recover_err(&[], loc),
        };
        self.sema.mark_expr_error(e)
    }

    /// Expands the definition-time found set recorded on
    /// `CXXDependentScopeMemberExpr` `e` (`TemplateTables::dependent_member_found`;
    /// `[basic.scope.class]/2`, `[class.mem.general]/7`, `[temp.dep.expr]`,
    /// WP-4869) into an instantiated [`ExpandedMemberFound`].
    ///
    /// Returns [`ExpandedMemberFound::None`] when `e` has no recorded found set
    /// or when an owning class resolved to an explicit specialization not
    /// instantiated from the pattern (so the caller falls back to normal
    /// lookup), and [`ExpandedMemberFound::EmptyPack`] when every recorded
    /// entry was a pack-expanded using-declaration that instantiated to an
    /// empty pack (WP-4920).
    #[allow(
        clippy::too_many_lines,
        reason = "expands UnresolvedUsingValue, UsingShadow, and direct member found entries"
    )]
    fn expand_dependent_member_found(
        &mut self,
        e: ExprId,
        default_naming: Option<DeclId>,
        loc: Loc,
    ) -> SubstResult<ExpandedMemberFound> {
        let pattern_found = self.sema.ast.dependent_member_found(e);
        if pattern_found.is_empty() {
            return Ok(ExpandedMemberFound::None);
        }
        let mut decls = Vec::new();
        let mut found = Vec::new();
        let mut seen = kiln_source::fx::FxHashSet::default();
        let mut naming = default_naming;
        let mut saw_empty_pack = false;
        let mut saw_non_empty_entry = false;
        let mut push_one = |sema: &crate::Sema, target: DeclId, via: DeclId| {
            let key = sema.ast.first(sema.ast.strip_shadow(target));
            if seen.insert(key) {
                decls.push(target);
                found.push(via);
            }
        };
        for &pf in &pattern_found {
            match self.sema.kind_of(pf) {
                DeclKind::UnresolvedUsingValue => {
                    let Some(u_owner) = self
                        .sema
                        .ast
                        .decls
                        .get(pf)
                        .ctx()
                        .filter(|&c| self.sema.kind_of(c) == DeclKind::CXXRecord)
                    else {
                        return Ok(ExpandedMemberFound::None);
                    };
                    let inst_u_owner = self.resolve_using_owner(u_owner, loc)?;
                    let inst_u_def = self.sema.ast.definition(inst_u_owner).unwrap_or(inst_u_owner);
                    if self.sema.ast.first(inst_u_def) == self.sema.ast.first(u_owner) {
                        if naming.is_none() {
                            naming = Some(inst_u_def);
                        }
                        saw_non_empty_entry = true;
                        push_one(self.sema, pf, pf);
                        continue;
                    }
                    if self.sema.ast.spec_info(inst_u_def).is_some_and(|(_, s)| {
                        s.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
                    }) {
                        return Ok(ExpandedMemberFound::None);
                    }
                    if naming.is_none() {
                        naming = Some(inst_u_def);
                    }
                    let is_packed = self.sema.ast.using_qualifier(pf).is_some_and(|pnns| {
                        self.sema.ast.types.nns_flags(pnns).contains(TypeFlags::UNEXPANDED_PACK)
                    }) || matches!(
                        self.sema.ast.names.view(self.sema.ast.decls.get(pf).name()),
                        DeclNameView::Conversion(t) if self.sema.has_unexpanded_pack(t)
                    );
                    let inst_usings: Vec<DeclId> = if is_packed {
                        self.sema
                            .ast
                            .members(inst_u_def)
                            .filter(|&x| {
                                matches!(
                                    self.sema.kind_of(x),
                                    DeclKind::Using | DeclKind::UnresolvedUsingValue
                                ) && self.sema.ast.templates.instantiated_from_map(x) == Some(pf)
                            })
                            .collect()
                    } else {
                        self.find_member_of(inst_u_owner, pf)
                            .or_else(|| {
                                (inst_u_def != inst_u_owner)
                                    .then(|| self.find_member_of(inst_u_def, pf))
                                    .flatten()
                            })
                            .into_iter()
                            .collect()
                    };
                    if is_packed && inst_usings.is_empty() && self.using_decl_is_empty_pack(pf, loc)
                    {
                        saw_empty_pack = true;
                    } else {
                        saw_non_empty_entry = true;
                    }
                    for iu in inst_usings {
                        if self.sema.kind_of(iu) == DeclKind::UnresolvedUsingValue {
                            push_one(self.sema, iu, iu);
                        } else if self.sema.kind_of(iu) == DeclKind::Using {
                            let shadows: Vec<DeclId> = self.sema.ast.using_shadows(iu).collect();
                            for sh in shadows {
                                if self.sema.ast.decls.hidden_shadow(sh).is_some() {
                                    continue;
                                }
                                let target = self.sema.ast.strip_shadow(sh);
                                push_one(self.sema, target, sh);
                            }
                        }
                    }
                }
                DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                    saw_non_empty_entry = true;
                    let target = self.sema.ast.strip_shadow(pf);
                    if self.sema.ast.decls.get(pf).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX) {
                        let inst_target = self.find_instantiated_decl(target, loc)?;
                        if let Some(sh) = self.instantiated_shadow(pf, inst_target) {
                            if self.sema.ast.decls.hidden_shadow(sh).is_none() {
                                if naming.is_none() {
                                    naming =
                                        self.sema.ast.decls.get(sh).ctx().filter(|&c| {
                                            self.sema.kind_of(c) == DeclKind::CXXRecord
                                        });
                                }
                                push_one(self.sema, self.sema.ast.strip_shadow(sh), sh);
                            }
                        } else if let Some(u_owner) = self
                            .sema
                            .ast
                            .decls
                            .get(pf)
                            .ctx()
                            .filter(|&c| self.sema.kind_of(c) == DeclKind::CXXRecord)
                            && let Some(u) = self.sema.ast.shadow_using(pf)
                        {
                            let inst_u_owner = self.resolve_using_owner(u_owner, loc)?;
                            let inst_u_def =
                                self.sema.ast.definition(inst_u_owner).unwrap_or(inst_u_owner);
                            if self.sema.ast.first(inst_u_def) == self.sema.ast.first(u_owner) {
                                if naming.is_none() {
                                    naming = Some(inst_u_def);
                                }
                                push_one(self.sema, target, pf);
                            } else if let Some(iu) =
                                self.find_member_of(inst_u_owner, u).or_else(|| {
                                    (inst_u_def != inst_u_owner)
                                        .then(|| self.find_member_of(inst_u_def, u))
                                        .flatten()
                                })
                            {
                                let first =
                                    self.sema.ast.first(self.sema.ast.strip_shadow(inst_target));
                                if let Some(sh) = self.sema.ast.using_shadows(iu).find(|&t| {
                                    self.sema.ast.first(self.sema.ast.strip_shadow(t)) == first
                                }) && self.sema.ast.decls.hidden_shadow(sh).is_none()
                                {
                                    if naming.is_none() {
                                        naming = Some(inst_u_def);
                                    }
                                    push_one(self.sema, self.sema.ast.strip_shadow(sh), sh);
                                }
                            }
                        }
                    } else {
                        push_one(self.sema, target, pf);
                    }
                }
                _ => {
                    saw_non_empty_entry = true;
                    let inst_d = if let Some(d_owner) = self
                        .sema
                        .ast
                        .decls
                        .get(pf)
                        .ctx()
                        .filter(|&c| self.sema.kind_of(c) == DeclKind::CXXRecord)
                    {
                        let inst_d_owner = self.resolve_using_owner(d_owner, loc)?;
                        let inst_d_def =
                            self.sema.ast.definition(inst_d_owner).unwrap_or(inst_d_owner);
                        if self.sema.ast.first(inst_d_def) == self.sema.ast.first(d_owner) {
                            if naming.is_none() {
                                naming = Some(inst_d_def);
                            }
                            pf
                        } else {
                            if self.sema.ast.spec_info(inst_d_def).is_some_and(|(_, s)| {
                                s.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
                            }) {
                                return Ok(ExpandedMemberFound::None);
                            }
                            if naming.is_none() {
                                naming = Some(inst_d_def);
                            }
                            match self.find_member_of(inst_d_owner, pf).or_else(|| {
                                (inst_d_def != inst_d_owner)
                                    .then(|| self.find_member_of(inst_d_def, pf))
                                    .flatten()
                            }) {
                                Some(m) => m,
                                None => self.find_instantiated_decl(pf, loc)?,
                            }
                        }
                    } else {
                        self.find_instantiated_decl(pf, loc)?
                    };
                    push_one(self.sema, inst_d, inst_d);
                }
            }
        }
        if decls.is_empty() && saw_empty_pack && !saw_non_empty_entry {
            return Ok(ExpandedMemberFound::EmptyPack);
        }
        Ok(ExpandedMemberFound::Found(crate::lookup::Found {
            decls,
            found,
            naming,
            ambiguity: None,
        }))
    }

    #[allow(
        clippy::too_many_lines,
        reason = "handles template-ids, dependent qualifiers, and recorded found sets"
    )]
    fn implicit_dependent_member(&mut self, e: ExprId, loc: Loc) -> SubstResult<ExprId> {
        let addr = std::mem::take(&mut self.sema.address_operand);
        let callee = std::mem::take(&mut self.as_callee);
        let name = self.sema.ast.dependent_member_name(e);
        let using_owner = self.sema.ast.templates.dependent_using_owner.get(e).copied();
        // Formed by `Sema::act_on_id_expression_dn` (a dependent
        // conversion-function-id or a name a dependent using-declarator
        // introduces), and with template arguments by
        // `Sema::widen_function_template_id_dn` (`using T::f;` beside a
        // member template `f`, then `f<int>(x)`, WP-3846): `D::template
        // f<A>` is a dependent-scope reference (`Sema::dep_member_nns`).
        if let Some(l) = self.sema.ast.templates.expr_targs.get(e).copied()
            && self.sema.ast.templates.expr_nns.get(e).is_none()
        {
            let owner = using_owner.map(|o| self.resolve_using_owner(o, loc)).transpose()?;
            let (name, conv_written) = self.expr_member_name(e, name, loc)?;
            let r = self.implicit_member_template_id(e, name, l, loc, callee, owner)?;
            if let Some(w) = conv_written {
                self.sema.note_conv_written_type(r, w);
            }
            return Ok(r);
        }
        let qual = match self.sema.ast.templates.expr_nns.get(e).copied() {
            Some(q) => {
                let at = self.sema.ast.templates.expr_begin.get(e).copied();
                let from = at.unwrap_or(loc);
                let nns = match self.written_expr_scope(e, from, |s| s.nns(q, from)) {
                    Ok(nns) => nns,
                    Err(err) => {
                        self.poison_req_key();
                        self.sema.poison_failed_lookup_prefix();
                        return Err(err);
                    }
                };
                if self.nns_still_dependent(nns) {
                    let (name, conv_written) = match self.expr_member_name(e, name, loc) {
                        Ok(v) => v,
                        Err(err) => {
                            self.poison_req_key();
                            return Err(err);
                        }
                    };
                    // `L::m` in a local class of a generic lambda (`struct L
                    // : B<decltype(x)> { using B<decltype(x)>::m; ... }`)
                    // instantiated with the lambda's own level retained:
                    // still a member of the current instantiation named by
                    // a dependent using-declarator ([temp.dep.type]/6.3).
                    let r = self.sema.builder().dependent_member(
                        None,
                        true,
                        name,
                        false,
                        Some(nns),
                        None,
                        loc,
                    );
                    if let Ok(ExpandedMemberFound::Found(inst_found)) =
                        self.expand_dependent_member_found(e, None, loc)
                    {
                        self.sema.note_dep_member_found_from(r, &inst_found);
                    }
                    if let Some(at) = at {
                        let _ = self.sema.ast.templates.expr_begin.insert(r, at);
                    }
                    if let Some(w) = conv_written {
                        self.sema.note_conv_written_type(r, w);
                    }
                    return Ok(r);
                }
                let at = at.unwrap_or(loc);
                let Ok(ctx) = self.nns_context(nns, at) else {
                    self.poison_req_key();
                    self.sema.poison_failed_lookup_prefix();
                    return Err(SubstFail);
                };
                Some(crate::using::Qualifier { ctx, nns, loc: at })
            }
            None => None,
        };
        let (name, conv_written) = match self.expr_member_name(e, name, loc) {
            Ok(v) => v,
            Err(err) => {
                if let Some(q) = qual
                    && self.pack.found.is_none()
                {
                    self.sema.note_written_spec_nns_failed(
                        kiln_ast::written_refs::PatternNode::Expr(e),
                        None,
                        Some(q.nns),
                        false,
                        None,
                    );
                }
                if qual.is_some() {
                    self.poison_req_only_key();
                }
                return Err(err);
            }
        };
        // `operator T()` in a member function ([temp.dep.expr]/3): an
        // implicit `this->operator U`, whose conversion templates are
        // found by deduction rather than by name ([temp.mem]/6).
        let inst_owner = match (qual, using_owner) {
            (None, Some(owner)) => Some(self.resolve_using_owner(owner, loc)?),
            _ => None,
        };
        let pre_found =
            self.expand_dependent_member_found(e, qual.map(|q| q.ctx).or(inst_owner), loc)?;
        let r = match pre_found {
            ExpandedMemberFound::EmptyPack => {
                let is_member = self.sema.current_this().is_some();
                self.diagnose_empty_pack_using(None, name, is_member, loc)
            }
            ExpandedMemberFound::Found(found) => self
                .sema
                .act_on_id_expression_dn_with_found(name, loc, qual, inst_owner, found, addr),
            ExpandedMemberFound::None => match (qual, inst_owner) {
                (None, None)
                    if matches!(self.sema.ast.names.view(name), DeclNameView::Conversion(_))
                        && self.sema.current_this().is_some() =>
                {
                    let this = self.this_expr(true, loc);
                    self.sema.act_on_member_q(this, None, name, loc, loc, true)
                }
                (None, Some(inst_owner)) => {
                    self.sema.act_on_id_expression_in_using_owner(name, loc, inst_owner)
                }
                _ => self.sema.act_on_id_expression_dn_in(name, loc, qual, addr),
            },
        };
        if let Some(w) = conv_written {
            self.sema.note_conv_written_type(r, w);
        }
        Ok(r)
    }

    /// `f<args>` naming the members of the instantiated class that a
    /// dependent using-declarator and the class's own member templates
    /// declare (`using T::f; template<class U> int f();`): the template-id
    /// is formed again from the instantiation context, over the whole
    /// overload set the name now finds (the base's members through the
    /// instantiated using-declaration's shadows, [namespace.udecl]/1), as
    /// the parser forms one in a non-template class (clang's
    /// `TransformUnresolvedLookupExpr` over the `UnresolvedUsingValueDecl`).
    /// Not called, it names its one specialization ([over.over]).
    fn implicit_member_template_id(
        &mut self,
        e: ExprId,
        name: DeclName,
        l: ArgListId,
        loc: Loc,
        callee: bool,
        owner: Option<DeclId>,
    ) -> SubstResult<ExprId> {
        let pre_found = self.expand_dependent_member_found(e, owner, loc)?;
        let (from_recorded, found) = match pre_found {
            ExpandedMemberFound::EmptyPack => {
                let is_member = self.sema.current_this().is_some();
                return Ok(self.diagnose_empty_pack_using(None, name, is_member, loc));
            }
            ExpandedMemberFound::Found(f) => (true, f),
            ExpandedMemberFound::None => (
                false,
                match owner {
                    Some(o) => {
                        self.sema.lookup_qualified_dn(o, name, crate::lookup::LookupKind::Ordinary)
                    }
                    None => self.sema.lookup_name_dn(name, crate::lookup::LookupKind::Ordinary),
                },
            ),
        };
        if let Some(o) = owner
            && self.sema.finds_member_dependent_using(&found)
        {
            let l = self.args(l, loc)?;
            let r =
                self.sema.builder().dependent_member(None, true, name, false, None, Some(l), loc);
            self.sema.ast.note_dependent_using_owner(r, o);
            if from_recorded {
                self.sema.note_dep_member_found_from(r, &found);
            }
            return Ok(r);
        }
        if self.sema.diagnose_member_ambiguity(&found, name, loc) {
            return Err(SubstFail);
        }
        // The class's own member template is always found (it made `f<`
        // a template-id when the pattern was parsed).
        let t = found.decls.iter().find_map(|&x| self.sema.template_of(x)).ok_or(SubstFail)?;
        let l = self.args(l, loc)?;
        let args = self.sema.ast.types.args(l).to_vec();
        let tn = self.sema.template_name_for(t);
        match self.sema.act_template_id(tn, &args, loc, loc) {
            Ok(crate::templ::actions::TemplateIdRef::Overload(x)) => {
                let x = if from_recorded {
                    self.sema.widen_function_template_id_with_found(x, name, owner, &found, None)
                } else {
                    self.sema.widen_function_template_id_dn(x, name, owner)
                };
                if callee {
                    self.sema.act_on_template_id_call_name(x);
                    Ok(x)
                } else {
                    Ok(self.sema.resolve_single_template_id(x))
                }
            }
            Ok(crate::templ::actions::TemplateIdRef::Value(x)) => Ok(x),
            Ok(crate::templ::actions::TemplateIdRef::Type(_)) | Err(()) => Err(SubstFail),
        }
    }

    /// [`Self::member_base`], except that an implicit `this` is not yet
    /// captured: whether the access uses it is known only once the
    /// member is looked up again ([`Self::note_deferred_this`]). Returns
    /// the location of that deferred use.
    fn member_base_deferred(&mut self, base: ExprId) -> SubstResult<(ExprId, Option<Loc>)> {
        let b = *self.sema.ast.exprs.get(base);
        if b.kind() == ExprKind::CXXThisExpr
            && self.sema.ast.exprs.this_is_implicit(base)
            && let Some(t) = self.sema.current_this()
        {
            return Ok((self.sema.builder().this_expr(t, true, b.loc()), Some(b.loc())));
        }
        Ok((self.member_base(base)?, None))
    }

    /// The deferred implicit `this` at `at` of the rebuilt member access
    /// `r` (`None`: a field or destructor access, which uses it): the
    /// enclosing lambdas capture `this` unless `r` is an implicit member
    /// overload set with a static member, which uses `this` only once
    /// an instance member wins ([`Sema::finish_member_winner`]), or a
    /// static member named without an object. As clang's
    /// `TreeTransform`, which does not transform an implicit access's
    /// `this` and builds the member reference again
    /// (`BuildPossibleImplicitMemberExpr`; [expr.prim.lambda.capture]/8,
    /// [class.mfct.non.static]/2).
    fn note_deferred_this(&mut self, r: Option<ExprId>, at: Option<Loc>) {
        let Some(loc) = at else { return };
        if let Some(r) = r {
            if let Some(x) = self.sema.member_overload(r)
                && let Some(m) = self.sema.ovl.members.get(&x)
                && m.implicit
                && !m.decls.iter().all(|&d| {
                    let f = self.sema.templated_or_self(d);
                    self.sema.is_instance_member(f)
                })
            {
                return;
            }
            let x = self.sema.ignore_parens(r);
            if self.sema.ast.exprs.get(x).kind() == ExprKind::DeclRefExpr {
                return;
            }
        }
        self.sema.note_this_use(loc);
    }

    fn this_expr(&mut self, implicit: bool, loc: Loc) -> ExprId {
        match self.sema.current_this() {
            Some(t) => {
                self.sema.watch_this_use(loc, implicit);
                self.sema.note_this_use(loc);
                self.sema.builder().this_expr(t, implicit, loc)
            }
            None => self.sema.act_on_this(loc),
        }
    }

    /// A non-ADL callee (`N::g`, `S::f<T>`): the decls were found in a
    /// non-dependent scope; the reference is rebuilt as written.
    #[allow(clippy::too_many_lines, reason = "resolves qualified callee with selection place")]
    fn qualified_callee(
        &mut self,
        c: ExprId,
        n: &ExprNode,
        name: DeclName,
        decls: &[DeclId],
        targs: Option<ArgListId>,
    ) -> SubstResult<ExprId> {
        if let (Some(&d), Some(q)) =
            (decls.first(), self.sema.ast.templates.expr_nns.get(c).copied())
            && self.in_dependent_specialization(d, n.loc())?
        {
            // A member of a class template pattern whose substituted class
            // is still dependent: `X<A...>::name`, looked up again later.
            let begin = self.sema.ast.templates.expr_begin.get(c).copied().unwrap_or(n.loc());
            let nns = self.written_expr_scope_from(c, (n.loc(), begin), |s| s.nns(q, n.loc()))?;
            return Ok(self.sema.act_dependent_scope_ref(nns, name, targs, begin, n.loc()));
        }
        // Unqualified (`sf()`, `vt<char>` in a constructor's signature,
        // named by an alias template's deduction guide): `B<T, 1>::vt<char>`,
        // as for a variable ([temp.dep.type]/6).
        if let Some(&d) = decls.first()
            && self.sema.ast.templates.expr_nns.get(c).is_none()
            && let Some((nns, _)) = self.dependent_member_ref(d, n.loc())?
        {
            let targs = match (targs, self.sema.ast.templates.expr_targs.get(c).copied()) {
                (Some(l), _) => Some(l),
                (None, Some(l)) => Some(self.args(l, n.loc())?),
                (None, None) => None,
            };
            return Ok(self.sema.act_dependent_scope_ref(nns, name, targs, n.loc(), n.loc()));
        }
        if let [d] = decls {
            let d = self.find_instantiated_decl(*d, n.loc())?;
            // `v<args>` naming a member variable template of the
            // current instantiation ([temp.dep.expr]/3).
            if self.sema.kind_of(d) == DeclKind::VarTemplate
                && let Some(&targs) = self.sema.ast.templates.expr_targs.get(c)
            {
                let l = self.args(targs, n.loc())?;
                let args = self.sema.ast.types.args(l).to_vec();
                let name = self.sema.template_name_for(d);
                let tid_place = self.sema.expr_row_performer(c);
                let Ok(crate::templ::actions::TemplateIdRef::Value(e)) =
                    self.sema.with_selection_place(tid_place, |s| {
                        s.act_template_id(name, &args, n.loc(), n.loc())
                    })
                else {
                    return Err(SubstFail);
                };
                if let Some(s) = self
                    .sema
                    .ast
                    .unresolved_shadow(c, 0)
                    .or_else(|| {
                        self.sema.ovl.ule_found.get(&c).and_then(|f| f.found.first().copied())
                    })
                    .filter(|&s| self.sema.kind_of(s) == DeclKind::UsingShadow)
                {
                    let s =
                        if self.sema.ast.decls.get(s).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
                        {
                            self.instantiated_shadow(s, d)
                        } else {
                            Some(s)
                        };
                    if let Some(s) = s {
                        let naming = self
                            .sema
                            .ovl
                            .ule_found
                            .get(&c)
                            .and_then(|f| f.naming)
                            .map(|cls| self.find_instantiated_decl(cls, n.loc()))
                            .transpose()?;
                        self.sema.apply_var_template_shadow(e, s, naming);
                    }
                }
                // `N::v<T>` keeps its qualifier (WP-300).
                if let Some(q) = self.sema.ast.templates.expr_nns.get(c).copied() {
                    let q = self.written_qualifier(c, q, n.loc())?;
                    self.sema.set_template_id_qualifier(e, q);
                }
                return Ok(e);
            }
            let nns = self.subst_expr_qualifier(c, n.loc())?;
            if self.sema.kind_of(d) == DeclKind::FunctionTemplate || targs.is_some() {
                let r = self.rebuild_unresolved_lookup(c, name, &[d], false, nns, targs, n.loc());
                return Ok(r);
            }
            return Ok(self.sema.build_decl_ref_qualified(d, n.loc(), None, nns));
        }
        // An overload set: resolved again at the call. An element the
        // pattern found through a using-declaration of a class template
        // whose specialization hides it ([namespace.udecl]/14: `using
        // B::m; static int m(T);` in `D<int>`) is not a member of the
        // specialization's set: lookup there finds the hider, which the set
        // has (WP-3403, spec/ast.md §8.8).
        let pairs: Vec<(DeclId, Option<DeclId>)> =
            self.sema.ast.unresolved_found_pairs(c).collect();
        let mut ds = Vec::with_capacity(decls.len());
        for (i, &d) in decls.iter().enumerate() {
            if pairs.len() == decls.len()
                && pairs[i].0 == d
                && let Some(s) = pairs[i].1
                && self.hidden_in_specialization(s, d)
            {
                continue;
            }
            ds.push(self.find_instantiated_decl(d, n.loc())?);
        }
        let nns = self.subst_expr_qualifier(c, n.loc())?;
        Ok(self.rebuild_unresolved_lookup(c, name, &ds, false, nns, targs, n.loc()))
    }

    fn subst_expr_qualifier(&mut self, c: ExprId, loc: Loc) -> SubstResult<Option<NnsId>> {
        match self.sema.ast.templates.expr_nns.get(c).copied() {
            Some(q) => Ok(Some(self.written_qualifier(c, q, loc)?)),
            None => Ok(None),
        }
    }

    /// Rebuilds an `UnresolvedLookupExpr` from pattern node `c`, preserving
    /// type-dependence when any substituted candidate remains in a dependent
    /// context and carrying `ule_found` / `unresolved_found` metadata.
    #[allow(clippy::too_many_arguments, reason = "mirrors unresolved_lookup_in fields")]
    fn rebuild_unresolved_lookup(
        &mut self,
        c: ExprId,
        name: DeclName,
        decls: &[DeclId],
        adl: bool,
        nns: Option<NnsId>,
        targs: Option<ArgListId>,
        loc: Loc,
    ) -> ExprId {
        let dep = self.sema.overload_set_is_dependent(decls);
        let r = self.sema.builder().unresolved_lookup_in(name, decls, adl, nns, targs, dep, loc);
        self.keep_ule_found(c, r);
        self.keep_unresolved_found(c, r);
        r
    }

    /// The qualified name `r` rebuilt from `c` keeps what `c`'s lookup
    /// found and its naming class when it names the same declarations (a
    /// member of a non-dependent class, `B::f<T>`), so the call or
    /// address resolving it checks the access of the function it selects
    /// ([class.access]/4, [class.protected]) as the parser's would.
    /// Its naming class is instantiated too (`&D::f<T>` in `D<T>` names
    /// `D<int>`'s member); one still dependent (or not found) stays the
    /// pattern's, as when `c` is shared.
    /// A pattern's using-shadow becomes the instantiation's
    /// ([`Self::instantiated_shadow`]), that of a block-scope
    /// using-declaration too, which the node itself does not list
    /// ([`Self::keep_unresolved_found`]); one whose instantiation is not
    /// found stays.
    fn keep_ule_found(&mut self, c: ExprId, r: ExprId) {
        let from = self.sema.ast.unresolved_decls(c);
        let decls = self.sema.ast.unresolved_decls(r);
        let mut f = match self.sema.ovl.ule_found.get(&c) {
            Some(f) if from == decls => f.clone(),
            f if self.finds_template_shadow(c) => {
                // What `c` found, for each declaration of `r`: in place, or
                // by entity when the lists have another length.
                let found: Vec<DeclId> = if let Some(f) = f {
                    f.found.clone()
                } else {
                    let pairs = self.sema.ast.unresolved_found_pairs(c);
                    pairs.map(|(d, s)| s.unwrap_or(d)).collect()
                };
                let ast = &self.sema.ast;
                let slot = |i: usize, d: DeclId| {
                    let at = if from.len() == decls.len() {
                        Some(i)
                    } else {
                        from.iter().position(|&x| ast.first(x) == ast.first(d))
                    };
                    at.and_then(|i| found.get(i).copied())
                        .filter(|&s| ast.decls.get(s).kind() == DeclKind::UsingShadow)
                        .unwrap_or(d)
                };
                crate::overload::UleFound {
                    found: decls.iter().enumerate().map(|(i, &d)| slot(i, d)).collect(),
                    naming: None,
                }
            }
            _ => return,
        };
        if let Some(n) = f.naming {
            let loc = self.sema.ast.exprs.get(c).loc();
            if let Ok(n) = self.find_instantiated_decl(n, loc)
                && !self.sema.in_dependent_class(n)
            {
                f.naming = Some(n);
            }
        }
        for (slot, &d) in f.found.iter_mut().zip(&decls) {
            if self.sema.kind_of(*slot) == DeclKind::UsingShadow
                && self.sema.ast.decls.get(*slot).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
            {
                *slot = self.instantiated_shadow(*slot, d).unwrap_or(*slot);
            }
        }
        self.sema.ovl.ule_found.insert(r, f);
    }

    /// The unresolved name `r` rebuilt from `c` keeps what `c`'s lookup
    /// found for the declarations they share (spec/ast.md §8.8): element
    /// by element when the lists have one length (each declaration
    /// instantiated in place), else by entity. A using-shadow of a class
    /// template's pattern becomes the instantiation's shadow
    /// ([`Self::instantiated_shadow`]); one whose instantiation is not
    /// found is dropped. The shadow of a block-scope using-declaration
    /// stays the pattern's, as the definition set of the name's entry has
    /// it (§18.12.4.1): the call or address resolving `r` takes the
    /// instantiation's from [`Self::keep_ule_found`].
    fn keep_unresolved_found(&mut self, c: ExprId, r: ExprId) {
        if c == r || self.sema.ast.exprs.get(r).kind() != ExprKind::UnresolvedLookupExpr {
            return;
        }
        let pairs: Vec<(DeclId, Option<DeclId>)> =
            self.sema.ast.unresolved_found_pairs(c).collect();
        if pairs.iter().all(|p| p.1.is_none()) {
            return;
        }
        let decls = self.sema.ast.unresolved_decls(r);
        let mut found = decls.clone();
        for (i, &d) in decls.iter().enumerate() {
            let shadow = if pairs.len() == decls.len() {
                pairs[i].1
            } else {
                let first = self.sema.ast.first(d);
                pairs.iter().find(|p| self.sema.ast.first(p.0) == first).and_then(|p| p.1)
            };
            let Some(s) = shadow else { continue };
            let node = self.sema.ast.decls.get(s);
            let member = node.ctx().is_some_and(|p| self.sema.kind_of(p) == DeclKind::CXXRecord);
            let s = if member && node.has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX) {
                match self.instantiated_shadow(s, d) {
                    Some(x) => x,
                    None => continue,
                }
            } else {
                s
            };
            found[i] = s;
        }
        self.sema.ast.note_unresolved_found(r, &found);
    }

    /// Whether pattern shadow `s` (of `target`) becomes, in the
    /// specialization enclosing the substitution, a shadow a member of
    /// that specialization hides ([`Self::instantiated_shadow`],
    /// `Ast::shadow_hider`; WP-3403).
    fn hidden_in_specialization(&mut self, s: DeclId, target: DeclId) -> bool {
        self.sema.ast.decls.get(s).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
            && self
                .instantiated_shadow(s, target)
                .is_some_and(|x| self.sema.ast.decls.hidden_shadow(x).is_some())
    }

    /// The shadow of `target` the instantiation of pattern shadow `s`'s
    /// using-declaration introduced: the one of the specialization of
    /// `s`'s class that encloses the substitution's context, or, for a
    /// block-scope using-declaration, the one of the instantiated block
    /// ([`Self::instantiated_local_using`]). Shadows are not in the
    /// instantiated class's member map, so
    /// [`Self::find_instantiated_decl`] would report a member not
    /// instantiated; `None` when there is no such specialization,
    /// using-declaration or shadow.
    fn instantiated_shadow(&mut self, s: DeclId, target: DeclId) -> Option<DeclId> {
        let parent = self.sema.ast.decls.get(s).ctx()?;
        let u = self.sema.ast.shadow_using(s)?;
        let iu = if self.sema.kind_of(parent) == DeclKind::CXXRecord {
            self.instantiated_class_using(u, parent)?
        } else {
            self.instantiated_local_using(u)?
        };
        let ast = &self.sema.ast;
        let first = ast.first(ast.strip_shadow(target));
        ast.using_shadows(iu).find(|&t| ast.first(ast.strip_shadow(t)) == first)
    }

    /// The instantiation of using-declaration `u`, a member of class
    /// pattern `parent`, in the specialization that encloses the
    /// substitution's context.
    fn instantiated_class_using(&self, u: DeclId, parent: DeclId) -> Option<DeclId> {
        let ast = &self.sema.ast;
        let mut at = Some(self.sema.ctx);
        while let Some(x) = at {
            if ast.decls.get(x).kind() == DeclKind::CXXRecord
                && self.instantiated_from_parent(x, parent)
            {
                return self.find_member_of(x, u);
            }
            at = ast.decls.get(x).ctx();
        }
        None
    }

    /// The instantiation of block-scope using-declaration `u`, made by
    /// this substitution (`Self::local_using_decl`) or, for a deferred
    /// constraint on a lambda or local class member, by the substitution
    /// of an enclosing function
    /// ([`Self::maybe_seed_enclosing_locals`]).
    fn instantiated_local_using(&mut self, u: DeclId) -> Option<DeclId> {
        if !self.locals.contains_key(&u) {
            self.maybe_seed_enclosing_locals(u);
        }
        match self.locals.get(&u) {
            Some(&super::DeclOrPack::Decl(x)) => Some(x),
            _ => None,
        }
    }

    /// A name `e` found as a block-scope dependent using-declarator
    /// (`using E<T>::a; ... a`): looked up again in the instantiation's
    /// block scope, which now holds the instantiated declaration's
    /// shadows (as a call's callee when `call`). A use of one whose
    /// instantiation failed is an error already reported (clang finds
    /// the invalid `UsingDecl`). `None` for any other name.
    fn local_using_ref(&mut self, e: ExprId, call: bool) -> Option<ExprId> {
        let decls = self.sema.ast.unresolved_decls(e);
        let &[d] = decls.as_slice() else { return None };
        if self.sema.kind_of(d) != DeclKind::UnresolvedUsingValue
            || !self.sema.is_block_scope_decl(d)
            || self.sema.ast.templates.expr_targs.get(e).is_some()
        {
            return None;
        }
        let loc = self.sema.ast.exprs.get(e).loc();
        if self.failed_locals.contains(&d) {
            return Some(self.sema.recover_err(&[], loc));
        }
        let name = self.sema.ast.unresolved_name(e);
        if self.using_decl_is_empty_pack(d, loc) {
            return Some(self.diagnose_empty_pack_using(None, name, false, loc));
        }
        Some(if call {
            self.sema.act_on_call_name_dn(name, loc)
        } else {
            self.sema.act_on_id_expression_dn(name, loc, None)
        })
    }

    /// A callee: an unresolved name is looked up again from the
    /// instantiation context, which also stands in for the
    /// argument-dependent lookup at the point of instantiation
    /// ([temp.dep.candidate]; spec §5.4 gap: one lookup, not two).
    fn callee(&mut self, c: ExprId) -> SubstResult<ExprId> {
        // An unqualified dependent call's name (spec/ast.md §18.9). Every
        // other callee kind delegates to `self.expr`, which already calls
        // `note_written_spec_expr` and `note_written_spec_oper` once.
        let is_ule = self.sema.ast.exprs.get(c).kind() == ExprKind::UnresolvedLookupExpr;
        let written = if is_ule { self.sema.written_spec_errors() } else { None };
        let carry_mark = if written.is_some() {
            self.sema.attempt_carry_mark()
        } else {
            crate::written_specs::CarryLookupMark::default()
        };
        let r = if is_ule
            && (self.written_locs || self.leading_occurrences.is_some())
            && self.writes_template_args(c)
        {
            // The unresolved name bypasses expr()'s template-argument scope.
            let at = self.sema.ast.exprs.get(c).loc();
            let from = self.sema.ast.templates.expr_begin.get(c).copied().unwrap_or(at);
            self.written_expr_scope_from(c, (at, from), |s| s.callee_node(c))
        } else {
            self.callee_node(c)
        };
        if let Ok(r) = r {
            self.inherit_written_extent(c, r);
        }
        if let Some(errors) = written {
            if let Ok(r) = r {
                let kept_expr = self.sema.note_written_spec_expr(c, r, None, carry_mark);
                let kept_oper = self.sema.note_written_spec_oper(
                    c,
                    r,
                    None,
                    crate::lookup::AppliedArrow::Unapplied,
                    carry_mark,
                );
                self.sema.finish_carry_node(carry_mark, kept_expr || kept_oper);
                self.callee_noted = Some((c, r));
            } else {
                self.sema.note_written_spec_failed(c, errors);
                self.sema.finish_carry_node(carry_mark, false);
            }
        }
        r
    }

    /// Copies the pattern node's side-table extent records (`end_loc` for a
    /// multi-token name, template-id, pseudo-destructor or concept-id, and
    /// `templates.expr_begin` for a qualifier or parenthesized aggregate
    /// initializer begin) onto the rebuilt node `to` when `to` did not already
    /// record one (spec/ast.md §21, WP-3704).
    pub(crate) fn inherit_written_extent(&mut self, from: ExprId, to: ExprId) {
        if from == to {
            return;
        }
        let is_name = |k| {
            matches!(
                k,
                ExprKind::DeclRefExpr
                    | ExprKind::UnresolvedLookupExpr
                    | ExprKind::DependentScopeDeclRefExpr
                    | ExprKind::MemberExpr
                    | ExprKind::CXXDependentScopeMemberExpr
                    | ExprKind::CXXPseudoDestructorExpr
                    | ExprKind::ConceptSpecializationExpr
            )
        };
        let fk = self.sema.ast.exprs.get(from).kind();
        let tk = self.sema.ast.exprs.get(to).kind();
        if is_name(fk) && is_name(tk) {
            if let Some(end) = self.sema.ast.exprs.end_loc(from) {
                self.sema.set_template_id_end(to, end);
            }
            if let Some(&b) = self.sema.ast.templates.expr_begin.get(from)
                && b.is_valid()
                && self.sema.ast.templates.expr_begin.get(to).is_none()
            {
                let _ = self.sema.ast.templates.expr_begin.insert(to, b);
            }
            return;
        }
        if fk == ExprKind::CXXParenListInitExpr
            && let Some(&b) = self.sema.ast.templates.expr_begin.get(from)
            && b.is_valid()
        {
            let _ = self.sema.keep_paren_list_begin(to, b);
        }
    }

    /// [`Self::callee`]'s rebuild.
    fn callee_node(&mut self, c: ExprId) -> SubstResult<ExprId> {
        let n = *self.sema.ast.exprs.get(c);
        // `(f)(x)` ([over.call.func]/3: no argument-dependent lookup, which
        // the name already records): the parenthesized name is a callee
        // too, looked up and access-checked from the instantiation context
        // (boost's `(on_capacity_overflow)(throw_on_overflow_t())`).
        if n.kind() == ExprKind::ParenExpr {
            let inner = self.sema.ast.exprs.operand(c);
            let named = self.sema.ignore_parens(inner);
            if self.sema.ast.exprs.get(named).kind() == ExprKind::UnresolvedLookupExpr {
                let end = self.sema.ast.exprs.end_loc(c).unwrap_or(n.loc());
                let o = self.callee(inner)?;
                return Ok(self.sema.act_on_paren(o, n.loc(), end));
            }
            // `(&t<T>)(x)`, `(&C::template sf<T>)(x)`, `(C::template sf<T>)(x)`:
            // keep the template-id as an overload set so the call resolves it
            // against its arguments ([over.call.func], [temp.arg.explicit]/4).
            let target = self.sema.addr_operand(c);
            let tk = self.sema.ast.exprs.get(target).kind();
            if (target != named && tk == ExprKind::UnresolvedLookupExpr)
                || tk == ExprKind::DependentScopeDeclRefExpr
                || (tk == ExprKind::CXXDependentScopeMemberExpr
                    && ExprId::from_raw(self.sema.ast.exprs.get(target).a()).is_none()
                    && self.sema.ast.templates.expr_targs.get(target).is_some())
            {
                let saved = std::mem::replace(&mut self.as_callee, true);
                let r = self.expr(c);
                self.as_callee = saved;
                return r;
            }
        }
        if n.kind() != ExprKind::UnresolvedLookupExpr {
            // A resolved callee rebuilt because of an argument (a
            // function-name-dependent default argument): the call is redone
            // on the function itself, so it adds its default arguments again.
            // A builtin's name (`BuiltinFnToFnPtr`) is called again as the
            // builtin: a custom-checked one (`__builtin_constant_p`) keeps
            // its own argument checks, not its declared type's ellipsis.
            let ex = &self.sema.ast.exprs;
            if n.kind() == ExprKind::ImplicitCastExpr
                && matches!(
                    ex.cast_kind(c),
                    CastKind::FunctionToPointerDecay | CastKind::BuiltinFnToFnPtr
                )
                && ex.get(ex.operand(c)).kind() == ExprKind::DeclRefExpr
            {
                let o = ex.operand(c);
                return self.expr(o);
            }
            if n.kind() == ExprKind::DependentScopeDeclRefExpr
                || (n.kind() == ExprKind::CXXDependentScopeMemberExpr
                    && ExprId::from_raw(n.a()).is_none()
                    && self.sema.ast.templates.expr_targs.get(c).is_some())
            {
                // `T::template f<A>(x)`, or `f<A>(x)` naming the members a
                // dependent using-declarator declares: the call deduces
                // the rest.
                self.as_callee = true;
                let r = self.expr(c);
                self.as_callee = false;
                return r;
            }
            return self.expr(c);
        }
        if let Some(r) = self.local_using_ref(c, true) {
            return Ok(r);
        }
        let name = self.sema.ast.unresolved_name(c);
        let (name, conv_written) = self.expr_member_name(c, name, n.loc())?;
        let r = self.unresolved_callee(c, &n, name)?;
        if let Some(w) = conv_written {
            self.sema.note_conv_written_type(r, w);
        }
        Ok(r)
    }

    fn unresolved_callee(
        &mut self,
        c: ExprId,
        n: &ExprNode,
        name: DeclName,
    ) -> SubstResult<ExprId> {
        let decls = self.sema.ast.unresolved_decls(c);
        let adl = n.aux() != 0;
        // Explicit template arguments (`f<T>(x)`): substituted, and kept
        // on the rebuilt name for the call's deduction (§6.1).
        let written_targs = self.sema.ast.templates.expr_targs.get(c).copied();
        let targs = match written_targs {
            Some(l) if !decls.iter().any(|&d| self.sema.kind_of(d) == DeclKind::VarTemplate) => {
                Some(self.args(l, n.loc())?)
            }
            _ => None,
        };
        if !adl || self.retained_static_members(&decls) {
            // `N::g(p)` keeps its written begin (the qualifier) for the
            // call-site notes that report it ([expr.const]).
            let begin = self.sema.ast.templates.expr_begin.get(c).copied();
            let r = self.qualified_callee(c, n, name, &decls, targs);
            if let (Ok(r), Some(b)) = (&r, begin) {
                let _ = self.sema.ast.templates.expr_begin.insert(*r, b);
            }
            if let Ok(r) = r {
                self.keep_template_kw(c, r);
            }
            return r;
        }
        if decls.is_empty() {
            // `get<0>(c)` assumed a template-name ([temp.names]/3): ADL at
            // the call finds it, with the explicit arguments.
            return Ok(if let Some(t) = targs {
                self.sema.builder().unresolved_lookup(name, &[], true, None, Some(t), n.loc())
            } else {
                self.sema.act_on_undeclared_call_name_dn(name, n.loc())
            });
        }
        if decls.iter().all(|&d| self.namespace_scope_decl(d)) {
            // [temp.dep.candidate]/1 (§3.5): the declarations unqualified
            // lookup found at the definition, plus argument-dependent
            // lookup at the call. Looking the name up again from the
            // context the instantiation runs in would see that context's
            // names instead (a `swap` of the namespace that requires a
            // concept, hiding the poison pill beside the concept), or
            // none at all: a partial specialization's argument
            // `decltype(declval<T>().f())` is substituted where the
            // specialization is named, outside the template's namespace.
            // Explicit template arguments stay on the name for the call.
            let r = self.sema.builder().unresolved_lookup(name, &decls, true, None, targs, n.loc());
            self.keep_ule_found(c, r);
            self.keep_unresolved_found(c, r);
            return Ok(r);
        }
        let r = self.sema.act_on_call_name_dn(name, n.loc());
        if let Some(t) = targs {
            if self.sema.ast.exprs.get(r).kind() == ExprKind::UnresolvedLookupExpr {
                // Rebuilt with the arguments, so that dependent ones (an
                // outer level still being substituted) make the name, and
                // the call, type-dependent ([temp.dep.expr]/3).
                let rn = *self.sema.ast.exprs.get(r);
                let ds = self.sema.ast.unresolved_decls(r);
                let nns = self.sema.ast.templates.expr_nns.get(r).copied();
                let x = self.sema.builder().unresolved_lookup(
                    name,
                    &ds,
                    rn.aux() != 0,
                    nns,
                    Some(t),
                    rn.loc(),
                );
                self.keep_unresolved_found(r, x);
                return Ok(x);
            } else if self.sema.is_member_template_ref(r) {
                // An implicit member template-id `this->f<T>` (§6.4).
                return Ok(self.sema.act_on_member_template_args(r, t));
            }
        }
        Ok(r)
    }

    /// `d`, a specialization of a member function template of a class
    /// template pattern that the pattern already selected (`ok<int>()`
    /// in a requires-clause, resolved at the definition): the same
    /// specialization of the member template of the instantiated class
    /// (clang keeps the call dependent and resolves it then). `None`
    /// when `d` is no such specialization or its template stays.
    fn respecialized_member_template(
        &mut self,
        d: DeclId,
        nns: Option<NnsId>,
        loc: Loc,
        addr: bool,
    ) -> SubstResult<Option<ExprId>> {
        let Some((ft, args)) = self.sema.ast.spec_info(d).map(|(_, s)| (s.template, s.args)) else {
            return Ok(None);
        };
        if self.sema.kind_of(ft) != DeclKind::FunctionTemplate
            || !self
                .sema
                .ast
                .decls
                .get(ft)
                .flags()
                .contains(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
        {
            return Ok(None);
        }
        let it = self.find_instantiated_decl(ft, loc)?;
        if it == ft {
            return Ok(None);
        }
        let l = self.args(args, loc)?;
        if let Some(spec) = self.structural_member_spec(it, l, loc)? {
            let saved_addr = std::mem::replace(&mut self.sema.address_operand, addr);
            let r = self.sema.build_decl_ref_qualified(spec, loc, None, nns);
            self.sema.address_operand = saved_addr;
            return Ok(Some(r));
        }
        let ty = &self.sema.ast.types;
        let flat: Vec<TemplateArg> = ty
            .args(l)
            .iter()
            .flat_map(|&a| match a.view() {
                ArgView::Pack(p) => ty.args(p).to_vec(),
                _ => vec![a],
            })
            .collect();
        let tn = self.sema.template_name_for(it);
        match self.sema.act_template_id(tn, &flat, loc, loc) {
            Ok(crate::templ::actions::TemplateIdRef::Value(x)) => Ok(Some(x)),
            Ok(crate::templ::actions::TemplateIdRef::Overload(x)) => {
                // `&C::f<A>` keeps its qualifier: a pointer to member, not
                // `&this->f<A>` ([expr.unary.op]/3).
                if let Some(q) = nns {
                    self.sema.set_template_id_qualifier(x, q);
                }
                Ok(Some(self.sema.resolve_single_template_id_in(x, addr)))
            }
            _ => Err(SubstFail),
        }
    }

    /// The specialization of member function template `it` for `l`, the
    /// substituted arguments the pattern's specialization was formed with
    /// (one per parameter, each pack one `Pack`), when `it` has a
    /// parameter pack that is not its last parameter: re-reading the
    /// flattened arguments as explicit ones would give the pack every
    /// argument after it ([temp.arg.explicit]/9), so a trailing defaulted
    /// or deduced parameter would be swallowed. The deduction already made
    /// is kept instead ([temp.deduct.call]/1, [temp.param]/14; clang's
    /// `FindInstantiatedDecl` re-forms the specialization from its
    /// structured argument list). `None` (the template-id path) otherwise,
    /// or while the arguments stay dependent.
    fn structural_member_spec(
        &mut self,
        it: DeclId,
        l: ArgListId,
        loc: Loc,
    ) -> SubstResult<Option<DeclId>> {
        let params = self.sema.template_params(it);
        let is_pack = |s: &Self, p: DeclId| s.sema.ast.template_parm(p).is_some_and(|x| x.pack);
        let inner_pack =
            params.split_last().is_some_and(|(_, init)| init.iter().any(|&p| is_pack(self, p)));
        if !inner_pack {
            return Ok(None);
        }
        let ty = &self.sema.ast.types;
        let args = ty.args(l);
        let canonical = ty.canonical_args(l);
        if args.len() != params.len()
            || params
                .iter()
                .zip(args)
                .any(|(&p, a)| is_pack(self, p) != matches!(a.view(), ArgView::Pack(_)))
            || ty
                .arg_list_flags(canonical)
                .intersects(TypeFlags::DEPENDENT | TypeFlags::UNEXPANDED_PACK)
        {
            return Ok(None);
        }
        let conv = crate::templ::args::ConvertedArgs { sugared: l, canonical, by_address: false };
        self.sema.get_function_spec(it, &conv, loc).map(Some).map_err(|()| SubstFail)
    }

    /// Whether `decls` are static member functions (or function
    /// templates) of a class template pattern, named outside the class or
    /// while its own level is kept: the deduction guide of a constructor template
    /// ([over.match.class.deduct]/1.2) naming `ok<U...>()` in its
    /// requires-clause. They are kept as found (clang's
    /// `TransformUnresolvedLookupExpr` transforms each declaration), not
    /// looked up again from the guide's namespace scope, and are found in
    /// the deduced specialization when the guide's constraints are
    /// checked (libstdc++ tuple:980 `__disambiguating_constraint`).
    fn retained_static_members(&mut self, decls: &[DeclId]) -> bool {
        let Some(&d0) = decls.first() else { return false };
        let Some(parent) = self.sema.ast.decls.get(d0).ctx() else { return false };
        if !self.is_class_pattern(parent) {
            return false;
        }
        decls.iter().all(|&d| {
            let d = self.sema.ast.strip_shadow(d);
            let f = match self.sema.kind_of(d) {
                DeclKind::FunctionTemplate => self.sema.templated_function(d),
                _ => Some(d),
            };
            self.sema.ast.decls.get(d).ctx() == Some(parent)
                && f.is_some_and(|f| self.sema.is_static_method(f))
        })
    }

    /// Whether `d`, found by an unqualified lookup at a template's
    /// definition, is a namespace member (not a class member, which
    /// needs the instantiated class and an implicit `this`, nor a
    /// block-scope declaration, which needs the instantiated function).
    fn namespace_scope_decl(&self, d: DeclId) -> bool {
        let d = self.sema.ast.strip_shadow(d);
        if !matches!(self.sema.kind_of(d), DeclKind::Function | DeclKind::FunctionTemplate) {
            return false;
        }
        let mut c = self.sema.ast.decls.get(d).ctx();
        while let Some(x) = c {
            match self.sema.kind_of(x) {
                DeclKind::Namespace | DeclKind::TranslationUnit => return true,
                DeclKind::LinkageSpec | DeclKind::Export => c = self.sema.ast.decls.get(x).ctx(),
                _ => return false,
            }
        }
        false
    }

    /// A reference to a non-type template parameter (§5.4): the
    /// argument as a literal wrapped in `SubstNonTypeTemplateParmExpr`.
    fn nttp_ref(&mut self, e: ExprId, p: DeclId, loc: Loc) -> SubstResult<ExprId> {
        let Some(info) = self.sema.ast.template_parm(p).copied() else { return Err(SubstFail) };
        let a = match self.lookup(info.depth, info.index) {
            // Rebuilding a partially substituted expansion (§7.2): the
            // pack stays, naming its arguments.
            ArgLookup::Arg(a)
                if self.pack.keep
                    && self.pack_index.is_none()
                    && matches!(a.view(), ArgView::Pack(_)) =>
            {
                let ArgView::Pack(l) = a.view() else { return Err(SubstFail) };
                let n = self.sema.ast.types.args(l).len();
                self.sweep_kept(n, |s| s.parm_pack_name(Some(p)), loc)?;
                let ty = self
                    .sema
                    .ast
                    .types
                    .args(l)
                    .iter()
                    .find_map(|x| match x.view() {
                        ArgView::Value { ty, .. } => Some(ty),
                        ArgView::Expr { expr, .. } => Some(self.sema.ast.exprs.get(expr).ty()),
                        _ => None,
                    })
                    .or_else(|| self.sema.ast.decls.get(p).ty());
                // An empty pack (the length sweep, §7.1): the parameter's
                // type substituted. A placeholder parameter (`auto...`)
                // has no element to deduce from, so the expression keeps
                // the dependent `auto` (clang's dependent `AutoType`): a
                // call `f(Vs)...` in the swept pattern must not deduce
                // `f<auto>` and instantiate it.
                let ty = match ty {
                    Some(t) if self.sema.ast.types.args(l).is_empty() => {
                        let t = self.ty(t, loc)?;
                        if self.sema.contained_placeholder(t).is_some() {
                            self.sema.dependent_auto(t)
                        } else {
                            t
                        }
                    }
                    Some(t) => t,
                    None => return Err(SubstFail),
                };
                let shown = self.shown_nttp(info.depth, info.index).unwrap_or(p);
                return Ok(self.sema.ast.builder().subst_nttp_pack_expr(shown, l, ty, loc));
            }
            ArgLookup::Arg(a) => self.element(a, Some(p), loc)?,
            ArgLookup::Retain(d) if d == info.depth => return Ok(e),
            // A parameter of a member template redeclared one level
            // shallower ([temp.mem]; §4.6). One whose head this
            // substitution keeps by depth only, without redeclaring it (a
            // member friend `template<int N> friend void A<N>::f();`,
            // [temp.friend]/1 and /5), is redeclared at its new depth
            // now, as its head's substitution would.
            ArgLookup::Retain(d) => {
                let mut np = self.find_instantiated_decl(p, loc)?;
                if np == p {
                    np = self.subst_template_parm(p, d, false)?;
                }
                return Ok(self.sema.build_decl_ref(np, loc));
            }
            ArgLookup::Missing => return Err(SubstFail),
        };
        let shown = self.shown_nttp(info.depth, info.index).unwrap_or(p);
        self.nttp_replacement(a, shown, loc)
    }

    /// The parameter of the level's template (an instantiated member
    /// template's own parameter, as clang) for `(depth, index)`.
    fn shown_nttp(&self, depth: u16, index: u16) -> Option<DeclId> {
        self.assoc(depth)
            .and_then(|a| self.sema.ast.template_info(a).copied())
            .and_then(|i| {
                let l = *self.sema.ast.templates.param_list(i.params);
                self.sema.ast.lists.iter::<DeclId>(l.params).nth(usize::from(index))
            })
            .filter(|&x| self.sema.kind_of(x) == DeclKind::NonTypeTemplateParm)
    }

    /// The argument `a` of the non-type parameter `shown`, wrapped in
    /// `SubstNonTypeTemplateParmExpr`.
    fn nttp_replacement(&mut self, a: TemplateArg, shown: DeclId, loc: Loc) -> SubstResult<ExprId> {
        let r = match a.view() {
            ArgView::Value { ty, value } => self.value_literal(ty, value, loc)?,
            ArgView::Expr { expr, .. } => expr,
            // A canonical value-dependent argument (a dependent default
            // argument converted for a partial substitution): its first
            // expression stands for it, as in `template_arg` (§5.1).
            ArgView::Profile(p) => self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?,
            // A type, template or pack (an element is taken first,
            // `element`) for a non-type parameter: the argument list was
            // checked against the parameters when it was formed
            // ([temp.arg.general]/2), so only a list already diagnosed, or a
            // level kiln misread (WP-1235's depth confusion), reaches here;
            // never silently dropped.
            ArgView::Null
            | ArgView::Type(_)
            | ArgView::Template(_)
            | ArgView::TemplateExpansion { .. }
            | ArgView::Pack(_) => {
                if self.sema.diags.error_count() == 0 {
                    let d = self
                        .sema
                        .diag(kiln_diag::DiagId::sema_nttp_arg_not_value, loc)
                        .arg(self.sema.decl_name(shown));
                    self.sema.emit(d);
                }
                return Err(SubstFail);
            }
        };
        // A parameter of reference type (also `decltype(auto)` deduced as
        // one) keeps its argument's type: `decltype` of it is the
        // reference ([dcl.type.decltype]/1.3), also when the referent is a
        // template parameter object.
        let flags = match a.view() {
            ArgView::Value { ty, .. } if self.sema.ast.types.is_reference(ty) => {
                ExprFlags::REFERENCE_PARAMETER
            }
            _ => ExprFlags::NONE,
        };
        Ok(self.sema.ast.builder().subst_nttp_expr_flagged(shown, r, loc, flags))
    }

    /// A non-type parameter pack substituted earlier while its expansion
    /// stayed dependent (§7.2): its element for the current index, or
    /// itself while another partial expansion is rebuilt.
    fn subst_nttp_pack(&mut self, e: ExprId, loc: Loc) -> SubstResult<ExprId> {
        if self.pack.keep && self.pack_index.is_none() {
            let l = self.sema.ast.exprs.subst_pack_args(e);
            let n = self.sema.ast.types.args(l).len();
            self.sweep_kept(n, |_| crate::templ::pack::PackName::outer(), loc)?;
            return Ok(e);
        }
        let p = self.sema.ast.exprs.subst_pack_parameter(e);
        let l = self.sema.ast.exprs.subst_pack_args(e);
        let n = u32::try_from(self.sema.ast.types.args(l).len()).unwrap_or(u32::MAX);
        // Unnamed: an outer pack in the length-mismatch diagnostic.
        let i = self.pack_reached(n, |_| crate::templ::pack::PackName::outer(), loc)?;
        let a = self.sema.ast.types.args(l)[i as usize];
        self.nttp_replacement(a, p, loc)
    }

    /// Rebuilding a partially substituted expansion (§7.2): a reference
    /// `e` to the function parameter pack `d`, instantiated as a list of
    /// parameters, stays a pack as a `FunctionParmPackExpr` naming them
    /// (clang's `TransformFunctionParmPackRefExpr` with no pack index).
    /// Each parameter is captured by the enclosing lambdas as a reference
    /// to it would be (clang's `MarkFunctionParmPackReferenced`). `None`
    /// outside keep mode or for any other declaration; a failure when the
    /// length sweep finds it non-empty (§7.1).
    fn kept_parm_pack(&mut self, e: ExprId, d: DeclId, loc: Loc) -> Option<SubstResult<ExprId>> {
        if !self.pack.keep || self.pack_index.is_some() {
            return None;
        }
        let Some(&super::DeclOrPack::Pack(l)) = self.locals.get(&d) else { return None };
        let n = self.sema.ast.lists.len(l);
        let name = |s: &Self| crate::templ::pack::PackName {
            name: s.sema.decl_name(d),
            ..crate::templ::pack::PackName::default()
        };
        if self.sweep_kept(n, name, loc).is_err() {
            return Some(Err(SubstFail));
        }
        let params: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(l).collect();
        for p in params {
            let _ = self.sema.capture_at_decl_ref(p, loc);
        }
        let mut ty = self.sema.ast.exprs.get(e).ty();
        // The length sweep (§7.1) asks which packs the result names by
        // declaration: the pattern's type, substituted, names none.
        if self.pack.sweep {
            ty = match self.ty(ty, loc) {
                Ok(t) => t,
                Err(e) => return Some(Err(e)),
            };
        }
        Some(Ok(self.sema.ast.builder().function_parm_pack_expr(d, l, ty, loc)))
    }

    /// A function parameter pack kept while its expansion stayed
    /// dependent (§7.2): a reference to its parameter for the current
    /// index, or itself while another partial expansion is rebuilt.
    fn subst_parm_pack(&mut self, e: ExprId, loc: Loc) -> SubstResult<ExprId> {
        let d = self.sema.ast.exprs.parm_pack_parameter(e);
        let l = self.sema.ast.exprs.parm_pack_params(e);
        if self.pack.keep && self.pack_index.is_none() {
            let n = self.sema.ast.lists.len(l);
            let name = |s: &Self| crate::templ::pack::PackName {
                name: s.sema.decl_name(d),
                outer: true,
                ..crate::templ::pack::PackName::default()
            };
            self.sweep_kept(n, name, loc)?;
            return Ok(e);
        }
        let n = u32::try_from(self.sema.ast.lists.len(l)).unwrap_or(u32::MAX);
        let i = self.pack_reached(
            n,
            |s| crate::templ::pack::PackName {
                name: s.sema.decl_name(d),
                depth: None,
                outer: true,
                partial: false,
            },
            loc,
        )?;
        let p = self.sema.ast.lists.at::<DeclId>(l, i as usize).ok_or(SubstFail)?;
        Ok(self.sema.build_decl_ref(p, loc))
    }

    /// The literal for a non-type template argument value
    /// (clang's `BuildExpressionFromNonTypeTemplateArgument`).
    fn value_literal(
        &mut self,
        ty: QualType,
        value: kiln_ast::ConstValueId,
        loc: Loc,
    ) -> SubstResult<ExprId> {
        if let Some(e) = self.sema.nttp_arg_expr(ty, value, loc) {
            return Ok(e);
        }
        // Every value a converted argument can hold has an expression
        // ([temp.arg.nontype]/1-3: integral, enumeration, floating, null,
        // pointer and reference to an object, its subobject or one past
        // its end, function, member pointer, class, complex, reflection;
        // `nttp_arg_expr`). The values it excludes (temporaries, string
        // literals, `typeid`, `__func__`) were rejected at conversion: an
        // internal error, not a silent drop.
        if self.sema.diags.error_count() == 0 {
            let d = self
                .sema
                .diag(kiln_diag::DiagId::sema_nttp_value_no_expression, loc)
                .arg(self.sema.ty_arg(ty));
            self.sema.emit(d);
        }
        Err(SubstFail)
    }

    pub(crate) fn int_literal(&mut self, ty: QualType, v: i128, loc: Loc) -> ExprId {
        self.sema.nttp_int_literal(ty, v, loc)
    }

    /// An initializer-clause of a braced list; a `DesignatedInitExpr`
    /// gives back its designators (clang `TransformDesignatedInitExpr`).
    fn init_value(&mut self, x: ExprId) -> SubstResult<InitItem> {
        let (designator, x) = if self.sema.ast.exprs.get(x).kind() == ExprKind::DesignatedInitExpr {
            let ds = self.sema.ast.exprs.designators(x).to_vec();
            let first_begin = self.sema.ast.templates.expr_begin.get(x).copied();
            let init = self.sema.ast.exprs.designated_init(x);
            (self.designators(&ds, first_begin)?, init)
        } else {
            (Vec::new(), x)
        };
        // A nested braced-init-list, also when its element was analyzed
        // into a list-initializing construction (`S a[2] = {{x, 1}}`,
        // [dcl.init.aggr]/4.2 with [dcl.init.list]/3.7): the list again.
        let value = match self.braced_source(x) {
            Some(b) => InitValue::List(self.braced_list(b)?),
            None => InitValue::Expr(self.expr(x)?),
        };
        Ok(InitItem { designator, value })
    }

    /// The designators of a clause, array indices substituted.
    /// Preserves the pattern `DesignatedInitExpr`'s recorded leading `.`
    /// location (`first_begin`) so rebuilt still-dependent designators keep
    /// their exact written extent.
    fn designators(
        &mut self,
        ds: &[kiln_ast::expr::Designator],
        first_begin: Option<Loc>,
    ) -> SubstResult<Vec<crate::init::Designator>> {
        use crate::init::Designator as D;
        use kiln_ast::expr::Designator as A;
        let mut out = Vec::with_capacity(ds.len());
        for (i, d) in ds.iter().enumerate() {
            out.push(match *d {
                A::Field { name, loc } => {
                    let dot = if i == 0 { first_begin.unwrap_or(loc) } else { loc };
                    D::Field(name, loc, dot)
                }
                A::Index { index, loc } => D::Index(self.constant_operand(index)?, loc),
                A::Range { first, last, loc, ellipsis } => D::Range(
                    self.constant_operand(first)?,
                    self.constant_operand(last)?,
                    loc,
                    ellipsis,
                ),
            });
        }
        Ok(out)
    }

    /// The initializer-clauses `items` of a braced list, pack expansions
    /// expanded ([temp.variadic]/5).
    fn init_items(&mut self, items: &[ExprId]) -> SubstResult<Vec<InitItem>> {
        let mark = self.sema.enter_init_list();
        let r = self.init_items_in_list(items);
        self.sema.exit_init_list(mark);
        r
    }

    fn init_items_in_list(&mut self, items: &[ExprId]) -> SubstResult<Vec<InitItem>> {
        let mut out = Vec::with_capacity(items.len());
        for &x in items {
            match crate::templ::pack::expr_pattern(self.sema, x) {
                Some(p)
                    if matches!(
                        self.sema.ast.exprs.get(p).kind(),
                        ExprKind::DesignatedInitExpr | ExprKind::InitListExpr
                    ) =>
                {
                    // `.m = e...`: one designated clause per element
                    // (clang expands the whole `DesignatedInitExpr`);
                    // `{a, b}...`: one braced-init-list per element
                    // ([temp.variadic]/5.4).
                    let ellipsis = self.sema.ast.exprs.get(x).loc();
                    match self.expand_expr_pattern(p, Some(ellipsis), false, |s| s.init_value(p))? {
                        crate::templ::pack::Expansion::Elements(v) => out.extend(v),
                        crate::templ::pack::Expansion::Unexpanded(mut it) => {
                            it.value = InitValue::Expr(match it.value {
                                InitValue::Expr(y) => self.sema.act_pack_expansion(y, ellipsis),
                                InitValue::List(l) => {
                                    self.sema.act_pack_expansion_list(&l, ellipsis)
                                }
                            });
                            out.push(it);
                        }
                    }
                }
                Some(_) => {
                    for y in self.expand_exprs(&[x])? {
                        out.push(InitItem { designator: Vec::new(), value: InitValue::Expr(y) });
                    }
                }
                None => out.push(self.init_value(x)?),
            }
        }
        Ok(out)
    }

    /// A binary operator of the pattern. A braced right operand
    /// (`x = {...}`, [expr.assign]/8) is assigned again from the
    /// rebuilt list ([`crate::Sema::act_on_assign_list`]).
    /// The binary operator expression `e` of the pattern rebuilt from its
    /// substituted operands, with the non-member candidates of its
    /// definition ([`Sema::oper_rebuild_set`]).
    fn binary(
        &mut self,
        e: ExprId,
        op: BinaryOp,
        l: ExprId,
        r: ExprId,
        loc: Loc,
    ) -> SubstResult<ExprId> {
        let l = self.expr(l)?;
        if op.is_assignment() && self.sema.ast.exprs.get(r).kind() == ExprKind::InitListExpr {
            let il = self.init_list(r)?;
            let place = self.sema.expr_row_performer(e);
            let trapped = self.sema.sfinae_errors();
            let x =
                self.sema.with_selection_place(place, |s| s.act_on_assign_list(op, l, &il, loc));
            if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(x) {
                self.sema.note_written_oper_attempt_failure(e);
            }
            self.note_oper_operands(e, &[l]);
            return Ok(x);
        }
        let r = self.expr(r)?;
        let place = self.sema.expr_row_performer(e);
        self.sema.oper_override = self.oper_rebuild_set(e);
        let trapped = self.sema.sfinae_errors();
        let x = self.sema.with_selection_place(place, |s| s.act_on_binary(op, l, r, loc));
        self.sema.oper_override = None;
        if self.sema.sfinae_errors() > trapped && !self.sema.is_err_expr(x) {
            self.sema.note_written_oper_attempt_failure(e);
        }
        self.note_oper_operands(e, &[l, r]);
        Ok(x)
    }

    /// Remaps any pattern block-scope operator declarations in an
    /// `OperSetId` to their instantiated declarations in `self.locals`
    /// (WP-3927). Returns `id` unchanged when no candidate is local.
    pub(crate) fn remap_oper_set(
        &mut self,
        id: kiln_ast::oper_lookup::OperSetId,
    ) -> kiln_ast::oper_lookup::OperSetId {
        let cands = self.sema.ast.templates.oper_lookups.candidates(id);
        let any_local = cands.iter().any(|c| {
            matches!(self.locals.get(&c.decl), Some(super::DeclOrPack::Decl(_)))
                || matches!(self.locals.get(&c.found), Some(super::DeclOrPack::Decl(_)))
        });
        if !any_local {
            return id;
        }
        let mapped: Vec<kiln_ast::oper_lookup::OperCandidate> = cands
            .iter()
            .map(|c| {
                let decl = match self.locals.get(&c.decl) {
                    Some(&super::DeclOrPack::Decl(x)) => x,
                    _ => c.decl,
                };
                let found = match self.locals.get(&c.found) {
                    Some(&super::DeclOrPack::Decl(x)) => x,
                    _ => c.found,
                };
                kiln_ast::oper_lookup::OperCandidate { decl, found }
            })
            .collect();
        self.sema.ast.templates.oper_lookups.intern(&mapped)
    }

    /// `Sema::oper_rebuild_set(e)` with any pattern block-scope operator
    /// declarations mapped to this instantiation's (`self.locals`, WP-3927).
    pub(crate) fn oper_rebuild_set(
        &mut self,
        e: ExprId,
    ) -> Option<crate::overload::oper::OperRebuild> {
        let (cands, adl) = self.sema.oper_rebuild_set(e)?;
        let cands = match cands {
            crate::overload::oper::OperCands::Set(id) => {
                crate::overload::oper::OperCands::Set(self.remap_oper_set(id))
            }
            crate::overload::oper::OperCands::One(c) => {
                let decl = match self.locals.get(&c.decl) {
                    Some(&super::DeclOrPack::Decl(x)) => x,
                    _ => c.decl,
                };
                let found = match self.locals.get(&c.found) {
                    Some(&super::DeclOrPack::Decl(x)) => x,
                    _ => c.found,
                };
                crate::overload::oper::OperCands::One(kiln_ast::oper_lookup::OperCandidate {
                    decl,
                    found,
                })
            }
            crate::overload::oper::OperCands::None => crate::overload::oper::OperCands::None,
        };
        Some((cands, adl))
    }

    /// A braced-init-list of the pattern. A semantic list built from a
    /// designated list is rebuilt from its written form (spec/ast.md
    /// §5.6), as clang's `TransformInitListExpr` uses the syntactic form.
    pub(crate) fn init_list(&mut self, e: ExprId) -> SubstResult<InitList> {
        if let Some(w) = self.sema.ast.exprs.syntactic_list(e) {
            self.note_default_uses(e);
            return self.init_list(w);
        }
        let n = *self.sema.ast.exprs.get(e);
        let l = self.sema.ast.exprs.init_list_inits(e);
        let mut items: Vec<ExprId> = self.sema.ast.lists.iter::<ExprId>(l).collect();
        // The default member initializers and value-initializations
        // filling the trailing fields are implicit (clang keeps them out
        // of the syntactic form): the rebuilt list fills them again, the
        // default member initializers in its own context (for the
        // source-location builtins in them). An `ImplicitValueInitExpr`
        // fed back as a written clause would initialize an array member
        // by brace elision from an expression of the array's own type
        // (`S s{};` with `char path[108]`, [dcl.init.aggr]/5; WP-613).
        // A written `{}` is an `InitListExpr`, never one of these; a
        // filler before a written clause only comes from designators,
        // whose list is rebuilt from its syntactic form above.
        while items.last().is_some_and(|&x| {
            matches!(
                self.sema.ast.exprs.get(x).kind(),
                ExprKind::CXXDefaultInitExpr | ExprKind::ImplicitValueInitExpr
            )
        }) {
            items.pop();
        }
        let parent = self.parent_expr.replace(e);
        let out = self.init_items(&items);
        self.parent_expr = parent;
        let out = out?;
        let rbrace = self.sema.ast.exprs.end_loc(e).unwrap_or(n.loc());
        // A default member initializer the semantic list used is used
        // again by the instantiation ([expr.const]/16).
        for &x in &items {
            if self.sema.ast.exprs.get(x).kind() == ExprKind::CXXDefaultInitExpr {
                let f = self.sema.ast.exprs.default_init_field(x);
                self.sema.note_default_use(x, f, rbrace);
            }
        }
        Ok(InitList { items: out, lbrace: n.loc(), rbrace, kept: false })
    }

    /// [`Substituter::init_list`]'s default-member-initializer uses of
    /// the semantic list `e` (all of its elements, nested lists too).
    fn note_default_uses(&mut self, e: ExprId) {
        let rbrace = self.sema.ast.exprs.end_loc(e).unwrap_or(self.sema.ast.exprs.get(e).loc());
        let l = self.sema.ast.exprs.init_list_inits(e);
        let items: Vec<ExprId> = self.sema.ast.lists.iter::<ExprId>(l).collect();
        for x in items {
            match self.sema.ast.exprs.get(x).kind() {
                ExprKind::CXXDefaultInitExpr => {
                    let f = self.sema.ast.exprs.default_init_field(x);
                    self.sema.note_default_use(x, f, rbrace);
                }
                ExprKind::InitListExpr => self.note_default_uses(x),
                _ => {}
            }
        }
    }

    /// Written arguments, pack expansions expanded; a braced argument
    /// (`m(v, {v + 1})`, `m(a..., {a..., 7})`) is rebuilt as a braced
    /// argument as in a call ([class.base.init]/7, WP-445).
    fn written_args(&mut self, v: &[ExprId]) -> SubstResult<Vec<ExprId>> {
        if v.iter().any(|&x| self.braced_source(x).is_some() || self.braced_pattern(x).is_some()) {
            return self.braced_args(v.to_vec());
        }
        self.expand_exprs(v)
    }

    /// The ctor-initializer of constructor `f`, an instantiation of the
    /// pattern definition `pdef`: the pattern's list (spec/ast.md §8.6)
    /// substituted and handed to `act_on_mem_initializer` as the parser
    /// would hand it (clang `InstantiateMemInitializers`), then ended at
    /// its `:` (`None` when it has none: the empty list, or no record for
    /// an invalid pattern). True if a mem-initializer failed (substitution
    /// or initialization).
    pub(crate) fn ctor_initializer(&mut self, f: DeclId, pdef: DeclId) -> bool {
        let rec = self.sema.ast.pattern_mem_inits(pdef).cloned();
        let (inits, colon, failed) =
            rec.map_or((Box::default(), None, false), |r| (r.inits, r.colon, r.failed));
        let pat_ext = self
            .sema
            .ast
            .clause_extents
            .is_on()
            .then(|| self.sema.ast.clause_extents.raw_mem_inits(pdef).cloned())
            .flatten();
        let mut expanded_items = Vec::new();
        let mut differs = false;
        for (pi, info) in inits.iter().enumerate() {
            // Unresolved at the definition: reported there (`failed`).
            if matches!(info.id, kiln_ast::templates::PatternMemInitId::Ident(_)) {
                differs = true;
                continue;
            }
            if let Ok(v) = self.mem_initializer(info) {
                let mi_place = Some(self.sema.mem_init_performer(f, info.loc).unwrap_or(
                    crate::performer::Performer::unswept(crate::performer::SiteKind::TypeHead),
                ));
                if v.len() != 1 {
                    differs = true;
                }
                if let Some(pat) = &pat_ext
                    && let Some(&item) = pat.items.get(pi)
                {
                    for _ in 0..v.len() {
                        expanded_items.push(item);
                    }
                }
                for i in &v {
                    self.sema.with_selection_place(mi_place, |s| s.act_on_mem_initializer(f, i));
                }
            } else {
                differs = true;
                self.sema.note_failed_mem_initializer(f);
            }
        }
        if differs && let Some(pat) = pat_ext {
            self.sema.ast.clause_extents.record_mem_inits(f, pat.colon, expanded_items);
        }
        let inits_failed = self.sema.instantiated_mem_inits_failed(f);
        if failed {
            self.sema.note_failed_mem_initializer(f);
        }
        self.sema.act_on_mem_initializers(f, &[], colon);
        inits_failed
    }

    /// A mem-initializer of a constructor of the pattern (clang
    /// `InstantiateMemInitializers`): the id's type and the initializer's
    /// expressions are substituted; an identifier (a member's name among
    /// them) is resolved again in the instantiated class.
    /// A pack expansion `B(args)...` gives one mem-initializer per
    /// element ([temp.variadic]/5); one whose packs belong to a level not
    /// substituted yet (a constructor of a member class template) stays an
    /// expansion of its substituted pattern.
    fn mem_initializer(
        &mut self,
        info: &kiln_ast::templates::PatternMemInit,
    ) -> SubstResult<Vec<crate::class::MemInitInfo>> {
        if !info.pack_expansion {
            return Ok(vec![self.mem_initializer_one(info)?]);
        }
        let mut pats = Vec::new();
        if let kiln_ast::templates::PatternMemInitId::Type { ty, .. } = info.id {
            pats.push(crate::templ::pack_empty::PackPattern::Type(ty, info.loc));
        }
        match &info.init {
            kiln_ast::templates::PatternMemInitArgs::Paren { args, .. } => {
                pats.extend(args.iter().copied().map(crate::templ::pack_empty::PackPattern::Expr));
            }
            kiln_ast::templates::PatternMemInitArgs::List(e) => {
                pats.push(crate::templ::pack_empty::PackPattern::Expr(*e));
            }
        }
        match self.expand_patterns(&pats, None, false, |s| s.mem_initializer_one(info))? {
            crate::templ::pack::Expansion::Elements(v) => Ok(v),
            crate::templ::pack::Expansion::Unexpanded(mut x) => {
                x.pack_expansion = true;
                Ok(vec![x])
            }
        }
    }

    fn mem_initializer_one(
        &mut self,
        info: &kiln_ast::templates::PatternMemInit,
    ) -> SubstResult<crate::class::MemInitInfo> {
        use crate::class::MemInitId;
        use kiln_ast::templates::{PatternMemInitArgs, PatternMemInitId};
        let id = match info.id {
            PatternMemInitId::Member(m) => {
                MemInitId::Ident(self.sema.ast.decls.get(m).name().as_ident().ok_or(SubstFail)?)
            }
            PatternMemInitId::Type { ident: Some(s), .. } | PatternMemInitId::Ident(s) => {
                MemInitId::Ident(s)
            }
            PatternMemInitId::Type { ty, ident: None } => {
                let scope = crate::templ::written::WrittenScope::after(info.loc);
                MemInitId::Type(self.with_written_scope(scope, |s| s.ty(ty, info.loc))?)
            }
        };
        let init = match &info.init {
            PatternMemInitArgs::Paren { args, lparen, rparen } => {
                Initializer::Paren(self.written_args(args)?, *lparen, *rparen)
            }
            PatternMemInitArgs::List(e) => Initializer::List(self.init_list(*e)?),
        };
        Ok(crate::class::MemInitInfo {
            id,
            loc: info.loc,
            end: info.end,
            init,
            pack_expansion: false,
            head: None,
        })
    }

    /// The initializer of a variable of the pattern, in the form the
    /// parser hands to `act_on_init` (§5.6).
    /// `None`: a default-initialized variable (its pattern initializer is
    /// the implicit `CXXConstructExpr` of [dcl.init.general]/7).
    ///
    /// The temporaries the pattern's variable extended are its own: in
    /// a subexpression shared with the pattern they are copied
    /// ([`Self::unsharing_temporaries`], WP-3271).
    pub(crate) fn initializer(
        &mut self,
        init: ExprId,
        style: kiln_ast::decl::InitStyle,
    ) -> SubstResult<Option<Initializer>> {
        self.unsharing_temporaries(|s| s.initializer_inner(init, style))
    }

    /// Runs `f`, a substitution of a declaration's initializer, with the
    /// temporaries of the subexpressions it shares with the pattern
    /// copied where the pattern's declaration extended them
    /// ([`Sema::unshare_temporaries`]; spec/ast.md "Lifetime-extended
    /// temporaries of instantiations", WP-3271).
    pub(crate) fn unsharing_temporaries<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.extending_init += 1;
        let r = f(self);
        self.extending_init -= 1;
        r
    }

    /// [`Self::initializer`].
    fn initializer_inner(
        &mut self,
        init: ExprId,
        style: kiln_ast::decl::InitStyle,
    ) -> SubstResult<Option<Initializer>> {
        use kiln_ast::decl::InitStyle;
        // clang `TransformInitializer`: strip the implicit full-expression
        // and temporary nodes; a construction (or a parenthesized
        // aggregate initialization) other than copy-initialization goes
        // back to its parenthesized or braced list of arguments, and the
        // initialization is redone for the instantiated variable.
        let peeled = self.peel_initializer(init);
        let pk = self.sema.ast.exprs.get(peeled).kind();
        // An array decomposition's element-wise copy: redone from the
        // array (clang `TransformInitializer` takes its common
        // expression's source).
        if pk == ExprKind::ArrayInitLoopExpr {
            let ex = &self.sema.ast.exprs;
            let [common, _] = ex.array_init_loop(peeled);
            let src = ex.opaque_source(common).ok_or(SubstFail)?;
            let at = ex.get(src).loc();
            let e = self.expr(src)?;
            return Ok(Some(match style {
                InitStyle::Call | InitStyle::ParenList => Initializer::Paren(vec![e], at, at),
                InitStyle::List => Initializer::List(InitList {
                    items: vec![InitItem { designator: Vec::new(), value: InitValue::Expr(e) }],
                    lbrace: at,
                    rbrace: at,
                    kept: false,
                }),
                InitStyle::C => Initializer::Expr(e),
            }));
        }
        let list_construct =
            pk == ExprKind::CXXConstructExpr && self.sema.ast.exprs.construct_info(peeled).list;
        if pk == ExprKind::CXXConstructExpr && (style != InitStyle::C || list_construct) {
            let pn = *self.sema.ast.exprs.get(peeled);
            let end = self.sema.ast.exprs.end_loc(peeled);
            if list_construct {
                let l = self.construct_list(peeled, pn.loc(), end.unwrap_or(pn.loc()))?;
                return Ok(Some(Initializer::List(l)));
            }
            // A single element of the class (or a derived class) in braces
            // initializes the object from that element ([dcl.init.list]/3.2):
            // a construction with no stored braces, redone as a list.
            if style == InitStyle::List && self.written_construct_args(peeled) {
                let l = self.construct_list(peeled, pn.loc(), pn.loc())?;
                return Ok(Some(Initializer::List(l)));
            }
            // No parentheses and no written argument: the variable was
            // default-initialized.
            if end.is_none() && !self.written_construct_args(peeled) {
                return Ok(None);
            }
            // A braced argument (`P p({x, 1}, y)`) stays one: the
            // constructor's parameter is list-initialized from it again.
            let args = self.call_arg_list(self.sema.ast.exprs.construct_args(peeled))?;
            let r = end.unwrap_or(pn.loc());
            return Ok(Some(Initializer::Paren(args, pn.loc(), r)));
        }
        if pk == ExprKind::CXXParenListInitExpr && style != InitStyle::C {
            let pn = *self.sema.ast.exprs.get(peeled);
            let args = self.paren_list_args(peeled)?;
            let r = self.sema.ast.exprs.end_loc(peeled).unwrap_or(pn.loc());
            return Ok(Some(Initializer::Paren(args, pn.loc(), r)));
        }
        // `= {…}` and `{…}` alike: list-initialization from the written list
        // ([dcl.init.list]/1), also of a `std::initializer_list` (WP-106) and
        // of a reference bound to the temporary that the list initialized
        // (`const long &r = {i};`, `const A &r{i, 2};`, /3.10).
        if pk == ExprKind::InitListExpr {
            return Ok(Some(Initializer::List(self.init_list(peeled)?)));
        }
        let init = match self.sema.ast.exprs.get(init).kind() {
            ExprKind::ExprWithCleanups
                if self.sema.ast.exprs.get(self.sema.ast.exprs.operand(init)).kind()
                    == ExprKind::ParenListExpr =>
            {
                self.sema.ast.exprs.operand(init)
            }
            _ => init,
        };
        let n = *self.sema.ast.exprs.get(init);
        Ok(Some(match n.kind() {
            // A braced-init-list argument stays a braced argument, which
            // the constructor's parameter is list-initialized from
            // ([over.ics.list], `C c({1, 2}, a)` with `a` dependent).
            ExprKind::ParenListExpr => {
                let l = kiln_ast::ids::ListId::new(n.a());
                let args = self.call_arg_list(l)?;
                let r = self.sema.ast.exprs.end_loc(init).unwrap_or(n.loc());
                Initializer::Paren(args, n.loc(), r)
            }
            // `T x(args...)`: the one written argument is an expansion.
            ExprKind::PackExpansionExpr => {
                let args = self.expand_exprs(&[init])?;
                let r = self.sema.ast.exprs.end_loc(init).unwrap_or(n.loc());
                Initializer::Paren(args, n.loc(), r)
            }
            _ => {
                // clang `TransformInitializer` strips the full-expression
                // even of a non-dependent initializer shared with the
                // pattern: the instantiated variable's conversion goes
                // inside it (`template <class T> constexpr T v = f().m;`
                // keeps `f()`'s temporary alive through the copy of `m`).
                let src = match n.kind() {
                    ExprKind::ExprWithCleanups => self.sema.ast.exprs.operand(init),
                    _ => init,
                };
                let e = self.expr(self.unextended(src, peeled))?;
                // A braced element of an expansion-init-list: `decl =
                // {…};` ([stmt.expand]/5.1).
                if pk == ExprKind::CXXExpansionSelectExpr && self.is_braced_element(e) {
                    return Ok(Some(Initializer::List(self.init_list(e)?)));
                }
                match style {
                    InitStyle::Call | InitStyle::ParenList => {
                        let r = self.sema.ast.exprs.end_loc(init).unwrap_or(n.loc());
                        Initializer::Paren(vec![e], n.loc(), r)
                    }
                    _ => Initializer::Expr(e),
                }
            }
        }))
    }

    /// An initializer without the pattern variable's lifetime extension.
    /// The materialized temporary belongs to the pattern alone,
    /// so the instantiated variable binds a temporary of its own, rebuilt
    /// as clang strips the materialization ([class.temporary]/6;
    /// `template <class> constexpr const int &v = 1;`, WP-1468).
    fn unextended(&self, src: ExprId, peeled: ExprId) -> ExprId {
        let ex = &self.sema.ast.exprs;
        if ex.get(src).kind() == ExprKind::MaterializeTemporaryExpr
            && ex.lifetime_extended_temporary(src).is_some()
        {
            // Rebuild the materialization for this variable, but keep the
            // binding of a shared prvalue. Its destructor is a use of the
            // instantiation too ([class.temporary]/6). Peeling that node
            // would leave only the pattern's use.
            let bound = ex.operand(src);
            if ex.get(bound).kind() == ExprKind::CXXBindTemporaryExpr && ex.operand(bound) == peeled
            {
                bound
            } else {
                peeled
            }
        } else {
            src
        }
    }

    /// The object argument of the conversion function call an implicit
    /// `UserDefinedConversion` cast `e` wraps (seen through the
    /// temporaries around the call), or `None` for any other cast: the
    /// operand as written, whose conversion the enclosing action forms
    /// again (clang `CastExpr::getSubExprAsWritten`; WP-563).
    pub(crate) fn udc_object(&self, e: ExprId) -> Option<ExprId> {
        let ex = &self.sema.ast.exprs;
        if ex.get(e).kind() != ExprKind::ImplicitCastExpr
            || ex.cast_kind(e) != CastKind::UserDefinedConversion
        {
            return None;
        }
        let mut x = ex.operand(e);
        while matches!(
            ex.get(x).kind(),
            ExprKind::MaterializeTemporaryExpr | ExprKind::CXXBindTemporaryExpr
        ) {
            x = ex.operand(x);
        }
        match ex.get(x).kind() {
            ExprKind::CXXMemberCallExpr
                if ex.get(ex.callee(x)).kind() == ExprKind::MemberExpr
                    && self.sema.kind_of(ex.decl(ex.callee(x))) == DeclKind::CXXConversion =>
            {
                Some(ex.member_call_object(x))
            }
            _ => None,
        }
    }

    /// The pattern full-expression `e` of a `return` or `co_return`
    /// operand or a default argument without its `ExprWithCleanups`, as
    /// clang's `TransformInitializer` strips it there too
    /// (`TransformReturnStmt`, `TransformCoreturnStmt`,
    /// `SubstDefaultArgument`). The instantiation converts the operand to
    /// a type the pattern could not (a dependent or deduced return type,
    /// a dependent parameter type), and the rebuilt action finishes the
    /// full-expression around that conversion, so its temporaries live
    /// until the operand is read ([class.temporary]/4). Shared whole, the
    /// operand kept its own cleanups inside the conversion: `return
    /// X(0).v;` in a generic lambda read `v` after `X(0)` was destroyed,
    /// which the Oven rejected. A shared operand's temporaries are noted
    /// for the new full-expression ([`Sema::note_shared_temporaries`]).
    pub(crate) fn without_cleanups(&self, e: ExprId) -> ExprId {
        let ex = &self.sema.ast.exprs;
        if ex.get(e).kind() == ExprKind::ExprWithCleanups { ex.operand(e) } else { e }
    }

    /// The initializer `init` without the implicit nodes clang's
    /// `TransformInitializer` strips: the full-expression, a
    /// materialization, temporary bindings and an implicit conversion.
    pub(crate) fn peel_initializer(&self, mut init: ExprId) -> ExprId {
        let ex = &self.sema.ast.exprs;
        // clang `TransformInitializer` strips a `FullExpr`: the
        // cleanups, or the `ConstantExpr` of an immediate invocation (a
        // consteval default constructor of `S e[2];`).
        while matches!(ex.get(init).kind(), ExprKind::ExprWithCleanups | ExprKind::ConstantExpr) {
            init = ex.operand(init);
        }
        if ex.get(init).kind() == ExprKind::MaterializeTemporaryExpr {
            init = ex.operand(init);
        }
        while ex.get(init).kind() == ExprKind::CXXBindTemporaryExpr {
            init = ex.operand(init);
        }
        if ex.get(init).kind() == ExprKind::ImplicitCastExpr {
            init = self.udc_object(init).unwrap_or_else(|| ex.operand(init));
        }
        // `std::initializer_list` over its backing array (WP-106).
        if ex.get(init).kind() == ExprKind::CXXStdInitializerListExpr {
            init = ex.operand(ex.operand(init));
        }
        init
    }

    /// A `CXXConstructExpr` that must be rebuilt ([class.ctor], [dcl.init];
    /// spec/sema-templates.md §5.4). As an implicit node it is stripped:
    /// with one argument it is the conversion of that argument, which the
    /// enclosing action redoes. A list-initializing one is the
    /// copy-list-initialization of its (substituted) class from the list
    /// again ([dcl.init.list]/3.7; a braced initializer of an aggregate
    /// element, of a call argument or of a variable is rebuilt as a list by
    /// its owner, [`Self::braced_source`]). Other forms appear only as
    /// initializers (see [`Self::initializer`]).
    fn construct_expr(&mut self, e: ExprId, loc: Loc) -> SubstResult<ExprId> {
        let ast = &self.sema.ast;
        let ex = &ast.exprs;
        if ex.construct_info(e).list {
            let ty = self.ty(ex.get(e).ty(), loc)?;
            let end = self.sema.ast.exprs.end_loc(e).unwrap_or(loc);
            let l = self.construct_list(e, loc, end)?;
            return Ok(self.sema.init_from_list_at(ty, &l, Some(loc)));
        }
        let args: Vec<ExprId> = ast
            .lists
            .iter::<ExprId>(ex.construct_args(e))
            .take_while(|&a| ex.get(a).kind() != ExprKind::CXXDefaultArgExpr)
            .collect();
        if let [a] = args.as_slice() {
            return self.expr(*a);
        }
        // No or several written arguments: the constructor call is
        // direct-initialization of the (substituted) class from the
        // substituted arguments, redone ([dcl.init.general]/16.6.2; clang
        // `TransformCXXConstructExpr` rebuilds the call). With none, a
        // zero-initializing one is value-initialization
        // ([dcl.init.general]/9), else default-initialization.
        let (pty, zeroing, end) = (ex.get(e).ty(), ex.construct_info(e).zeroing, ex.end_loc(e));
        let ty = self.ty(pty, loc)?;
        let ctor_place = self.sema.expr_type_performer(e);
        let args = self.call_arg_list(self.sema.ast.exprs.construct_args(e))?;
        if args.is_empty() && zeroing {
            return Ok(self
                .sema
                .with_selection_place(ctor_place, |s| s.value_init_class(ty, loc))
                .unwrap_or_else(|| self.sema.recover(ty, &[], loc)));
        }
        let mut site = crate::class::ConstructSite::at(loc);
        site.rparen = end;
        Ok(self
            .sema
            .with_selection_place(ctor_place, |s| {
                s.construct_class(ty, &args, crate::class::InitStyle::Direct, site)
            })
            .unwrap_or_else(|| self.sema.recover(ty, &args, loc)))
    }

    /// Whether construct expression `e` has a written argument (one that
    /// is not a default argument).
    fn written_construct_args(&self, e: ExprId) -> bool {
        let ast = &self.sema.ast;
        ast.lists
            .iter::<ExprId>(ast.exprs.construct_args(e))
            .next()
            .is_some_and(|a| ast.exprs.get(a).kind() != ExprKind::CXXDefaultArgExpr)
    }

    /// The braced list of list-initializing construct expression `e`
    /// (clang `TransformInitializer` reverting it to syntactic form).
    pub(crate) fn construct_list(
        &mut self,
        e: ExprId,
        lbrace: Loc,
        rbrace: Loc,
    ) -> SubstResult<InitList> {
        let items: Vec<ExprId> = self
            .sema
            .ast
            .lists
            .iter::<ExprId>(self.sema.ast.exprs.construct_args(e))
            .take_while(|&a| self.sema.ast.exprs.get(a).kind() != ExprKind::CXXDefaultArgExpr)
            .collect();
        // An initializer-list constructor's one argument is the
        // `std::initializer_list` over the whole braced list
        // ([dcl.init.list]/3.7, /5): the list is that argument's, not a
        // list holding it (clang `TransformInitializer` unwraps
        // `isStdInitListInitialization`). Rebuilt as `{{...}}`, a list
        // whose single element initializes one `E` from the elements
        // would be chosen ([over.match.list]/1.1): `V v{"2", 1}` would be
        // `V v{{"2", 1}}` and `{{"a", b}, {"c", d}}` one pair (WP-801,
        // WP-804). An empty list is the value-initialized
        // `std::initializer_list`, a list-initializing construct with no
        // arguments (`V v{}`).
        if self.sema.ast.exprs.construct_info(e).std_init_list
            && let [a] = items.as_slice()
            && let Some(b) = self.braced_source(*a)
        {
            let mut l = self.braced_list(b)?;
            (l.lbrace, l.rbrace) = (lbrace, rbrace);
            return Ok(l);
        }
        let out = self.init_items(&items)?;
        Ok(InitList { items: out, lbrace, rbrace, kept: false })
    }
}

impl Substituter<'_, '_, '_> {
    /// Whether the substituted `T{...}` names a class whose definition is
    /// invalid (a failed `static_assert` in its instantiation, say): the
    /// expression is then dropped without a second diagnostic, as clang
    /// rebuilds no `CXXUnresolvedConstructExpr` list-initialization of an
    /// invalid class (`std::numbers::e_v<int>` reports only the
    /// `static_assert`, spec/sema.md §5.22).
    /// Type `t` written in expression `e` from `loc` (its start, or its
    /// type's: a cast's, a functional cast's, `sizeof(T::type)`'s,
    /// `new T::type`'s): its dependent names are their occurrences after
    /// `loc` (§5.8), not the nearest ones, which may be another site's (the
    /// enclosing declaration's type, an earlier expression's), and none
    /// past `e`'s end: with none in range the name has no occurrence and
    /// its row is a miss (spec/ast.md §18.9.4).
    fn written_expr_ty(&mut self, t: QualType, e: ExprId, loc: Loc) -> SubstResult<QualType> {
        self.written_expr_scope(e, loc, |s| s.ty(t, loc))
    }

    /// Qualifier `q` of pattern expression `e`, substituted at anchor
    /// `loc` with its dependent names' occurrences inside `e`
    /// ([`Self::written_expr_scope_from`] from `e`'s start).
    fn written_qualifier(&mut self, e: ExprId, q: NnsId, loc: Loc) -> SubstResult<NnsId> {
        let from = self.sema.ast.templates.expr_begin.get(e).copied().unwrap_or(loc);
        self.written_expr_scope_from(e, (loc, from), |s| s.nns(q, loc))
    }

    /// Whether pattern expression `e` writes a template argument list
    /// (`f<typename T::X>`, `C<T, typename T::X>` as a concept-id).
    fn writes_template_args(&self, e: ExprId) -> bool {
        self.sema.ast.exprs.get(e).kind() == ExprKind::ConceptSpecializationExpr
            || self.sema.ast.templates.expr_targs.get(e).is_some()
    }

    /// Runs `f`, which substitutes the types written in expression `e`
    /// with anchor `loc`, under [`Self::written_expr_ty`]'s rule.
    pub(crate) fn written_expr_scope<T>(
        &mut self,
        e: ExprId,
        loc: Loc,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        self.written_expr_scope_from(e, (loc, loc), f)
    }

    /// [`Self::written_expr_scope`] for substitutions anchored at `anchor`
    /// whose occurrences start at `from` (a qualifier before the name).
    pub(crate) fn written_expr_scope_from<T>(
        &mut self,
        e: ExprId,
        (anchor, from): (Loc, Loc),
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        use crate::templ::written::{WrittenScope, WrittenSide};
        let limit = self.sema.ast.exprs.end_loc(e).unwrap_or(Loc::INVALID);
        let scope = WrittenScope {
            anchor,
            side: WrittenSide::Expansion { include_end: true, or_nearest: !limit.is_valid() },
            bound: from,
            limit,
        };
        self.with_written_expr_scope(scope, f)
    }

    fn invalid_class_braced_cast(&mut self, ty: QualType, loc: Loc) -> bool {
        let Some(r) = self.sema.ast.types.as_record(ty) else { return false };
        let _ = self.sema.require_complete(ty, loc);
        let def = self.sema.ast.definition(r).unwrap_or(r);
        self.sema.ast.decls.get(def).has(kiln_ast::decl::DeclFlags::INVALID)
    }
}

impl Substituter<'_, '_, '_> {
    /// The operand of `^^` as GCC 16.1 instantiates it in the body of an
    /// expansion statement (spec/reflection.md §2.3): its tsubst treats
    /// that body as a template definition, finds no local specialization
    /// of a type alias declared outside every template, and drops one
    /// level of the alias (gcc/cp/pt.cc `tsubst`, "We don't have an
    /// instantiation yet, so drop the typedef"). So inside `template for`
    /// `^^std::meta::info` is `^^decltype(^^int)`, and code comparing a
    /// reflected value's `type_of` with it takes that branch. An alias
    /// declared in a template (a member of a class template, a local of
    /// a function template or of the body itself) is kept, as are alias
    /// template specializations and every alias outside such a body.
    /// Whether `e`, though not dependent, is a `^^` whose alias operand
    /// [`Self::expansion_dealias`] drops, so it is formed again. Only a
    /// `^^` reached as its own operand is: a non-dependent expression
    /// containing one deeper is still shared (GCC rebuilds that too).
    fn dealiased_in_expansion(&self, e: ExprId) -> bool {
        if self.expansions.is_empty()
            || self.sema.ast.exprs.get(e).kind() != ExprKind::CXXReflectExpr
        {
            return false;
        }
        match self.sema.ast.exprs.reflect_operand(e) {
            Reflectee::Type(q) => self.expansion_dealias(q) != q,
            _ => false,
        }
    }

    fn expansion_dealias(&self, q: QualType) -> QualType {
        if self.expansions.is_empty() {
            return q;
        }
        let ast = &self.sema.ast;
        let kiln_ast::types::TypeView::Typedef { decl, .. } = ast.types.view(q.ty()) else {
            return q;
        };
        if ast.decls.get(decl).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX) {
            return q;
        }
        // The aliased type as written (`using B = A;` drops to `A`).
        let Some(underlying) = ast.decls.typedef(decl).map(|t| t.underlying) else {
            return q;
        };
        QualType::new(underlying.ty(), underlying.quals_bits() | q.quals_bits())
    }
}

/// A later component of a member qualifier formed again from the object's
/// class (`Substituter::later_component_kind`).
#[derive(Clone, Copy)]
enum LaterComponent {
    /// `name::`.
    Name(kiln_source::symbol::Symbol),
    /// `[template] name<args>::`: the template's name, the arguments as
    /// written, the `template` keyword.
    TemplateId(kiln_source::symbol::Symbol, ArgListId, bool),
}

/// What the first component of a member access's qualifier names in the
/// class of the substituted object ([`Substituter::relook_member_root`]).
enum RelookedRoot {
    /// Nothing, or it is not looked up there: the definition's specifier
    /// stands.
    NotInClass,
    /// What the definition found (the component as the class names it): the
    /// definition's specifier stands.
    Same(NnsId),
    /// Something else: the specifier's scope, formed again.
    Other((DeclId, NnsId)),
}

/// Where [`Substituter::relook_member_root`] failed, already diagnosed.
#[derive(Clone, Copy)]
struct RelookStop {
    /// The components formed before the failing one (`None`: it is the
    /// first).
    done: Option<NnsId>,
    /// What the failing component's name found and cannot use.
    found: Option<DeclId>,
}

/// What [`Substituter::pseudo_destructor_relooked`] did.
enum RelookedDtor {
    /// The destructor access was formed with the names the object's class
    /// supplied, or diagnosed.
    Done(ExprId),
    /// The definition's names stand; the object, with any `operator->`
    /// applied, and whether the access is an arrow.
    Object(ExprId, bool),
}
