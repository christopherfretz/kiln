//! The reflection operator `^^` for every operand kind (M6-03, WP-472;
//! P2996R13 [expr.reflect]; spec/reflection-repr.md §2).
//!
//! Each operand maps to a [`Reflectee`] keyed so that equal entities
//! intern to equal ids (`kiln_ast::reflect`): declarations, namespaces
//! and namespace aliases on their first declaration, templates on the
//! canonical name of theirs, types through `Ast::reflection_type`. A
//! declaration of a dependent context reflects the pattern until
//! substitution remaps it (`templ/subst/exprs.rs`).

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::names::DeclName;
use kiln_ast::reflect::Reflectee;
use kiln_ast::types::{TagKeyword, TypeView};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::lookup::{Found, LookupKind, WalkProvenance};
use crate::templ::actions::TemplateIdRef;
use crate::using::Qualifier;
use crate::written_refs::{ReflectName, Target};

impl Sema<'_, '_> {
    /// `^^type-id` ([expr.reflect]/6): the type as written, a top-level
    /// alias kept.
    pub fn act_on_reflect_type(&mut self, ty: QualType, loc: Loc, end: Loc) -> ExprId {
        let info = self.meta_info_type();
        if ty == QualType::ERROR {
            return self.recover(info, &[], loc);
        }
        let ty = self.typename_denoted_type(ty);
        self.make_reflect_expr(Reflectee::Type(ty), loc, end)
    }

    /// `^^type-id` re-formed at substitution: the substituted type as is.
    /// A non-dependent operand was already resolved when the pattern was
    /// parsed; a dependent `typename` operand keeps the alias its
    /// substitution finds (GCC 16.1 does the same; the text says the type
    /// denoted; spec/reflection.md §2.2, docs/status/deviations.md).
    pub fn act_on_reflect_type_substituted(&mut self, ty: QualType, loc: Loc, end: Loc) -> ExprId {
        let info = self.meta_info_type();
        if ty == QualType::ERROR {
            return self.recover(info, &[], loc);
        }
        self.make_reflect_expr(Reflectee::Type(ty), loc, end)
    }

    /// [expr.reflect]/6: a `typename`-prefixed operand (`^^typename S::T`)
    /// is a type-id that is not a reflection-name, so it represents the
    /// type it denotes, not the type alias its terminal name names; only a
    /// simple-template-id naming an alias template keeps the alias
    /// (WP-1674). Only a non-dependent operand: see
    /// `act_on_reflect_type_substituted`.
    fn typename_denoted_type(&self, ty: QualType) -> QualType {
        let types = &self.ast.types;
        if types.is_dependent(ty) {
            return ty;
        }
        let TypeView::Elaborated { keyword: TagKeyword::Typename, named, .. } = types.view(ty.ty())
        else {
            return ty;
        };
        let mut cur = named;
        loop {
            match types.view(cur.ty()) {
                TypeView::Paren(inner) | TypeView::Elaborated { named: inner, .. } => cur = inner,
                TypeView::Typedef { .. } | TypeView::Using { .. } => return types.canonical(ty),
                _ => return ty,
            }
        }
    }

    /// `^^::` ([expr.reflect]/4): the global namespace.
    pub fn act_on_reflect_global(&mut self, loc: Loc, end: Loc) -> ExprId {
        let tu = self.ast.tu;
        self.make_reflect_expr(Reflectee::Namespace(tu), loc, end)
    }

    /// `^^name` / `^^nns name` ([expr.reflect]/5, /7): a namespace,
    /// namespace alias, template, concept, or the entity an
    /// id-expression names. An overload set is ill-formed (/7: the
    /// id-expression must name a unique function).
    pub fn act_on_reflect_name(
        &mut self,
        qual: Option<Qualifier>,
        name: Symbol,
        written: Option<ReflectName>,
        name_loc: Loc,
        loc: Loc,
        end: Loc,
    ) -> ExprId {
        self.act_on_reflect_dn(qual, DeclName::ident(name), written, name_loc, loc, end)
    }

    /// [`Sema::act_on_reflect_name`] for any declaration name: also
    /// `^^S::operator=`, `^^operator+`, `^^S::operator int` (WP-519; the
    /// implicit special members the name can find are declared first).
    pub fn act_on_reflect_dn(
        &mut self,
        qual: Option<Qualifier>,
        name: DeclName,
        written: Option<ReflectName>,
        name_loc: Loc,
        loc: Loc,
        end: Loc,
    ) -> ExprId {
        let (r, target, walk) = self.reflect_dn(qual, name, written, name_loc, loc, end);
        if written.is_some() {
            self.note_written_reflect_target(r, written, target, walk, qual.map(|q| q.nns));
        }
        r
    }

    /// [`Sema::act_on_reflect_dn`], with what the name's lookup found and
    /// its walk (kept for a `written` name): the reflection holds the
    /// entity on its first declaration, and nothing when it is ill-formed.
    /// With written references off what was found is not worked out.
    pub(crate) fn reflect_dn(
        &mut self,
        qual: Option<Qualifier>,
        name: DeclName,
        written: Option<ReflectName>,
        name_loc: Loc,
        loc: Loc,
        end: Loc,
    ) -> (ExprId, Target, Option<WalkProvenance>) {
        if let Some(q) = qual
            && self.is_dependent_ctx(q.ctx)
        {
            let nns = (q.nns, q.loc);
            let r = self.act_on_reflect_dependent(nns, name, None, None, None, name_loc, loc, end);
            return (r, self.reflect_dependent_target(r), None);
        }
        match qual {
            Some(q) => self.declare_implicit_named(q.ctx, name),
            None => self.declare_implicit_named_in_scope(name),
        }
        let (mut found, mut walk) = self.lookup_reflect_name(qual, name, written);
        found = self.conversion_template_fallback(found, qual.map(|q| q.ctx), name, name_loc);
        if found.decls.is_empty() && name.as_ident().is_some() {
            let namespace = match qual {
                Some(q) => self.lookup_qualified_dn(q.ctx, name, LookupKind::Nested),
                None => self.lookup_name_dn(name, LookupKind::Nested),
            };
            // The walk of the lookup that failed says nothing of what this
            // one found.
            if !namespace.decls.is_empty() {
                walk = None;
            }
            found = namespace;
        }
        let mut decls: Vec<DeclId> =
            found.decls.iter().map(|&d| self.ast.strip_shadow(d)).collect();
        decls.dedup_by_key(|d| self.entity_decl(*d)); // same_entity: raw ok
        let target = if self.records_written_refs() {
            self.reflect_target(&found, &decls)
        } else {
            Target::Unresolved
        };
        let r = self.reflect_found(qual, name, &found, &decls, (name_loc, loc, end));
        (r, target, walk)
    }

    /// The reflection of the entities `decls` that the lookup `found` of
    /// a `^^` operand's name yields.
    #[inline]
    fn reflect_found(
        &mut self,
        qual: Option<Qualifier>,
        name: DeclName,
        found: &Found,
        decls: &[DeclId],
        (name_loc, loc, end): (Loc, Loc, Loc),
    ) -> ExprId {
        let info = self.meta_info_type();
        match decls {
            [] => {
                let text = self.decl_name_str(name);
                let d = match qual {
                    Some(q) => self
                        .diag(DiagId::sema_no_member, name_loc)
                        .arg(text)
                        .arg(self.qualifier_desc(q.ctx)),
                    None => self.diag(DiagId::sema_undeclared_var_use, name_loc).arg(text),
                };
                self.emit(d);
                self.recover(info, &[], loc)
            }
            &[d] if qual.is_none() && self.reflect_local_across_lambda(d, name_loc) => {
                self.recover(info, &[], loc)
            }
            &[d] => {
                // The operand names a member: it is access-checked like
                // any other use of the name ([class.access]/4; GCC 16.1
                // rejects `^^C::priv` outside C), but without
                // [class.protected]'s object check. Splices are not
                // ([expr.prim.splice]), so this is the only check.
                if !self.check_reflected_access(found, name_loc) {
                    return self.recover(info, &[], loc);
                }
                if self.reflect_auto_var_in_own_init(d, name_loc) {
                    return self.recover(info, &[], loc);
                }
                // [expr.reflect]/5: "if lookup finds a declaration that
                // replaced a using-declarator during a single search, R is
                // ill-formed" (a using-declaration is not an entity; the
                // same name found by another path, as for a virtual base,
                // is fine).
                if found.found.iter().any(|&f| self.ast.strip_shadow(f) != f) {
                    let text = self.decl_name_str(name);
                    let e = self.diag(DiagId::sema_reflect_using_declarator, name_loc).arg(text);
                    self.emit(e);
                    return self.recover(info, &[], loc);
                }
                self.reflect_entity(d, name_loc, loc, end)
            }
            _ => self.reflect_overload_set(name_loc, loc),
        }
    }

    /// `^^v` inside the initializer of `v`, a variable declared with a
    /// placeholder type: the id-expression names a variable whose type is
    /// not yet deduced ([dcl.spec.auto.general]/11), as in `auto v = v;`
    /// (GCC 16.1: "use of 'v' before deduction of 'auto'"). Diagnosed
    /// here, so no reflection of a variable with an undeduced type
    /// reaches a query (WP-1243).
    fn reflect_auto_var_in_own_init(&mut self, d: DeclId, loc: Loc) -> bool {
        let n = *self.ast.decls.get(d);
        let Some(t) = n.ty() else { return false };
        if n.kind() != DeclKind::Var
            || n.has(DeclFlags::INVALID)
            || !self.contains_undeduced_auto(t)
        {
            return false;
        }
        let msg = self
            .diag(DiagId::sema_auto_var_in_own_initializer, loc)
            .arg(self.decl_name(d))
            .arg(self.ty_arg(t));
        self.emit(msg);
        self.invalidate(d);
        true
    }

    /// `r`, the instantiated `^^T::name` (no `typename`): a name that was
    /// assumed not to name a type ([temp.res.general]/4: `^^T::x` is not
    /// a type-only context) must not name one at instantiation, nor a
    /// class or alias template unless `template` said so (`^^T::template
    /// m`). Clang's missing-`typename` error, at the name; GCC 16.1
    /// rejects the same operands.
    pub(crate) fn check_reflect_dependent_kind(
        &mut self,
        r: ExprId,
        ctx: DeclId,
        name: DeclName,
        template_kw: bool,
        name_loc: Loc,
        loc: Loc,
    ) -> ExprId {
        if self.ast.exprs.get(r).kind() != ExprKind::CXXReflectExpr {
            return r;
        }
        let names_type = match self.ast.exprs.reflect_operand(r) {
            Reflectee::Type(_) => true,
            Reflectee::Template(n) => {
                !template_kw
                    && self.ast.types.template_decl(n).is_some_and(|d| {
                        matches!(
                            self.kind_of(d),
                            DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate
                        )
                    })
            }
            _ => false,
        };
        if !names_type {
            return r;
        }
        let text = format!("{}::{}", self.qualified_decl_name(ctx), self.decl_name_str(name));
        let d = self.diag(DiagId::parse_missing_typename, name_loc).arg(text);
        self.emit(d);
        let info = self.meta_info_type();
        self.recover(info, &[], loc)
    }

    /// `^^nns ~C` / `^^~C` ([expr.reflect]/7, [class.dtor]/1): the
    /// destructor of class `C` (its implicit one declared first). The
    /// type-name is looked up in the qualifier's class, then here, as for
    /// a destructor name in a member access ([basic.lookup.qual.general]/4);
    /// it must name the qualifier's class.
    pub fn act_on_reflect_destructor(
        &mut self,
        qual: Option<Qualifier>,
        name: Symbol,
        written: Option<ReflectName>,
        (tilde, name_loc): (Loc, Loc),
        loc: Loc,
        end: Loc,
    ) -> ExprId {
        let class = qual.filter(|q| self.kind_of(q.ctx) == DeclKind::CXXRecord);
        let mut found = match class {
            Some(q) => self.lookup_in_class(q.ctx, name, LookupKind::Ordinary),
            None => Found::default(),
        };
        let mut named = self.type_named_by(&found);
        let in_class = named.is_some();
        if !in_class {
            found = self.lookup_name(name, LookupKind::Ordinary);
            named = self.type_named_by(&found);
        }
        let named = self.injected_named(named);
        let lookup = match named {
            Some((ty, d)) if written.is_some() => {
                Some(self.reflect_dtor_lookup(ty, d, &found, in_class))
            }
            _ => None,
        };
        let (r, target) = self.reflect_named_destructor(qual, name, named, name_loc, loc, end);
        let nns = qual.map(|q| q.nns);
        let id = self.note_written_reflect_target(r, written, target, None, nns);
        if let Some(lookup) = lookup {
            self.note_written_reflect_dtor_type(id, written, lookup, tilde);
        }
        r
    }

    /// The reflection of the destructor whose name `~name` names the type
    /// `named`, and what the name names.
    fn reflect_named_destructor(
        &mut self,
        qual: Option<Qualifier>,
        name: Symbol,
        named: Option<(QualType, DeclId)>,
        name_loc: Loc,
        loc: Loc,
        end: Loc,
    ) -> (ExprId, Target) {
        // `^^T::~T`: the destructor name of the type named here, looked
        // up in `T`'s class at instantiation.
        if let Some(q) = qual
            && self.is_dependent_ctx(q.ctx)
            && let Some((ty, _)) = named
        {
            let canon = self.ast.types.canonical(ty).ty();
            let dn = self.ast.names.destructor(canon);
            let nns = (q.nns, q.loc);
            let r = self.act_on_reflect_dependent(nns, dn, None, None, None, name_loc, loc, end);
            return (r, self.reflect_dependent_target(r));
        }
        let Some((ty, _)) = named else {
            let text = crate::decl::sym_str(self, name);
            let d = self.diag(DiagId::sema_undeclared_var_use, name_loc).arg(text);
            self.emit(d);
            let info = self.meta_info_type();
            return (self.recover(info, &[], loc), Target::Unresolved);
        };
        let Some(c) = self.ast.types.as_record(ty) else {
            return (self.reflect_bad_operand(name_loc, loc), Target::Unresolved);
        };
        if let Some(q) = qual
            && !self.same_entity(q.ctx, c)
        {
            return (self.reflect_bad_operand(name_loc, loc), Target::Unresolved);
        }
        self.reflect_destructor_of(c, name_loc, loc, end)
    }

    /// The reflection of class `c`'s destructor, an implicit one
    /// declared first; `^^` of a class with none (incomplete, or a
    /// dependent pattern without a user-declared one) is ill-formed.
    pub(crate) fn reflect_destructor_of(
        &mut self,
        c: DeclId,
        name_loc: Loc,
        loc: Loc,
        end: Loc,
    ) -> (ExprId, Target) {
        let def = self.ast.definition(c).unwrap_or(c);
        self.ensure_implicit(def, crate::class::SpecialKind::Dtor);
        match self.ast.destructor(def) {
            Some(d) => (self.reflect_entity(d, name_loc, loc, end), Target::Decl(d, None)),
            None => (self.reflect_bad_operand(name_loc, loc), Target::Unresolved),
        }
    }

    /// What the dependent reflection `r` names: its operand's node.
    pub(crate) fn reflect_dependent_target(&self, r: ExprId) -> Target {
        self.ast.exprs.reflect_dependent_name(r).map_or(Target::Unresolved, Target::Dependent)
    }

    /// `^^nns name` with a dependent `nns` (`^^T::x`, `^^T::template
    /// m<U>`, `^^T::operator=`, `^^T::~T`; [temp.dep.constexpr]): a
    /// value-dependent reflection of the `DependentScopeDeclRefExpr`,
    /// resolved by substitution (`templ/subst/exprs.rs`) to whatever the
    /// qualified-id names then.
    #[allow(clippy::too_many_arguments, reason = "the parts of the qualified-id")]
    pub fn act_on_reflect_dependent(
        &mut self,
        (nns, begin): (kiln_ast::ids::NnsId, Loc),
        name: DeclName,
        targs: Option<kiln_ast::ArgListId>,
        template_kw: Option<Loc>,
        written: Option<ReflectName>,
        name_loc: Loc,
        loc: Loc,
        end: Loc,
    ) -> ExprId {
        let r = self.act_dependent_scope_ref(nns, name, targs, begin, name_loc);
        self.set_template_kw(r, template_kw);
        let info = self.meta_info_type();
        let e = self.builder().dependent_reflect_expr(r, info, loc, end);
        self.note_consteval_only(e);
        self.note_written_reflect_target(e, written, Target::Dependent(r), None, Some(nns));
        e
    }

    /// `^^template-id` ([expr.reflect]/6-7): a class or alias template
    /// specialization is a type, a variable template specialization a
    /// variable, a function template-id the unique specialization it
    /// selects without a target ([over.over]).
    pub fn act_on_reflect_template_id(
        &mut self,
        r: TemplateIdRef,
        name_loc: Loc,
        loc: Loc,
        end: Loc,
    ) -> ExprId {
        // A class, alias or variable template-id has read its declaration.
        let selects = matches!(r, TemplateIdRef::Overload(_));
        let (e, target) = self.reflect_template_id(r, name_loc, loc, end);
        if selects {
            self.probe_reflect_operand(target);
        }
        e
    }

    /// [`Sema::act_on_reflect_template_id`], with what the template-id
    /// names: the specialization, and the template lookup found.
    pub(crate) fn reflect_template_id(
        &mut self,
        r: TemplateIdRef,
        name_loc: Loc,
        loc: Loc,
        end: Loc,
    ) -> (ExprId, Target) {
        let info = self.meta_info_type();
        let e = match r {
            TemplateIdRef::Type(t) => {
                return (self.act_on_reflect_type(t, loc, end), Target::Type(t));
            }
            TemplateIdRef::Value(e) => e,
            // The one specialization the template-id names without a
            // target ([over.over]/3, [temp.arg.explicit]/4), found as
            // `&f<A>` finds it but not referenced: a member function
            // template's needs no object.
            TemplateIdRef::Overload(e) => match self.single_template_spec(e) {
                // A specialization of a member template of a class
                // template (`template<int I> static int f(...)` in `S<T>`,
                // whether its type mentions `T` or not): its template-id is
                // resolved again in each instantiation, as `^^ns::f<T>` is,
                // so that it reflects that instantiation's specialization.
                Some((d, _))
                    if self.ast.exprs.get(e).kind() == ExprKind::UnresolvedLookupExpr
                        && (self.ast.decls.get(d).has(DeclFlags::DEPENDENT_CTX)
                            || self
                                .ast
                                .decls
                                .get(d)
                                .ty()
                                .is_some_and(|t| self.ast.types.is_dependent(t))) =>
                {
                    let r = self.builder().dependent_reflect_expr(e, info, loc, end);
                    self.note_consteval_only(r);
                    return (r, Target::Dependent(e));
                }
                Some((d, found)) if !self.expr_has_error(e) => {
                    let naming = self.ovl.ule_found.get(&e).and_then(|f| f.naming);
                    self.resolve_written_ref(e, d, Some(found), naming);
                    let r = self.reflect_entity(d, name_loc, loc, end);
                    return (r, Target::Decl(d, Some(found)));
                }
                _ => {
                    // Names no single specialization: no target will.
                    if !self.expr_is_value_dependent(e) {
                        // The failed row has the routes of the name's
                        // lookup, as a failed call's does.
                        let name = match self.ast.exprs.get(e).kind() {
                            ExprKind::UnresolvedLookupExpr => self.ast.unresolved_name(e),
                            _ => DeclName::EMPTY,
                        };
                        self.fail_written_member_call(e, name, false);
                    }
                    e
                }
            },
        };
        if self.expr_has_error(e) {
            return (self.recover(info, &[], loc), Target::Unresolved);
        }
        let target = self.written_target(e);
        let r = match self.ast.exprs.get(e).kind() {
            ExprKind::DeclRefExpr => {
                let d = self.ast.exprs.decl(e);
                self.reflect_entity(d, name_loc, loc, end)
            }
            // `^^ns::f<T>` in a template: a dependent `CXXReflectExpr`
            // over the template-id, which substitution resolves to its
            // single specialization (spec/reflection-repr.md §2).
            ExprKind::UnresolvedLookupExpr if self.expr_is_value_dependent(e) => {
                let r = self.builder().dependent_reflect_expr(e, info, loc, end);
                self.note_consteval_only(r);
                r
            }
            ExprKind::UnresolvedLookupExpr => self.reflect_overload_set(name_loc, loc),
            _ => self.reflect_bad_operand(name_loc, loc),
        };
        (r, target)
    }

    /// The reflection of the entity declaration `d` names (after lookup;
    /// also substitution's remapped declaration).
    pub(crate) fn reflect_entity(
        &mut self,
        d: DeclId,
        name_loc: Loc,
        loc: Loc,
        end: Loc,
    ) -> ExprId {
        match self.kind_of(d) {
            // A type found by name (an injected-class-name hidden from the
            // type-id parse, say): its type.
            DeclKind::Typedef | DeclKind::TypeAlias | DeclKind::CXXRecord | DeclKind::Enum => {
                match self.ast.decls.get(d).ty() {
                    Some(t) => self.act_on_reflect_type(t, loc, end),
                    None => self.reflect_bad_operand(name_loc, loc),
                }
            }
            // [expr.reflect]/7: an id-expression naming a non-type template
            // parameter is ill-formed.
            DeclKind::NonTypeTemplateParm => {
                let text = self.decl_name(d);
                let e = self.diag(DiagId::sema_reflect_nttp, name_loc).arg(text);
                self.emit(e);
                let info = self.meta_info_type();
                self.recover(info, &[], loc)
            }
            DeclKind::CXXConstructor => self.reflect_overload_set(name_loc, loc),
            // [expr.reflect]/7: an id-expression naming a local parameter
            // of a requires-expression is ill-formed.
            DeclKind::ParmVar
                if self
                    .ast
                    .decls
                    .get(d)
                    .ctx()
                    .is_some_and(|c| self.kind_of(c) == DeclKind::RequiresExprBody) =>
            {
                let text = self.decl_name(d);
                let e = self.diag(DiagId::sema_reflect_requires_param, name_loc).arg(text);
                self.emit(e);
                let info = self.meta_info_type();
                self.recover(info, &[], loc)
            }
            _ => match self.reflectee_of_decl(d) {
                Some(r) => {
                    self.mark_reflected(d);
                    self.make_reflect_expr(r, loc, end)
                }
                None => self.reflect_bad_operand(name_loc, loc),
            },
        }
    }

    /// `^^d` names `d` as any other id-expression does: the declaration
    /// is referenced (not odr-used), so a variable, parameter or
    /// structured binding whose only use is its reflection gets no
    /// `-Wunused-*` warning, and the reflection counts as a use for
    /// `-Wunused-but-set-variable` (GCC 16.1 warns for none of them;
    /// what a metafunction or splice later does with the reflection
    /// cannot be seen from here).
    fn mark_reflected(&mut self, d: DeclId) {
        self.ast.decls.set_flags(d, DeclFlags::REFERENCED);
        if matches!(self.ast.decls.get(d).kind(), DeclKind::Var | DeclKind::ParmVar) {
            self.count_var_ref(d);
        }
    }

    /// The reflectee of the entity declaration `d` declares, keyed as
    /// `^^` keys it (spec/reflection-repr.md §1): a namespace, alias,
    /// template, value entity, or a type (its declared type, a typedef's
    /// alias kept). `None` for anything else (a constructor, a template
    /// parameter, a declaration with no entity).
    pub(crate) fn reflectee_of_decl(&mut self, d: DeclId) -> Option<Reflectee> {
        // A member of an anonymous union named from the enclosing scope
        // is that union's member ([class.union.anon]/1): one reflection,
        // the one `members_of` of the union yields.
        let d = if self.kind_of(d) == DeclKind::IndirectField {
            let chain = self.ast.indirect_field_chain(d);
            self.ast.lists.iter::<DeclId>(chain).last().unwrap_or(d)
        } else {
            d
        };
        // One reflection per entity (`Sema::same_entity`).
        let first = self.entity_decl(d);
        Some(match self.kind_of(d) {
            DeclKind::Namespace | DeclKind::TranslationUnit => Reflectee::Namespace(first),
            DeclKind::NamespaceAlias => Reflectee::NamespaceAlias(first),
            DeclKind::ClassTemplate
            | DeclKind::FunctionTemplate
            | DeclKind::VarTemplate
            | DeclKind::TypeAliasTemplate
            | DeclKind::Concept
            | DeclKind::TemplateTemplateParm => {
                let n = self.template_name_for(first);
                Reflectee::Template(self.ast.types.canonical_template_name(n))
            }
            DeclKind::Var
            | DeclKind::ParmVar
            | DeclKind::Binding
            | DeclKind::VarTemplateSpecialization
            | DeclKind::Field
            | DeclKind::IndirectField
            | DeclKind::EnumConstant
            | DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConversion
            | DeclKind::CXXDestructor => Reflectee::Decl(first),
            DeclKind::Typedef | DeclKind::TypeAlias | DeclKind::CXXRecord | DeclKind::Enum => {
                let t = self.ast.decls.get(d).ty().filter(|&t| t != QualType::ERROR)?;
                Reflectee::Type(self.ast.reflection_type(t))
            }
            _ => return None,
        })
    }

    /// The `CXXReflectExpr` of `r`, a consteval-only leaf
    /// ([`Sema::note_consteval_only`]); past the reflection table's limit,
    /// the fatal `sema_too_many_reflections` and a recovery expression
    /// ([`Sema::build_reflect_expr`]).
    pub(crate) fn make_reflect_expr(&mut self, r: Reflectee, loc: Loc, end: Loc) -> ExprId {
        let info = self.meta_info_type();
        let e = self.build_reflect_expr(r, info, loc, end);
        if self.ast.exprs.get(e).kind() == ExprKind::CXXReflectExpr {
            self.note_consteval_only(e);
        }
        e
    }

    /// [expr.reflect]/7: an id-expression that names an overload set does
    /// not designate an entity.
    pub fn reflect_overload_set(&mut self, name_loc: Loc, loc: Loc) -> ExprId {
        self.error(DiagId::sema_reflect_overload_set, name_loc);
        // No row lists the set, so a key whose attempt fails on it, or whose
        // constraint is unsatisfied for it, is not certified (spec/ast.md
        // §18.14.12). A requirement is, by its own failure.
        if self.inst.stack.is_sfinae()
            && (self.in_failed_attempt_scope() || self.in_constraint_scope())
        {
            self.note_failed_sfinae_lookup_miss(name_loc);
        }
        let info = self.meta_info_type();
        self.recover(info, &[], loc)
    }

    /// [expr.reflect]/1: the operand is none of the reflectable forms.
    pub fn reflect_bad_operand(&mut self, at: Loc, loc: Loc) -> ExprId {
        self.error(DiagId::sema_reflect_operand, at);
        let info = self.meta_info_type();
        self.recover(info, &[], loc)
    }

    /// `^^nns template name` where `name` does not denote a template
    /// ([expr.reflect]/2): clang's error for `template` before a
    /// non-template, at the name.
    pub fn reflect_template_kw_non_template(
        &mut self,
        qual: Qualifier,
        name: Symbol,
        written: Option<ReflectName>,
        name_loc: Loc,
        loc: Loc,
    ) -> ExprId {
        let text = crate::decl::sym_str(self, name);
        let d = self.diag(DiagId::sema_template_kw_refers_to_non_template, name_loc).arg(text);
        self.emit(d);
        let info = self.meta_info_type();
        let r = self.recover(info, &[], loc);
        if written.is_some() {
            let dn = DeclName::ident(name);
            let (found, walk) = self.lookup_reflect_name(Some(qual), dn, written);
            let target = self.reflect_target(&found, &found.decls);
            self.note_written_reflect_target(r, written, target, walk, Some(qual.nns));
        }
        r
    }

    /// The namespace or class `name ::` names in `ctx` (the current scope
    /// when `None`), for the parser's bare-template-name lookahead: plain
    /// namespaces, namespace aliases and classes only.
    pub fn lookup_nested_ctx(&self, name: Symbol, ctx: Option<DeclId>) -> Option<DeclId> {
        let found = match ctx {
            Some(c) => self.lookup_qualified(c, name, LookupKind::Nested),
            None => self.lookup_name(name, LookupKind::Nested),
        };
        let &[d] = found.decls.as_slice() else { return None };
        let d = self.ast.resolve_alias(self.ast.strip_shadow(d));
        matches!(self.kind_of(d), DeclKind::Namespace | DeclKind::CXXRecord).then_some(d)
    }

    /// True if `name` in `ctx` (the current scope when `None`) finds a
    /// template itself — not an injected-class-name, which is a type
    /// when no `<` follows ([temp.local]/1) — for the parser's
    /// bare-template-name lookahead.
    pub fn names_template(&self, name: Symbol, ctx: Option<DeclId>) -> bool {
        let found = match ctx {
            Some(c) => self.lookup_qualified(c, name, LookupKind::Ordinary),
            None => self.lookup_name(name, LookupKind::Ordinary),
        };
        found.decls.iter().any(|&d| {
            matches!(
                self.kind_of(self.ast.strip_shadow(d)),
                DeclKind::ClassTemplate
                    | DeclKind::FunctionTemplate
                    | DeclKind::VarTemplate
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::Concept
                    | DeclKind::TemplateTemplateParm
            )
        })
    }

    /// Whether lookup of `name` in `ctx` (the current scope when `None`)
    /// finds a declaration that replaced a using-declarator: then `^^`
    /// of the reflection-name is ill-formed even when the name is a
    /// type-name ([expr.reflect]/5.1 comes before the type-id form, /6),
    /// so the parser does not take the type-id path for it.
    pub fn names_using_declarator(&self, name: Symbol, ctx: Option<DeclId>) -> bool {
        let found = match ctx {
            Some(c) => self.lookup_qualified(c, name, LookupKind::Ordinary),
            None => self.lookup_name(name, LookupKind::Ordinary),
        };
        found.found.iter().any(|&f| self.ast.strip_shadow(f) != f)
    }

    /// The pattern class of the class template `name` in `ctx` (the
    /// current scope when `None`) finds, for the parser's lookahead past
    /// a qualifier `C<args>::`.
    pub fn class_template_pattern(&self, name: Symbol, ctx: Option<DeclId>) -> Option<DeclId> {
        let found = match ctx {
            Some(c) => self.lookup_qualified(c, name, LookupKind::Ordinary),
            None => self.lookup_name(name, LookupKind::Ordinary),
        };
        let &[d] = found.decls.as_slice() else { return None };
        let d = self.ast.strip_shadow(d);
        if self.kind_of(d) != DeclKind::ClassTemplate {
            return None;
        }
        self.ast.template_info(d).and_then(|t| t.pattern)
    }

    /// True if `c` is a class whose name is `name` (`C::C` names its
    /// constructors, [class.qual]/2).
    pub fn is_class_named(&self, c: DeclId, name: Symbol) -> bool {
        self.kind_of(c) == DeclKind::CXXRecord
            && self.ast.decls.get(c).name().as_ident() == Some(name)
    }
}
