//! Friend declarations ([class.friend], spec/sema-class.md §2.4; WP-066b).

use kiln_ast::DeclId;
use kiln_ast::QualType;
use kiln_ast::decl::{ConstexprKind, DeclKind, FriendTarget};
use kiln_ast::friend_form::{
    FriendBinding, FriendBindingRule, FriendDeclSpecLocs, FriendForm, FriendFormFlags,
    FriendFormKind,
};
use kiln_ast::ids::{NnsId, RawId, TemplateParamListId};
use kiln_ast::names::DeclName;
use kiln_ast::types::{TagKeyword, TemplateArg, TypeView};
use kiln_diag::DiagId;
use kiln_source::Loc;

use super::friend_form::friend_decl_specs;
use crate::Sema;
use crate::decl::NsFriendTemplates;
use crate::declspec::{DeclSpec, Declarator, DefaultArg, SpecialName};
use crate::local_friend::LocalFriendMember;
use crate::lookup::{Found, LookupKind};
use crate::overload::redecl::NewFn;
use crate::templ::funcs::SpecMiss;
use crate::templ::pack::PackOperand;

/// Which special member a friend of a class template's pattern names
/// (`friend Z<T>::Z(typename T::t);`, `friend Z<T>::~Z();`, `friend
/// Z<T>::operator int();`; [class.friend]/4, [class.qual]/2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub(crate) enum SpecialFriendKind {
    /// A constructor.
    Ctor,
    /// The destructor.
    Dtor,
    /// A conversion function (its type: the function type's return type).
    Conversion,
}

/// A special member friend matched per specialization, with its
/// candidate (spec/ast.md §23.3).
#[derive(Clone, Copy)]
struct PerSpec(Option<DeclId>);

/// How a special member friend is checked against the member it names.
#[derive(Clone, Copy)]
struct SpecialFriendChecks {
    /// Its exception specification is compared once it is parsed, at the
    /// end of the class.
    late_exc: bool,
    /// The member must be accessible.
    access: bool,
}

/// Outcome of attempting to match `friend R A::f(params)` against a
/// specialization of a function template of the class or namespace `A`.
enum TemplateSpecFriend {
    /// No function template specialization matched (fall through).
    NoMatch,
    /// Ill-formed and diagnosed: a definition, an ambiguous match, or an
    /// exception specification that differs.
    Rejected,
    /// Matched and befriended the specialization.
    Matched(DeclId),
}

impl SpecialFriendKind {
    /// The row kind of a friend naming this special member.
    pub(crate) const fn form_kind(self) -> FriendFormKind {
        match self {
            Self::Ctor => FriendFormKind::Constructor,
            Self::Dtor => FriendFormKind::Destructor,
            Self::Conversion => FriendFormKind::Conversion,
        }
    }

    /// The special member a row of kind `k` names.
    pub(crate) const fn of_form(k: FriendFormKind) -> Option<Self> {
        match k {
            FriendFormKind::Constructor => Some(Self::Ctor),
            FriendFormKind::Destructor => Some(Self::Dtor),
            FriendFormKind::Conversion => Some(Self::Conversion),
            _ => None,
        }
    }
}

impl Sema<'_, '_> {
    /// Writes the semantic result at the friend matching site.
    pub(crate) fn record_friend_binding(
        &mut self,
        fd: DeclId,
        rule: FriendBindingRule,
        bound: Option<DeclId>,
        introduces: bool,
    ) {
        self.write_friend_binding(
            fd,
            FriendBinding { rule, bound, via: None, introduces, deferred_to_instantiation: false },
        );
    }

    /// Writes the semantic result, including the owner of a selected shadow.
    pub(crate) fn write_friend_binding(&mut self, fd: DeclId, binding: FriendBinding) {
        self.builder().set_friend_binding(fd, binding);
    }

    /// Classifies the scope where a class-key friend found a declaration.
    /// A using-shadow is classified by the scope that introduced it.
    pub(crate) fn friend_namespace_binding_rule(
        &self,
        scope: DeclId,
        found: DeclId,
    ) -> Option<FriendBindingRule> {
        let namespace = self.ast.enclosing_namespace_by_ctx(scope);
        let found = self.ast.enclosing_namespace_by_ctx(found);
        if found == namespace {
            Some(FriendBindingRule::InnermostNamespace)
        } else {
            self.encloses(namespace, found).then_some(FriendBindingRule::InnermostNamespaceSubtree)
        }
    }

    /// A class-template friend's replay can also discover a using-declaration
    /// in the exact namespace that names a template outside its subtree.
    pub(crate) fn class_template_friend_namespace_rule(
        &self,
        scope: DeclId,
        candidate: Option<DeclId>,
    ) -> FriendBindingRule {
        candidate
            .and_then(|d| self.friend_namespace_binding_rule(scope, d))
            .unwrap_or(FriendBindingRule::InnermostNamespace)
    }

    /// Saves a class-key lookup decision until the parser declares the friend.
    pub(crate) fn prepare_friend_tag_binding(
        &mut self,
        rule: FriendBindingRule,
        bound: Option<DeclId>,
        via: Option<DeclId>,
        introduces: bool,
    ) {
        self.pending_friend_tag_binding =
            Some(FriendBinding { rule, bound, via, introduces, deferred_to_instantiation: false });
    }

    /// The entity a friend type names, including a template parameter in a pattern.
    pub(crate) fn friend_type_binding_target(&self, ty: QualType) -> Option<DeclId> {
        let ty = match self.ast.types.view(ty.ty()) {
            TypeView::PackExpansion { pattern, .. } => pattern,
            _ => ty,
        };
        self.ast
            .types
            .as_record(ty)
            .or_else(|| self.ast.types.as_enum(ty))
            .or_else(|| self.friend_current_instantiation(ty))
            .or_else(|| self.written_type_entity(ty, 0).map(|(target, _)| target))
    }

    /// GNU `noreturn` and `nothrow` are function type attributes on a
    /// friend as on any declaration (spec/types.md §5.4, WP-752): a later
    /// redeclaration inherits them from the friend's type.
    fn friend_fn_type_attrs(&mut self, ty: QualType, ds: &DeclSpec, d: &Declarator) -> QualType {
        if !self.ast.types.is_function(ty) {
            return ty;
        }
        let mut attrs = self.non_vector_attrs(&ds.attrs);
        attrs.extend(d.attrs.iter().copied());
        let ty = self.apply_nothrow_attrs(ty, &mut attrs);
        let ty = self.apply_noreturn_attrs(ty, &attrs);
        self.apply_cc_attrs(ty, &mut attrs, true)
    }

    /// [temp.param]/12: a friend template declaration that is not a
    /// function template definition specifies no default template
    /// argument. Reported at each defaulted parameter of `head` (its
    /// name, or the `=` when unnamed; clang
    /// `err_template_parameter_default_friend_template`). Checked as
    /// written, not on instantiation. The written default stays in the
    /// AST (`TemplateTables::defaults` is write-once).
    pub(crate) fn check_friend_template_defaults(&mut self, head: Option<TemplateParamListId>) {
        let Some(list) = head.filter(|_| self.inst.stack.is_empty()) else { return };
        let l = *self.ast.templates.param_list(list);
        let params: Vec<DeclId> = self.ast.lists.iter::<DeclId>(l.params).collect();
        for p in params {
            // Recovery: the default no longer counts for the
            // redeclaration rules (clang drops it).
            if self.templ.default_locs.remove(&p).is_some() {
                let loc = self.ast.decls.get(p).loc();
                let m = self.diag(DiagId::sema_template_param_default_friend_template, loc);
                self.emit(m.allow_duplicate());
            }
        }
    }

    /// [`Sema::check_friend_template_defaults`] for `template<...> friend
    /// class X;`: not in a dependent context, where clang's
    /// `CheckClassTemplate` does not check the head of a friend.
    pub(crate) fn check_friend_class_template_defaults(
        &mut self,
        head: Option<TemplateParamListId>,
    ) {
        if head.is_some_and(|l| self.ast.templates.param_list(l).depth == 0) {
            self.check_friend_template_defaults(head);
        }
    }

    /// [dcl.fct.default]/4: a friend declaration `f` that specifies a
    /// default argument is a definition and the only declaration of its
    /// function (clang `ActOnFriendFunctionDecl`; a later redeclaration
    /// is reported by `act_on_function`). Checked as written, not on
    /// instantiation; an invalid redeclaration was already reported.
    fn check_friend_default_args(&mut self, f: DeclId, d: &Declarator, def: bool) {
        if !has_default_arg(d) || self.ast.decls.get(f).has(kiln_ast::decl::DeclFlags::INVALID) {
            return;
        }
        if let Some(p) = self.ast.prev(f) {
            let msg = self.diag(DiagId::sema_friend_decl_with_def_arg_redeclared, d.name_loc());
            let msg = self.note_prev(msg, p, false);
            self.emit(msg);
        } else if !def {
            self.error(DiagId::sema_friend_decl_with_def_arg_must_be_def, d.name_loc());
        }
    }

    /// A friend declaration `d` that names a function template
    /// specialization by a template-id or by deduction (`friend int
    /// f<int>(int);`, `friend int B::m(int);`, `friend B::B(int);`), or a
    /// special member by its type, is no definition, so it has neither a
    /// default argument ([temp.friend]/8, [dcl.fct.default]/4) nor a
    /// trailing requires-clause ([temp.friend]/9). Checked as written, not
    /// on instantiation. `matched`: the function it named already; one
    /// that depends on a template parameter has named none, and clang words
    /// its default argument differently. False after a requires-clause,
    /// after which clang checks nothing else of the friend.
    pub(super) fn check_friend_spec_written(
        &mut self,
        ds: &DeclSpec,
        d: &Declarator,
        matched: Option<DeclId>,
    ) -> bool {
        if !self.inst.stack.is_empty() {
            return true;
        }
        if let Some(r) = d.trailing_requires.filter(|&r| !self.is_err_expr(r)) {
            let at = self.begin_loc(r);
            // clang: a template-id, or a member of a class template
            // specialization (`O<int>::m`), is a "friend specialization".
            let special = d.spec_id.is_some()
                || d.qualifier.is_some_and(|c| {
                    self.kind_of(c) == DeclKind::CXXRecord && self.member_of_class_spec(c)
                });
            let e = if special {
                self.diag(DiagId::sema_friend_spec_requires_clause, at)
            } else if self.in_template() {
                // Each declarator is reported at the same place, as in
                // `check_constrained_friend_def`.
                self.diag(
                    DiagId::sema_non_temp_friend_decl_with_requires_clause_must_be_def,
                    ds.lead_cxx11.unwrap_or(ds.loc),
                )
                .allow_duplicate()
            } else {
                self.diag(DiagId::sema_trailing_requires_non_template, at)
            };
            self.emit(e);
            return false;
        }
        if has_default_arg(d) {
            let loc = d.name_loc();
            if let Some(f) = matched {
                // clang moves an implicit specialization to the friend.
                let implicit = self.ast.spec_info(f).is_some_and(|(_, i)| {
                    i.kind != kiln_ast::templates::SpecKind::ExplicitSpecialization
                });
                let at = if implicit { loc } else { self.ast.decls.get(f).loc() };
                let note = self.diag(DiagId::note_previous_declaration, at);
                let e = self
                    .diag(DiagId::sema_friend_decl_with_def_arg_redeclared, loc)
                    .with_note(note);
                self.emit(e);
            } else {
                self.error(DiagId::sema_friend_decl_with_def_arg_must_be_def, loc);
            }
        }
        true
    }

    /// Whether class `c` is a class template specialization or a member of
    /// one that depends on no template parameter (`O<int>`, `O<int>::I`).
    fn member_of_class_spec(&self, c: DeclId) -> bool {
        !self.in_dependent_class(c)
            && std::iter::successors(Some(c), |&x| self.declaring_class(x))
                .any(|x| self.ast.spec_info(x).is_some())
    }

    /// [class.friend]/9: the function template specialization or special
    /// member `spec` a friend at `loc` names must be accessible (clang
    /// `CheckFriendAccess`): where the friend is written, and again in each
    /// instantiation of the class it is in, whose own access may differ
    /// (the same error at the same place is given once).
    pub(crate) fn check_friend_spec_access(&mut self, spec: DeclId, loc: Loc) {
        if !self.ast.decls.get(spec).has(kiln_ast::decl::DeclFlags::INVALID)
            && self.declaring_class(spec).is_some_and(|c| !self.in_dependent_class(c))
        {
            // clang moves a deduced specialization to the friend.
            let note_at = self.ast.spec_info(spec).is_some().then_some(loc);
            self.check_friend_access_noted(spec, loc, note_at);
        }
    }

    /// [class.friend]/10: befriending a member function of another class
    /// names it, so it must be accessible from the befriending class
    /// (clang `CheckFriendAccess`, only for a qualified declaration that
    /// redeclares a member of a class). A member of a dependent class is
    /// checked in each instantiation (`TemplateDeclInstantiator`), as is
    /// one only a befriended specialization may name.
    fn friend_needs_access_check(&self, target: DeclId) -> bool {
        self.ast.first(target) != target
            && !self.ast.decls.get(target).has(kiln_ast::decl::DeclFlags::INVALID)
            && self.inst.stack.is_empty()
            && self.declaring_class(target).is_some_and(|c| !self.in_dependent_class(c))
    }

    /// [temp.friend]/9: a non-template friend declaration with a
    /// requires-clause, and a friend function template with a constraint
    /// that depends on a template parameter of an enclosing template,
    /// must be definitions (clang `ActOnFunctionDeclarator`:
    /// `err_non_temp_friend_decl_with_requires_clause_must_be_def`,
    /// `err_friend_decl_with_enclosing_temp_constraint_must_be_def`, at
    /// the start of the declaration after any template head). Checked as
    /// written, for a friend `f` that is not a definition; `f` is marked
    /// invalid as in clang, which then reports nothing else about its
    /// default arguments. A requires-clause outside a templated entity
    /// is reported by `act_on_trailing_requires` instead.
    fn check_constrained_friend_def(
        &mut self,
        f: DeclId,
        head: Option<TemplateParamListId>,
        ds: &DeclSpec,
        d: &Declarator,
    ) {
        if !self.in_template() {
            return;
        }
        let id = match head {
            None => {
                if d.trailing_requires.is_none_or(|r| self.is_err_expr(r)) {
                    return;
                }
                DiagId::sema_non_temp_friend_decl_with_requires_clause_must_be_def
            }
            // An invalid template (`template<C<T> U>` for a unary `C`)
            // was reported already.
            Some(list)
                if !self.ast.decls.get(f).has(kiln_ast::decl::DeclFlags::INVALID)
                    && self.constraints_name_enclosing(
                        list,
                        d.trailing_requires,
                        self.current_class().map(|c| c.record),
                    ) =>
            {
                DiagId::sema_friend_decl_with_enclosing_temp_constraint_must_be_def
            }
            Some(_) => return,
        };
        // Each declarator of `friend void f() requires C<T>, g() requires
        // C<T>;` is reported at the same place.
        let e = self.diag(id, ds.lead_cxx11.unwrap_or(ds.loc)).allow_duplicate();
        self.emit(e);
        self.invalidate(f);
    }

    /// Whether a constraint of a friend function template with head
    /// `list` (a parameter's type-constraint, the head's requires-clause
    /// or the trailing requires-clause `trailing`) names a template
    /// parameter of an enclosing template, directly, through an enclosing
    /// templated class (such as `In` or `OutF::In` in `OutF<T>::In`), or
    /// through a member typedef or written nested-name-specifier
    /// (clang `FriendConstraintsDependOnEnclosingTemplate` /
    /// `ConstraintRefersToContainingTemplateChecker`, [temp.friend]/9,
    /// WP-4386). Pure read-only AST inspection: never instantiates or
    /// evaluates constraint expressions.
    ///
    /// Deliberate standard-following divergences from Clang's checker (which
    /// misses these and wrongly treats them as non-enclosing): outer
    /// `sizeof...(Ts)`, outer template template parameters, and
    /// compound-requirement type-constraints naming enclosing parameters.
    /// True if `list` or any nested template template parameter head inside
    /// `list` carries a `requires`-clause or constrained template parameter
    /// (WP-5193).
    pub(crate) fn param_list_has_constraints(&self, list: TemplateParamListId, depth: u32) -> bool {
        if depth > 64 {
            return false;
        }
        let l = *self.ast.templates.param_list(list);
        if l.requires.is_some() {
            return true;
        }
        self.ast.lists.iter::<DeclId>(l.params).any(|p| {
            self.ast.template_parm(p).is_some_and(|i| {
                i.constraint.is_some()
                    || i.params
                        .is_some_and(|inner| self.param_list_has_constraints(inner, depth + 1))
            })
        })
    }

    /// Collects every constraint expression in `list` and its nested template
    /// template parameter heads (WP-5193).
    pub(crate) fn collect_param_list_constraints(
        &self,
        list: TemplateParamListId,
        out: &mut Vec<kiln_ast::ExprId>,
        depth: u32,
    ) {
        if depth > 64 {
            return;
        }
        let l = *self.ast.templates.param_list(list);
        for p in self.ast.lists.iter::<DeclId>(l.params) {
            if let Some(i) = self.ast.template_parm(p) {
                out.extend(i.constraint);
                if let Some(inner) = i.params {
                    self.collect_param_list_constraints(inner, out, depth + 1);
                }
            }
        }
        out.extend(l.requires);
    }

    /// True if the constraints of a template head (and optional trailing
    /// requires-clause) name any enclosing template parameter or enclosing
    /// class; recurses into nested template template parameter heads (WP-5193).
    pub(crate) fn constraints_name_enclosing(
        &self,
        list: TemplateParamListId,
        trailing: Option<kiln_ast::ExprId>,
        enclosing_class: Option<DeclId>,
    ) -> bool {
        let l = *self.ast.templates.param_list(list);
        if l.depth == 0 {
            return false;
        }
        let mut cs = Vec::new();
        self.collect_param_list_constraints(list, &mut cs, 0);
        cs.extend(trailing);
        cs.retain(|&c| !self.is_err_expr(c));
        if cs.is_empty() {
            return false;
        }
        let mut enclosing_records = Vec::new();
        let mut cur = enclosing_class;
        while let Some(c) = cur {
            match self.kind_of(c) {
                DeclKind::CXXRecord | DeclKind::ClassTemplatePartialSpecialization => {
                    if self.in_templated_class(Some(c)) {
                        enclosing_records.push(self.ast.first(c));
                    }
                }
                DeclKind::TranslationUnit | DeclKind::Namespace => break,
                _ => {}
            }
            cur = self.ast.decls.get(c).ctx();
        }
        let max_depth = u32::from(l.depth);
        cs.iter().any(|&c| self.expr_names_enclosing(c, max_depth, &enclosing_records, 0))
    }

    /// Collects all constraint expressions held by `self.pending_friend_cmp`
    /// (including nested template template parameter heads).
    pub(crate) fn collect_pending_friend_constraints(&self) -> Vec<kiln_ast::ExprId> {
        let Some(pending) = &self.pending_friend_cmp else { return Vec::new() };
        let mut cs = Vec::new();
        for &p in &pending.old_params {
            if let Some(i) = self.ast.template_parm(p) {
                cs.extend(i.constraint);
                if let Some(inner) = i.params {
                    self.collect_param_list_constraints(inner, &mut cs, 0);
                }
            }
        }
        cs.extend(pending.req);
        cs.extend(self.ast.templates.trailing_requires.get(pending.pattern).copied());
        cs
    }

    fn find_inst_member(&self, inst_cls: DeclId, pat_decl: DeclId) -> Option<DeclId> {
        let first_inst = self.ast.first(inst_cls);
        let first_pat = self.ast.first(pat_decl);
        let t = &self.ast.templates;
        t.find_member(inst_cls, pat_decl)
            .or_else(|| t.find_member(first_inst, pat_decl))
            .or_else(|| t.find_member(inst_cls, first_pat))
            .or_else(|| t.find_member(first_inst, first_pat))
    }

    fn push_decl_remap(
        &self,
        d: DeclId,
        pairs: &[(DeclId, DeclId)],
        out: &mut Vec<(DeclId, DeclId)>,
    ) {
        let first_d = self.ast.first(d);
        if out.iter().any(|&(k, _)| k == first_d) {
            return;
        }
        let d_ctx = self.ast.decls.get(d).ctx().map(|c| self.ast.first(c));
        for &(pat_cls, inst_cls) in pairs {
            let pat_first = self.ast.first(pat_cls);
            if first_d == pat_first {
                out.push((first_d, self.ast.first(inst_cls)));
                return;
            }
            if d_ctx == Some(pat_first)
                && let Some(inst_m) = self.find_inst_member(inst_cls, d)
            {
                out.push((first_d, self.ast.first(inst_m)));
                return;
            }
        }
    }

    /// Builds a read-only `(pattern_decl, inst_decl)` remap table for
    /// enclosing-class members referenced in `roots` using context `pairs`
    /// (`(pattern_class, inst_class)`), allocating no AST nodes (WP-5193).
    pub(crate) fn collect_enclosing_decl_remap(
        &self,
        pairs: &[(DeclId, DeclId)],
        roots: &[kiln_ast::ExprId],
    ) -> Vec<(DeclId, DeclId)> {
        if pairs.is_empty() || roots.is_empty() {
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut stack = roots.to_vec();
        let mut kids = Vec::new();
        while let Some(e) = stack.pop() {
            let n = self.ast.exprs.get(e);
            match n.kind() {
                kiln_ast::expr::ExprKind::DeclRefExpr | kiln_ast::expr::ExprKind::MemberExpr => {
                    self.push_decl_remap(self.ast.exprs.decl(e), pairs, &mut out);
                }
                kiln_ast::expr::ExprKind::RequiresExpr => {
                    if let Some(r) = self.ast.requires_of(e) {
                        for req in self.ast.templates.requirements(r) {
                            match *req {
                                kiln_ast::templates::Requirement::Simple(s)
                                | kiln_ast::templates::Requirement::Nested(s) => stack.push(s),
                                kiln_ast::templates::Requirement::Compound {
                                    expr,
                                    constraint,
                                    ..
                                } => {
                                    stack.push(expr);
                                    stack.extend(constraint);
                                }
                                kiln_ast::templates::Requirement::Type(ty, _) => {
                                    if let Some(d) = self.ast.types.as_record(ty) {
                                        self.push_decl_remap(d, pairs, &mut out);
                                    }
                                }
                            }
                        }
                    }
                }
                _ => {}
            }
            if let Some(d) = self.ast.types.as_record(n.ty()) {
                self.push_decl_remap(d, pairs, &mut out);
            }
            kids.clear();
            self.ast.exprs.children_into(e, &self.ast.lists, &mut kids);
            stack.extend(kids.iter().copied());
        }
        out
    }

    /// True if `roots` contains a reference to a member of an enclosing
    /// templated class that is not already resolved by `mapped` (such as an
    /// `UnresolvedLookupExpr` overloaded member name; WP-5193).
    pub(crate) fn exprs_have_unmapped_enclosing_ref(
        &self,
        roots: &[kiln_ast::ExprId],
        mapped: &[(DeclId, DeclId)],
    ) -> bool {
        let mut stack = roots.to_vec();
        let mut kids = Vec::new();
        while let Some(e) = stack.pop() {
            let n = self.ast.exprs.get(e);
            match n.kind() {
                kiln_ast::expr::ExprKind::DeclRefExpr | kiln_ast::expr::ExprKind::MemberExpr => {
                    let d = self.ast.exprs.decl(e);
                    if !matches!(
                        self.kind_of(d),
                        DeclKind::ParmVar
                            | DeclKind::TemplateTypeParm
                            | DeclKind::NonTypeTemplateParm
                            | DeclKind::TemplateTemplateParm
                    ) && self.in_templated_class(self.ast.decls.get(d).ctx())
                    {
                        let first_d = self.ast.first(d);
                        if !mapped.iter().any(|&(k, _)| k == d || k == first_d) {
                            return true;
                        }
                    }
                }
                kiln_ast::expr::ExprKind::UnresolvedLookupExpr => {
                    if self
                        .ast
                        .lists
                        .iter::<DeclId>(kiln_ast::ids::ListId::new(n.b()))
                        .any(|d| self.in_templated_class(self.ast.decls.get(d).ctx()))
                    {
                        return true;
                    }
                }
                kiln_ast::expr::ExprKind::RequiresExpr => {
                    if let Some(r) = self.ast.requires_of(e) {
                        for req in self.ast.templates.requirements(r) {
                            match *req {
                                kiln_ast::templates::Requirement::Simple(s)
                                | kiln_ast::templates::Requirement::Nested(s) => stack.push(s),
                                kiln_ast::templates::Requirement::Compound {
                                    expr,
                                    constraint,
                                    ..
                                } => {
                                    stack.push(expr);
                                    stack.extend(constraint);
                                }
                                kiln_ast::templates::Requirement::Type(..) => {}
                            }
                        }
                    }
                }
                _ => {}
            }
            kids.clear();
            self.ast.exprs.children_into(e, &self.ast.lists, &mut kids);
            stack.extend(kids.iter().copied());
        }
        false
    }

    /// True if `self.pending_friend_cmp` still needs AST substitution because
    /// read-only depth shift + `decl_map` / `parm_remap` cannot represent all
    /// of its enclosing references (WP-5193).
    pub(crate) fn pending_friend_cmp_needs_subst(
        &self,
        decl_map: &[(DeclId, DeclId)],
        parm_remap: &[(DeclId, QualType)],
    ) -> bool {
        let Some(pending) = &self.pending_friend_cmp else { return false };
        let max_depth = u32::from(pending.old_depth);
        if max_depth == 0 {
            return false;
        }
        let trailing = self.ast.templates.trailing_requires.get(pending.pattern).copied();
        if trailing.is_some()
            && let Some(fd) = self.ast.decls.function(pending.pattern)
            && self.ast.lists.iter::<DeclId>(fd.params).any(|p| {
                !parm_remap.iter().any(|&(k, _)| k == p)
                    && self
                        .ast
                        .decls
                        .get(p)
                        .ty()
                        .is_some_and(|t| self.type_names_enclosing(t, max_depth, &[], 0))
            })
        {
            return true;
        }
        let roots = self.collect_pending_friend_constraints();
        self.exprs_have_unmapped_enclosing_ref(&roots, decl_map)
    }

    /// Whether the template head of `t`, a friend template of a templated
    /// class, names the enclosing class's template parameters
    /// (`template <V v> friend struct Y;`): it is then checked against the
    /// template it redeclares only in each specialization ([temp.friend]/1).
    pub(crate) fn friend_head_names_enclosing(&self, t: DeclId) -> bool {
        let Some(info) = self.ast.template_info(t).copied() else { return false };
        let l = *self.ast.templates.param_list(info.params);
        if l.depth == 0 {
            return false;
        }
        let mut enclosing_records = Vec::new();
        let mut cur = info.pattern.and_then(|p| self.ast.decls.lexical_ctx(p));
        while let Some(c) = cur {
            match self.kind_of(c) {
                DeclKind::CXXRecord | DeclKind::ClassTemplatePartialSpecialization => {
                    if self.in_templated_class(Some(c)) {
                        enclosing_records.push(self.ast.first(c));
                    }
                }
                DeclKind::TranslationUnit | DeclKind::Namespace => break,
                _ => {}
            }
            cur = self.ast.decls.get(c).ctx();
        }
        self.template_param_list_names_enclosing(
            info.params,
            u32::from(l.depth),
            &enclosing_records,
            0,
        )
    }

    fn parm_names_enclosing(&self, p: DeclId, max_depth: u32) -> bool {
        self.ast.template_parm(p).is_some_and(|i| u32::from(i.depth) < max_depth)
    }

    #[allow(clippy::too_many_lines, reason = "one arm per TypeView variant")]
    pub(crate) fn type_names_enclosing(
        &self,
        q: QualType,
        max_depth: u32,
        enc: &[DeclId],
        lvl: u32,
    ) -> bool {
        use kiln_ast::types::{ExprOperand, TypeOfOperand};
        if lvl > 256 {
            return false;
        }
        let t = &self.ast.types;
        let lvl = lvl + 1;
        let expr_op = |o: ExprOperand| match o {
            ExprOperand::Expr(e) => Some(e),
            ExprOperand::Profile(p) => t.profile_expr(p),
        };
        match t.view(q.ty()) {
            TypeView::Invalid | TypeView::Builtin(_) | TypeView::Enum(_) => false,
            TypeView::CanonTemplateTypeParm { depth, .. } => depth < max_depth,
            TypeView::TemplateTypeParm(p) => self.parm_names_enclosing(p, max_depth),
            TypeView::Record(d) => enc.contains(&self.ast.first(d)),
            TypeView::UnresolvedUsing(d) => {
                self.ast.decls.get(d).ctx().is_some_and(|c| enc.contains(&self.ast.first(c)))
            }
            TypeView::InjectedClassName { pattern, injected } => {
                enc.contains(&self.ast.first(pattern))
                    || self.type_names_enclosing(injected, max_depth, enc, lvl)
            }
            TypeView::Elaborated { nns, named, .. } => {
                nns.is_some_and(|n| {
                    let count_qualifier = match t.view(named.ty()) {
                        TypeView::Typedef { decl, .. } | TypeView::Using { shadow: decl, .. }
                            if self.clang_compat >= 22 =>
                        {
                            self.constraint_ref_through_dependent_base(n, decl, enc)
                        }
                        _ => true,
                    };
                    count_qualifier && self.nns_names_enclosing(n, max_depth, enc, lvl)
                }) || self.type_names_enclosing(named, max_depth, enc, lvl)
            }
            TypeView::Typedef { underlying, .. } | TypeView::Using { underlying, .. } => {
                self.type_names_enclosing(underlying, max_depth, enc, lvl)
            }
            TypeView::TemplateSpecialization { name, args, underlying, .. } => {
                self.template_name_names_enclosing(name, max_depth, enc, lvl)
                    || self.args_names_enclosing(args, max_depth, enc, lvl)
                    || underlying.is_some_and(|u| self.type_names_enclosing(u, max_depth, enc, lvl))
            }
            TypeView::DependentName { nns, .. } => {
                self.nns_names_enclosing(nns, max_depth, enc, lvl)
            }
            TypeView::DependentTemplateSpecialization { nns, args, .. } => {
                self.nns_names_enclosing(nns, max_depth, enc, lvl)
                    || self.args_names_enclosing(args, max_depth, enc, lvl)
            }
            TypeView::Pointer(x)
            | TypeView::LValueRef(x)
            | TypeView::RValueRef(x)
            | TypeView::IncompleteArray(x)
            | TypeView::Paren(x)
            | TypeView::Complex(x)
            | TypeView::Atomic(x)
            | TypeView::ExtQual { base: x, .. }
            | TypeView::Attributed { modified: x, .. }
            | TypeView::PackExpansion { pattern: x, .. }
            | TypeView::SubstTemplateTypeParm { replacement: x, .. }
            | TypeView::UnaryTransform { base: x, .. } => {
                self.type_names_enclosing(x, max_depth, enc, lvl)
            }
            TypeView::SubstTemplateTypeParmPack { pack, .. } => {
                self.args_names_enclosing(pack, max_depth, enc, lvl)
            }
            TypeView::ConstantArray(c) => {
                self.type_names_enclosing(c.elem, max_depth, enc, lvl)
                    || c.size_expr
                        .is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl))
            }
            TypeView::QualifiedArray { base, .. } => {
                self.type_names_enclosing(QualType::unqual(base), max_depth, enc, lvl)
            }
            TypeView::VariableArray { elem, size } => {
                self.type_names_enclosing(elem, max_depth, enc, lvl)
                    || self.expr_names_enclosing(size, max_depth, enc, lvl)
            }
            TypeView::DependentSizedArray { elem, size }
            | TypeView::DependentVector { elem, size, .. }
            | TypeView::DependentAddrSpace { pointee: elem, space: size } => {
                self.type_names_enclosing(elem, max_depth, enc, lvl)
                    || expr_op(size)
                        .is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl))
            }
            TypeView::Vector { elem, size_expr, .. } => {
                self.type_names_enclosing(elem, max_depth, enc, lvl)
                    || size_expr.is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl))
            }
            TypeView::BitInt { width_expr, .. } => {
                width_expr.is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl))
            }
            TypeView::DependentBitInt { width, .. } => {
                expr_op(width).is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl))
            }
            TypeView::PackIndexing { pattern, index, selected } => {
                selected.is_some_and(|s| self.type_names_enclosing(s, max_depth, enc, lvl))
                    || self.type_names_enclosing(pattern, max_depth, enc, lvl)
                    || expr_op(index)
                        .is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl))
            }
            TypeView::Decltype { expr, .. } => self.expr_names_enclosing(expr, max_depth, enc, lvl),
            TypeView::DependentDecltype(p) => {
                t.profile_expr(p).is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl))
            }
            TypeView::TypeOf { operand, .. } => match operand {
                TypeOfOperand::Expr(e) => self.expr_names_enclosing(e, max_depth, enc, lvl),
                TypeOfOperand::Type(x) => self.type_names_enclosing(x, max_depth, enc, lvl),
                TypeOfOperand::Profile(p) => t
                    .profile_expr(p)
                    .is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl)),
            },
            TypeView::Splice { operand, .. } => {
                expr_op(operand).is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl))
            }
            TypeView::MemberPointer { pointee, class } => {
                self.type_names_enclosing(QualType::unqual(class), max_depth, enc, lvl)
                    || self.type_names_enclosing(pointee, max_depth, enc, lvl)
            }
            TypeView::Function(p) => {
                self.type_names_enclosing(p.ret(), max_depth, enc, lvl)
                    || t.params(&p)
                        .iter()
                        .any(|&x| self.type_names_enclosing(x, max_depth, enc, lvl))
                    || matches!(
                        t.exc_spec(&p),
                        kiln_ast::types::ExcSpec::NoexceptExpr { expr, .. }
                        if self.expr_names_enclosing(expr, max_depth, enc, lvl)
                    )
            }
            TypeView::Auto { deduced, args, .. } => {
                deduced.is_some_and(|d| self.type_names_enclosing(d, max_depth, enc, lvl))
                    || args.is_some_and(|a| self.args_names_enclosing(a, max_depth, enc, lvl))
            }
            TypeView::DeducedTemplateSpecialization { name, deduced } => {
                self.template_name_names_enclosing(name, max_depth, enc, lvl)
                    || deduced.is_some_and(|d| self.type_names_enclosing(d, max_depth, enc, lvl))
            }
            TypeView::Decayed { original, adjusted } => {
                self.type_names_enclosing(original, max_depth, enc, lvl)
                    || self.type_names_enclosing(adjusted, max_depth, enc, lvl)
            }
        }
    }

    fn arg_names_enclosing(
        &self,
        a: TemplateArg,
        max_depth: u32,
        enc: &[DeclId],
        lvl: u32,
    ) -> bool {
        use kiln_ast::types::ArgView;
        if lvl > 256 {
            return false;
        }
        match a.view() {
            ArgView::Type(x) => self.type_names_enclosing(x, max_depth, enc, lvl + 1),
            ArgView::Expr { expr, .. } => self.expr_names_enclosing(expr, max_depth, enc, lvl + 1),
            ArgView::Profile(p) => self
                .ast
                .types
                .profile_expr(p)
                .is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl + 1)),
            ArgView::Template(n) | ArgView::TemplateExpansion { name: n, .. } => {
                self.template_name_names_enclosing(n, max_depth, enc, lvl + 1)
            }
            ArgView::Pack(l) => self.args_names_enclosing(l, max_depth, enc, lvl + 1),
            _ => false,
        }
    }

    fn args_names_enclosing(
        &self,
        args: kiln_ast::ids::ArgListId,
        max_depth: u32,
        enc: &[DeclId],
        lvl: u32,
    ) -> bool {
        if lvl > 256 {
            return false;
        }
        self.ast.types.args(args).iter().any(|&a| self.arg_names_enclosing(a, max_depth, enc, lvl))
    }

    fn template_param_list_names_enclosing(
        &self,
        tpl: TemplateParamListId,
        max_depth: u32,
        enc: &[DeclId],
        lvl: u32,
    ) -> bool {
        if lvl > 256 {
            return false;
        }
        let lvl = lvl + 1;
        let l = *self.ast.templates.param_list(tpl);
        if self.ast.lists.iter::<DeclId>(l.params).any(|p| {
            let parm = self.ast.template_parm(p);
            parm.and_then(|i| i.constraint)
                .is_some_and(|c| self.expr_names_enclosing(c, max_depth, enc, lvl))
                || parm.and_then(|i| i.params).is_some_and(|tp| {
                    self.template_param_list_names_enclosing(tp, max_depth, enc, lvl)
                })
                || self
                    .ast
                    .decls
                    .get(p)
                    .ty()
                    .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl))
                || self
                    .ast
                    .templates
                    .defaults
                    .get(p)
                    .is_some_and(|&a| self.arg_names_enclosing(a, max_depth, enc, lvl))
        }) {
            return true;
        }
        l.requires.is_some_and(|r| self.expr_names_enclosing(r, max_depth, enc, lvl))
    }

    fn template_name_names_enclosing(
        &self,
        n: kiln_ast::ids::TemplateNameId,
        max_depth: u32,
        enc: &[DeclId],
        lvl: u32,
    ) -> bool {
        use kiln_ast::types::TemplateName;
        if lvl > 256 {
            return false;
        }
        match self.ast.types.template_name_view(n) {
            TemplateName::TemplateTemplateParm { depth, .. }
            | TemplateName::CanonTemplateTemplateParm { depth, .. } => depth < max_depth,
            TemplateName::Qualified { nns, underlying, .. } => {
                self.nns_names_enclosing(nns, max_depth, enc, lvl + 1)
                    || self.template_name_names_enclosing(underlying, max_depth, enc, lvl + 1)
            }
            TemplateName::DependentIdentifier { nns, .. }
            | TemplateName::DependentOperator { nns, .. } => {
                self.nns_names_enclosing(nns, max_depth, enc, lvl + 1)
            }
            _ => false,
        }
    }

    fn nns_names_enclosing(&self, n: NnsId, max_depth: u32, enc: &[DeclId], lvl: u32) -> bool {
        use kiln_ast::types::Nns;
        if lvl > 256 {
            return false;
        }
        match self.ast.types.nns_view(n) {
            Nns::Type { prefix, ty, .. } => {
                prefix.is_some_and(|p| self.nns_names_enclosing(p, max_depth, enc, lvl + 1))
                    || self.type_names_enclosing(ty, max_depth, enc, lvl + 1)
            }
            Nns::Identifier { prefix, .. } => {
                prefix.is_some_and(|p| self.nns_names_enclosing(p, max_depth, enc, lvl + 1))
            }
            Nns::Splice(e) => self.expr_names_enclosing(e, max_depth, enc, lvl + 1),
            _ => false,
        }
    }

    /// Clang leaves a qualified lookup through a class with a dependent
    /// base unresolved when the name is inherited. Kiln has already
    /// resolved the declaration here, so check each step of the qualifier
    /// for that case (WP-4553).
    fn constraint_ref_through_dependent_base(
        &self,
        mut nns: NnsId,
        decl: DeclId,
        enclosing: &[DeclId],
    ) -> bool {
        use kiln_ast::types::Nns;
        let ast = &self.ast;
        let mut name = ast.decls.get(decl).name();
        while let Nns::Type { ty, prefix, .. } = ast.types.nns_view(nns) {
            if let Some(class) =
                self.constraint_qualifier_class(ty, enclosing).and_then(|d| ast.definition(d))
                && self.has_dependent_bases(class)
                && ast.decls.get(class).name() != name
                && ast.lookup_local(class, name).iter_ordinary().next().is_none()
            {
                return true;
            }
            let Some(parent) = prefix else { return false };
            let Some((entity, found)) = self.written_type_entity(ty, 0) else { return false };
            name = ast.decls.get(found.unwrap_or(entity)).name();
            nns = parent;
        }
        false
    }

    /// Resolve `D<T>` against the friend pattern's enclosing classes.
    /// During replay the current context is the instantiated class, so
    /// the written specialization need not be the current instantiation there.
    fn constraint_qualifier_class(&self, ty: QualType, enclosing: &[DeclId]) -> Option<DeclId> {
        let ast = &self.ast;
        if let Some(class) = ast.types.as_record(ty) {
            return Some(class);
        }
        let TypeView::TemplateSpecialization { name, args, .. } = ast.types.canonical_view(ty)
        else {
            return None;
        };
        let template = ast.first(ast.types.template_decl(name)?);
        enclosing.iter().copied().find(|&class| {
            if let Some((_, partial)) = ast.partial_spec_info(class) {
                return ast.first(partial.template) == template
                    && partial.canonical == ast.types.canonical_args(args);
            }
            ast.described_template(class).is_some_and(|t| ast.first(t) == template)
                && self.names_own_args(template, args)
        })
    }

    #[allow(clippy::too_many_lines, reason = "one arm per type/decl-carrying ExprKind")]
    fn expr_names_enclosing(
        &self,
        e: kiln_ast::ExprId,
        max_depth: u32,
        enc: &[DeclId],
        lvl: u32,
    ) -> bool {
        use kiln_ast::expr::{ExprKind, GenericControl, OffsetofComponent, TypeidOperand};
        use kiln_ast::templates::Requirement;
        if lvl > 256 {
            return false;
        }
        let n = self.ast.exprs.get(e);
        let lvl = lvl + 1;
        let hit = match n.kind() {
            ExprKind::DeclRefExpr => {
                let decl = self.ast.exprs.decl(e);
                self.parm_names_enclosing(decl, max_depth)
                    || self.ast.exprs.decl_ref_extra(e).and_then(|x| x.qualifier).is_some_and(|q| {
                        (self.clang_compat < 22
                            || self.constraint_ref_through_dependent_base(q, decl, enc))
                            && self.nns_names_enclosing(q, max_depth, enc, lvl)
                    })
            }
            ExprKind::SizeOfPackExpr => {
                DeclId::from_raw(n.a()).is_some_and(|d| self.parm_names_enclosing(d, max_depth))
            }
            ExprKind::ConceptSpecializationExpr => {
                DeclId::from_raw(n.a()).is_some_and(|d| self.parm_names_enclosing(d, max_depth))
                    || kiln_ast::ids::ArgListId::from_raw(n.b())
                        .is_some_and(|l| self.args_names_enclosing(l, max_depth, enc, lvl))
            }
            ExprKind::UnresolvedLookupExpr => {
                self.var_ttp_ref(e).is_some_and(|d| self.parm_names_enclosing(d, max_depth))
                    || self
                        .ast
                        .templates
                        .expr_targs
                        .get(e)
                        .is_some_and(|&l| self.args_names_enclosing(l, max_depth, enc, lvl))
                    || self
                        .ast
                        .templates
                        .expr_nns
                        .get(e)
                        .is_some_and(|&q| self.nns_names_enclosing(q, max_depth, enc, lvl))
                    || (self.clang_compat < 22
                        && self
                            .ast
                            .lists
                            .iter::<DeclId>(kiln_ast::ids::ListId::new(n.b()))
                            .any(|cand| self.in_templated_class(self.ast.decls.get(cand).ctx())))
            }
            ExprKind::DependentScopeDeclRefExpr => {
                NnsId::from_raw(n.a())
                    .is_some_and(|q| self.nns_names_enclosing(q, max_depth, enc, lvl))
                    || self
                        .ast
                        .templates
                        .expr_targs
                        .get(e)
                        .is_some_and(|&l| self.args_names_enclosing(l, max_depth, enc, lvl))
            }
            ExprKind::UnaryExprOrTypeTraitExpr => self
                .ast
                .exprs
                .trait_type_arg(e)
                .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl)),
            ExprKind::CXXTypeidExpr => matches!(
                self.ast.exprs.typeid_operand(e),
                TypeidOperand::Type(t) if self.type_names_enclosing(t, max_depth, enc, lvl)
            ),
            ExprKind::TypeTraitExpr => self
                .ast
                .lists
                .iter::<QualType>(self.ast.exprs.type_trait_args(e))
                .any(|t| self.type_names_enclosing(t, max_depth, enc, lvl)),
            ExprKind::ArrayTypeTraitExpr => {
                self.type_names_enclosing(self.ast.exprs.array_trait_type(e), max_depth, enc, lvl)
                    || self
                        .ast
                        .exprs
                        .array_trait(e)
                        .dim
                        .is_some_and(|d| self.expr_names_enclosing(d, max_depth, enc, lvl))
            }
            ExprKind::OffsetOfExpr => {
                self.ast
                    .exprs
                    .offsetof_designator(e)
                    .is_some_and(|(t, _)| self.type_names_enclosing(t, max_depth, enc, lvl))
                    || self.ast.exprs.cold.offsetof_pattern.get(e).is_some_and(|(t, comps)| {
                        self.type_names_enclosing(*t, max_depth, enc, lvl)
                            || comps.iter().any(|c| {
                                matches!(
                                    *c,
                                    OffsetofComponent::Index { index, .. }
                                    if self.expr_names_enclosing(index, max_depth, enc, lvl)
                                )
                            })
                    })
            }
            ExprKind::CompoundLiteralExpr => self.type_names_enclosing(
                self.ast.exprs.compound_literal_written_type(e),
                max_depth,
                enc,
                lvl,
            ),
            ExprKind::CXXUnresolvedConstructExpr => self.type_names_enclosing(
                self.ast.exprs.unresolved_construct_type(e),
                max_depth,
                enc,
                lvl,
            ),
            ExprKind::CXXNewExpr => {
                self.type_names_enclosing(
                    self.ast.exprs.new_extra(e).allocated_ty,
                    max_depth,
                    enc,
                    lvl,
                ) || self
                    .ast
                    .exprs
                    .cast_written_type(e)
                    .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl))
            }
            ExprKind::CXXReflectExpr
                if n.aux() != kiln_ast::reflect::Reflectee::DEPENDENT_NAME_TAG =>
            {
                matches!(
                    self.ast.reflect_operand(e),
                    kiln_ast::reflect::Reflectee::Type(t)
                        if self.type_names_enclosing(t, max_depth, enc, lvl)
                )
            }
            ExprKind::GenericSelectionExpr => {
                matches!(
                    self.ast.exprs.generic_control(e, &self.ast.lists),
                    GenericControl::Type(t, _) if self.type_names_enclosing(t, max_depth, enc, lvl)
                ) || self.ast.exprs.generic_assocs(e, &self.ast.lists).into_iter().any(|a| {
                    a.ty.is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl))
                        || self.expr_names_enclosing(a.expr, max_depth, enc, lvl)
                })
            }
            ExprKind::CXXPseudoDestructorExpr => {
                let (_, _, dty) = self.ast.exprs.pseudo_destructor(e);
                self.type_names_enclosing(dty, max_depth, enc, lvl)
                    || self
                        .ast
                        .templates
                        .pseudo_dtor_first
                        .get(e)
                        .is_some_and(|&(t, _)| self.type_names_enclosing(t, max_depth, enc, lvl))
            }
            k if k.is_cast() => self
                .ast
                .exprs
                .cast_written_type(e)
                .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl)),
            ExprKind::LambdaExpr => {
                return self.lambda_names_enclosing(e, max_depth, enc, lvl);
            }
            ExprKind::StmtExpr => {
                self.stmt_names_enclosing(self.ast.exprs.stmt_expr_body(e), max_depth, enc, lvl)
            }
            ExprKind::RequiresExpr => {
                let Some(rq) = self.ast.requires_of(e) else { return false };
                let param_hit = self.ast.lists.iter::<DeclId>(rq.params).any(|p| {
                    self.ast
                        .decls
                        .get(p)
                        .ty()
                        .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl))
                });
                let req_hit = self.ast.templates.requirements(rq).iter().any(|r| match *r {
                    Requirement::Simple(x) | Requirement::Nested(x) => {
                        self.expr_names_enclosing(x, max_depth, enc, lvl)
                    }
                    Requirement::Compound { expr, constraint, .. } => {
                        self.expr_names_enclosing(expr, max_depth, enc, lvl)
                            || constraint
                                .is_some_and(|c| self.expr_names_enclosing(c, max_depth, enc, lvl))
                    }
                    Requirement::Type(t, _) => self.type_names_enclosing(t, max_depth, enc, lvl),
                });
                return param_hit || req_hit;
            }
            _ => false,
        };
        if hit
            || self
                .ast
                .exprs
                .conv_written_type(e)
                .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl))
        {
            return true;
        }
        if self
            .ast
            .exprs
            .children(e, &self.ast.lists)
            .into_iter()
            .any(|k| self.expr_names_enclosing(k, max_depth, enc, lvl))
        {
            return true;
        }
        self.type_names_enclosing(n.ty(), max_depth, enc, lvl)
    }

    /// Walks a `LambdaExpr`'s captures, call-operator signature (template
    /// parameters, constraints, default arguments, parameters, default
    /// arguments, return type, exception specification, trailing requires),
    /// and body statements for references to an enclosing template
    /// (`requires ([]{ return sizeof(T); }() > 0)`).
    ///
    /// Called directly as a terminal arm of `expr_names_enclosing` (without
    /// falling through to `children`) and walks only the call operator's
    /// return type / `noexcept(...)` (not the full function type) so each
    /// capture initializer and parameter type is visited once, keeping nested
    /// lambdas linear.
    fn lambda_names_enclosing(
        &self,
        e: kiln_ast::ExprId,
        max_depth: u32,
        enc: &[DeclId],
        lvl: u32,
    ) -> bool {
        let lam = self.ast.exprs.lambda(e);
        let cap_hit =
            match lam.inits {
                Some(inits) => {
                    self.ast
                        .lists
                        .iter::<kiln_ast::ExprId>(inits)
                        .any(|i| self.expr_names_enclosing(i, max_depth, enc, lvl))
                        || lam.captures.iter().any(|c| {
                            c.init
                                && c.var.is_some_and(|v| {
                                    self.ast.decls.get(v).ty().is_some_and(|t| {
                                        self.type_names_enclosing(t, max_depth, enc, lvl)
                                    })
                                })
                        })
                }
                None => lam.captures.iter().any(|c| {
                    c.var.is_some_and(|v| {
                        self.ast
                            .decls
                            .get(v)
                            .ty()
                            .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl))
                            || (c.init
                                && self.ast.decls.var(v).and_then(|vd| vd.init).is_some_and(|i| {
                                    self.expr_names_enclosing(i, max_depth, enc, lvl)
                                }))
                    })
                }),
            };
        if cap_hit {
            return true;
        }
        if let Some(op) = lam.call_op {
            if let Some(mut op_ty) = self.ast.decls.get(op).ty() {
                for _ in 0..=16 {
                    match self.ast.types.view(op_ty.ty()) {
                        TypeView::Attributed { modified: x, .. }
                        | TypeView::Paren(x)
                        | TypeView::ExtQual { base: x, .. } => op_ty = x,
                        TypeView::Function(p) => {
                            if self.type_names_enclosing(p.ret(), max_depth, enc, lvl)
                                || matches!(
                                    self.ast.types.exc_spec(&p),
                                    kiln_ast::types::ExcSpec::NoexceptExpr { expr, .. }
                                    if self.expr_names_enclosing(expr, max_depth, enc, lvl)
                                )
                            {
                                return true;
                            }
                            break;
                        }
                        _ => break,
                    }
                }
            }
            if let Some(f) = self.ast.decls.function(op)
                && self.ast.lists.iter::<DeclId>(f.params).any(|p| {
                    self.ast
                        .decls
                        .get(p)
                        .ty()
                        .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl))
                        || self
                            .ast
                            .decls
                            .param(p)
                            .and_then(|pd| pd.default_arg)
                            .is_some_and(|d| self.expr_names_enclosing(d, max_depth, enc, lvl))
                })
            {
                return true;
            }
            if let Some(tmpl) = self.ast.described_template(op)
                && let Some(tpl) = self.ast.template_info(tmpl).map(|i| i.params)
                && self.template_param_list_names_enclosing(tpl, max_depth, enc, lvl)
            {
                return true;
            }
            if self
                .ast
                .templates
                .trailing_requires
                .get(op)
                .is_some_and(|&r| self.expr_names_enclosing(r, max_depth, enc, lvl))
            {
                return true;
            }
        }
        lam.body.is_some_and(|b| self.stmt_names_enclosing(b, max_depth, enc, lvl))
    }

    #[allow(clippy::too_many_lines, reason = "one arm per StmtKind")]
    fn stmt_names_enclosing(
        &self,
        s: kiln_ast::StmtId,
        max_depth: u32,
        enc: &[DeclId],
        lvl: u32,
    ) -> bool {
        use kiln_ast::stmt::StmtKind;
        if lvl > 256 {
            return false;
        }
        let lvl = lvl + 1;
        let st = self.ast.stmts.get(s);
        match st.kind() {
            StmtKind::CompoundStmt => self
                .ast
                .lists
                .iter::<kiln_ast::StmtId>(self.ast.stmts.compound_body(s))
                .any(|sub| self.stmt_names_enclosing(sub, max_depth, enc, lvl)),
            StmtKind::ExprStmt => {
                self.expr_names_enclosing(self.ast.stmts.expr_stmt_expr(s), max_depth, enc, lvl)
            }
            StmtKind::ReturnStmt => self
                .ast
                .stmts
                .return_value(s)
                .is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl)),
            StmtKind::CoreturnStmt => self
                .ast
                .stmts
                .coreturn_operand(s)
                .is_some_and(|e| self.expr_names_enclosing(e, max_depth, enc, lvl)),
            StmtKind::DeclStmt => {
                self.ast.lists.iter::<DeclId>(self.ast.stmts.decl_stmt_decls(s)).any(|d| {
                    self.ast
                        .decls
                        .get(d)
                        .ty()
                        .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl))
                        || self
                            .ast
                            .decls
                            .var(d)
                            .and_then(|v| v.init)
                            .is_some_and(|i| self.expr_names_enclosing(i, max_depth, enc, lvl))
                })
            }
            StmtKind::IfStmt => {
                let d = self.ast.stmts.if_data(s);
                d.init.is_some_and(|x| self.stmt_names_enclosing(x, max_depth, enc, lvl))
                    || d.cond.is_some_and(|x| self.expr_names_enclosing(x, max_depth, enc, lvl))
                    || d.then.is_some_and(|x| self.stmt_names_enclosing(x, max_depth, enc, lvl))
                    || d.els.is_some_and(|x| self.stmt_names_enclosing(x, max_depth, enc, lvl))
            }
            StmtKind::SwitchStmt => {
                let d = self.ast.stmts.switch_data(s);
                d.init.is_some_and(|x| self.stmt_names_enclosing(x, max_depth, enc, lvl))
                    || self.expr_names_enclosing(d.cond, max_depth, enc, lvl)
                    || self.stmt_names_enclosing(d.body, max_depth, enc, lvl)
            }
            StmtKind::CaseStmt => {
                let d = self.ast.stmts.case_data(s);
                self.expr_names_enclosing(d.lhs, max_depth, enc, lvl)
                    || d.rhs.is_some_and(|x| self.expr_names_enclosing(x, max_depth, enc, lvl))
                    || self.stmt_names_enclosing(d.sub, max_depth, enc, lvl)
            }
            StmtKind::DefaultStmt => {
                self.stmt_names_enclosing(self.ast.stmts.default_sub(s), max_depth, enc, lvl)
            }
            StmtKind::WhileStmt | StmtKind::DoStmt | StmtKind::ForStmt => {
                let d = self.ast.stmts.loop_data(s);
                d.init.is_some_and(|x| self.stmt_names_enclosing(x, max_depth, enc, lvl))
                    || d.cond.is_some_and(|x| self.expr_names_enclosing(x, max_depth, enc, lvl))
                    || d.inc.is_some_and(|x| self.expr_names_enclosing(x, max_depth, enc, lvl))
                    || d.body.is_some_and(|x| self.stmt_names_enclosing(x, max_depth, enc, lvl))
            }
            StmtKind::CXXForRangeStmt => {
                let d = self.ast.stmts.range_for_data(s);
                d.init.is_some_and(|x| self.stmt_names_enclosing(x, max_depth, enc, lvl))
                    || self
                        .ast
                        .decls
                        .var(d.range)
                        .and_then(|v| v.init)
                        .is_some_and(|i| self.expr_names_enclosing(i, max_depth, enc, lvl))
                    || self
                        .ast
                        .decls
                        .get(d.loop_var)
                        .ty()
                        .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl))
                    || self.stmt_names_enclosing(d.body, max_depth, enc, lvl)
            }
            StmtKind::LabelStmt | StmtKind::AttributedStmt => {
                self.stmt_names_enclosing(self.ast.stmts.sub_stmt(s), max_depth, enc, lvl)
            }
            StmtKind::CXXTryStmt => {
                self.stmt_names_enclosing(self.ast.stmts.try_block(s), max_depth, enc, lvl)
                    || self
                        .ast
                        .lists
                        .iter::<kiln_ast::StmtId>(self.ast.stmts.try_handlers(s))
                        .any(|h| self.stmt_names_enclosing(h, max_depth, enc, lvl))
            }
            StmtKind::CXXCatchStmt => {
                self.ast
                    .stmts
                    .catch_var(s)
                    .and_then(|v| self.ast.decls.get(v).ty())
                    .is_some_and(|t| self.type_names_enclosing(t, max_depth, enc, lvl))
                    || self.stmt_names_enclosing(self.ast.stmts.catch_block(s), max_depth, enc, lvl)
            }
            _ => false,
        }
    }

    /// [`Sema::declare_friend`]: true (after reporting it) if a friend
    /// declarator's type is not a function type, or contains an
    /// unexpanded pack ([temp.variadic]/12: `friend void f(Ts);`, which
    /// clang reports at the declarator-id).
    fn friend_fn_type_invalid(&mut self, ty: QualType, d: &Declarator) -> bool {
        if !self.ast.types.is_function(ty) {
            if !self.is_error_type(ty) {
                self.error(DiagId::sema_friend_not_class_or_fn, d.name_loc());
            }
            return true;
        }
        self.diagnose_unexpanded_pack(PackOperand::Type(ty), "friend declaration", d.name_loc())
    }

    /// [class.friend]/6: a function defined in a friend declaration is
    /// named by an unqualified name. `Some(dependent)` when `d` is a
    /// qualified friend function definition being parsed, `dependent`
    /// when its nested-name-specifier is (clang reports a dependent one
    /// at once and a non-dependent one once the friend matched).
    fn qualified_friend_def(&self, d: &Declarator) -> Option<bool> {
        let n = d.qualifier_nns.filter(|_| self.templ.fn_def_next && self.inst.stack.is_empty())?;
        Some(self.ast.types.nns_flags(n).intersects(kiln_ast::types::TypeFlags::DEPENDENT))
    }

    /// clang's `err_qualified_friend_def` at the start of the
    /// nested-name-specifier (clang 22 prints it without its trailing
    /// `::`, except the global `::`). The declaration goes on as written
    /// (WP-3140).
    fn report_qualified_friend_def(&mut self, d: &Declarator) {
        let Some(n) = d.qualifier_nns else { return };
        let mut spec = self.nns_str(n);
        if self.clang_compat >= 22 && spec.len() > 2 && spec.ends_with("::") {
            spec.truncate(spec.len() - 2);
        }
        let at = if d.id_qual.is_valid() { d.id_qual } else { d.name_loc() };
        let e = self.diag(DiagId::sema_qualified_friend_def, at).arg(spec);
        self.emit(e);
    }

    /// The written nested-name-specifier of a friend type specifier `ty`
    /// (`friend struct m::S;`, `friend m::S;`, `friend class T::Y;`), if any.
    fn type_written_qualifier(&self, ty: QualType) -> Option<NnsId> {
        let mut cur = ty;
        for _ in 0..16 {
            match self.ast.types.view(cur.ty()) {
                TypeView::PackExpansion { pattern, .. } => cur = pattern,
                TypeView::Elaborated { nns: Some(n), .. }
                | TypeView::DependentName { nns: n, .. }
                | TypeView::DependentTemplateSpecialization { nns: n, .. } => return Some(n),
                TypeView::Elaborated { nns: None, named, .. } => cur = named,
                TypeView::TemplateSpecialization { name, .. } => {
                    return match self.ast.types.template_name_view(name) {
                        kiln_ast::types::TemplateName::Qualified { nns, .. } => Some(nns),
                        _ => None,
                    };
                }
                _ => return None,
            }
        }
        None
    }

    /// [`Sema::act_on_friend`]: the befriended function or type, recorded
    /// in the class being defined (`RecordCold.friends` at `}`).
    pub(crate) fn declare_friend(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: Option<&Declarator>,
        friend_loc: Loc,
    ) -> Option<DeclId> {
        let record = self.current_class().map(|c| c.record);
        let qual_nns = match d {
            Some(d) => d.qualifier_nns,
            None => ds.tag_qual_nns.or_else(|| self.type_written_qualifier(base)),
        };
        let fd = self.declare_friend_impl(ds, base, d, friend_loc);
        if let Some(d) = d
            && let Some(owner) = fd.or(record)
        {
            self.adopt_friend_params(d, owner);
            #[cfg(debug_assertions)]
            if let Some(record) = record {
                self.assert_friend_params_owned(d, fd, record);
            }
        }
        let fd = fd?;
        if let Some(nns) = qual_nns {
            self.builder().set_decl_qualifier(fd, nns);
        }
        Some(fd)
    }

    /// Adopts prototype `ParmVar`s of friend declarator `d` that were not
    /// already adopted by a function declaration (`create_params`), assigning
    /// them `owner` (the `Friend` declaration, or the befriending class on
    /// error recovery) so none stays owned by a qualifier scope (WP-4018).
    fn adopt_friend_params(&mut self, d: &Declarator, owner: DeclId) {
        for c in &d.chunks {
            if let crate::declspec::Chunk::Function { params, .. } = c {
                for p in params {
                    if let Some(pd) = p.decl
                        && self.unowned_params.remove(&pd)
                    {
                        self.ast.decls.set_param_owner(pd, owner);
                    }
                }
            }
        }
        for &pd in &d.scope_params {
            if self.unowned_params.remove(&pd) {
                self.ast.decls.set_param_owner(pd, owner);
            }
        }
    }

    /// Verifies that every prototype `ParmVar` created by friend declarator
    /// `d` has a valid owner tied to `fd` or the befriending class `record`
    /// (never a namespace or foreign class; WP-4018).
    #[cfg(debug_assertions)]
    fn assert_friend_params_owned(&self, d: &Declarator, fd: Option<DeclId>, record: DeclId) {
        let check = |pd: DeclId| {
            let node = self.ast.decls.get(pd);
            debug_assert_eq!(node.kind(), DeclKind::ParmVar);
            debug_assert!(
                !self.unowned_params.contains(&pd),
                "friend prototype param {pd:?} left in unowned_params"
            );
            let owner = node.ctx().expect("friend prototype param has owner");
            let ok = owner == record
                || fd == Some(owner)
                || (self.kind_of(owner).is_function()
                    && self.ast.decls.lexical_ctx(owner) == Some(record));
            debug_assert!(
                ok,
                "friend prototype param {pd:?} has unexpected owner {owner:?} \
                 ({:?}, lexical {:?}); expected friend {fd:?} or record {record:?}",
                self.kind_of(owner),
                self.ast.decls.lexical_ctx(owner),
            );
        };
        for c in &d.chunks {
            if let crate::declspec::Chunk::Function { params, .. } = c {
                for p in params {
                    if let Some(pd) = p.decl {
                        check(pd);
                    }
                }
            }
        }
        for &pd in &d.scope_params {
            check(pd);
        }
    }

    #[allow(
        clippy::too_many_lines,
        reason = "one step per friend rule, as clang's ActOnFriendFunctionDecl"
    )]
    fn declare_friend_impl(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: Option<&Declarator>,
        friend_loc: Loc,
    ) -> Option<DeclId> {
        let record = self.current_class()?.record;
        let owned = self.friend_tag.take();
        let tag_binding = self.pending_friend_tag_binding.take();
        self.pending_unsupported_friend = false;
        self.pending_qualified_friend = None;
        self.templ.rejected_defaulted_friend_spec = None;
        let Some(d) = d else {
            return self.declare_friend_type(ds, base, record, (owned, tag_binding), friend_loc);
        };
        // Constructor, destructor, conversion and operator names
        // (WP-067a/WP-068b) are still stubs; report them by name.
        // `template<class U> friend void f(U);` ([temp.friend]/1): a
        // friend function template.
        if d.dropped {
            return None;
        }
        // [temp.expl.spec]/1: an explicit specialization is not declared
        // by a friend (`template<> friend void f<0>();`, clang
        // `err_template_spec_decl_friend` at the name; nothing declared).
        if self.templ.explicit_spec.is_some() && self.at_explicit_head() {
            self.templ.explicit_spec = None;
            self.error(DiagId::sema_template_spec_decl_friend, d.name_loc());
            return None;
        }
        // `friend void f(auto);` is an abbreviated friend function
        // template ([dcl.fct]/22): its invented head is the friend's.
        self.finish_invented_head();
        let qualified_def = self.qualified_friend_def(d);
        if qualified_def == Some(true) {
            self.report_qualified_friend_def(d);
        }
        let concrete_qualified_def = qualified_def == Some(false);
        // `template<class T> friend void A<T>::f();` ([temp.friend]/5).
        if let Some(fd) = self.declare_member_friend_fn(ds, base, d, record) {
            return Some(fd);
        }
        let own_head = self.friend_head_is_own(d);
        let head = self.take_template_head_of(if own_head { None } else { d.qualifier }, true);
        // [temp.expl.spec]/15 (clang `err_template_param_list_matches_nontemplate`,
        // diagnosed by the call): a head matching an implicitly
        // instantiated class of the qualifier; nothing is declared.
        if self.templ.head_mismatch {
            return None;
        }
        if self.check_template_in_local_class(true, ds.lead_cxx11.unwrap_or(ds.loc)) {
            return None;
        }
        if let Some((sp, sloc)) = d.special
            && matches!(
                sp,
                SpecialName::Constructor(_)
                    | SpecialName::Destructor(_)
                    | SpecialName::Conversion(_)
            )
            && let Some(class) = d.qualifier
        {
            let fd = self.declare_special_member_friend(ds, base, d, record, class, head, sloc);
            if concrete_qualified_def && fd.is_some() {
                self.report_qualified_friend_def(d);
            }
            return fd;
        }
        // [class.friend]/1, [class.mem.general]/3: a constructor,
        // destructor or conversion function is a member, so a friend names
        // it qualified (clang's "must use a qualified name" error, after
        // the declarator's type checks; nothing declared).
        if let Some((sp, sloc)) = d.special
            && d.qualifier.is_none()
            && let Some(k) = match sp {
                SpecialName::Constructor(_) => Some(0u8),
                SpecialName::Destructor(_) => Some(1),
                SpecialName::Conversion(_) => Some(2),
                _ => None,
            }
        {
            if matches!(sp, SpecialName::Conversion(_)) {
                let ty = self.type_for_declarator_at(base, ds.type_loc.unwrap_or(ds.loc), d);
                let _ = self.drop_invalid_fn_quals(ty, d, false, ds.loc);
            }
            self.templ.cur = None;
            let msg = self.diag(DiagId::sema_friend_special_unqualified, sloc).arg(k);
            self.emit(msg);
            return None;
        }
        let op_d = self.operator_declarator(d);
        let d = op_d.as_ref().unwrap_or(d);
        if self.unsupported_declarator(ds, d) {
            self.templ.cur = None;
            return None;
        }
        let ty = self.type_for_declarator_at(base, ds.type_loc.unwrap_or(ds.loc), d);
        let ty = self.check_qualified_fn_type(ty, ds, d);
        let ty = self.friend_fn_type_attrs(ty, ds, d);
        let Some((name, _)) = d.name else {
            self.templ.cur = None;
            self.error(DiagId::parse_expected_unqualified_id, d.loc);
            return None;
        };
        if self.friend_fn_type_invalid(ty, d) {
            self.templ.cur = None;
            if let Some(sid) = &d.spec_id {
                self.discard_resolved_nttp_exprs(&sid.args);
            }
            return None;
        }
        // [temp.friend], [temp.expl.spec], [over.literal]: a friend
        // literal-operator function declarator with both a template parameter
        // list and template arguments is a function template partial
        // specialization.
        if head.is_some()
            && d.lit_suffix.is_some()
            && d.spec_langle.is_valid()
            && self.ast.types.is_function(ty)
        {
            self.templ.cur = None;
            self.error(DiagId::sema_function_partial_spec, d.name_loc());
            return None;
        }
        if head.is_none()
            && let Some(sid) = &d.spec_id
            && self.kind_of(sid.template) == DeclKind::FunctionTemplate
        {
            let dname = d.fn_decl_name(name);
            return self.declare_friend_spec(record, ds, d, ty, dname);
        }
        if head.is_none()
            && let Some(class) = d.qualifier
        {
            match self.declare_deduced_spec_friend(record, ds, d, ty, d.fn_decl_name(name), class) {
                TemplateSpecFriend::Matched(fd) => return Some(fd),
                TemplateSpecFriend::Rejected => return None,
                TemplateSpecFriend::NoMatch => {}
            }
        }
        if head.is_some() {
            self.mark_pattern_next();
        }
        // An unqualified friend of a local class may redeclare a member
        // of an enclosing local class ([class.friend]/11): declared as
        // if qualified by that class.
        let local = d.qualifier.is_none() && self.is_local_class(record);
        // A definition being parsed (not one instantiated meanwhile).
        let def = self.templ.fn_def_next && self.inst.stack.is_empty();
        let member_d;
        let d = if local && head.is_none() {
            let dname = d.fn_decl_name(name);
            match self.local_friend_member(dname, ty, d.trailing_requires, d.name_loc()) {
                LocalFriendMember::None => d,
                LocalFriendMember::Member(class) => {
                    let mut q = d.clone();
                    q.qualifier = Some(class);
                    member_d = q;
                    &member_d
                }
                LocalFriendMember::Invalid => {
                    self.templ.cur = None;
                    return None;
                }
            }
        } else {
            d
        };
        let f = self.act_on_function(ds, ty, d, name, true, false);
        if concrete_qualified_def && !self.ast.decls.get(f).has(kiln_ast::decl::DeclFlags::INVALID)
        {
            self.report_qualified_friend_def(d);
        }
        // [class.friend]/6: a function may be defined in a friend
        // declaration only of a non-local class (clang
        // `err_friend_def_in_local_class`, for a valid declaration).
        if local && def && !self.ast.decls.get(f).has(kiln_ast::decl::DeclFlags::INVALID) {
            self.error(DiagId::sema_friend_def_in_local_class, d.name_loc());
        }
        if ds.invalid || d.invalid {
            self.invalidate(f);
        }
        if !def && self.inst.stack.is_empty() {
            self.check_constrained_friend_def(f, head, ds, d);
        }
        if self.inst.stack.is_empty() {
            self.check_friend_default_args(f, d, def);
        }
        self.act_on_written_trailing_requires(f, d);
        let mut attrs = ds.attrs.clone();
        attrs.extend(d.attrs.iter().copied());
        // clang `ProcessDeclAttributes` -> `AddPragmaAttributes`: a friend
        // function declaration (a hidden friend included) takes the pushed
        // `#pragma clang attribute` attributes as any function does.
        self.add_pragma_attrs(f, &mut attrs);
        if !attrs.is_empty() {
            if !def {
                // [dcl.attr.annotation]/1.
                self.reject_annotations(
                    &mut attrs,
                    Some("a friend declaration that is not a definition"),
                );
            }
            self.check_decl_attrs(f, &mut attrs);
            let _ = self.builder().attach_attrs(f, &attrs);
        }
        self.note_lost_attrs(f, ds, d);
        if self.has_version_attr(ds, d) {
            // Other declarations of its name are not joined to it (`target`;
            // the other kinds count wherever they are, `fmv_attribute`).
            self.ast.attrs.add_unit_effects(kiln_ast::attr::UnitEffects::ADDRESSES);
        }
        // Read by the attribute checks above only; the redeclaration
        // errors held for them follow (WP-1848).
        self.after_def_prev = None;
        self.release_after_def_held();
        if !def {
            self.check_friend_template_defaults(head);
        }
        let target = self.finish_template_pattern(f).unwrap_or(f);
        if target != f {
            self.note_function_template_region(target, Some(ds), d);
        }
        if d.qualifier.is_none() && d.op_name.is_none() && d.lit_suffix.is_none() {
            self.record_extern_c(name, f);
        }
        if let Some(nns) = d.qualifier_nns {
            self.builder().set_decl_qualifier(f, nns);
        }
        if d.qualifier.is_some() && !local && self.friend_needs_access_check(target) {
            // clang notes a member template at the friend redeclaring it.
            let note_at = head.is_some().then(|| d.name_loc());
            self.check_friend_access_noted(target, d.name_loc(), note_at);
        }
        let fd = self.builder().friend(record, d.name_loc(), FriendTarget::Decl(target));
        if self.in_unnamed_class() {
            let begin = head
                .map(|h| self.ast.templates.param_list(h).template_loc)
                .filter(|l| l.is_valid())
                .or_else(|| self.ast.decls.cold.begin_loc.get(target).copied())
                .unwrap_or(ds.loc);
            if begin.is_valid() {
                let _ = self.ast.decls.cold.begin_loc.insert(fd, begin);
            }
        }
        let first = self.ast.first(target);
        self.push_friend(first);
        // Its written form (spec/ast.md §23): a qualified friend's row, or an
        // unqualified friend with function-relevant decl-specifiers
        // (`constexpr`/`consteval`/`inline`, WP-3732); one matched per
        // specialization names a candidate.
        let pending = self.pending_qualified_friend.take().filter(|p| p.0 == f);
        let rule = if d.qualifier.is_none() {
            FriendBindingRule::InnermostNamespace
        } else if local {
            FriendBindingRule::EnclosingClass
        } else {
            FriendBindingRule::Qualified
        };
        let deferred = pending.is_some_and(|p| p.1)
            || (d.qualifier.is_none() && self.in_templated_class(Some(record)));
        let mut bound = if deferred {
            self.friend_pattern_prev.get(&f).copied().or_else(|| {
                (d.qualifier.is_none() && head.is_some())
                    .then(|| self.pattern_friend_template_candidate(f, target))
                    .flatten()
            })
        } else if self.is_invalid_decl(f) {
            self.ast.prev(f)
        } else {
            Some(target)
        };
        let introduces = !deferred
            && rule == FriendBindingRule::InnermostNamespace
            && bound.is_some()
            && self.ast.prev(f).is_none();
        let qualified_dependent = pending.is_some_and(|p| p.1);
        let unqualified_dependent = (deferred || local)
            && d.qualifier.is_none()
            && !self.is_invalid_decl(f)
            && (head.is_some() || self.ast.types.is_dependent(ty));
        let (specs, _) = friend_decl_specs(ds);
        let dname = d.fn_decl_name(name);
        let qualified_prev = if deferred
            && !def
            && !self.is_invalid_decl(f)
            && d.qualifier.is_some()
            && let Some(h) = head
        {
            self.match_qualified_pattern_friend_template(f, record, d, dname, ty, h)
        } else {
            None
        };
        if d.qualifier_nns.is_some() || !specs.is_empty() || unqualified_dependent {
            let (mut row, spec_locs) = self.friend_form_of(FriendFormKind::Function, ds, d, dname);
            row.heads = self.friend_heads_list(head.as_slice());
            let found = if qualified_dependent {
                row.flags |= FriendFormFlags::DEPENDENT;
                let (candidate, found) = self.friend_fn_candidate(f, d, dname, ty, head);
                let candidate = candidate.or_else(|| qualified_prev.map(|p| self.ast.first(p)));
                row.entity = candidate;
                bound = candidate;
                found
            } else if unqualified_dependent {
                row.flags |= FriendFormFlags::DEPENDENT;
                row.entity = bound.map(|d| self.ast.first(d));
                self.unqualified_friend_function_found(f, dname, local)
            } else {
                None
            };
            if let Some(found) = found {
                row.found = found;
                row.flags |= FriendFormFlags::FOUND_COMPLETE;
            }
            self.record_friend_form(fd, row, spec_locs);
        }
        if let Some((f, _)) = pending {
            self.friend_fn_decls.insert(f, fd);
        }
        if bound.is_none()
            && let Some(p) = qualified_prev
        {
            bound = Some(self.ast.first(p));
        }
        self.write_friend_binding(
            fd,
            FriendBinding {
                rule,
                bound,
                via: None,
                introduces,
                deferred_to_instantiation: deferred && bound.is_none() && !self.is_invalid_decl(f),
            },
        );
        // A friend of a templated class that resolves to an existing entity
        // (unqualified, or a qualified friend function template naming a
        // non-dependent declaration whose signature, head, and constraints do
        // not depend on the enclosing template's parameters; [temp.friend]/1,
        // [dcl.meaning]/1) stays off that entity's chain, but its entity is
        // that one from now on (`Ast::link_pattern_friend`, spec/ast.md §4.4;
        // WP-5134, WP-5193). Bound to none, an unqualified non-template friend
        // redeclares the entity an earlier such friend of a templated class
        // declared first. A friend definition (a body, `= delete` or
        // `= default`) keeps an entity of its own: it defines the function
        // only in the specializations that instantiate it. A friend of a
        // non-templated class, an instantiated one included, declares the
        // function in its namespace now, as a declaration outside any class
        // does (`link_after_pattern_friend_fn`).
        let linkable = d.qualifier.is_none() && !self.is_invalid_decl(f);
        if deferred && def {
            let _ = self.templ.pattern_friend_fn_defs.insert(f);
        } else if deferred && linkable {
            let prev = bound
                .or_else(|| if head.is_none() { self.earlier_pattern_friend_fn(f) } else { None });
            if let Some(p) = prev {
                self.ast.link_pattern_friend(target, p);
            }
        } else if deferred && let Some(p) = qualified_prev {
            self.ast.link_pattern_friend(target, p);
        } else if !deferred && !local && linkable {
            self.link_after_pattern_friend_fn(target);
        }
        Some(fd)
    }

    /// `friend A::A(int);`, `friend A::~A();`, `friend A::operator int();`
    /// ([class.friend]/4, [temp.friend]/1): a constructor, destructor or
    /// conversion function of class `class` befriended by `record`. The
    /// member is found by its name in `class` and matched by type, as an
    /// out-of-line declaration is ([class.mfct]/3): a non-template member
    /// first, else the specialization of a member template deduced from
    /// the type ([temp.friend]/1.2, [temp.deduct.decl]); no match is
    /// "friend declaration of 'A' does not match any declaration in 'A'".
    /// The befriended member must be accessible ([class.friend]/9).
    ///
    /// A templated or dependent class, or a dependent type, cannot be
    /// matched in the template definition: the friend keeps its type and
    /// a [`SpecialFriend`] entry, matched in each specialization
    /// (WP-1507). A friend template (`head`, `template<class U> friend
    /// Z::Z(U);`) befriends the member template whose head and type are
    /// equivalent ([temp.friend]/1, [temp.over.link]/6; WP-1513).
    #[allow(clippy::too_many_arguments, reason = "the friend's parts as declare_friend has them")]
    fn declare_special_member_friend(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: &Declarator,
        record: DeclId,
        class: DeclId,
        head: Option<TemplateParamListId>,
        sloc: Loc,
    ) -> Option<DeclId> {
        let ty = self.type_for_declarator_at(base, ds.type_loc.unwrap_or(ds.loc), d);
        self.templ.cur = None;
        let (sp, _) = d.special?;
        // [class.dtor]/1: a destructor is not a template, a friend one
        // either (clang `err_destructor_template`).
        if head.is_some() && matches!(sp, SpecialName::Destructor(_)) {
            self.error(DiagId::sema_destructor_template, sloc);
            return None;
        }
        if !self.ast.types.is_function(ty) {
            self.error(DiagId::parse_expected_unqualified_id, sloc);
            return None;
        }
        let ty = match sp {
            SpecialName::Constructor(_) => self.rebuild_fn_type(ty, QualType::VOID, None, true),
            SpecialName::Destructor(n) => {
                if !self.is_dependent_ctx(class)
                    && !self.dtor_name_matches(class, n, Some(class), sloc)
                {
                    return None;
                }
                self.rebuild_fn_type(ty, QualType::VOID, Some(&[]), true)
            }
            SpecialName::Conversion(t) => self.rebuild_fn_type(ty, t, None, false),
            _ => return None,
        };
        let at = d.name_loc();
        if let Some(l) = ds.constinit {
            // [dcl.constinit]/1: only on variables (clang
            // `err_constinit_non_variable`; WP-3732).
            self.error(DiagId::sema_constinit_non_var, l);
        }
        let constexpr = friend_decl_specs(ds).0.constexpr_kind();
        let kind = match sp {
            SpecialName::Constructor(_) => SpecialFriendKind::Ctor,
            SpecialName::Destructor(_) => SpecialFriendKind::Dtor,
            _ => SpecialFriendKind::Conversion,
        };
        // A class of a template (`Z<T>::` outside `Z` names `Z`'s pattern
        // when the parameters line up) is matched in each specialization.
        let templated_class =
            self.kind_of(class) == DeclKind::CXXRecord && self.in_dependent_class(class);
        let concrete = !templated_class && !self.is_dependent_ctx(class);
        if let Some(h) = head
            && concrete
        {
            // [class.friend]/4: a friend template naming a member template
            // that does not exist (clang `err_qualified_friend_no_match`,
            // without notes). Not in a templated class, whose friend's
            // parameters are one level deeper than the member's: clang
            // matches those by depth (rejecting a valid conversion
            // function template), kiln befriends nothing.
            let t = self.match_special_template(class, kind, ty, h);
            if self.in_dependent_class(record) {
                let fd = self.befriend_matched_template(record, t, ty, at);
                self.record_special_friend_form(fd, ds, d, (kind, head), None);
                return Some(fd);
            }
            let Some(t) = t else {
                let def = self.ast.definition(class).unwrap_or(class);
                let name = self.special_friend_name(def, kind, ty);
                let fname = self.decl_name_str(name);
                let msg = self
                    .diag(DiagId::sema_friend_def_no_match, at)
                    .arg(fname)
                    .arg(self.qualifier_desc(def));
                self.emit(msg);
                return None;
            };
            // [class.friend]/9: it must be accessible.
            if self.inst.stack.is_empty()
                && !self.ast.decls.get(t).has(kiln_ast::decl::DeclFlags::INVALID)
            {
                self.check_friend_access_noted(t, at, Some(at));
            }
            if !self.ast.decls.get(t).has(kiln_ast::decl::DeclFlags::INVALID) {
                self.check_friend_constexpr_redecl(t, constexpr, at);
            }
            let fd = self.befriend_matched_template(record, Some(t), ty, at);
            self.record_special_friend_form(fd, ds, d, (kind, head), None);
            return Some(fd);
        }
        let per_spec = !concrete || self.ast.types.is_dependent(ty);
        let def = self.templ.fn_def_next && self.inst.stack.is_empty();
        if per_spec && head.is_none() && !def && !self.check_friend_spec_written(ds, d, None) {
            return None;
        }
        if head.is_some() || per_spec {
            return Some(self.befriend_special_per_spec(record, ds, d, (kind, head), class, ty));
        }
        let fd = self.befriend_special_member_inner(
            record,
            class,
            (kind, Some(constexpr)),
            ty,
            at,
            SpecialFriendChecks { late_exc: d.late_noexcept.is_some(), access: true },
        )?;
        if !def {
            let member = match self.ast.decls.friend_target(fd) {
                FriendTarget::Decl(m) => Some(m),
                FriendTarget::Type { .. } => None,
            };
            let _ = self.check_friend_spec_written(ds, d, member);
        }
        self.record_special_friend_form(fd, ds, d, (kind, None), None);
        Some(fd)
    }

    /// The friend `d` of special member `kind` (own head `head`) of `class`
    /// that is matched in each specialization of the class template it is
    /// in, by its type `ty`.
    fn befriend_special_per_spec(
        &mut self,
        record: DeclId,
        ds: &DeclSpec,
        d: &Declarator,
        (kind, head): (SpecialFriendKind, Option<TemplateParamListId>),
        class: DeclId,
        ty: QualType,
    ) -> DeclId {
        let at = d.name_loc();
        // A member of the current instantiation (`friend M::M(T);`
        // for a member class `M`) also befriends the pattern's member,
        // for the access checks in the template definition.
        let pattern = if self.kind_of(class) != DeclKind::CXXRecord {
            None
        } else if let Some(h) = head {
            self.match_special_template(class, kind, ty, h)
        } else {
            self.match_special_member(class, kind, ty, at, false).ok()
        };
        // The friend keeps its type, matched per specialization from
        // its row (spec/ast.md §23); the pattern's member is its
        // candidate.
        let fd = self.builder().friend(record, at, FriendTarget::Type { ty, owned_tag: None });
        if let Some(p) = pattern {
            let first = self.ast.first(p);
            self.push_friend(first);
        }
        let entity = pattern.map(|p| self.ast.first(p));
        self.record_friend_binding(fd, FriendBindingRule::Qualified, entity, false);
        self.record_special_friend_form(fd, ds, d, (kind, head), Some(PerSpec(entity)));
        fd
    }

    /// The row of special member friend `fd` of `kind` with own head
    /// `head` (spec/ast.md §23): matched per specialization when
    /// `per_spec` is given, which holds its candidate.
    fn record_special_friend_form(
        &mut self,
        fd: DeclId,
        ds: &DeclSpec,
        d: &Declarator,
        (kind, head): (SpecialFriendKind, Option<TemplateParamListId>),
        per_spec: Option<PerSpec>,
    ) {
        // The member's own name (a constructor's, destructor's or
        // conversion function's); the name as written when no member is
        // known yet.
        let named = match self.ast.decls.friend_target(fd) {
            FriendTarget::Decl(t) => Some(t),
            FriendTarget::Type { .. } => per_spec.and_then(|p| p.0),
        };
        let name = match named {
            Some(t) => self.ast.decls.get(t).name(),
            None => d.name.map_or(DeclName::EMPTY, |n| DeclName::ident(n.0)),
        };
        let (mut row, spec_locs) = self.friend_form_of(kind.form_kind(), ds, d, name);
        row.heads = self.friend_heads_list(head.as_slice());
        if let Some(PerSpec(e)) = per_spec {
            row.flags |= FriendFormFlags::DEPENDENT;
            row.entity = e;
        }
        self.record_friend_form(fd, row, spec_locs);
    }

    /// The special member `kind` of `class` whose type is `ty` befriended
    /// by `record` at `at`: a non-template member first, else the
    /// specialization of a member template deduced from the type
    /// ([temp.friend]/1.2, [temp.deduct.decl]); no match is "friend
    /// declaration of 'A' does not match any declaration in 'A'", with
    /// clang's candidate notes. The befriended member must be accessible
    /// ([class.friend]/9), and the friend is a redeclaration: its
    /// exception specification ([except.spec]/5) and then its `constexpr`
    /// or `consteval` specifier `cx` ([dcl.constexpr]/1) match the
    /// member's, an implicitly-declared one's included (clang
    /// `MergeFunctionDecl`), unless the member is a specialization of a
    /// member template, which is not compared (WP-5928). `cx` is None per
    /// specialization, where clang compares a dependent friend with the
    /// member inconsistently. Also each specialization's match of a
    /// [`SpecialFriend`] (`templ/subst/decls.rs` `friend_decl`).
    pub(crate) fn befriend_special_member(
        &mut self,
        record: DeclId,
        class: DeclId,
        (kind, cx): (SpecialFriendKind, Option<ConstexprKind>),
        ty: QualType,
        at: Loc,
        dependent_class: bool,
    ) -> Option<DeclId> {
        let checks = SpecialFriendChecks { late_exc: false, access: !dependent_class };
        self.befriend_special_member_inner(record, class, (kind, cx), ty, at, checks)
    }

    fn befriend_special_member_inner(
        &mut self,
        record: DeclId,
        class: DeclId,
        (kind, cx): (SpecialFriendKind, Option<ConstexprKind>),
        ty: QualType,
        at: Loc,
        checks: SpecialFriendChecks,
    ) -> Option<DeclId> {
        let (found, name) = match self.match_special_member(class, kind, ty, at, true) {
            Ok(target) => {
                // The member itself, not a redeclaration, so checked in a
                // class template's definition too (clang).
                if checks.access {
                    self.check_friend_spec_access(target, at);
                }
                let missing_exc =
                    !checks.late_exc && self.check_friend_exc_spec(target, kind, ty, at);
                if let Some(cx) = cx
                    && !missing_exc
                    && self.friend_specifier_compared(target)
                    && !self.ast.decls.get(target).has(kiln_ast::decl::DeclFlags::INVALID)
                {
                    self.check_friend_constexpr_redecl(target, cx, at);
                }
                let fd = self.builder().friend(record, at, FriendTarget::Decl(target));
                self.record_friend_binding(fd, FriendBindingRule::Qualified, Some(target), false);
                if self.ast.types.has_written_exprs(ty) {
                    self.builder().set_written_decl_type(fd, ty);
                }
                let first = self.ast.first(target);
                self.push_friend(first);
                return Some(fd);
            }
            Err(x) => x,
        };
        let def = self.ast.definition(class).unwrap_or(class);
        let fname = self.decl_name_str(name);
        let msg = self
            .diag(DiagId::sema_friend_def_no_match, at)
            .arg(fname)
            .arg(self.qualifier_desc(def));
        let msg = self.with_friend_candidate_notes(msg, &found, ty);
        self.emit(msg);
        None
    }

    /// [except.spec]/5: a friend declaration `ty` of constructor,
    /// destructor or conversion function `target` redeclares it, so its
    /// exception specification is checked as an out-of-line
    /// redeclaration's ([`Sema::check_special_redecl_exc`], clang
    /// `CheckEquivalentExceptionSpec` through `MergeFunctionDecl`): one
    /// written without a specification is potentially throwing (a
    /// destructor's is the implicit one, [except.spec]/8), a written one
    /// must match, and `-Wimplicit-exception-spec-mismatch` notes an
    /// implicit specification on one side only. Whether the "missing
    /// exception specification" error was given, after which clang does
    /// not check `constexpr` agreement (it does after a mismatch).
    pub(super) fn check_friend_exc_spec(
        &mut self,
        target: DeclId,
        kind: SpecialFriendKind,
        ty: QualType,
        at: Loc,
    ) -> bool {
        if self.ast.decls.get(target).has(kiln_ast::decl::DeclFlags::INVALID) {
            return false;
        }
        self.resolve_exc_for_type(target, at);
        let Some(pty) = self.declared_fn_type(target) else { return false };
        let name = self.decl_name(target);
        let missing = kind != SpecialFriendKind::Dtor
            && self.written_exc_spec(ty) == kiln_ast::types::ExcSpec::None;
        let error = self
            .check_special_redecl_exc(
                (target, pty, ty),
                kind == SpecialFriendKind::Dtor,
                (at, &name, None),
            )
            .1;
        missing && error
    }

    /// [except.spec]/4: the exception specification of `ty`, the type of a
    /// friend at `loc`, against the one of the function `target`, a
    /// specialization or not, that an instantiation matched the friend to
    /// ([`Self::instantiate_deduced_spec_friend`]).
    pub(crate) fn compare_rematched_friend_exc(&mut self, target: DeclId, ty: QualType, loc: Loc) {
        if self.is_function_spec(target) {
            let _ = self.check_spec_exc_spec(target, ty, loc, None);
            return;
        }
        self.resolve_exc_for_type(target, loc);
        if let Some(pty) = self.declared_fn_type(target) {
            let name = self.decl_name(target);
            let _ = self.check_special_redecl_exc((target, pty, ty), false, (loc, &name, None));
        }
    }

    /// [dcl.constexpr]/1: a friend redeclaring function, function template, or
    /// special member `target` with the `constexpr` or `consteval` specifier
    /// `cx` agrees with it; an implicitly-declared or defaulted member that is
    /// constexpr counts as declared so (clang `err_constexpr_redecl_mismatch`;
    /// GCC does not check friend special members; clang skips dependent
    /// special-member friends). A friend that names a function template
    /// specialization is compared only as
    /// [`Self::friend_specifier_compared`] says.
    fn check_friend_constexpr_redecl(&mut self, target: DeclId, cx: ConstexprKind, at: Loc) {
        let target = self.pattern_of(target).unwrap_or(target);
        let ok = self.fn_spec(target).constexpr_kind();
        if ok == cx {
            return;
        }
        // clang names a specialization with its arguments (`f<int>`).
        let name = if self.ast.spec_info(target).is_some() {
            self.unqualified_decl_name(target)
        } else {
            self.decl_name(target)
        };
        let msg = self
            .diag(DiagId::sema_constexpr_redecl_mismatch, at)
            .arg(cx as u8)
            .arg(name)
            .arg(ok as u8);
        let msg = self.note_prev(msg, target, false);
        self.emit(msg);
    }

    /// Whether a friend's `constexpr` or `consteval` is compared with those
    /// of the function `target` it names ([dcl.constexpr]/1). A friend that
    /// names a function template specialization is not: [temp.friend]/8
    /// forbids it the specifier, so it cannot repeat the template's, and one
    /// that writes it all the same is accepted, as in clang and GCC. It
    /// neither gives the specialization a specifier nor takes one away
    /// (WP-5928; libstdc++'s `<experimental/simd>` relies on that). The
    /// exception is an explicit specialization declared before the friend of
    /// a class that is no part of a template: there clang and GCC follow
    /// [dcl.constexpr]/1 against /8 and reject a friend that differs.
    fn friend_specifier_compared(&self, target: DeclId) -> bool {
        self.ast.spec_info(target).is_none_or(|(_, info)| {
            info.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
                && !self.in_template()
                && self.inst.stack.is_empty()
        })
    }

    /// `template<class U> friend Z::Z(U);` in `record`: befriends the
    /// member template of `class` of kind `kind` whose head is
    /// equivalent to `head` and whose type is `ty` ([temp.friend]/1),
    /// so every specialization of it. None matching befriends nothing.
    /// Also each specialization's match of a [`SpecialFriend`] with a
    /// head, checking `[dcl.constexpr]/1` against `cx` (WP-3732).
    pub(crate) fn befriend_special_template(
        &mut self,
        record: DeclId,
        class: DeclId,
        (kind, cx): (SpecialFriendKind, ConstexprKind),
        ty: QualType,
        head: TemplateParamListId,
        at: Loc,
    ) -> DeclId {
        let t = self.match_special_template(class, kind, ty, head);
        if let Some(t) = t
            && !self.ast.decls.get(t).has(kiln_ast::decl::DeclFlags::INVALID)
        {
            self.check_friend_constexpr_redecl(t, cx, at);
        }
        self.befriend_matched_template(record, t, ty, at)
    }

    /// The friend of [`Sema::befriend_special_template`] once matched.
    fn befriend_matched_template(
        &mut self,
        record: DeclId,
        t: Option<DeclId>,
        ty: QualType,
        at: Loc,
    ) -> DeclId {
        let Some(t) = t else {
            let fd = self.builder().friend(record, at, FriendTarget::Type { ty, owned_tag: None });
            self.record_friend_binding(fd, FriendBindingRule::Qualified, None, false);
            return fd;
        };
        let fd = self.builder().friend(record, at, FriendTarget::Decl(t));
        self.record_friend_binding(fd, FriendBindingRule::Qualified, Some(t), false);
        if self.ast.types.has_written_exprs(ty) {
            self.builder().set_written_decl_type(fd, ty);
        }
        let first = self.ast.first(t);
        self.push_friend(first);
        fd
    }

    /// The name a special member friend of kind `kind` and type `ty` of
    /// class `def` declares.
    fn special_friend_name(
        &mut self,
        def: DeclId,
        kind: SpecialFriendKind,
        ty: QualType,
    ) -> DeclName {
        let canon = self.ast.types.canonical(self.class_type(def)).ty();
        match kind {
            SpecialFriendKind::Ctor => self.ast.names.constructor(canon),
            SpecialFriendKind::Dtor => self.ast.names.destructor(canon),
            SpecialFriendKind::Conversion => {
                let ret = self
                    .ast
                    .types
                    .proto(ty)
                    .map_or(QualType::ERROR, kiln_ast::types::FuncProto::ret);
                self.ast.names.conversion(self.ast.types.canonical(ret))
            }
        }
    }

    /// The member template of `class` of kind `kind` with a head
    /// equivalent to `head` and type `ty` ([temp.over.link]/6).
    fn match_special_template(
        &mut self,
        class: DeclId,
        kind: SpecialFriendKind,
        ty: QualType,
        head: TemplateParamListId,
    ) -> Option<DeclId> {
        let def = self.ast.definition(class).unwrap_or(class);
        let canon = self.ast.types.canonical(self.class_type(def)).ty();
        let candidates = match kind {
            SpecialFriendKind::Conversion => self.conversion_templates_of(def),
            SpecialFriendKind::Ctor | SpecialFriendKind::Dtor => {
                let name = if kind == SpecialFriendKind::Ctor {
                    self.ast.names.constructor(canon)
                } else {
                    self.ast.names.destructor(canon)
                };
                let found: Vec<DeclId> = self.ast.lookup_local(def, name).iter().collect();
                self.function_templates_in(&found)
            }
        };
        candidates.into_iter().find(|&t| {
            let own = self.ast.template_info(t).map(|i| i.params);
            let pty = self.pattern_of(t).and_then(|p| self.ast.decls.get(p).ty());
            match (own, pty) {
                (Some(own), Some(pty)) if self.same_ignoring_exc_spec(pty, ty) => {
                    if self.heads_equivalent(own, head) {
                        true
                    } else if self.heads_same_constraint_slots(own, head)
                        && let Some(old_depth) =
                            self.pending_friend_cmp.as_ref().map(|p| p.old_depth)
                    {
                        let target_depth = self.ast.templates.param_list(own).depth;
                        let shift = kiln_ast::types::DepthShift::new(target_depth, old_depth);
                        let roots = self.collect_pending_friend_constraints();
                        let decl_map = self
                            .pending_friend_cmp
                            .as_ref()
                            .map(|p| self.collect_enclosing_decl_remap(&p.pairs, &roots))
                            .unwrap_or_default();
                        let remap = kiln_ast::types::ProfileRemap { decls: &decl_map, parms: &[] };
                        if (shift.is_active() || !remap.is_empty())
                            && self.heads_equivalent_constraints_shifted_remapped(
                                own, head, shift, remap,
                            )
                        {
                            true
                        } else if self.pending_friend_cmp_needs_subst(&decl_map, &[])
                            && self.constraints_shape_compatible(Some(own), None, Some(head), None)
                        {
                            self.ensure_friend_cmp_constraints();
                            self.heads_equivalent(own, head)
                        } else {
                            false
                        }
                    } else {
                        false
                    }
                }
                _ => false,
            }
        })
    }

    /// The special member `kind` of `class` of type `ty`
    /// ([`Sema::befriend_special_member`]), else what lookup found and the
    /// name looked up. `implicit`: declare the implicit members first
    /// (not in a template's pattern).
    fn match_special_member(
        &mut self,
        class: DeclId,
        kind: SpecialFriendKind,
        ty: QualType,
        at: Loc,
        implicit: bool,
    ) -> Result<DeclId, (Vec<DeclId>, DeclName)> {
        let def = self.ast.definition(class).unwrap_or(class);
        let canon = self.ast.types.canonical(self.class_type(def)).ty();
        let name = match kind {
            SpecialFriendKind::Ctor => {
                if implicit {
                    for k in [
                        crate::class::special::SpecialKind::DefaultCtor,
                        crate::class::special::SpecialKind::CopyCtor,
                        crate::class::special::SpecialKind::MoveCtor,
                    ] {
                        self.ensure_implicit(def, k);
                    }
                }
                self.ast.names.constructor(canon)
            }
            SpecialFriendKind::Dtor => {
                if implicit {
                    self.ensure_implicit(def, crate::class::special::SpecialKind::Dtor);
                }
                self.ast.names.destructor(canon)
            }
            SpecialFriendKind::Conversion => {
                let ret = self
                    .ast
                    .types
                    .proto(ty)
                    .map_or(QualType::ERROR, kiln_ast::types::FuncProto::ret);
                let c = self.ast.types.canonical(ret);
                self.ast.names.conversion(c)
            }
        };
        let found: Vec<DeclId> = self.ast.lookup_local(def, name).iter().collect();
        let mut target = found.iter().copied().find(|&c| {
            self.ast.described_template(c).is_none()
                && self.kind_of(c) != DeclKind::FunctionTemplate
                && self
                    .ast
                    .decls
                    .get(c)
                    .ty()
                    .is_some_and(|cty| self.same_ignoring_exc_spec(cty, ty))
        });
        if target.is_none() {
            let candidates = match kind {
                SpecialFriendKind::Conversion => self.conversion_templates_of(def),
                _ => self.function_templates_in(&found),
            };
            if !candidates.is_empty() {
                target =
                    self.match_function_spec_quiet(&candidates, name, ty, at).ok().map(|m| m.spec);
            }
        }
        target.ok_or((found, name))
    }

    /// clang's notes on "friend declaration of 'X' does not match any
    /// declaration in 'C'" ([class.friend]/4): one per function `found`
    /// by the name in the class, why its type differs from `want`
    /// (`HandleFunctionTypeMismatch`), then one per function template
    /// ("candidate template ignored: failed template argument
    /// deduction").
    pub(crate) fn with_friend_candidate_notes(
        &self,
        mut msg: kiln_diag::Diag,
        found: &[DeclId],
        want: QualType,
    ) -> kiln_diag::Diag {
        use crate::class::special::SpecialKind;
        let mut templates = Vec::new();
        for &c in found {
            // Not an invalid declaration, nor a friend redeclaration.
            let decl = self.ast.decls.get(c);
            if decl.has(kiln_ast::decl::DeclFlags::INVALID)
                || self.ast.decls.lexical_ctx(c).is_some_and(|l| Some(l) != decl.ctx())
            {
                continue;
            }
            let kind = self.kind_of(c);
            if kind == DeclKind::FunctionTemplate {
                templates.push(self.templated_function(c).unwrap_or(c));
                continue;
            }
            if !kind.is_function() {
                continue;
            }
            if self.ast.described_template(c).is_some() {
                templates.push(c);
                continue;
            }
            let implicit = self.ast.decls.get(c).has(kiln_ast::decl::DeclFlags::IMPLICIT);
            let what = match (kind, implicit) {
                (DeclKind::CXXConstructor, true) => match self.special_kind_of(c) {
                    Some(SpecialKind::DefaultCtor) => {
                        "constructor (the implicit default constructor)"
                    }
                    Some(SpecialKind::MoveCtor) => "constructor (the implicit move constructor)",
                    _ => "constructor (the implicit copy constructor)",
                },
                (DeclKind::CXXConstructor, false) => "constructor",
                _ => "function",
            };
            msg = msg.with_note(self.mismatch_note_as(c, want, what));
        }
        for f in templates {
            let at = self.ast.decls.get(f).loc();
            msg = msg.with_note(self.diag(DiagId::note_ovl_candidate_bad_deduction, at));
        }
        msg
    }

    /// `friend T;`, `friend class X;` and `template<class U> friend class
    /// X;`: [`Sema::declare_friend`] without a declarator.
    fn declare_friend_type(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        record: DeclId,
        (owned, tag_binding): (Option<DeclId>, Option<FriendBinding>),
        friend_loc: Loc,
    ) -> Option<DeclId> {
        let pending_head = self.pending_friend_class_head.take();
        let pending_qual = self.pending_friend_class_qual.take();
        // A friend class declaration is a free-standing one first (clang's
        // `ParsedFreeStandingDeclSpec` before `ActOnFriendTypeDecl`).
        if let Some(t) = ds.tag.or(owned) {
            if !self.free_standing_tag_specifiers(ds, t) {
                self.friend_class_template = None;
                return None;
            }
        } else {
            if let Some(l) = ds.inline {
                self.inline_non_function(l);
            }
            if let Some(l) = ds.constinit {
                self.error(DiagId::sema_constinit_non_var, l);
            }
        }
        // [class.friend]/3: a friend type declaration is `friend` followed
        // by the type specifier (clang `err_friend_not_first_in_declaration`,
        // C++11 on).
        if ds.friend_not_first && self.std >= kiln_lex::Std::Cxx11 {
            self.error(DiagId::sema_friend_not_first, ds.friend.unwrap_or(friend_loc));
        }
        self.reject_friend_type_quals(ds);
        // `template<class U> friend class X;` ([temp.friend]/1): the
        // befriended class template (declared, hidden, by
        // `act_on_friend_tag`).
        if let Some(t) = self.friend_class_template.take() {
            let loc = ds.type_loc.unwrap_or(friend_loc);
            let fd = self.declare_friend_class_template(
                record,
                loc,
                t,
                tag_binding,
                pending_head,
                pending_qual,
            );
            return Some(fd);
        }
        // [temp.friend]/1: a friend class template is declared by an
        // elaborated-type-specifier (`template<class U> friend S<U>;` and
        // `template<int U> friend typename S<U>::Y;` are clang
        // `err_tagless_friend_type_template` at `friend`; nothing declared).
        if self.has_pending_head()
            && owned.is_none()
            && ds.tag.is_none()
            && ds.dependent_tag_name.is_none()
            && !self.is_error_type(base)
        {
            self.take_open_heads();
            self.error(DiagId::sema_tagless_friend_type_template, ds.loc);
            return None;
        }
        // Recovery from a rejected friend class template (`act_on_friend_class_template`
        // / `act_on_qualified_friend_class_template`): do not record a stray friend.
        if ds.tag.is_some_and(|t| self.is_invalid_decl(t)) {
            return None;
        }
        // `friend T;` / `friend class X;` ([class.friend]/3). A pack
        // outside an expansion is ill-formed ([temp.variadic]/12).
        if self.diagnose_unexpanded_pack(PackOperand::Type(base), "friend declaration", friend_loc)
        {
            return None;
        }
        // [dcl.fct]/6: a qualified function typedef (`typedef int G()
        // const; friend G;`) is not the type of a non-static member
        // function; clang `err_invalid_qualified_function_type` at the
        // start of the declaration (the friend is ignored either way,
        // [class.friend]/3). A dependent type is not checked when it
        // substitutes (clang is silent for `friend T;` with `T = G`), and
        // a non-dependent one was reported in the pattern.
        let base = if self.inst.stack.in_instantiation_record() {
            base
        } else {
            self.reject_qualified_fn_type(base, ds.loc, false)
        };
        self.check_cxx98_friend_type(ds, base, owned);
        let loc = ds.type_loc.unwrap_or(friend_loc);
        // `template<class T> friend class A<T>::Member;` ([temp.friend]/5).
        if owned.is_none()
            && let Some(fd) = self.declare_member_friend_class(ds, base, record, loc)
        {
            return Some(fd);
        }
        if owned.is_none() && self.ignore_dependent_friend_class_template(ds, base, loc) {
            return None;
        }
        let target = FriendTarget::Type { ty: base, owned_tag: owned };
        let fd = self.builder().friend(record, loc, target);
        if self.in_unnamed_class() && ds.loc.is_valid() {
            let _ = self.ast.decls.cold.begin_loc.insert(fd, ds.loc);
        }
        let b = tag_binding.unwrap_or_else(|| FriendBinding {
            rule: if ds.tag_qual_nns.is_some() || self.type_written_qualifier(base).is_some() {
                FriendBindingRule::Qualified
            } else {
                FriendBindingRule::Ordinary
            },
            bound: self.friend_type_binding_target(base),
            via: ds.friend_type_via.or_else(|| {
                self.written_type_entity(base, 0).and_then(|(_, s)| self.ast.shadow_using(s?))
            }),
            introduces: false,
            deferred_to_instantiation: false,
        });
        self.write_friend_binding(fd, b);
        // `friend class X<T>;` naming the current instantiation
        // befriends the pattern too ([temp.dep.type]/1): its own
        // members are checked against it before instantiation.
        let rec =
            self.ast.types.as_record(base).or_else(|| self.friend_current_instantiation(base));
        if let Some(c) = rec {
            let c = self.ast.first(c);
            self.push_friend(c);
        }
        Some(fd)
    }

    /// Records the template selected by a class-key friend declaration.
    fn declare_friend_class_template(
        &mut self,
        record: DeclId,
        loc: Loc,
        t: DeclId,
        tag_binding: Option<FriendBinding>,
        pending_head: Option<(Option<TemplateParamListId>, Loc)>,
        pending_qual: Option<(NnsId, Loc)>,
    ) -> DeclId {
        let fd = self.builder().friend(record, loc, FriendTarget::Decl(t));
        if self.in_unnamed_class() {
            let begin = pending_head
                .and_then(|(h, _)| h.map(|h| self.ast.templates.param_list(h).template_loc))
                .filter(|l| l.is_valid())
                .or_else(|| {
                    self.ast
                        .template_info(t)
                        .map(|i| self.ast.templates.param_list(i.params).template_loc)
                        .filter(|l| l.is_valid())
                });
            if let Some(tloc) = begin {
                let _ = self.ast.decls.cold.begin_loc.insert(fd, tloc);
            }
        }
        let first = self.ast.first(t);
        let ok = match pending_head {
            Some((Some(head), _)) => self.check_friend_class_template_head(t, head),
            _ => true,
        };
        if ok {
            self.push_friend(first);
        } else {
            self.invalidate(fd);
        }
        let b = tag_binding.unwrap_or(FriendBinding {
            rule: FriendBindingRule::Qualified,
            bound: Some(t),
            via: None,
            introduces: false,
            deferred_to_instantiation: false,
        });
        self.write_friend_binding(
            fd,
            FriendBinding {
                bound: ok.then_some(b.bound).flatten(),
                via: ok.then_some(b.via).flatten(),
                introduces: ok && b.introduces,
                deferred_to_instantiation: ok && b.deferred_to_instantiation,
                ..b
            },
        );
        // `template<class U> friend class N::X;` and unqualified
        // `template<class U> friend struct In;` naming an enclosing
        // member template: a class friend with an own head whose target
        // is the befriended template itself has a row (spec/ast.md §23.1).
        if let Some((head, nloc)) = pending_head {
            let name = self.ast.decls.get(t).name();
            let mut row = FriendForm::new(FriendFormKind::Class, name, nloc);
            if let Some((nns, qloc)) = pending_qual {
                row.qualifier = Some(nns);
                row.qualifier_loc = qloc;
                if self.nns_is_global_first(nns) {
                    row.flags |= FriendFormFlags::GLOBAL;
                }
            }
            row.heads = self.friend_heads_list(head.as_slice());
            self.record_friend_form(fd, row, FriendDeclSpecLocs::NONE);
        } else if let Some(info) = self.ast.template_info(t) {
            let h = info.params;
            self.record_friend_head_refs_for(&[h]);
        }
        fd
    }

    /// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl]: checks the
    /// template-head and requires-clause of a qualified or enclosing-member
    /// friend class template against its target `t` outside a dependent
    /// context (inside a template, `head`'s depth is non-zero and the check
    /// runs at instantiation in `Substituter::check_friend_class_head`).
    fn check_friend_class_template_head(&mut self, t: DeclId, head: TemplateParamListId) -> bool {
        let depth = self.ast.templates.param_list(head).depth;
        if depth > 0 {
            return true;
        }
        let latest = self.ast.latest(t);
        let Some(prev) = self.head_comparable_decl(latest) else { return true };
        let Some(old) = self.ast.template_info(prev).map(|i| i.params) else { return true };
        if self.ast.templates.param_list(old).depth != depth {
            return true;
        }
        self.check_template_heads_match_against(head, old, prev)
    }

    /// C++11 [class.friend]/3 allows a friend type declaration without a
    /// class-key; before it clang's `ext_unelaborated_friend_type` (a
    /// class) or `ext_nonclass_type_friend` (anything else) at the start of
    /// the declaration. Checked in the pattern only.
    fn check_cxx98_friend_type(&mut self, ds: &DeclSpec, base: QualType, owned: Option<DeclId>) {
        if self.std >= kiln_lex::Std::Cxx11
            || owned.is_some()
            || ds.tag.is_some()
            || ds.dependent_tag_name.is_some()
            || matches!(
                ds.keyword,
                TagKeyword::Struct | TagKeyword::Class | TagKeyword::Union | TagKeyword::Enum
            )
            || self.inst.stack.in_instantiation_record()
            || self.is_error_type(base)
            || matches!(
                self.ast.types.view(base.ty()),
                TypeView::Elaborated { keyword, .. }
                    if !matches!(keyword, TagKeyword::None | TagKeyword::Typename)
            )
        {
            return;
        }
        let d = if let Some(r) = self.ast.types.as_record(base) {
            let key = self.tag_keyword(r);
            self.diag(DiagId::sema_ext_unelaborated_friend_type, ds.loc).arg(key)
        } else {
            self.diag(DiagId::sema_ext_nonclass_type_friend, ds.loc)
        };
        let d = d.arg(self.ty_arg(base));
        self.emit(d);
    }

    /// [class.friend]/3: a friend-type-specifier is a simple-, elaborated-
    /// or typename-specifier, so no cv-qualifier may be written in a
    /// friend type declaration (`friend const T;`): clang reports each
    /// (`err_friend_decl_spec`, in the order const, volatile, restrict,
    /// _Atomic, at the qualifier) and declares the friend without it. A
    /// cv-qualified typedef is fine.
    fn reject_friend_type_quals(&mut self, ds: &DeclSpec) {
        let [c, v, r] = ds.cv_locs;
        let quals = [(c, "const"), (v, "volatile"), (r, "restrict"), (ds.atomic_qual, "_Atomic")];
        for (at, name) in quals {
            if let Some(at) = at {
                let d = self.diag(DiagId::parse_friend_decl_spec, at).arg(name);
                self.emit(d);
            }
        }
    }

    /// [class.friend]/6: a function template specialization cannot be
    /// defined in a friend declaration (clang `err_friend_function_spec_definition`;
    /// a qualified friend definition gets `err_qualified_friend_def` instead).
    /// Returns true when the definition was rejected.
    fn reject_friend_spec_def(&mut self, d: &Declarator, loc: Loc) -> bool {
        if !(self.templ.fn_def_next && self.inst.stack.is_empty()) {
            return false;
        }
        if d.qualifier_nns.is_some() {
            // A dependent qualifier was already diagnosed by `declare_friend_impl`.
            if self.qualified_friend_def(d) == Some(false) {
                self.report_qualified_friend_def(d);
            }
        } else {
            self.error(DiagId::sema_friend_function_spec_def, loc);
        }
        if d.defaulted {
            self.templ.rejected_defaulted_friend_spec = Some((d.op_name, loc));
        }
        true
    }

    /// Emits the follow-on `= default` diagnostic for a rejected friend
    /// function template specialization (`friend void g<>(B*) = default;` or
    /// `friend bool operator==<>(C, C) = default;`) without mutating the
    /// specialization.
    pub fn act_on_defaulted_rejected_friend_spec(&mut self, kw_loc: Loc) {
        use kiln_ast::names::OverloadedOperator as O;
        let Some((op, name_loc)) = self.templ.rejected_defaulted_friend_spec.take() else {
            return;
        };
        let pre20 = self.std < kiln_lex::Std::Cxx20;
        let cmp = match op {
            Some(O::EqualEqual) => Some(0u8),
            Some(O::Spaceship) if !pre20 => Some(1),
            Some(O::ExclaimEqual) => Some(2),
            Some(O::Less | O::LessEqual | O::Greater | O::GreaterEqual) if !pre20 => Some(3),
            _ => None,
        };
        if let Some(kind) = cmp {
            if pre20 {
                let d = self.diag(DiagId::sema_ext_defaulted_comparison, kw_loc);
                self.emit(d);
            }
            let note = self.diag(DiagId::note_previous_declaration, name_loc);
            let d = self
                .diag(DiagId::sema_defaulted_cmp_non_first_in_class, name_loc)
                .arg(kind)
                .with_note(note);
            self.emit(d);
        } else {
            let d = self.diag(DiagId::sema_default_not_special, kw_loc).arg(u8::from(!pre20));
            self.emit(d);
        }
    }

    /// `friend R f<args>(params);` ([temp.friend]/1.3): befriends the
    /// specialization of a function template found by lookup of `name`
    /// that the declared type deduces ([temp.deduct.decl]); in a
    /// dependent context the match waits for each specialization of the
    /// class ([`FriendSpec`]). Its `constexpr` or `consteval` changes
    /// nothing ([`Sema::friend_specifier_compared`]).
    fn declare_friend_spec(
        &mut self,
        record: DeclId,
        ds: &DeclSpec,
        d: &Declarator,
        ty: QualType,
        name: DeclName,
    ) -> Option<DeclId> {
        let sid = d.spec_id.as_ref()?;
        let loc = d.name_loc();
        if let Some(l) = ds.constinit {
            self.error(DiagId::sema_constinit_non_var, l);
        }
        let rule = if d.qualifier.is_some() {
            FriendBindingRule::Qualified
        } else {
            FriendBindingRule::Ordinary
        };
        let found = self.friend_spec_lookup(name, d.qualifier);
        if self.in_template() {
            return self.declare_pattern_friend_spec(record, (ds, d), ty, (name, rule), &found);
        }
        let templates = self.function_templates_in(&found.decls);
        let explicit = Some(self.ast.types.arg_list(&sid.args));
        let m = self.match_function_spec_in(&templates, explicit, name, ty, false, loc)?;
        if self.reject_friend_spec_def(d, loc) {
            self.discard_resolved_nttp_exprs(&sid.args);
            return None;
        }
        if let Some(id) = d.id_ref {
            self.note_written_spec_template(id, m.template);
        }
        let fix_at = crate::except::missing_exc_spec_fixit_loc(d);
        if !self.check_friend_spec_written(ds, d, Some(m.spec)) {
            self.discard_resolved_nttp_exprs(&sid.args);
            return None;
        }
        if d.late_noexcept.is_none() {
            if !self.check_spec_exc_spec(m.spec, ty, loc, fix_at) {
                self.discard_resolved_nttp_exprs(&sid.args);
                return None;
            }
        } else {
            // [except.spec]/13, clang `CheckFunctionTemplateSpecialization` /
            // `MergeFunctionDecl`: the specialization's exception specification
            // is instantiated here (before `m.spec` is befriended by `record`),
            // while the friend's own late-parsed `noexcept(...)` is compared
            // once replayed at the end of `record` (WP-4234a).
            self.resolve_exception_spec(m.spec, loc);
        }
        self.check_friend_spec_constexpr(m.spec, ds, loc);
        self.check_friend_spec_access(m.spec, loc);
        let fd = self.befriend_spec(record, m.spec, loc);
        self.write_friend_binding(
            fd,
            FriendBinding {
                rule,
                bound: Some(m.spec),
                via: self.friend_spec_via(&found, m.template),
                introduces: false,
                deferred_to_instantiation: false,
            },
        );
        if self.ast.types.has_written_exprs(ty) {
            self.builder().set_written_decl_type(fd, ty);
        }
        let (mut row, spec_locs) = self.friend_form_of(FriendFormKind::Specialization, ds, d, name);
        row.found = self.ast.lists.push(&templates);
        self.record_friend_form(fd, row, spec_locs);
        Some(fd)
    }

    /// Records a friend template-id in the pattern, matching it immediately
    /// when its type and template arguments are independent of the pattern.
    fn declare_pattern_friend_spec(
        &mut self,
        record: DeclId,
        (ds, d): (&DeclSpec, &Declarator),
        ty: QualType,
        (name, rule): (DeclName, FriendBindingRule),
        found: &Found,
    ) -> Option<DeclId> {
        let sid = d.spec_id.as_ref()?;
        let loc = d.name_loc();
        let templates = self.function_templates_in(&found.decls);
        if templates.is_empty() {
            self.dependent_spec_no_candidate(
                DiagId::sema_dependent_friend_spec_no_candidate,
                &found.decls,
                loc,
            );
            return None;
        }
        // A specialization that depends on nothing of the template is
        // matched where written ([temp.res.general]/6.4; clang
        // `CheckFunctionTemplateSpecialization` at the definition):
        // when no template matches it is an error now, and the
        // friend is dropped (`friend void A::f<0>(int);`).
        let written = self.ast.types.arg_list(&sid.args);
        let deferred_args = self.by_address_fn_args(&templates, written, loc);
        let matched = if deferred_args.is_some() || self.friend_spec_dependent(d, ty, &sid.args) {
            None
        } else {
            Some(self.match_function_spec_in(&templates, Some(written), name, ty, false, loc)?)
        };
        if self.reject_friend_spec_def(d, loc) {
            self.discard_resolved_nttp_exprs(&sid.args);
            return None;
        }
        if !self.check_friend_spec_written(ds, d, matched.as_ref().map(|m| m.spec)) {
            self.discard_resolved_nttp_exprs(&sid.args);
            return None;
        }
        if let Some(m) = &matched {
            let spec = m.spec;
            let fix_at = crate::except::missing_exc_spec_fixit_loc(d);
            if d.late_noexcept.is_none() && !self.check_spec_exc_spec(spec, ty, loc, fix_at) {
                self.discard_resolved_nttp_exprs(&sid.args);
                return None;
            }
            self.check_friend_spec_access(spec, loc);
        }
        let target = FriendTarget::Type { ty, owned_tag: None };
        let fd = self.builder().friend(record, loc, target);
        if self.in_unnamed_class() && ds.loc.is_valid() {
            let _ = self.ast.decls.cold.begin_loc.insert(fd, ds.loc);
        }
        // Its row (spec/ast.md §23): the written arguments and the
        // templates found, matched per specialization.
        let (mut row, spec_locs) = self.friend_form_of(FriendFormKind::Specialization, ds, d, name);
        if let Some(args) = deferred_args {
            row.args = Some(args);
        }
        row.found = self.ast.lists.push(&templates);
        row.entity = match (matched, templates.as_slice()) {
            (Some(m), _) => Some(self.ast.first(m.template)),
            (None, [one]) => Some(self.ast.first(*one)),
            (None, _) => None,
        };
        self.write_friend_binding(
            fd,
            FriendBinding {
                rule,
                bound: matched.map(|m| m.spec).or(row.entity),
                via: row.entity.and_then(|t| self.friend_spec_via(found, t)),
                introduces: false,
                deferred_to_instantiation: false,
            },
        );
        if matched.is_none() {
            row.flags |= FriendFormFlags::DEPENDENT;
            if row.entity.is_none() {
                self.record_friend_overload_via(fd, &templates, found);
            }
        }
        self.record_friend_form(fd, row, spec_locs);
        // Its written name: the template matched, else the
        // candidates, decided per specialization (spec/ast.md §18.4),
        // with the row's candidate (§23.3).
        if let Some(id) = d.id_ref {
            match matched {
                Some(m) => self.note_written_spec_template(id, m.template),
                None => self.note_written_friend_spec(id, fd, &templates, found, d.qualifier),
            }
        }
        if d.late_noexcept.is_some() {
            self.friend_late_exc.insert(fd);
        }
        Some(fd)
    }

    /// Whether the friend function template specialization `d` (of type
    /// `ty`, explicit arguments `args`) depends on a template parameter:
    /// its qualifier, type or explicit arguments.
    fn friend_spec_dependent(&self, d: &Declarator, ty: QualType, args: &[TemplateArg]) -> bool {
        use kiln_ast::types::{ArgView, TypeFlags};
        let t = &self.ast.types;
        let dep = TypeFlags::DEPENDENT | TypeFlags::UNEXPANDED_PACK;
        d.qualifier_nns.is_some_and(|n| t.nns_flags(n).intersects(dep))
            || t.qflags(ty).intersects(dep)
            || args.iter().any(|&a| match a.view() {
                ArgView::Expr { expr, .. } => {
                    let n = self.ast.exprs.get(expr);
                    n.is_value_dependent() || n.is_type_dependent()
                }
                _ => t.arg_flags(a).intersects(dep),
            })
    }

    /// The friend function template specialization `pattern` (its row's
    /// `name` written at `loc`) of a class template's pattern for the
    /// specialization being instantiated (`record`): the specialization of
    /// one of `templates` (the row's `found`, instantiated) that its
    /// substituted type `ty` and arguments `args` select.
    #[allow(clippy::too_many_arguments, reason = "the row's parts, substituted")]
    pub(crate) fn instantiate_friend_spec(
        &mut self,
        record: DeclId,
        pattern: DeclId,
        (name, loc): (DeclName, Loc),
        templates: &[DeclId],
        ty: QualType,
        args: &[TemplateArg],
    ) -> Option<DeclId> {
        let explicit = Some(self.ast.types.arg_list(args));
        let m = self.match_function_spec_in(templates, explicit, name, ty, false, loc)?;
        self.discard_resolved_nttp_exprs(args);
        let late_exc = self.friend_late_exc.contains(&pattern);
        if (!late_exc || self.written_exc_spec(ty) != kiln_ast::types::ExcSpec::None)
            && !self.check_spec_exc_spec(m.spec, ty, loc, None)
        {
            return None;
        }
        if late_exc && !self.in_template() {
            self.resolve_exception_spec(m.spec, loc);
        }
        // No access to a member of a class that depends on a template
        // parameter is asked for (docs/status/deviations.md).
        let dependent_class =
            self.ast.decls.friend_form_row(pattern).and_then(|r| r.qualifier).is_some_and(|n| {
                self.ast.types.nns_flags(n).intersects(kiln_ast::types::TypeFlags::DEPENDENT)
            });
        if !dependent_class {
            self.check_friend_spec_access(m.spec, loc);
        }
        let fd = self.befriend_spec(record, m.spec, loc);
        let binding = self.ast.friend_binding(pattern);
        let via = binding.via.or_else(|| self.friend_overload_via(pattern, templates, m.template));
        self.write_friend_binding(
            fd,
            FriendBinding { bound: Some(m.spec), via, deferred_to_instantiation: false, ..binding },
        );
        if self.ast.types.has_written_exprs(ty) {
            self.builder().set_written_decl_type(fd, ty);
        }
        Some(fd)
    }

    /// `friend void A::f(int);` where the class or namespace `A` declares
    /// no non-template function `f` the friend redeclares but a function
    /// template whose specialization the type deduces ([temp.friend]/1.3,
    /// [temp.deduct.decl]): only that specialization becomes the friend.
    /// A matching non-template function wins (the ordinary path,
    /// `NoMatch`), as does a dependent class or type (matched per
    /// instantiation) and a template-id (`declare_friend_spec`). No match:
    /// `NoMatch`, and the ordinary path reports that the friend matches
    /// nothing.
    fn declare_deduced_spec_friend(
        &mut self,
        record: DeclId,
        ds: &DeclSpec,
        d: &Declarator,
        ty: QualType,
        name: DeclName,
        scope: DeclId,
    ) -> TemplateSpecFriend {
        if d.spec_id.is_some()
            || self.is_dependent_ctx(scope)
            || self.ast.types.is_dependent(ty)
            || !self.ast.types.is_function(ty)
        {
            return TemplateSpecFriend::NoMatch;
        }
        let class = match self.kind_of(scope) {
            DeclKind::CXXRecord => match self.ast.definition(scope) {
                Some(def) => Some(def),
                None => return TemplateSpecFriend::NoMatch,
            },
            DeclKind::Namespace | DeclKind::TranslationUnit => None,
            _ => return TemplateSpecFriend::NoMatch,
        };
        let templates = if let Some(def) = class {
            let found: Vec<DeclId> = self.ast.lookup_local(def, name).iter().collect();
            if found.iter().any(|&c| {
                self.kind_of(c) != DeclKind::FunctionTemplate
                    && self.ast.described_template(c).is_none()
                    && self
                        .declared_fn_type(c)
                        .is_some_and(|cty| self.same_ignoring_exc_spec(cty, ty))
            }) {
                return TemplateSpecFriend::NoMatch;
            }
            self.function_templates_in(&found)
        } else if ds.invalid || d.invalid {
            Vec::new()
        } else {
            let new = self.friend_new_fn(ty, d);
            match self.qualified_ns_friend_templates(scope, name, new) {
                NsFriendTemplates::Templates(t) => {
                    // The template can be a hidden friend, which the second
                    // lookup for the row's routes never finds (WP-6391).
                    self.note_qualified_redecl_walk(
                        scope,
                        name,
                        LookupKind::Ordinary,
                        d.name_loc(),
                    );
                    t
                }
                NsFriendTemplates::Function(_) | NsFriendTemplates::Using(..) => Vec::new(),
            }
        };
        if templates.is_empty() {
            return TemplateSpecFriend::NoMatch;
        }
        let loc = d.name_loc();
        if let Some(l) = ds.constinit {
            self.error(DiagId::sema_constinit_non_var, l);
        }
        let m = match self.match_function_spec_quiet(&templates, name, ty, loc) {
            Ok(m) => m,
            Err(SpecMiss::None) => return TemplateSpecFriend::NoMatch,
            Err(SpecMiss::Ambiguous) => {
                self.templ.cur = None;
                return TemplateSpecFriend::Rejected;
            }
        };
        if self.reject_friend_spec_def(d, loc) {
            self.templ.cur = None;
            return TemplateSpecFriend::Rejected;
        }
        let spec = m.spec;
        let fix_at = crate::except::missing_exc_spec_fixit_loc(d);
        // Neither the access nor the exception specification of a member
        // of a class that depends on a template parameter
        // (docs/status/deviations.md).
        let compared = !d.dependent_friend_class;
        if class.is_none() {
            // The type depends on nothing here, so neither does the
            // specialization, in a class template's pattern either.
            self.resolve_exception_spec(spec, loc);
        }
        if !self.check_friend_spec_written(ds, d, Some(spec))
            || compared
                && d.late_noexcept.is_none()
                && !self.check_spec_exc_spec(spec, ty, loc, fix_at)
        {
            self.templ.cur = None;
            return TemplateSpecFriend::Rejected;
        }
        if class.is_none() {
            self.check_spec_friend_declarator(spec, ty, d);
        } else if d.late_noexcept.is_some() && !self.in_template() {
            // Compared once replayed (`act_on_friend_exception_spec`).
            self.resolve_exception_spec(spec, loc);
        }
        if compared {
            self.check_friend_spec_access(spec, loc);
        }
        self.check_friend_spec_constexpr(spec, ds, loc);
        self.templ.cur = None;
        let fd = self.befriend_spec(record, spec, loc);
        self.record_friend_binding(fd, FriendBindingRule::Qualified, Some(spec), false);
        if self.ast.types.has_written_exprs(ty) {
            self.builder().set_written_decl_type(fd, ty);
        }
        let (row, spec_locs) = self.friend_form_of(FriendFormKind::Function, ds, d, name);
        self.record_friend_form(fd, row, spec_locs);
        TemplateSpecFriend::Matched(fd)
    }

    /// What declarator `d` (type `ty`) of a friend that names the
    /// specialization `spec` of a namespace's function template may not
    /// write beside what `check_friend_spec_written` reports: another
    /// calling convention and a pure-specifier ([class.mem.general]/1).
    fn check_spec_friend_declarator(&mut self, spec: DeclId, ty: QualType, d: &Declarator) {
        self.check_spec_friend_cc(spec, ty, d.name_loc());
        if d.pure.is_some() && self.inst.stack.is_empty() {
            self.error(DiagId::sema_pure_friend, d.name_loc());
        }
    }

    /// The calling convention of a friend's type `ty`, written at `loc`,
    /// against that of the specialization `spec` it names (clang
    /// `MergeFunctionDecl`, whose note is at the friend).
    pub(crate) fn check_spec_friend_cc(&mut self, spec: DeclId, ty: QualType, loc: Loc) {
        if let Some(sty) = self.declared_fn_type(spec) {
            let _ = self.merge_cc_noted(ty, sty, spec, loc, Some(loc));
        }
    }

    /// The friend `pattern` of a class template's pattern, written
    /// without a template-id and bound where it was written to the
    /// function template specialization `spec`
    /// ([`Self::declare_deduced_spec_friend`]), for the specialization
    /// `record` being instantiated. A member of a class is the same
    /// function. In a namespace the friend is matched again: a function
    /// or template declared since the definition may be what it names now
    /// (clang matches it in each instantiation too).
    pub(crate) fn instantiate_deduced_spec_friend(
        &mut self,
        record: DeclId,
        pattern: DeclId,
        spec: DeclId,
        loc: Loc,
    ) -> Option<DeclId> {
        let ty = self.ast.decls.written_decl_type(pattern).or_else(|| self.declared_fn_type(spec));
        let scope = self
            .ast
            .decls
            .friend_form_row(pattern)
            .and_then(|r| r.qualifier)
            .and_then(|n| self.nns_last_context(n))
            .filter(|&q| self.kind_of(q) != DeclKind::CXXRecord);
        let mut target = spec;
        if let (Some(q), Some(ty)) = (scope, ty) {
            let name = self.ast.decls.get(spec).name();
            let new = NewFn::plain(ty);
            target = match self.qualified_ns_friend_templates(q, name, new) {
                NsFriendTemplates::Templates(t) => {
                    self.match_function_spec_in(&t, None, name, ty, false, loc)?.spec
                }
                NsFriendTemplates::Function(f)
                    if self
                        .declared_fn_type(f)
                        .is_some_and(|fty| self.same_ignoring_exc_spec(fty, ty)) =>
                {
                    f
                }
                NsFriendTemplates::Function(f) => {
                    let msg = self.diag(DiagId::sema_ovl_diff_return_type, loc);
                    let msg = self.note_prev(msg, f, false);
                    self.emit(msg);
                    return None;
                }
                NsFriendTemplates::Using(s, t) => {
                    self.emit_friend_using_target(s, t, loc);
                    return None;
                }
            };
        }
        let fd = self.befriend_spec(record, target, loc);
        self.record_friend_binding(fd, FriendBindingRule::Qualified, Some(target), false);
        Some(fd)
    }

    /// [`Self::check_friend_constexpr_redecl`] of a friend written with
    /// `ds` that names the function template specialization `spec`.
    fn check_friend_spec_constexpr(&mut self, spec: DeclId, ds: &DeclSpec, at: Loc) {
        if self.friend_specifier_compared(spec) {
            self.check_friend_constexpr_redecl(spec, friend_decl_specs(ds).0.constexpr_kind(), at);
        }
    }

    fn befriend_spec(&mut self, record: DeclId, spec: DeclId, loc: Loc) -> DeclId {
        let fd = self.builder().friend(record, loc, FriendTarget::Decl(spec));
        self.push_friend(self.ast.first(spec));
        fd
    }

    /// What lookup of a friend's template-id name finds ([temp.friend]/1.3,
    /// [dcl.meaning.general]/2: ordinary lookup when unqualified; direct
    /// member lookup without using-directives, using-declarations, or base
    /// classes when qualified; WP-3806).
    fn friend_spec_lookup(&self, name: DeclName, qualifier: Option<DeclId>) -> Found {
        match qualifier {
            Some(q) => {
                let ctx = if self.kind_of(q) == DeclKind::CXXRecord {
                    self.ast.definition(q).unwrap_or(q)
                } else {
                    q
                };
                let found: Vec<_> = self
                    .lookup_in_dn(ctx, name, LookupKind::Ordinary)
                    .found
                    .into_iter()
                    .filter(|&d| self.kind_of(d) != DeclKind::UsingShadow)
                    .collect();
                Found { decls: found.clone(), found, ..Found::default() }
            }
            None => self.lookup_name_dn(name, LookupKind::Ordinary),
        }
    }

    fn friend_spec_via(&self, lookup: &Found, template: DeclId) -> Option<DeclId> {
        let template = self.ast.first(template);
        lookup.decls.iter().zip(&lookup.found).find_map(|(&d, &raw)| {
            (self.ast.first(d) == template).then(|| self.ast.shadow_using(raw)).flatten()
        })
    }

    /// Saves the per-candidate owners when a dependent pattern has yet to
    /// select a template. Candidate order is shared with `FriendForm::found`.
    fn record_friend_overload_via(&mut self, fd: DeclId, templates: &[DeclId], lookup: &Found) {
        let paths: Vec<_> = templates
            .iter()
            .map(|&t| self.friend_spec_via(lookup, t).map_or(0, RawId::raw))
            .collect();
        if paths.iter().any(|&raw| raw != 0) {
            let list = self.ast.lists.push_raw(&paths);
            let _ = self.ast.decls.cold.friend_spec_using_candidates.insert(fd, list);
        }
    }

    /// Resolves the selected candidate's saved owner after substitution.
    fn friend_overload_via(
        &self,
        pattern: DeclId,
        templates: &[DeclId],
        selected: DeclId,
    ) -> Option<DeclId> {
        let list = *self.ast.decls.cold.friend_spec_using_candidates.get(pattern)?;
        let selected = self.ast.first(selected);
        let i = templates.iter().position(|&t| self.ast.first(t) == selected)?;
        DeclId::from_raw(*self.ast.lists.get(list).get(i)?)
    }

    /// The function template a friend declarator-id `name<...>` names
    /// (the first found), for the parser.
    pub fn friend_spec_template(
        &self,
        name: DeclName,
        qualifier: Option<DeclId>,
    ) -> Option<DeclId> {
        let found = self.friend_spec_lookup(name, qualifier);
        self.function_templates_in(&found.decls).first().copied()
    }

    /// `friend void f<>(int);` where lookup of `f` finds no function
    /// template: clang's `err_dependent_function_template_spec_no_match`
    /// in a dependent context (with a note per declaration found), else
    /// `err_function_template_spec_no_match`. The declaration is dropped.
    pub fn act_on_friend_spec_without_template(
        &mut self,
        name: DeclName,
        qualifier: Option<DeclId>,
        loc: Loc,
    ) {
        if self.in_template() {
            let found = self.friend_spec_lookup(name, qualifier);
            self.dependent_spec_no_candidate(
                DiagId::sema_dependent_friend_spec_no_candidate,
                &found.decls,
                loc,
            );
        } else {
            let n = self.decl_name_str(name);
            let e = self.diag(DiagId::sema_fn_template_spec_no_match, loc).arg(n);
            self.emit(e);
        }
    }

    /// clang's `err_dependent_function_template_spec_no_match` (`id`: the
    /// friend or member form) at `loc`, with "candidate ignored: not a
    /// function template" at each declaration `found`.
    pub(crate) fn dependent_spec_no_candidate(&mut self, id: DiagId, found: &[DeclId], loc: Loc) {
        let mut e = self.diag(id, loc);
        for &f in found {
            let n =
                self.diag(DiagId::note_dependent_spec_not_template, self.ast.decls.get(f).loc());
            e = e.with_note(n);
        }
        self.emit(e);
    }

    /// The pattern a dependent `X<P...>` (befriended in a class, or the
    /// type of a member access's object) names when it is the current
    /// instantiation ([temp.dep.type]/1.2).
    pub(crate) fn friend_current_instantiation(&self, ty: QualType) -> Option<DeclId> {
        let mut q = ty;
        for _ in 0..16 {
            if let TypeView::TemplateSpecialization { name, .. } = self.ast.types.view(q.ty()) {
                let tmpl = self.ast.types.template_decl(name)?;
                return self.current_instantiation(tmpl, q);
            }
            let n = self.ast.types.desugar_once(q);
            if n == q {
                return None;
            }
            q = n;
        }
        None
    }

    pub(crate) fn push_friend(&mut self, d: DeclId) {
        if let Some(c) = self.classes.last_mut()
            && !c.friends.contains(&d)
        {
            c.friends.push(d);
        }
    }
}

/// Whether function declarator `d` writes a default argument.
fn has_default_arg(d: &Declarator) -> bool {
    d.function_params()
        .is_some_and(|ps| ps.iter().any(|p| !matches!(p.default_arg, DefaultArg::None)))
}
