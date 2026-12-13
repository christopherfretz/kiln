//! Special member functions (WP-067a; [special], [class.ctor],
//! [class.dtor], [class.copy.ctor], [class.copy.assign],
//! [class.conv.fct], [dcl.fct.def.default], [dcl.fct.def.delete];
//! spec/sema-class.md §4).
//!
//! - `declare`: constructor, destructor and conversion-function
//!   declarators (the §4.7 checks), `explicit`, member `operator=`.
//! - `implicit`: which special members a class has, their implicit
//!   declarations (eager at `}` as clang does, else lazily when sema
//!   needs them), triviality, `constexpr` and the literal-type bits.
//! - `deletion`: `should_delete` ([class.default.ctor]/2,
//!   [class.copy.ctor]/10, [class.copy.assign]/7, [class.dtor]/7) and
//!   its notes, `= default` checks.
//! - `eligible`: eligible special members ([special]/6) and the
//!   trivially copyable and trivial class predicates ([class.prop]/1-2).
//! - `excspec`: the implicit exception specifications of special
//!   members ([except.spec]/7-8), resolved when the member is used.
//! - `uses`: uses of deleted functions ([dcl.fct.def.delete]/2) and the
//!   default-initialization checks of variables of class type.

mod declare;
mod define;
mod deletion;
mod eligible;
mod excspec;
mod implicit;
mod prospective;
mod uses;

use kiln_ast::decl::{DeclFlags, DeclKind, Defaulted, DefinitionBits, FnSpec, ParamData};
use kiln_ast::names::DeclNameView;
use kiln_ast::types::TypeView;
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};

use crate::Sema;

pub(crate) use define::{
    CtorCall, DeletedAs, DiagSites, ImplicitInit, InitEntity, SynthContext, SynthKind,
};
pub(crate) use deletion::Selected;
pub(crate) use excspec::ImplicitThrows;
pub(crate) use uses::PendingDeleted;

/// The six special member functions ([special]/1), in clang's
/// `CXXSpecialMemberKind` order, which is also the `%select` index of the
/// diagnostics naming them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpecialKind {
    /// [class.default.ctor].
    DefaultCtor = 0,
    /// [class.copy.ctor].
    CopyCtor = 1,
    /// [class.copy.ctor].
    MoveCtor = 2,
    /// [class.copy.assign].
    CopyAssign = 3,
    /// [class.copy.assign].
    MoveAssign = 4,
    /// [class.dtor].
    Dtor = 5,
}

impl SpecialKind {
    /// Every kind, in order.
    pub const ALL: [SpecialKind; 6] = [
        SpecialKind::DefaultCtor,
        SpecialKind::CopyCtor,
        SpecialKind::MoveCtor,
        SpecialKind::CopyAssign,
        SpecialKind::MoveAssign,
        SpecialKind::Dtor,
    ];

    /// The `%select` index.
    pub const fn index(self) -> u8 {
        self as u8
    }

    /// The `select` argument of a diagnostic.
    pub(crate) fn sel(self) -> String {
        self.index().to_string()
    }

    /// The [`super::implicit`] bit of the kind.
    pub const fn bit(self) -> u8 {
        1 << self.index()
    }

    /// A constructor.
    pub const fn is_ctor(self) -> bool {
        matches!(self, SpecialKind::DefaultCtor | SpecialKind::CopyCtor | SpecialKind::MoveCtor)
    }

    /// An assignment operator.
    pub const fn is_assign(self) -> bool {
        matches!(self, SpecialKind::CopyAssign | SpecialKind::MoveAssign)
    }

    /// A move operation.
    pub const fn is_move(self) -> bool {
        matches!(self, SpecialKind::MoveCtor | SpecialKind::MoveAssign)
    }

    /// The kind's name in diagnostics (`default constructor`, ...).
    pub const fn spelling(self) -> &'static str {
        match self {
            SpecialKind::DefaultCtor => "default constructor",
            SpecialKind::CopyCtor => "copy constructor",
            SpecialKind::MoveCtor => "move constructor",
            SpecialKind::CopyAssign => "copy assignment operator",
            SpecialKind::MoveAssign => "move assignment operator",
            SpecialKind::Dtor => "destructor",
        }
    }

    /// The `TRIVIAL_*` definition bit.
    pub const fn trivial_bit(self) -> DefinitionBits {
        match self {
            SpecialKind::DefaultCtor => DefinitionBits::TRIVIAL_DEFAULT_CTOR,
            SpecialKind::CopyCtor => DefinitionBits::TRIVIAL_COPY_CTOR,
            SpecialKind::MoveCtor => DefinitionBits::TRIVIAL_MOVE_CTOR,
            SpecialKind::CopyAssign => DefinitionBits::TRIVIAL_COPY_ASSIGN,
            SpecialKind::MoveAssign => DefinitionBits::TRIVIAL_MOVE_ASSIGN,
            SpecialKind::Dtor => DefinitionBits::TRIVIAL_DTOR,
        }
    }

    /// The `NONTRIVIAL_*` definition bit (clang `hasNonTrivial*`; none for
    /// the destructor, which is non-trivial exactly when not
    /// `TRIVIAL_DTOR`: a class has one destructor).
    pub const fn nontrivial_bit(self) -> Option<DefinitionBits> {
        match self {
            SpecialKind::DefaultCtor => Some(DefinitionBits::NONTRIVIAL_DEFAULT_CTOR),
            SpecialKind::CopyCtor => Some(DefinitionBits::NONTRIVIAL_COPY_CTOR),
            SpecialKind::MoveCtor => Some(DefinitionBits::NONTRIVIAL_MOVE_CTOR),
            SpecialKind::CopyAssign => Some(DefinitionBits::NONTRIVIAL_COPY_ASSIGN),
            SpecialKind::MoveAssign => Some(DefinitionBits::NONTRIVIAL_MOVE_ASSIGN),
            SpecialKind::Dtor => None,
        }
    }

    /// The `USER_DECLARED_*` definition bit (`USER_DECLARED_CTOR` for the
    /// default constructor: any user-declared constructor suppresses it,
    /// [class.default.ctor]/1).
    pub const fn user_declared_bit(self) -> DefinitionBits {
        match self {
            SpecialKind::DefaultCtor => DefinitionBits::USER_DECLARED_CTOR,
            SpecialKind::CopyCtor => DefinitionBits::USER_DECLARED_COPY_CTOR,
            SpecialKind::MoveCtor => DefinitionBits::USER_DECLARED_MOVE_CTOR,
            SpecialKind::CopyAssign => DefinitionBits::USER_DECLARED_COPY_ASSIGN,
            SpecialKind::MoveAssign => DefinitionBits::USER_DECLARED_MOVE_ASSIGN,
            SpecialKind::Dtor => DefinitionBits::USER_DECLARED_DTOR,
        }
    }

    /// The `NEEDS_OVL_*` definition bit (none for the default
    /// constructor).
    pub const fn needs_ovl_bit(self) -> Option<DefinitionBits> {
        match self {
            SpecialKind::DefaultCtor => None,
            SpecialKind::CopyCtor => Some(DefinitionBits::NEEDS_OVL_COPY_CTOR),
            SpecialKind::MoveCtor => Some(DefinitionBits::NEEDS_OVL_MOVE_CTOR),
            SpecialKind::CopyAssign => Some(DefinitionBits::NEEDS_OVL_COPY_ASSIGN),
            SpecialKind::MoveAssign => Some(DefinitionBits::NEEDS_OVL_MOVE_ASSIGN),
            SpecialKind::Dtor => Some(DefinitionBits::NEEDS_OVL_DTOR),
        }
    }

    /// The `DEFAULTED_*_DELETED` definition bit (constructors and the
    /// destructor; clang keeps none for assignment).
    pub const fn defaulted_deleted_bit(self) -> Option<DefinitionBits> {
        match self {
            SpecialKind::DefaultCtor => Some(DefinitionBits::DEFAULTED_DEFAULT_CTOR_DELETED),
            SpecialKind::CopyCtor => Some(DefinitionBits::DEFAULTED_COPY_CTOR_DELETED),
            SpecialKind::MoveCtor => Some(DefinitionBits::DEFAULTED_MOVE_CTOR_DELETED),
            SpecialKind::Dtor => Some(DefinitionBits::DEFAULTED_DTOR_DELETED),
            SpecialKind::CopyAssign | SpecialKind::MoveAssign => None,
        }
    }
}

/// A provisional odr-use of an early-resolved function template-id
/// ([`Sema::resolve_single_template_id`], WP-4832).
///
/// Keyed by the template-id's `UnresolvedLookupExpr` (`ule`, found via
/// [`Sema::overload_set_of`]), so it survives parentheses, `&`, and
/// `rebuild_over`, and keeps the entries of `&S::m<int>` as one unit.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PendingTidUse {
    /// The template-id's `UnresolvedLookupExpr`.
    pub ule: ExprId,
    /// The reference node recorded by the immediate-function check (and
    /// partitioned by `setting_aside_uses_outside`).
    pub at: ExprId,
    /// The early specialization.
    pub decl: DeclId,
    /// The use location passed to [`Sema::mark_function_referenced`].
    pub loc: Loc,
    /// `Some(exempt)` where the non-deferred path called
    /// `note_immediate_ref` after `mark_function_referenced` (`exempt` =
    /// `immediate_exempt()` sampled at the build); `None` otherwise.
    pub imm: Option<bool>,
    /// `at` is a shared pattern node from `mark_shared_expr_referenced`:
    /// escalating an instantiation on it must not mutate `at`'s
    /// `ExprFlags::IMMEDIATE_ESCALATING` bit (other instantiations share `at`).
    pub shared: bool,
    /// Recorded inside a template definition (`in_template()`): commits only
    /// at concrete non-dependent use points to check immediate-function
    /// legality (without odr-using non-immediate functions); leftovers left
    /// uncommitted by dependent contexts are dropped at full-expression end.
    pub in_template: bool,
}

/// The special-member state of [`Sema`] (spec/sema-class.md §8.3).
#[derive(Debug, Default, kiln_snap::Snap)]
pub(crate) struct SpecialState {
    /// Explicitly defaulted special members declared in a class being
    /// defined, with the `default` keyword: checked at the class's `}`.
    pub defaulted: Vec<(DeclId, Loc)>,
    /// Deleted functions named by the expression being analysed whose
    /// diagnostic waits to see whether they are called.
    pub pending_deleted: Vec<PendingDeleted>,
    /// Function template-ids resolved early with the substitution
    /// warnings their specialization held back, reported at the end of
    /// the full-expression unless an initialization finds no match for
    /// them ([`Sema::template_id_no_match`]); the entry follows the
    /// enclosing parentheses and `&` as [`PendingDeleted`] does.
    pub pending_tid_warnings: Vec<(ExprId, DeclId, Vec<kiln_diag::Diag>)>,
    /// Function template-ids resolved early whose provisional use effects
    /// ([`Sema::mark_function_referenced`], then the immediate-function
    /// check) wait for their use point (`commit_template_id_use` /
    /// `commit_pending_template_id_uses`) unless retargeted
    /// ([`Sema::retarget_template_id`]) or rejected with no match
    /// ([`Sema::template_id_no_match`]). Transient (empty outside an
    /// expression being analysed).
    #[snap(skip)]
    pub pending_tid_uses: Vec<PendingTidUse>,
    /// Specializations whose held-back warnings an initialization that
    /// found no match handed back ([`Sema::drop_template_id_warnings`]),
    /// with that use's location: from clang 22 on their context notes
    /// move to the next use ([`Sema::take_suppressed_diags`]).
    pub dropped_tid_warnings: FxHashMap<DeclId, Loc>,
    /// Implicit special members found deleted after their class's
    /// definition bits froze (lazy declarations; clang's
    /// `setImplicit*IsDeleted` and its `DefaultedCopyAssignmentIsDeleted`
    /// / `DefaultedMoveAssignmentIsDeleted`, which have no definition
    /// bit): class definition to [`SpecialKind::bit`]s.
    pub deleted_implicit: FxHashMap<DeclId, u8>,
    /// The definition bits of classes at their `}`, before
    /// `complete_record_definition` freezes them (innermost last).
    pub finishing: Vec<(DeclId, DefinitionBits)>,
    /// Fields declared with a default member initializer
    /// ([class.mem.general]/11), whose initializer is parsed later.
    pub nsdmi: FxHashSet<DeclId>,
    /// The shared `false` operand of the resolved `noexcept(false)`
    /// specifications of implicit special members (`excspec`).
    pub noexcept_false: Option<ExprId>,
    /// Defaulted comparison operator state (`class/compare.rs`).
    pub cmp: crate::class::compare::CompareState,
    /// Classes with virtual bases whose defaulted destructor is constexpr
    /// in C++23 by clang's running `DefaultedDestructorIsConstexpr` flag
    /// (`vbase_flag_cxx23`; spec/sema-class.md §4.6).
    pub vbase_dtor_constexpr: FxHashSet<DeclId>,
    /// The FP pragma state at the declaration of each implicit or
    /// explicitly defaulted special member and defaulted comparison (its
    /// first declaration; an out-of-class `= default` replaces it): its
    /// implicit definition takes it, so the member is `strictfp` exactly
    /// when that state is constrained (clang passes
    /// `getCurFPFeatures().isFPConstrained()` as `UsesFPIntrin` when it
    /// declares the member; WP-1808).
    pub fp_at_decl: FxHashMap<DeclId, kiln_ast::fp::FpOverride>,
}

/// Snapshot of [`SpecialState`] expression-holding extents for guarded scratch
/// expression rollback (WP-5207).
#[derive(Clone, Copy, Debug)]
pub(crate) struct SpecialExprMark {
    pending_deleted: usize,
    pending_tid_warnings: usize,
    pending_tid_uses: usize,
    noexcept_false: Option<ExprId>,
}

impl SpecialState {
    /// Whether a use named by the expression being analysed waits for
    /// its context (a deleted function, a template-id's warnings or odr-use).
    pub(crate) fn has_pending(&self) -> bool {
        !self.pending_deleted.is_empty()
            || !self.pending_tid_warnings.is_empty()
            || !self.pending_tid_uses.is_empty()
    }

    pub(crate) fn expr_mark(&self) -> SpecialExprMark {
        SpecialExprMark {
            pending_deleted: self.pending_deleted.len(),
            pending_tid_warnings: self.pending_tid_warnings.len(),
            pending_tid_uses: self.pending_tid_uses.len(),
            noexcept_false: self.noexcept_false,
        }
    }

    pub(crate) fn unchanged_since(&self, mark: &SpecialExprMark, limit: u32) -> bool {
        self.pending_deleted.len() == mark.pending_deleted
            && self.pending_tid_warnings.len() == mark.pending_tid_warnings
            && self.pending_tid_uses.len() == mark.pending_tid_uses
            && self.noexcept_false == mark.noexcept_false
            && self.noexcept_false.is_none_or(|e| e.index() <= limit)
    }

    /// Asserts no field of [`SpecialState`] retains a rolled-back [`ExprId`]
    /// above `limit` (WP-5207). Exhaustive over every field.
    #[cfg(debug_assertions)]
    pub(crate) fn assert_no_dangling_expr_ids(&self, limit: u32) {
        let Self {
            defaulted: _,
            pending_deleted,
            pending_tid_warnings,
            pending_tid_uses,
            dropped_tid_warnings: _,
            deleted_implicit: _,
            finishing: _,
            nsdmi: _,
            noexcept_false,
            cmp: _,
            vbase_dtor_constexpr: _,
            fp_at_decl: _,
        } = self;
        for p in pending_deleted {
            assert!(
                p.expr.index() <= limit,
                "dangling ExprId {:?} in SpecialState::pending_deleted",
                p.expr
            );
        }
        for (e, _, _) in pending_tid_warnings {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} in SpecialState::pending_tid_warnings"
            );
        }
        for u in pending_tid_uses {
            assert!(
                u.ule.index() <= limit && u.at.index() <= limit,
                "dangling ExprId ({:?}, {:?}) in SpecialState::pending_tid_uses",
                u.ule,
                u.at
            );
        }
        if let Some(e) = *noexcept_false {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in SpecialState::noexcept_false");
        }
    }
}

impl Sema<'_, '_> {
    /// The class type of record `r` (shared by its redeclarations).
    pub(crate) fn class_type(&self, r: DeclId) -> QualType {
        self.tag_type(r)
    }

    /// Whether `q` (cv-qualifiers ignored) is the class `r`. In the
    /// pattern of class template `X`, `X` and `X<P...>` for `X`'s own
    /// parameters `P` (canonically the same specialization) name the
    /// class too ([temp.dep.type]/1; clang compares with the canonical
    /// injected-class-name type), so `X(const X &) = default;` in a
    /// template is a copy constructor.
    pub fn is_class_type_of(&self, q: QualType, r: DeclId) -> bool {
        let first = self.ast.first(r);
        if self.ast.types.as_record(q).is_some_and(|d| self.ast.first(d) == first) {
            return true;
        }
        let Some(tmpl) = self.ast.described_template(first) else { return false };
        let TypeView::TemplateSpecialization { name, args, .. } = self.ast.types.canonical_view(q)
        else {
            return false;
        };
        if self.ast.types.template_decl(name).map(|d| self.ast.first(d))
            != Some(self.ast.first(tmpl))
        {
            return false;
        }
        let Some(info) = self.ast.template_info(tmpl).copied() else { return false };
        let list = *self.ast.templates.param_list(info.params);
        let params: Vec<DeclId> = self.ast.lists.iter(list.params).collect();
        let args = self.ast.types.args(args);
        params.len() == args.len()
            && params.iter().zip(args).all(|(&p, &a)| self.arg_names_param(p, a))
    }

    /// The parameters of function `f`.
    pub(crate) fn param_decls(&self, f: DeclId) -> Vec<DeclId> {
        self.ast
            .decls
            .function(f)
            .map(|x| self.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default()
    }

    /// The non-object parameters of member function `f`: those of a
    /// special member's parameter-type-list ([class.copy.assign]/1, an
    /// explicit object parameter excluded; clang `getNonObjectParameter`).
    pub(crate) fn special_params(&self, f: DeclId) -> Vec<DeclId> {
        let mut v = self.param_decls(f);
        if self.has_explicit_object(f) && !v.is_empty() {
            v.remove(0);
        }
        v
    }

    /// Whether parameter `p` has a default argument (possibly not parsed
    /// yet).
    pub(crate) fn param_has_default(&self, p: DeclId) -> bool {
        self.ast.decls.param(p).is_some_and(|x| {
            x.default_arg.is_some() || x.flags & ParamData::DEFAULT_ARG_PENDING != 0
        })
    }

    /// The error for an out-of-class definition redeclaring member `p`
    /// that is implicitly declared or whose first declaration is
    /// explicitly defaulted (clang `MergeFunctionDecl`'s
    /// `err_definition_of_implicitly_declared_member` /
    /// `err_definition_of_explicitly_defaulted_member`, ahead of the
    /// exception-specification and `constexpr` checks), with the
    /// special-member select (6: any other function, a defaulted
    /// comparison).
    pub(crate) fn defaulted_member_definition(&self, p: DeclId) -> Option<(DiagId, String)> {
        let sel = || self.special_kind_of(p).map_or_else(|| "6".to_owned(), SpecialKind::sel);
        if self.ast.decls.get(p).has(DeclFlags::IMPLICIT) {
            return Some((DiagId::sema_define_implicit_member, sel()));
        }
        (self.fn_spec(self.ast.first(p)).defaulted() == Defaulted::Explicit)
            .then(|| (DiagId::sema_define_explicitly_defaulted_member, sel()))
    }

    /// Which special member function `f` is, if any ([special]/1;
    /// clang `getSpecialMember`). Function templates are never special
    /// members.
    pub(crate) fn special_kind_of(&self, f: DeclId) -> Option<SpecialKind> {
        let kind = self.kind_of(f);
        if !matches!(kind, DeclKind::CXXConstructor | DeclKind::CXXDestructor | DeclKind::CXXMethod)
        {
            return None;
        }
        if self.ast.described_template(f).is_some() || self.inh_ctor_base.contains_key(&f) {
            return None;
        }
        let class = self.ast.decls.get(f).ctx()?;
        if kind == DeclKind::CXXDestructor {
            return Some(SpecialKind::Dtor);
        }
        let params = self.special_params(f);
        let pty = |i: usize| -> QualType {
            self.ast.decls.get(params[i]).ty().unwrap_or(QualType::ERROR)
        };
        if kind == DeclKind::CXXConstructor {
            if params.first().is_none_or(|&p| self.param_has_default(p)) {
                return Some(SpecialKind::DefaultCtor);
            }
            if !params[1..].iter().all(|&p| self.param_has_default(p)) {
                return None;
            }
            return match self.ast.types.canonical_view(pty(0)) {
                TypeView::LValueRef(t) if self.is_class_type_of(t, class) => {
                    Some(SpecialKind::CopyCtor)
                }
                TypeView::RValueRef(t) if self.is_class_type_of(t, class) => {
                    Some(SpecialKind::MoveCtor)
                }
                _ => None,
            };
        }
        // [class.copy.assign]/1: a non-template non-static `operator=`
        // with exactly one non-object parameter of type X, X&, X&& (cv
        // any); an explicit object parameter does not count.
        let name = self.ast.decls.get(f).name();
        if !matches!(
            self.ast.names.view(name),
            DeclNameView::Operator(kiln_ast::names::OverloadedOperator::Equal)
        ) || self.is_static_method(f)
            || params.len() != 1
        {
            return None;
        }
        match self.ast.types.canonical_view(pty(0)) {
            TypeView::LValueRef(t) if self.is_class_type_of(t, class) => {
                Some(SpecialKind::CopyAssign)
            }
            TypeView::RValueRef(t) if self.is_class_type_of(t, class) => {
                Some(SpecialKind::MoveAssign)
            }
            _ if self.is_class_type_of(pty(0), class) => Some(SpecialKind::CopyAssign),
            _ => None,
        }
    }

    /// Whether `f` was declared by the user (not implicitly).
    pub(crate) fn is_user_declared(&self, f: DeclId) -> bool {
        !self.ast.decls.get(f).flags().contains(DeclFlags::IMPLICIT)
    }

    /// clang `isUserProvided` ([dcl.fct.def.default]/5): user-declared
    /// and not defaulted or deleted on its first declaration.
    pub(crate) fn is_user_provided(&self, f: DeclId) -> bool {
        let first = self.ast.first(f);
        let spec = self.ast.decls.function(first).map(|x| x.spec).unwrap_or_default();
        self.is_user_declared(first) && spec.defaulted() == Defaulted::No && !spec.is_deleted()
    }

    /// `= default;` after the declarator of function `f`
    /// ([dcl.fct.def.default], spec/sema-class.md §4.4).
    pub(crate) fn defaulted_impl(&mut self, f: DeclId, loc: Loc) {
        if self.ast.decls.get(f).flags().contains(DeclFlags::INVALID) {
            return;
        }
        // `= default` in the class is a definition there: implicitly
        // inline ([class.mfct]/1; clang `setImplicitlyInline` for a
        // defaulted function definition in a record).
        if self.ast.decls.lexical_ctx(f).is_some_and(|c| self.kind_of(c) == DeclKind::CXXRecord) {
            self.ast.decls.mark_function(f, FnSpec::new().with_implicit_inline(true));
        }
        let Some(kind) = self.special_kind_of(f) else {
            let name = self.ast.decls.get(f).name();
            let op = match self.ast.names.view(name) {
                DeclNameView::Operator(op) => Some(op),
                _ => None,
            };
            if self.ast.decls.get(f).has(DeclFlags::DEPENDENT_CTX)
                && self.ast.described_template(f).is_none()
                && (self.kind_of(f) == DeclKind::CXXConstructor
                    || op == Some(kiln_ast::names::OverloadedOperator::Equal))
            {
                // A constructor or `operator=` in a dependent context may
                // instantiate to a special member: checked when its class
                // is instantiated (clang `SetDeclDefaulted`).
                self.ast.decls.mark_function(f, FnSpec::new().with_defaulted(Defaulted::Explicit));
                return;
            }
            // clang `getDefaultedFunctionKind`: before C++20 only `==`
            // and `!=` may be defaulted (`<=>` does not exist), and
            // `SetDeclDefaulted` warns that it is an extension.
            let pre20 = self.std < kiln_lex::Std::Cxx20;
            let eq = matches!(
                op,
                Some(
                    kiln_ast::names::OverloadedOperator::EqualEqual
                        | kiln_ast::names::OverloadedOperator::ExclaimEqual
                )
            );
            if op.is_some_and(is_comparison) && (eq || !pre20) {
                if pre20 {
                    let d = self.diag(DiagId::sema_ext_defaulted_comparison, loc);
                    self.emit(d);
                }
                self.defaulted_comparison(f, loc);
            } else {
                let d = self
                    .diag(DiagId::sema_default_not_special, loc)
                    .arg(u8::from(self.std >= kiln_lex::Std::Cxx20));
                self.emit(d);
            }
            return;
        };
        let first = self.ast.prev(f).is_none();
        if first {
            // `constexpr`, the implicit exception specification and
            // triviality are decided once the class is complete
            // ([dcl.fct.def.default]/3, [except.spec]/8).
            self.ast.decls.mark_function(f, FnSpec::new().with_defaulted(Defaulted::Explicit));
            let class = self.ast.decls.get(f).ctx();
            if self.classes.iter().any(|c| Some(c.record) == class) {
                self.special.defaulted.push((f, loc));
            } else {
                self.check_defaulted(f, kind, loc);
            }
        } else {
            // An out-of-line `= default` is user-provided
            // ([dcl.fct.def.default]/5).
            self.ast.decls.mark_function(f, FnSpec::new().with_defaulted(Defaulted::Explicit));
            if self.check_out_of_line_defaulted(f, kind) {
                // Defined here (clang `SetDeclDefaulted` →
                // `DefineDefaultedFunction`): codegen emits it and the
                // Oven evaluates it like any user-provided definition.
                self.define_implicit_special(f, kind, loc);
            }
        }
    }

    /// `= delete;` / `= delete("msg");` ([dcl.fct.def.delete]/4: the first
    /// declaration).
    pub(crate) fn deleted_impl(&mut self, f: DeclId, loc: Loc, msg: Option<ExprId>) {
        // A deleted definition is a definition ([dcl.fct.def.general]/1).
        let first = self.ast.first(f);
        if first != f && self.is_deleted_fn(first) {
            let prev = self.ast.prev(f).filter(|&q| self.is_deleted_fn(q)).unwrap_or(first);
            let m = self
                .diag(DiagId::sema_redefinition, self.ast.decls.get(f).loc())
                .arg(self.name_for_diagnostic(first));
            let m = self.note_prev(m, prev, true);
            self.emit(m);
            self.invalidate(f);
            return;
        }
        // A function already defined is redefined by `= delete`
        // ([basic.def.odr]/1; clang `CheckForFunctionRedefinition`;
        // WP-1471, WP-3819).
        if let Some(def) = self
            .ast
            .prev(f)
            .and_then(|p| self.ast.definition(p))
            .or_else(|| self.instantiated_friend_definition(f))
            && def != f
            && !self.is_deleted_fn(def)
        {
            let m = self
                .diag(DiagId::sema_redefinition, self.ast.decls.get(f).loc())
                .arg(self.name_for_diagnostic(first));
            let m = self.note_prev(m, def, true);
            self.emit(m);
            // clang retains the rejected redeclaration in lookup and
            // records the deletion on the first declaration.
            self.ast.decls.mark_function(first, FnSpec::new().with_deleted(true));
            // Deduction through a rejected template definition fails
            // substitution, as with other invalid template bodies.
            if self.ast.described_template(first).is_some() {
                self.templ.body_invalid.insert(first);
            }
            self.invalidate(f);
            return;
        }
        // A non-template member specialization still follows its
        // instantiated declaration (`template<> void C<int>::q() =
        // delete;`). That initial declaration does not count.
        if let Some(p) = self.ast.prev(f)
            && self.ast.definition(p).is_none_or(|d| d == f)
            && !(self.ast.prev(p).is_none()
                && self.ast.member_spec_info(p).is_some_and(|(_, m)| {
                    m.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
                }))
        {
            let m = self.diag(DiagId::sema_deleted_not_first, loc);
            let m = self.note_prev(m, p, false);
            self.emit(m);
            self.invalidate(f);
            return;
        }
        // Deletion is read off the first declaration, which may be the
        // instantiated declaration of a non-template member.
        for g in [f, first] {
            self.ast.decls.mark_function(g, FnSpec::new().with_deleted(true));
            if let Some(m) = msg {
                let _ = self.ast.decls.cold.delete_message.insert(g, m);
            }
        }
    }
}

/// `==`, `!=`, `<`, `>`, `<=`, `>=`, `<=>` ([class.compare]).
fn is_comparison(op: kiln_ast::names::OverloadedOperator) -> bool {
    use kiln_ast::names::OverloadedOperator as O;
    matches!(
        op,
        O::EqualEqual
            | O::ExclaimEqual
            | O::Less
            | O::Greater
            | O::LessEqual
            | O::GreaterEqual
            | O::Spaceship
    )
}
