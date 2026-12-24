//! Constraint normalization (spec/sema-templates.md §8.2,
//! [temp.constr.normal]): normal forms are hash-consed in a
//! [`NormTable`], atomic constraints identified by `(expression,
//! parameter mapping)`.

use kiln_ast::ExprId;
use kiln_ast::ids::ArgListId;
use kiln_source::fx::FxHashMap;

/// A hash-consed normal-form node.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub struct NormId(u32);

/// A normal-form node ([temp.constr.normal]/1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum NormNode {
    /// An atomic constraint: its expression (as written, in the concept
    /// or template that declares it) and its parameter mapping (the
    /// canonical arguments, in terms of the outermost template's
    /// parameters).
    Atomic {
        /// The expression.
        expr: ExprId,
        /// The parameter mapping.
        mapping: ArgListId,
    },
    /// A conjunction.
    And(NormId, NormId),
    /// A disjunction.
    Or(NormId, NormId),
    /// A fold expanded constraint ([temp.constr.fold]/1, P2963R3): the
    /// normal form of a fold `(E && ...)`/`(E || ...)` whose pattern
    /// expands packs the normalization cannot fix. `pattern` is `E`'s
    /// normal form (with the packs' parameters standing for one
    /// element); `packs` the identities of the packs `E` expands
    /// ([`NormTable::pack_set`]), compared by [temp.constr.fold]/2's
    /// "equivalent unexpanded pack". A fold is a leaf of the DNF/CNF
    /// (§8.5).
    Fold {
        /// `&&` (a conjunction of the elements) or `||`.
        and: bool,
        /// The normal form of the pattern.
        pattern: NormId,
        /// The interned pack set.
        packs: u32,
    },
}

/// The interned normal forms: equal nodes share an id, so atomic
/// constraint identity is an id comparison (§8.5).
#[derive(Debug, Default, kiln_snap::Snap)]
pub struct NormTable {
    nodes: Vec<NormNode>,
    map: FxHashMap<NormNode, NormId>,
    pack_sets: Vec<Box<[u32]>>,
    pack_map: FxHashMap<Box<[u32]>, u32>,
}

impl NormTable {
    /// The id of `n`, interning it.
    pub fn intern(&mut self, n: NormNode) -> NormId {
        if let Some(&id) = self.map.get(&n) {
            return id;
        }
        let id = NormId(u32::try_from(self.nodes.len()).unwrap_or(u32::MAX));
        self.nodes.push(n);
        self.map.insert(n, id);
        id
    }

    /// The id of the pack set `packs` (each pack `depth << 16 | index`,
    /// sorted and deduplicated here), interning it.
    pub fn intern_packs(&mut self, mut packs: Vec<u32>) -> u32 {
        packs.sort_unstable();
        packs.dedup();
        let key = packs.into_boxed_slice();
        if let Some(&id) = self.pack_map.get(&key) {
            return id;
        }
        let id = u32::try_from(self.pack_sets.len()).unwrap_or(u32::MAX);
        self.pack_sets.push(key.clone());
        self.pack_map.insert(key, id);
        id
    }

    /// The packs of pack set `id`.
    pub fn pack_set(&self, id: u32) -> &[u32] {
        self.pack_sets.get(id as usize).map_or(&[], |b| b)
    }

    /// Node `id`.
    pub fn get(&self, id: NormId) -> NormNode {
        self.nodes[id.0 as usize]
    }

    /// The number of interned nodes.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// No node is interned.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::expr::{BinaryOp, ExprKind};
use kiln_ast::ids::RawId;
use kiln_ast::templates::TtpKind;
use kiln_ast::types::{ArgView, TemplateArg};

use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;

use super::NormalForm;
use crate::Sema;
use crate::templ::pack::PackOperand;
use crate::templ::stack::{FrameKind, InstFrame};
use crate::templ::subst::Substituter;

/// Deepest concept expansion normalized (the rest are atoms). Only
/// concept-ids and fold expansions count: a long `||` chain (a 70-clause
/// disjunction) is no deeper an expansion than its operands.
const MAX_EXPANSION: u32 = 64;

/// The concept whose constraint is normalized, with the parameter mapping
/// a concept-id gave it.
#[derive(Clone, Copy, Debug)]
struct MapCtx {
    concept: DeclId,
    args: ArgListId,
    /// The parameters whose argument did not substitute, one bit per index
    /// (their arguments are null); the errors are in [`NormCx::failures`].
    failed: u64,
}

/// One argument of a parameter mapping that did not substitute.
#[derive(Clone, Debug)]
struct MappingFailure {
    concept: DeclId,
    args: ArgListId,
    slot: u32,
    /// The error, and where the argument starts.
    diag: Diag,
    at: Loc,
    /// The concept-id of [`NormCx::path`] that gave the argument what makes
    /// it fail.
    from: usize,
}

/// What asks for an argument that did not substitute.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MappingUse {
    /// The mapping itself: every argument of the concept-id is formed.
    Mapping,
    /// An atomic constraint that names the parameter.
    Atom,
}

/// The arguments of a concept-id being substituted, which can ask for the
/// normal form they are part of ([`Sema::normal_form`]): the concept-id and the
/// mapping of the concept it is in, or the constraint of a concept and the
/// arguments given, when its default arguments are substituted.
pub(crate) type PendingArgs = (ExprId, ArgListId);

/// An argument that did not substitute: the parameter's index, the error and
/// its place, and the concept-id of the path ([`NormCx::path`]) it is from.
type ArgFailure = (u32, Diag, Loc, usize);

/// What substituting the arguments of a concept-id gave.
#[derive(Clone, Debug, Default)]
pub(crate) struct MappedArgs {
    /// The concept and its arguments; `None`: the concept-id is one atom.
    to: Option<(DeclId, ArgListId)>,
    fails: Vec<ArgFailure>,
    /// The error of a default argument that did not substitute.
    default: Option<Diag>,
    /// It made the normal form ill-formed; the error is printed.
    failed: bool,
    /// How long the path was.
    path: usize,
}

/// One normalization ([`Sema::normal_form`]).
#[derive(Debug, Default)]
struct NormCx {
    /// The concept-ids being expanded, outermost first: the concept, where
    /// its first argument is, and its written arguments.
    path: Vec<(DeclId, Loc, ArgListId)>,
    /// The depth of the instantiation stack where it began.
    base: usize,
    /// How many folds are being expanded over the elements of a mapping:
    /// an element's failure makes that atom unsatisfied, nothing else.
    folds: u32,
    failures: Vec<MappingFailure>,
    /// The type-constraints of the entity's template parameters, each with
    /// its parameter's name: clang places what fails in one there.
    introduced: Vec<(ExprId, Loc)>,
    /// The failure that makes the normal form ill-formed was printed.
    failed: bool,
    /// It is formed inside itself.
    again: bool,
    /// How many concept-ids were being checked when it began.
    checks: usize,
    /// The errors printed when it began.
    printed: u32,
    /// A concept-id whose arguments are being substituted further out was
    /// taken as an atom: the answer is for the question asked there only.
    partial: bool,
}

impl NormCx {
    /// The first failure among parameters `mask` of the mapping `args` of
    /// `concept`.
    fn failure_of(&self, concept: DeclId, args: ArgListId, mask: u64) -> Option<MappingFailure> {
        self.failures
            .iter()
            .find(|f| f.concept == concept && f.args == args && mask & (1 << f.slot) != 0)
            .cloned()
    }
}

impl Sema<'_, '_> {
    /// The one place where the answer to a parameter mapping that does not
    /// substitute depends on the level ([temp.constr.normal]/1.4:
    /// ill-formed, no diagnostic required). `true` (clang 22): an error
    /// when any argument of the mapping fails, where constraints are checked
    /// and where they are compared, also when one side has none. `false`
    /// (clang 19): only where two constrained entities are compared and an
    /// atom names the argument.
    fn whole_mapping_checked(&self) -> bool {
        self.clang_compat >= 22
    }

    /// Whether comparing constraints `ca` and `cb` is settled by one of them
    /// being empty, without a normal form.
    pub(crate) fn one_side_decides(&self, ca: &[ExprId], cb: &[ExprId]) -> bool {
        (ca.is_empty() || cb.is_empty()) && !self.whole_mapping_checked()
    }

    /// The normal form of the constraints `exprs` of entity `key`
    /// (a template or partial specialization), cached (§8.2), a failed one
    /// too. It is a property of the entity, not of the question that needs
    /// it first: it is formed in a context of its own, and nothing that
    /// fails in it is a substitution failure of an enclosing deduction.
    ///
    /// Substituting an argument can compare the same entity again (a member
    /// typedef whose class calls the constrained function). The normal form
    /// is then formed again, with the concept-id whose argument that is as
    /// one atom. A form with such an atom, or with arguments substituted
    /// while there was one, is not kept.
    pub(crate) fn normal_form(&mut self, key: DeclId, exprs: &[ExprId]) -> NormalForm {
        if let Some(&n) = self.inst.concepts.normal_forms.get(&key) {
            return n;
        }
        if exprs.is_empty() {
            return NormalForm::Unconstrained;
        }
        let at = self.expr_loc(exprs[0]);
        let again = self.inst.concepts.forming.contains(&key);
        if again && !self.may_form_again(key, at) {
            return NormalForm::Failed;
        }
        self.inst.concepts.forming.push(key);
        let saved = std::mem::take(&mut self.ast.templates.dependent_depth);
        let suppress = self.inst.suppress_access.replace(false);
        let ctx = self.normal_form_context(key);
        let introduced = self.parameter_constraints(key);
        let mut cx = NormCx {
            base: self.inst.stack.frames.len(),
            introduced,
            again,
            checks: self.inst.concepts.checking.len(),
            printed: self.diags.printed_error_count(),
            ..NormCx::default()
        };
        let r = self.in_inst_context(ctx, |s| {
            s.in_sfinae(FrameKind::ConstraintSubstitution, key, None, at, |s| {
                let mut acc: Option<NormId> = None;
                for &e in exprs {
                    let n = s.normalize(e, None, 0, &mut cx);
                    if cx.failed {
                        return None;
                    }
                    acc = Some(match acc {
                        None => n,
                        Some(a) => s.inst.concepts.norm.intern(NormNode::And(a, n)),
                    });
                }
                acc
            })
        });
        self.inst.suppress_access.set(suppress);
        self.ast.templates.dependent_depth = saved;
        self.inst.concepts.forming.pop();
        if self.inst.concepts.forming.is_empty() {
            self.inst.concepts.unkept_forms = 0;
            self.inst.concepts.inner_args.clear();
            self.inst.concepts.inner_failures.clear();
        }
        let form = match r {
            // Instantiation had stopped (a fatal error): nothing to keep.
            None => return NormalForm::Failed,
            Some((Some(n), Ok(()))) => NormalForm::Form(n),
            Some((_, st)) => {
                if !cx.failed {
                    self.emit_mapping_error(st.err().flatten(), at, &[], &cx);
                }
                NormalForm::Failed
            }
        };
        if again || cx.partial {
            self.inst.concepts.unkept_forms += 1;
        } else {
            self.inst.concepts.normal_forms.insert(key, form);
        }
        form
    }

    /// Whether the normal form of `key` may be formed once more inside
    /// itself. How deep that goes, and how many arguments are substituted for
    /// it alone, is limited as the depth of the instantiation stack is, with
    /// the same fatal error at `at`.
    fn may_form_again(&mut self, key: DeclId, at: Loc) -> bool {
        let concepts = &self.inst.concepts;
        if concepts.inner_args.len().max(concepts.forming.len()) < self.inst.limits.depth as usize {
            return true;
        }
        self.stop_at_depth_limit(FrameKind::ConstraintSubstitution, key, key, at, None);
        false
    }

    /// Substitutes the arguments `args` of a concept-id by `f`. `None`: they
    /// are being substituted further out, so the concept-id is one atom.
    ///
    /// The normal forms formed inside another one share what they
    /// substituted when that asked for one of the forms again: each
    /// argument is computed once for them, not once per order of the
    /// arguments. The outermost normal form, which is kept, computes its own.
    fn substitute_args(
        &mut self,
        args: PendingArgs,
        cx: &mut NormCx,
        f: impl FnOnce(&mut Self, &mut NormCx) -> MappedArgs,
    ) -> Option<MappedArgs> {
        let concepts = &mut self.inst.concepts;
        if concepts.pending.contains(&args) {
            cx.partial = true;
            return None;
        }
        let inner = concepts.forming.len() > 1;
        let key = (args, cx.folds > 0);
        let path = cx.path.len();
        if inner && let Some(known) = concepts.inner_args.get(&key) {
            let mut known = known.clone();
            for f in &mut known.fails {
                f.3 = (f.3 + path).saturating_sub(known.path);
            }
            cx.partial = true;
            cx.failed |= known.failed;
            return Some(known);
        }
        let unkept = concepts.unkept_forms;
        concepts.pending.push(args);
        let r = MappedArgs { path, ..f(self, cx) };
        let r = MappedArgs { failed: cx.failed, ..r };
        let concepts = &mut self.inst.concepts;
        concepts.pending.pop();
        if inner && concepts.unkept_forms != unkept {
            concepts.inner_args.insert(key, r.clone());
        }
        Some(r)
    }

    /// Whether the normal form of `key` was needed and is ill-formed
    /// (diagnosed): a comparison with it means nothing.
    pub(crate) fn normal_form_failed(&self, key: DeclId) -> bool {
        self.inst.concepts.normal_forms.get(&key) == Some(&NormalForm::Failed)
    }

    /// Where the constraints of `key` are looked up and access checked from:
    /// the function, or the scope the entity is a member of.
    fn normal_form_context(&self, key: DeclId) -> DeclId {
        self.constrained_function(key)
            .unwrap_or_else(|| self.ast.decls.get(key).ctx().unwrap_or(self.ast.tu))
    }

    /// The normal form of `entity`, whose constraints were just checked and
    /// met a concept-id with an argument that does not substitute; whether
    /// it is ill-formed (diagnosed). The entities whose checks this one is
    /// part of come first: clang normalizes the outermost with the
    /// concept-ids in it.
    pub(crate) fn check_normal_form_of(&mut self, entity: DeclId) -> bool {
        if !self.whole_mapping_checked() {
            return false;
        }
        let frames = &self.inst.stack.frames;
        let mut checks: Vec<(usize, DeclId)> = Vec::new();
        for (i, f) in frames.iter().enumerate().rev() {
            if f.kind.is_satisfaction_check() {
                checks.push((i, f.entity));
            } else if !f.kind.is_constraint_substitution() {
                break;
            }
        }
        debug_assert!(checks.first().is_some_and(|&(_, e)| e == entity));
        for (i, e) in checks.into_iter().rev() {
            let (key, exprs) = self.constraints_and_key(e);
            // Being formed: this check is part of forming it.
            if exprs.is_empty() || self.inst.concepts.forming.contains(&key) {
                continue;
            }
            let inner = self.inst.stack.set_aside(i + 1);
            let form = self.normal_form(key, &exprs);
            self.inst.stack.put_back(inner);
            if form == NormalForm::Failed {
                return true;
            }
        }
        false
    }

    /// The associated constraints of `entity` (a concept, a template, a
    /// partial specialization or a function) and the key of their normal
    /// form.
    fn constraints_and_key(&self, entity: DeclId) -> (DeclId, Vec<ExprId>) {
        if self.kind_of(entity) == DeclKind::Concept {
            let ce = self.ast.template_info(entity).and_then(|i| i.constraint);
            return (entity, ce.into_iter().collect());
        }
        if self.ast.partial_spec_info(entity).is_some() {
            return self.partial_constraints(entity);
        }
        if self.ast.template_info(entity).is_some() {
            return (entity, self.associated_constraints(entity));
        }
        (entity, self.ast.templates.trailing_requires.get(entity).copied().into_iter().collect())
    }

    /// Asks for an argument of a parameter mapping that did not substitute:
    /// an error where [`Self::whole_mapping_checked`] says so, printed once.
    fn mapping_failure(&mut self, by: MappingUse, f: MappingFailure, cx: &mut NormCx) {
        if cx.failed || (by == MappingUse::Mapping && !self.whole_mapping_checked()) {
            return;
        }
        cx.failed = true;
        // A run inside this one printed it.
        let id = (f.concept, f.args, f.slot);
        if self.inst.concepts.inner_failures.contains(&id) {
            return;
        }
        // clang 19 has the argument's place only, not the failing name's, and
        // substitutes from the inside outwards: one concept-id is at fault.
        let (at, by) = if self.whole_mapping_checked() {
            (f.diag.loc(), &cx.path[..])
        } else {
            (f.at, cx.path.get(f.from..=f.from).unwrap_or(&[]))
        };
        self.emit_mapping_error(Some(f.diag), at, by, cx);
        if cx.again && self.diags.printed_error_count() > cx.printed {
            self.inst.concepts.inner_failures.push(id);
        }
    }

    /// Prints the error `d` (at `at`) of the normalization `cx`, outside
    /// every substitution context around it; `by`: the concept-ids it names,
    /// outermost first.
    fn emit_mapping_error(
        &mut self,
        d: Option<Diag>,
        at: Loc,
        by: &[(DeclId, Loc, ArgListId)],
        cx: &NormCx,
    ) {
        let mut d = d.unwrap_or_else(|| self.diag(DiagId::sema_mapping_substitution_failed, at));
        // Nothing was caught: an error in what the mapping instantiated. It
        // was printed there, unless something around it held it back.
        if d.id() == Some(DiagId::sema_mapping_substitution_failed)
            && self.diags.printed_error_count() > cx.printed
        {
            return;
        }
        d.set_loc(at);
        // The normalization's own trap is not part of the context.
        let base = cx.base.min(self.inst.stack.frames.len());
        let own = self.inst.stack.set_aside(base);
        if by.is_empty() {
            let kind = FrameKind::ParameterMappingSubstitution;
            let tu = self.ast.tu;
            self.inst.stack.push(InstFrame::shown(kind, tu, tu, at, Some(false)));
        }
        for &(c, loc, _) in by {
            let kind = FrameKind::ParameterMappingSubstitution;
            self.inst.stack.push(InstFrame::shown(kind, c, c, loc, Some(false)));
        }
        self.emit_stopping_fatal(d);
        let _ = self.inst.stack.set_aside(base);
        self.inst.stack.put_back(own);
    }

    /// Normalizes `e` ([temp.constr.normal]/1); `ctx` is the concept
    /// (and its parameter mapping) `e` appears in.
    fn normalize(&mut self, e: ExprId, ctx: Option<MapCtx>, depth: u32, cx: &mut NormCx) -> NormId {
        if depth > MAX_EXPANSION || cx.failed {
            return self.intern_atom(e, ctx, cx);
        }
        let n = *self.ast.exprs.get(e);
        match n.kind() {
            ExprKind::ParenExpr => {
                let o = self.ast.exprs.operand(e);
                return self.normalize(o, ctx, depth, cx);
            }
            ExprKind::BinaryOperator
                if matches!(self.ast.exprs.binary_op(e), BinaryOp::LAnd | BinaryOp::LOr) =>
            {
                let [l, r] = self.ast.exprs.operands(e);
                let a = self.normalize(l, ctx, depth, cx);
                let b = self.normalize(r, ctx, depth, cx);
                let node = if self.ast.exprs.binary_op(e) == BinaryOp::LAnd {
                    NormNode::And(a, b)
                } else {
                    NormNode::Or(a, b)
                };
                return self.inst.concepts.norm.intern(node);
            }
            ExprKind::ConceptSpecializationExpr => {
                if let Some(x) = self.normalize_concept_id(e, ctx, depth, cx) {
                    return x;
                }
            }
            ExprKind::CXXFoldExpr => {
                if let Some(x) = self.normalize_concept_fold(e, ctx, depth, cx) {
                    return x;
                }
                // C++26 only (clang's `CPlusPlus26`): before it a fold is
                // an atomic constraint, so two folds are incomparable.
                if self.std >= kiln_lex::Std::Cxx26
                    && let Some(x) = self.normalize_fold_expanded(e, ctx, depth, cx)
                {
                    return x;
                }
            }
            _ => {}
        }
        self.intern_atom(e, ctx, cx)
    }

    /// The atomic constraint `e` with the parameter mapping `ctx` gives
    /// it, restricted to the parameters `e` names ([temp.constr.atomic]/1):
    /// the others' arguments are null, so `sizeof(T) > 1` of `C<T, int>`
    /// and of `C<T, long>` is one atom. Unknown uses keep the whole
    /// mapping. A non-dependent expression argument kept as written
    /// (`1` of `C<1, int>` in a template's requires-clause) is
    /// canonicalized ([`Self::written_mapping_arg`]), so equal arguments
    /// written in two declarations map alike ([temp.constr.atomic]/2).
    fn intern_atom(&mut self, e: ExprId, ctx: Option<MapCtx>, cx: &mut NormCx) -> NormId {
        use kiln_ast::types::ArgView;
        let mut mapping = ctx.map_or(ArgListId::EMPTY, |c| c.args);
        if let Some(MapCtx { concept: cc, args: m, failed }) = ctx {
            let level = self.template_param_depth(cc);
            let used = self.used_template_params(e, level);
            if failed != 0
                && let Some(d) = cx.failure_of(cc, m, used.unwrap_or(u64::MAX) & failed)
            {
                self.mapping_failure(MappingUse::Atom, d, cx);
            }
            let keep = |i: usize| used.is_none_or(|u| i < 64 && u & (1 << i) != 0);
            let args = self.ast.types.args(m).to_vec();
            let written = |a: &TemplateArg| matches!(a.view(), ArgView::Expr { profile: None, .. });
            if args.iter().enumerate().any(|(i, a)| {
                if keep(i) { written(a) } else { a.kind() != kiln_ast::types::ArgKind::Null }
            }) {
                let mut v = Vec::with_capacity(args.len());
                for (i, &a) in args.iter().enumerate() {
                    v.push(match a.view() {
                        _ if !keep(i) => TemplateArg::NULL,
                        ArgView::Expr { expr, profile: None } => {
                            self.written_mapping_arg(cc, i, expr, &args[..i])
                        }
                        _ => a,
                    });
                }
                mapping = self.ast.types.arg_list(&v);
            }
        }
        self.inst.concepts.norm.intern(NormNode::Atomic { expr: e, mapping })
    }

    /// The mapping argument of a non-dependent expression `expr` written
    /// for parameter `i` of concept `c` (`prior` the mapping's earlier
    /// arguments): the converted template argument, so value-equal
    /// spellings map alike ([temp.arg.nontype]/1, [temp.type]/2
    /// template-argument-equivalence). An integral or enumeration
    /// parameter's value is folded to its type (`2 - 1` and `1`); any
    /// other non-pack parameter of a non-dependent type (a pointer, a
    /// class type, a reference: `&x` and `&(x)`, `S{1}` and `S{0 + 1}`)
    /// converts the argument as a template argument in a SFINAE frame.
    /// Otherwise, or when the conversion fails, the expression's profile
    /// (equal for equivalent expressions, [temp.over.link]/5).
    fn written_mapping_arg(
        &mut self,
        c: DeclId,
        i: usize,
        expr: ExprId,
        prior: &[TemplateArg],
    ) -> TemplateArg {
        let param = self.template_params(c).get(i).copied().and_then(|p| {
            let info = self.ast.template_parm(p)?;
            let ty = self.ast.decls.get(p).ty()?;
            (self.kind_of(p) == DeclKind::NonTypeTemplateParm && !info.pack)
                .then(|| (p, self.ast.types.canonical(ty)))
        });
        if let Some((p, pty)) = param {
            let t = &self.ast.types;
            if t.is_integral(pty) || t.as_enum(pty).is_some() {
                if let Some(v) = self.fold_int(expr) {
                    return TemplateArg::value(pty, self.int_const(pty, v));
                }
            } else if let Some(v) = self.converted_mapping_arg(c, p, expr, prior) {
                return v;
            }
        }
        TemplateArg::profile(self.ast.profile_expr(expr))
    }

    /// `expr` converted as the template argument for non-type parameter
    /// `p` of concept `c` ([temp.arg.nontype]/2), quietly: `None` unless
    /// it gives a value.
    fn converted_mapping_arg(
        &mut self,
        c: DeclId,
        p: DeclId,
        expr: ExprId,
        prior: &[TemplateArg],
    ) -> Option<TemplateArg> {
        let depth = self.template_param_depth(c);
        let loc = self.ast.exprs.get(expr).loc();
        let a = TemplateArg::expr(expr, None);
        let r = self.in_sfinae(FrameKind::ConstraintSubstitution, c, None, loc, |s| {
            let res =
                s.check_template_arg(c, depth, p, a, loc, prior).ok().map(|checked| checked.arg);
            s.discard_resolved_nttp_exprs(&[a]);
            res
        });
        match r {
            Some((Some(v), Ok(()))) if matches!(v.view(), ArgView::Value { .. }) => Some(v),
            _ => None,
        }
    }

    /// [temp.constr.normal]/1.4: the normal form of concept-id `e` is the
    /// normal form of its concept's constraint with the arguments as the
    /// parameter mapping.
    fn normalize_concept_id(
        &mut self,
        e: ExprId,
        ctx: Option<MapCtx>,
        depth: u32,
        cx: &mut NormCx,
    ) -> Option<NormId> {
        let n = *self.ast.exprs.get(e);
        let c = self.ast.first(DeclId::from_raw(n.a())?);
        let l = ArgListId::from_raw(n.b())?;
        let ttp = self.kind_of(c) == DeclKind::TemplateTemplateParm;
        // The errors of the parameters that got no argument, by index.
        let mut fails: Vec<ArgFailure> = Vec::new();
        let (c, args) = match ctx {
            // [temp.constr.normal]/1.4.1: `C<A...>` naming a concept
            // template parameter is a concept-dependent constraint.
            None if ttp => return None,
            None => (c, l),
            Some(m) => {
                let mapped = self.substitute_args((e, m.args), cx, |s, cx| {
                    let mut r = MappedArgs::default();
                    r.to = s.mapped_concept_id(e, c, l, m, &mut r.fails, cx);
                    r
                });
                let Some(mapped) = mapped else {
                    return Some(self.intern_atom(e, Some(MapCtx { failed: 0, ..m }), cx));
                };
                fails = mapped.fails;
                mapped.to?
            }
        };
        let ce = self.ast.template_info(c).and_then(|i| i.constraint);
        let (args, default) = if self.ast.types.args(args).len() < self.template_params(c).len() {
            let given = self.ast.types.canonical_args(args);
            let mapped = self.substitute_args((ce?, given), cx, |s, _| {
                let (args, default) = s.concept_default_args_or_failure(c, args, n.loc());
                MappedArgs { to: Some((c, args)), default, ..MappedArgs::default() }
            });
            let Some(mapped) = mapped else {
                // The concept's constraint with the arguments given.
                let m = MapCtx { concept: c, args: given, failed: 0 };
                return Some(self.intern_atom(ce?, Some(m), cx));
            };
            (mapped.to?.1, mapped.default)
        } else {
            (args, None)
        };
        if let Some(d) = default
            && !cx.path.is_empty()
        {
            if cx.folds > 0 {
                return None;
            }
            let given = self.ast.types.args(args).len();
            for slot in given..self.template_params(c).len().min(64) {
                let slot = u32::try_from(slot).unwrap_or(0);
                fails.push((slot, d.clone(), d.loc(), cx.path.len() - 1));
            }
        }
        let args = self.concept_mapping_args(c, args);
        let canonical = self.ast.types.canonical_args(args);
        let mut failed = 0u64;
        for (slot, diag, at, from) in fails {
            failed |= 1 << slot;
            let f = MappingFailure { concept: c, args: canonical, slot, diag, at, from };
            cx.failures.push(f.clone());
            self.mapping_failure(MappingUse::Mapping, f, cx);
        }
        // A concept-id this expansion is already in.
        let own = self.inst.concepts.checking.get(cx.checks..).unwrap_or(&[]);
        if cx.failed || own.contains(&(c, canonical)) {
            return None;
        }
        let ce = ce?;
        self.inst.concepts.checking.push((c, canonical));
        cx.path.push((c, self.concept_args_loc(e, n.loc(), cx), l));
        let m = MapCtx { concept: c, args: canonical, failed };
        let r = self.normalize(ce, Some(m), depth + 1, cx);
        cx.path.pop();
        self.inst.concepts.checking.pop();
        Some(r)
    }

    /// The concept and the arguments of concept-id `e` = `c<l>` under the
    /// mapping `m`; the parameters without an argument go to `fails`. `None`:
    /// the concept-id stays one atom.
    fn mapped_concept_id(
        &mut self,
        e: ExprId,
        c: DeclId,
        l: ArgListId,
        m: MapCtx,
        fails: &mut Vec<(u32, Diag, Loc, usize)>,
        cx: &mut NormCx,
    ) -> Option<(DeclId, ArgListId)> {
        let n = *self.ast.exprs.get(e);
        let ttp = self.kind_of(c) == DeclKind::TemplateTemplateParm;
        // /1.4.2: the concept argument the mapping gives a
        // concept template parameter is substituted; one that is
        // itself a concept template parameter leaves the
        // constraint concept-dependent.
        let c = if ttp {
            let t = self.template_name_for(c);
            let t = self.in_mapping(m, n.loc(), |s| s.template_name(t, n.loc()).ok()).ok()?;
            let c2 = self.ast.types.template_decl(t)?;
            if self.kind_of(c2) != DeclKind::Concept {
                return None;
            }
            self.ast.first(c2)
        } else {
            c
        };
        // Written after the concept's name (spec/sema-templates.md §5.8).
        let scope = crate::templ::written::WrittenScope::after(n.loc());
        let whole = if m.failed == 0 {
            self.in_mapping(m, n.loc(), |s| {
                s.with_written_scope(scope, |s| s.args(l, n.loc())).ok()
            })
        } else {
            Err(None)
        };
        match whole {
            Ok(args) => Some((c, args)),
            // An element of a fold: the atom is not satisfied.
            Err(_) if cx.folds > 0 => None,
            Err(d) => match self.mapping_by_argument(c, l, m, n.loc(), fails, cx) {
                Some(args) => Some((c, args)),
                None => {
                    let at = self.concept_args_loc(e, n.loc(), cx);
                    let diag = d
                        .unwrap_or_else(|| self.diag(DiagId::sema_mapping_substitution_failed, at));
                    let from = cx.path.len().saturating_sub(1);
                    let f = MappingFailure { concept: c, args: l, slot: 0, diag, at, from };
                    self.mapping_failure(MappingUse::Atom, f, cx);
                    None
                }
            },
        }
    }

    /// The type-constraint of each template parameter of `key`, with the
    /// parameter's name.
    fn parameter_constraints(&self, key: DeclId) -> Vec<(ExprId, Loc)> {
        let params = match self.ast.partial_spec_info(key) {
            Some((_, info)) => self.ast.templates.param_list(info.params).params,
            None => match self.ast.template_info(key) {
                Some(i) => self.ast.templates.param_list(i.params).params,
                None => return Vec::new(),
            },
        };
        self.ast
            .lists
            .iter::<DeclId>(params)
            .filter_map(|p| {
                let c = self.ast.template_parm(p).and_then(|i| i.constraint)?;
                Some((c, self.ast.decls.get(p).loc()))
            })
            .collect()
    }

    /// Where the arguments of concept-id `e` (its name at `name`) are: the
    /// first one, or the parameter `e` is the type-constraint of.
    fn concept_args_loc(&self, e: ExprId, name: Loc, cx: &NormCx) -> Loc {
        match cx.introduced.iter().find(|&&(c, _)| c == e) {
            Some(&(_, at)) => at,
            None => self.first_concept_arg_loc(name),
        }
    }

    /// Where the first argument of the concept-id whose name is at `name`
    /// starts; the name for a type-constraint without a list.
    fn first_concept_arg_loc(&self, name: Loc) -> Loc {
        let sm = self.diags.sm();
        let Some((file, off)) = sm.offset_of(name) else { return name };
        let text = sm.text(file).as_bytes();
        let skip = |mut i: usize, f: fn(u8) -> bool| {
            while text.get(i).is_some_and(|&b| f(b)) {
                i += 1;
            }
            i
        };
        let i = skip(off as usize, |b| b.is_ascii_alphanumeric() || b == b'_');
        let i = skip(i, |b| b.is_ascii_whitespace());
        if text.get(i) != Some(&b'<') {
            return name;
        }
        let i = skip(i + 1, |b| b.is_ascii_whitespace());
        u32::try_from(i).ok().and_then(|o| sm.loc_in_range_of(name, o)).unwrap_or(name)
    }

    /// The concept-id of `cx`'s path whose arguments make an argument naming
    /// parameters `named` of the innermost concept fail: outwards as long as
    /// what those parameters stand for names parameters of the next one.
    fn failing_concept_id(&self, named: u64, cx: &NormCx) -> usize {
        let mut named = named;
        let mut i = cx.path.len().saturating_sub(1);
        while i > 0 {
            let level = self.template_param_depth(cx.path[i - 1].0);
            let outer = self
                .ast
                .types
                .args(cx.path[i].2)
                .iter()
                .enumerate()
                .filter(|&(k, _)| k >= 64 || named & (1 << k) != 0)
                .map(|(_, &a)| self.used_template_params_in_arg(a, level).unwrap_or(0))
                .fold(0, |a, b| a | b);
            if outer == 0 {
                break;
            }
            named = outer;
            i -= 1;
        }
        i
    }

    /// Runs `f` with a substituter for the mapping `m`, in a trap of its
    /// own: the first error when it fails.
    fn in_mapping<R>(
        &mut self,
        m: MapCtx,
        loc: Loc,
        f: impl FnOnce(&mut Substituter<'_, '_, '_>) -> Option<R>,
    ) -> Result<R, Option<Diag>> {
        let d = self.template_param_depth(m.concept);
        let prior: Vec<TemplateArg> = self.ast.types.args(m.args).to_vec();
        let levels = self.prior_levels(m.concept, d, &prior);
        let r = self.in_sfinae(FrameKind::ConstraintSubstitution, m.concept, None, loc, |s| {
            f(&mut Substituter::new(s, &levels))
        });
        match r {
            Some((Some(x), Ok(()))) => Ok(x),
            Some((_, st)) => Err(st.err().flatten()),
            None => Err(None),
        }
    }

    /// The arguments `l` of a concept-id of `c` substituted one parameter
    /// at a time after they failed as a whole: a parameter whose argument
    /// fails, or names a failed parameter of `m`, gets a null argument and
    /// its error goes to `fails`. `None` when the parameters' arguments
    /// cannot be told apart.
    fn mapping_by_argument(
        &mut self,
        c: DeclId,
        l: ArgListId,
        m: MapCtx,
        loc: Loc,
        fails: &mut Vec<(u32, Diag, Loc, usize)>,
        cx: &NormCx,
    ) -> Option<ArgListId> {
        let params = self.template_params(c).clone();
        let written: Vec<TemplateArg> = self.ast.types.args(l).to_vec();
        let pack =
            params.last().is_some_and(|&p| self.ast.template_parm(p).is_some_and(|i| i.pack));
        let fixed = params.len() - usize::from(pack);
        if params.len() > 64 || written.iter().take(fixed).any(|&a| self.is_pack_expansion_arg(a)) {
            return None;
        }
        let level = self.template_param_depth(m.concept);
        // The first argument's place; the others' are not recorded.
        let at = self.first_concept_arg_loc(loc);
        let mut out = Vec::with_capacity(params.len());
        let mut wi = 0;
        for i in 0..params.len() {
            let group = if i < fixed {
                written.get(wi..=wi).unwrap_or(&[]).to_vec()
            } else {
                written.get(wi..).unwrap_or(&[]).to_vec()
            };
            if group.is_empty() {
                break;
            }
            wi += group.len();
            let named = group
                .iter()
                .map(|&a| self.used_template_params_in_arg(a, level).unwrap_or(u64::MAX))
                .fold(0, |a, b| a | b);
            let slot = u32::try_from(i).unwrap_or(0);
            if let Some(f) = cx.failure_of(m.concept, m.args, named & m.failed) {
                fails.push((slot, f.diag, f.at, f.from));
                out.push(TemplateArg::NULL);
                continue;
            }
            let list = self.ast.types.arg_list(&group);
            let scope = crate::templ::written::WrittenScope::after(loc);
            match self
                .in_mapping(m, loc, |s| s.with_written_scope(scope, |s| s.args(list, loc)).ok())
            {
                Ok(v) if i < fixed => out.extend(self.ast.types.args(v).iter().copied()),
                Ok(v) => out.push(TemplateArg::pack(v)),
                Err(d) => {
                    let d = d
                        .unwrap_or_else(|| self.diag(DiagId::sema_mapping_substitution_failed, at));
                    fails.push((slot, d, at, self.failing_concept_id(named, cx)));
                    out.push(TemplateArg::NULL);
                }
            }
        }
        Some(self.ast.types.arg_list(&out))
    }

    /// [temp.constr.normal]/1.5.3: a fold `(E op ...)` (or `(E op ... op
    /// I)`) with `op` `&&` or `||` whose pattern expands only concept
    /// template parameter packs of the concept `ctx` names, all given
    /// `N > 0` concept arguments by its parameter mapping, normalizes as
    /// `E0 op ... op EN-1`, each `Ei` normalized with the packs' `i`th
    /// arguments in the mapping (/1.5.3.1). Anything else (`None`) stays
    /// one atom: a fold over other packs, or over concept packs the
    /// mapping does not fix (/1.5.3.2's fold expanded constraint, which
    /// is concept-dependent and so never subsumes, §8.5).
    fn normalize_concept_fold(
        &mut self,
        e: ExprId,
        ctx: Option<MapCtx>,
        depth: u32,
        cx: &mut NormCx,
    ) -> Option<NormId> {
        use kiln_ast::expr::ExprDeps;
        let MapCtx { concept: cc, args: m, failed } = ctx?;
        let n = *self.ast.exprs.get(e);
        let op = BinaryOp::from_u8(n.aux())?;
        if !matches!(op, BinaryOp::LAnd | BinaryOp::LOr) {
            return None;
        }
        let (lhs, rhs) = (ExprId::from_raw(n.a()), ExprId::from_raw(n.b()));
        let right =
            lhs.is_some_and(|x| self.ast.exprs.get(x).deps().contains(ExprDeps::UNEXPANDED_PACK));
        let (pattern, init) = if right { (lhs?, rhs) } else { (rhs?, lhs) };
        let level = self.template_param_depth(cc);
        let mut slots = Vec::new();
        for p in self.unexpanded_packs(PackOperand::Expr(pattern)) {
            let info = self.ast.template_parm(p)?;
            if self.ttp_kind(p) != TtpKind::Concept || info.depth != level {
                return None;
            }
            slots.push(usize::from(info.index));
        }
        let margs: Vec<TemplateArg> = self.ast.types.args(m).to_vec();
        let mut elems: Vec<Vec<TemplateArg>> = Vec::with_capacity(slots.len());
        for &i in &slots {
            let ArgView::Pack(l) = margs.get(i)?.view() else { return None };
            let v = self.ast.types.args(l).to_vec();
            let known = v.iter().all(|a| {
                matches!(a.view(), ArgView::Template(t)
                    if self.ast.types.template_decl(t)
                        .is_some_and(|d| self.kind_of(d) == DeclKind::Concept))
            });
            if !known || elems.first().is_some_and(|f| f.len() != v.len()) {
                return None;
            }
            elems.push(v);
        }
        let len = elems.first().map_or(0, Vec::len);
        if len == 0 {
            return None;
        }
        let mut acc: Option<NormId> = None;
        for i in 0..len {
            let mut mi = margs.clone();
            for (&s, e) in slots.iter().zip(&elems) {
                mi[s] = e[i];
            }
            let mi = self.ast.types.arg_list(&mi);
            let x = self.normalize(
                pattern,
                Some(MapCtx { concept: cc, args: mi, failed }),
                depth + 1,
                cx,
            );
            acc = Some(acc.map_or(x, |a| self.norm_join(op, a, x)));
        }
        let mut acc = acc?;
        if let Some(init) = init {
            let y = self.normalize(init, ctx, depth + 1, cx);
            acc = if right { self.norm_join(op, acc, y) } else { self.norm_join(op, y, acc) };
        }
        Some(acc)
    }

    /// [temp.constr.normal]/1.5.2, [temp.constr.fold]/1 (P2963R3): a fold
    /// `(E op ...)` or `(... op E)` with `op` `&&` or `||` normalizes to
    /// a fold expanded constraint whose constraint is `E`'s normal form;
    /// `(E op ... op I)` to `(E op ...) op I` and `(I op ... op E)` to
    /// `I op (... op E)`. The packs `E` expands are identified by their
    /// parameters' (depth, index): the constrained template's own packs,
    /// whatever pattern names them (`(C<Ts> && ...)`, `(C<Ts, int> &&
    /// ...)`, `(C<Box<Ts>> && ...)`).
    ///
    /// Inside a concept, /1.4 substitutes the concept-id's arguments into
    /// the mapping, so the fold expands what its mapping gives the
    /// concept's pack parameters ([`Self::fold_over_mapping`]): an
    /// element `X...` stands for each element of `X`'s packs (`AllA<Ts...>`
    /// and `AllA<Box<Ts>...>` are fold expanded constraints over `Ts`, with
    /// `X` in the parameter's place), so the constraint and its atoms are
    /// those the same fold written in the constrained template has.
    /// `None` (the fold stays one atom) for a fold over a concept
    /// template parameter pack (concept-dependent, handled by
    /// [`Self::normalize_concept_fold`] or kept whole), over a pack of an
    /// enclosing level, an empty mapping, and an element whose pattern
    /// names packs the walk cannot identify.
    fn normalize_fold_expanded(
        &mut self,
        e: ExprId,
        ctx: Option<MapCtx>,
        depth: u32,
        cx: &mut NormCx,
    ) -> Option<NormId> {
        use kiln_ast::expr::ExprDeps;
        let n = *self.ast.exprs.get(e);
        let op = BinaryOp::from_u8(n.aux())?;
        if !matches!(op, BinaryOp::LAnd | BinaryOp::LOr) {
            return None;
        }
        let (lhs, rhs) = (ExprId::from_raw(n.a()), ExprId::from_raw(n.b()));
        let right =
            lhs.is_some_and(|x| self.ast.exprs.get(x).deps().contains(ExprDeps::UNEXPANDED_PACK));
        let (pattern, init) = if right { (lhs?, rhs) } else { (rhs?, lhs) };
        let packs = self.unexpanded_packs(PackOperand::Expr(pattern));
        if packs.is_empty() {
            return None;
        }
        let mut acc = match ctx {
            None => {
                let mut ids = Vec::with_capacity(packs.len());
                for p in packs {
                    if self.ttp_kind(p) == TtpKind::Concept {
                        return None;
                    }
                    let info = self.ast.template_parm(p)?;
                    ids.push(u32::from(info.depth) << 16 | u32::from(info.index));
                }
                let inner = self.normalize(pattern, None, depth + 1, cx);
                self.fold_node(op, inner, ids)
            }
            Some(mc @ MapCtx { concept: cc, .. }) => {
                let level = self.template_param_depth(cc);
                let mut slots: Vec<usize> = Vec::with_capacity(packs.len());
                for p in packs {
                    let info = *self.ast.template_parm(p)?;
                    if self.ttp_kind(p) == TtpKind::Concept || info.depth != level {
                        return None;
                    }
                    if !slots.contains(&usize::from(info.index)) {
                        slots.push(usize::from(info.index));
                    }
                }
                cx.folds += 1;
                let r = self.fold_over_mapping(op, pattern, mc, &slots, depth, cx);
                cx.folds -= 1;
                r?
            }
        };
        if let Some(init) = init {
            let y = self.normalize(init, ctx, depth + 1, cx);
            acc = if right { self.norm_join(op, acc, y) } else { self.norm_join(op, y, acc) };
        }
        Some(acc)
    }

    /// The fold `(E op ...)` of concept `cc` over its pack parameters at
    /// `slots`, whose arguments in mapping `m` are known
    /// ([temp.constr.normal]/1.4: the mapping's arguments are substituted
    /// into the constraint). With one pack parameter, each element of its
    /// argument contributes in order, joined by `op`: an element `X...`
    /// the fold expanded constraint over `X`'s packs with `X` in the
    /// parameter's place, any other element `E`'s normal form with that
    /// element (`AllA<int, Ts...>` is `A<int> && (A<Ts> && ...)`, as the
    /// expansion of `A<Us>...` with `Us` = `int, Ts...` is
    /// `A<int>, A<Ts>...`). Several pack parameters need one element
    /// `X...` each, and the fold expands the packs of all of them.
    fn fold_over_mapping(
        &mut self,
        op: BinaryOp,
        pattern: ExprId,
        MapCtx { concept: cc, args: m, failed }: MapCtx,
        slots: &[usize],
        depth: u32,
        cx: &mut NormCx,
    ) -> Option<NormId> {
        let margs: Vec<TemplateArg> = self.ast.types.args(m).to_vec();
        let mut elems: Vec<Vec<TemplateArg>> = Vec::with_capacity(slots.len());
        for &i in slots {
            let ArgView::Pack(l) = margs.get(i)?.view() else { return None };
            elems.push(self.ast.types.args(l).to_vec());
        }
        let mapped = |s: &mut Self, xs: &[(usize, TemplateArg)]| {
            let mut mi = margs.clone();
            for &(i, x) in xs {
                mi[i] = x;
            }
            let mi = s.ast.types.arg_list(&mi);
            s.ast.types.canonical_args(mi)
        };
        if let [one] = slots {
            let es = elems.pop()?;
            if es.is_empty() {
                return None;
            }
            let mut acc: Option<NormId> = None;
            for x in es {
                let node = if self.is_pack_expansion_arg(x) {
                    let (arg, ids) = self.fold_pack_element(x)?;
                    let mi = mapped(self, &[(*one, arg)]);
                    let inner = self.normalize(
                        pattern,
                        Some(MapCtx { concept: cc, args: mi, failed }),
                        depth + 1,
                        cx,
                    );
                    self.fold_node(op, inner, ids)
                } else {
                    let mi = mapped(self, &[(*one, x)]);
                    self.normalize(
                        pattern,
                        Some(MapCtx { concept: cc, args: mi, failed }),
                        depth + 1,
                        cx,
                    )
                };
                acc = Some(acc.map_or(node, |a| self.norm_join(op, a, node)));
            }
            return acc;
        }
        let mut ids = Vec::new();
        let mut xs = Vec::with_capacity(slots.len());
        for (&i, es) in slots.iter().zip(&elems) {
            let &[x] = es.as_slice() else { return None };
            let (arg, mut more) = self.fold_pack_element(x)?;
            ids.append(&mut more);
            xs.push((i, arg));
        }
        let mi = mapped(self, &xs);
        let inner =
            self.normalize(pattern, Some(MapCtx { concept: cc, args: mi, failed }), depth + 1, cx);
        Some(self.fold_node(op, inner, ids))
    }

    /// The fold expanded constraint `(inner op ...)` over the packs `ids`.
    fn fold_node(&mut self, op: BinaryOp, inner: NormId, ids: Vec<u32>) -> NormId {
        let set = self.inst.concepts.norm.intern_packs(ids);
        let node = NormNode::Fold { and: op == BinaryOp::LAnd, pattern: inner, packs: set };
        self.inst.concepts.norm.intern(node)
    }

    /// An element `X...` of a pack argument in a concept's parameter
    /// mapping (a type or a non-type pack expansion): its pattern `X`, the
    /// argument standing for each of its elements, and the identities
    /// (`depth << 16 | index`) of the template parameter packs `X` names
    /// outside a nested expansion. `None` when they cannot all be
    /// identified.
    fn fold_pack_element(&mut self, x: TemplateArg) -> Option<(TemplateArg, Vec<u32>)> {
        let mut ids = Vec::new();
        match x.view() {
            ArgView::Type(q) => {
                let p = crate::templ::pack::type_pattern(self, q)?;
                self.canon_type_packs(p, &mut ids, 0)?;
                (!ids.is_empty()).then(|| (TemplateArg::ty(p), ids))
            }
            ArgView::Expr { expr, .. } => {
                let p = crate::templ::pack::expr_pattern(self, expr)?;
                self.expr_pack_ids(p, &mut ids)?;
                (!ids.is_empty()).then(|| (self.ast.builder().template_arg_expr(p), ids))
            }
            _ => None,
        }
    }

    /// The template parameter packs expression `e` names outside an
    /// expansion, as `depth << 16 | index` ids; `None` for a pack that
    /// is not a template parameter (a function parameter pack).
    fn expr_pack_ids(&self, e: ExprId, out: &mut Vec<u32>) -> Option<()> {
        for p in self.unexpanded_packs(PackOperand::Expr(e)) {
            let info = self.ast.template_parm(p)?;
            let id = u32::from(info.depth) << 16 | u32::from(info.index);
            if !out.contains(&id) {
                out.push(id);
            }
        }
        Some(())
    }

    /// [`Self::expr_pack_ids`] for a canonical type (a mapping's argument,
    /// whose type parameters are `CanonTemplateTypeParm`s): the packs a
    /// nested `PackExpansion` or pack index expands are not its own.
    /// `None` for a type kind holding a pack the walk does not look into.
    fn canon_type_packs(&self, q: kiln_ast::QualType, out: &mut Vec<u32>, lvl: u32) -> Option<()> {
        use kiln_ast::types::{ConstArray, ExprOperand, TypeView};
        if !self.has_unexpanded_pack(q) {
            return Some(());
        }
        let t = &self.ast.types;
        if lvl > 256 {
            return None;
        }
        let lvl = lvl + 1;
        let expr_op = |o: ExprOperand| match o {
            ExprOperand::Expr(e) => Some(e),
            ExprOperand::Profile(p) => t.profile_expr(p),
        };
        match t.canonical_view(q) {
            TypeView::CanonTemplateTypeParm { depth, index, pack: true } => {
                let id = depth << 16 | index;
                if !out.contains(&id) {
                    out.push(id);
                }
            }
            TypeView::TemplateTypeParm(d) => {
                let info = self.ast.template_parm(d)?;
                let id = u32::from(info.depth) << 16 | u32::from(info.index);
                if info.pack && !out.contains(&id) {
                    out.push(id);
                }
            }
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Vector { elem: x, .. }
            | TypeView::ConstantArray(ConstArray { elem: x, .. }) => {
                self.canon_type_packs(x, out, lvl)?;
            }
            TypeView::DependentBitInt { width, .. } => self.expr_pack_ids(expr_op(width)?, out)?,
            TypeView::TypeOf { operand, .. } => match operand {
                kiln_ast::types::TypeOfOperand::Expr(e) => self.expr_pack_ids(e, out)?,
                kiln_ast::types::TypeOfOperand::Type(x) => self.canon_type_packs(x, out, lvl)?,
                kiln_ast::types::TypeOfOperand::Profile(p) => {
                    self.expr_pack_ids(t.profile_expr(p)?, out)?;
                }
            },
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                self.canon_type_packs(elem, out, lvl)?;
                self.expr_pack_ids(expr_op(size)?, out)?;
            }
            TypeView::MemberPointer { pointee, class } => {
                self.canon_type_packs(kiln_ast::QualType::unqual(class), out, lvl)?;
                self.canon_type_packs(pointee, out, lvl)?;
            }
            TypeView::Function(p) => {
                self.canon_type_packs(p.ret(), out, lvl)?;
                for &x in t.params(&p) {
                    self.canon_type_packs(x, out, lvl)?;
                }
            }
            TypeView::TemplateSpecialization { args, .. } => {
                for &a in t.args(args) {
                    match a.view() {
                        ArgView::Type(x) => self.canon_type_packs(x, out, lvl)?,
                        ArgView::Expr { expr, .. } => self.expr_pack_ids(expr, out)?,
                        ArgView::Template(n) => {
                            use kiln_ast::types::TemplateName;
                            if let TemplateName::TemplateTemplateParm {
                                depth,
                                index,
                                pack: true,
                                ..
                            }
                            | TemplateName::CanonTemplateTemplateParm {
                                depth,
                                index,
                                pack: true,
                                ..
                            } = t.template_name_view(n)
                            {
                                let id = depth << 16 | index;
                                if !out.contains(&id) {
                                    out.push(id);
                                }
                            }
                        }
                        // A nested expansion expands its own packs.
                        _ => {}
                    }
                }
            }
            TypeView::Decltype { expr, .. } => self.expr_pack_ids(expr, out)?,
            TypeView::PackExpansion { .. } => {}
            _ => return None,
        }
        Some(())
    }

    /// `a op b` for `op` `&&` (a conjunction) or `||`.
    fn norm_join(&mut self, op: BinaryOp, a: NormId, b: NormId) -> NormId {
        let node = if op == BinaryOp::LAnd { NormNode::And(a, b) } else { NormNode::Or(a, b) };
        self.inst.concepts.norm.intern(node)
    }

    /// Whether atom `n` is a concept-dependent constraint
    /// ([temp.constr.normal]/1.4.1): a concept-id naming a concept
    /// template parameter, or a fold over a concept template parameter
    /// pack the normalization left unexpanded (/1.5.3.2).
    pub(crate) fn is_concept_dependent(&self, n: NormId) -> bool {
        let NormNode::Atomic { expr, .. } = self.inst.concepts.norm.get(n) else { return false };
        let x = self.ast.exprs.get(expr);
        match x.kind() {
            ExprKind::ConceptSpecializationExpr => DeclId::from_raw(x.a())
                .is_some_and(|d| self.kind_of(d) == DeclKind::TemplateTemplateParm),
            ExprKind::CXXFoldExpr => {
                [x.a(), x.b()].into_iter().filter_map(ExprId::from_raw).any(|k| {
                    self.unexpanded_packs(PackOperand::Expr(k))
                        .iter()
                        .any(|&p| self.ttp_kind(p) == TtpKind::Concept)
                })
            }
            _ => false,
        }
    }

    /// The arguments `args` of a concept-id of `c` completed with the
    /// concept's default template arguments ([temp.arg.general]/9): the
    /// parameter mapping is formed from the converted arguments, so
    /// `K<F, char*>` and `K<F, char*, int>` name the same atomic
    /// constraints when `int` is the third parameter's default
    /// ([temp.constr.normal]/1.4, [temp.constr.atomic]/2). The defaults
    /// are substituted in a SFINAE context; on failure the written
    /// arguments are kept (the concept-id is then an atom of its own).
    pub(crate) fn concept_default_args(
        &mut self,
        c: DeclId,
        args: ArgListId,
        loc: Loc,
    ) -> ArgListId {
        self.concept_default_args_or_failure(c, args, loc).0
    }

    /// [`Self::concept_default_args`], and the error of the default that
    /// did not substitute.
    fn concept_default_args_or_failure(
        &mut self,
        c: DeclId,
        args: ArgListId,
        loc: Loc,
    ) -> (ArgListId, Option<Diag>) {
        let params = self.template_params(c);
        let written: Vec<TemplateArg> = self.ast.types.args(args).to_vec();
        if written.len() >= params.len() || written.iter().any(|&a| self.is_pack_expansion_arg(a)) {
            return (args, None);
        }
        let depth = self.template_param_depth(c);
        let r = self.in_sfinae(FrameKind::ConstraintSubstitution, c, None, loc, |s| {
            let mut out = written.clone();
            for &p in &params[written.len()..] {
                if s.ast.template_parm(p).is_some_and(|x| x.pack) {
                    break;
                }
                let def = s.template_default(p)?;
                out.push(s.default_template_arg(c, depth, p, def, loc, &out).ok()?);
            }
            Some(out)
        });
        match r {
            Some((Some(out), Ok(()))) => (self.ast.types.arg_list(&out), None),
            Some((_, Err(d))) => (args, d),
            _ => (args, None),
        }
    }

    /// The written arguments `args` of a concept-id of `c`, shaped as its
    /// parameter mapping: the arguments for a trailing parameter pack are
    /// grouped into one pack argument ([temp.arg.general]/4), so the
    /// concept's own constraint substitutes `A...` element-wise and the
    /// mapping is the same whichever route named the concept.
    pub(crate) fn concept_mapping_args(&mut self, c: DeclId, args: ArgListId) -> ArgListId {
        let params = self.template_params(c);
        let Some((&last, fixed)) = params.split_last() else { return args };
        if !self.ast.template_parm(last).is_some_and(|x| x.pack) {
            return args;
        }
        let written: Vec<TemplateArg> = self.ast.types.args(args).to_vec();
        if written.len() < fixed.len()
            || written[..fixed.len()].iter().any(|&a| self.is_pack_expansion_arg(a))
            || (written.len() == params.len()
                && matches!(written[fixed.len()].view(), ArgView::Pack(_)))
        {
            return args;
        }
        let tail = self.ast.types.arg_list(&written[fixed.len()..]);
        let mut out = written[..fixed.len()].to_vec();
        out.push(TemplateArg::pack(tail));
        self.ast.types.arg_list(&out)
    }
}
