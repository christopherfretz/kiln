//! Redeclarations of a name as a different kind of entity involving
//! templates, typedefs and namespaces ([basic.scope.scope]/4,
//! [temp.pre]/7, [dcl.type.elab]/2): clang's "redefinition of 'X' as
//! different kind of symbol" between a class template and any other
//! declaration of its scope, "definition of type 'X' conflicts with
//! typedef of the same name", and "template 'X' cannot be referenced
//! with the 'struct' specifier" (spec/sema-templates.md §3.13).
//!
//! WP-3856 adds the name-kind conflicts of one namespace scope that the
//! per-form checks missed ([`NewForm`], spec/sema.md §4.6): function and
//! variable templates and concepts against the other kinds, every form
//! against a block-scope `extern` or function declaration whose target
//! scope is the namespace ([dcl.meaning.general]/3), and namespaces,
//! class and variable templates and concepts against the using-shadows of
//! the scope ([namespace.udecl]/11).

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclKind, FriendKind};
use kiln_ast::names::DeclName;
use kiln_ast::types::TagKeyword;
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::decl::sym_str;
use crate::lookup::{Found, LookupKind, is_tag_kind};

/// What a new declaration whose name may conflict is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NewKind {
    /// A class template (a primary template's declaration or definition).
    ClassTemplate,
    /// A non-template class or enumeration declaration or definition.
    Tag,
    /// A non-template variable.
    Var,
    /// A non-template function.
    Function,
}

/// A new namespace-scope (or block-scope `extern`) declaration checked by
/// [`Sema::form_kind_conflict`] (WP-3856).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum NewForm {
    /// A namespace definition or namespace alias.
    Namespace,
    /// A typedef-name or alias declaration (an alias template too).
    Typedef,
    /// A primary class template.
    ClassTemplate,
    /// A primary function template.
    FunctionTemplate,
    /// A primary variable template.
    VarTemplate,
    /// A concept definition.
    Concept,
    /// An enumerator of an unscoped enumeration.
    Enumerator,
    /// A block-scope `extern` variable declaration.
    BlockVar,
    /// A block-scope function declaration.
    BlockFunction,
}

/// What a new declaration conflicts with ([`Sema::form_kind_conflict`]).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum KindHit {
    /// A declaration of the scope, or a block-scope `extern` or function
    /// declaration whose target scope it is.
    Decl(DeclId),
    /// A using-shadow of the scope.
    Shadow(DeclId),
}

impl Sema<'_, '_> {
    /// The block-scope `extern` variable and function declarations named
    /// `name` whose target scope is namespace `ns` ([dcl.meaning.general]/3;
    /// [`Sema::local_externs`]), in declaration order: those a redeclaration
    /// can find ([`Sema::module_local_extern_candidate`]).
    pub(crate) fn local_externs_named(
        &self,
        ns: DeclId,
        name: Symbol,
    ) -> impl DoubleEndedIterator<Item = DeclId> + '_ {
        let ns = self.ast.first(ns);
        self.local_externs
            .iter()
            .filter(move |&&(n, s, d)| {
                n == ns && s == name && self.module_local_extern_candidate(d)
            })
            .map(|x| x.2)
    }

    /// The namespace whose scope is the current scope, if it is a
    /// namespace scope (not a block, class or enumeration).
    pub(crate) fn current_namespace_scope(&self) -> Option<DeclId> {
        if self.in_local_scope() {
            return None;
        }
        let c = self.ast.redecl_context(self.ctx);
        matches!(self.kind_of(c), DeclKind::Namespace | DeclKind::TranslationUnit).then_some(c)
    }

    /// The declaration a new declaration `new` of `name` conflicts with
    /// that the form's own redeclaration checks do not see
    /// ([basic.scope.scope]/4 and /6, [namespace.udecl]/11, [basic.link]/11;
    /// clang's redeclaration lookup with `IDNS_LocalExtern`, WP-3856):
    /// - a function template, variable template or concept against an
    ///   ordinary declaration of the scope of another kind (a variable
    ///   template conflicts with a class too: it declares no variable
    ///   [basic.scope.scope]/4.2 exempts);
    /// - a namespace, class template, variable template or concept against
    ///   a using-shadow of the scope whose target is of another kind;
    /// - any of the forms against a block-scope `extern` or function
    ///   declaration of the scope's namespace that no declaration of the
    ///   scope redeclares (a function template overloads a function);
    /// - a block-scope `extern` or function declaration against a
    ///   namespace, enumerator, class, variable, alias or function
    ///   template or concept of the innermost enclosing namespace.
    pub(crate) fn form_kind_conflict(&self, name: Symbol, new: NewForm) -> Option<KindHit> {
        if self.is_c() {
            return None;
        }
        if matches!(new, NewForm::BlockVar | NewForm::BlockFunction) {
            return self.block_kind_conflict(name, new == NewForm::BlockVar);
        }
        let ns = self.current_namespace_scope()?;
        let scope = self.lookup_current_scope(name);
        if matches!(new, NewForm::FunctionTemplate | NewForm::VarTemplate | NewForm::Concept) {
            let found = scope.iter().copied().find(|&d| {
                if self.ast.decls.get(d).misc().friend() == FriendKind::Undeclared
                    || self.ast.described_template(d).is_some()
                {
                    return false;
                }
                let k = self.kind_of(d);
                match new {
                    NewForm::FunctionTemplate => matches!(
                        k,
                        DeclKind::Namespace
                            | DeclKind::NamespaceAlias
                            | DeclKind::Var
                            | DeclKind::EnumConstant
                            | DeclKind::Typedef
                            | DeclKind::TypeAlias
                            | DeclKind::Concept
                    ),
                    NewForm::VarTemplate => {
                        k.is_function()
                            || matches!(
                                k,
                                DeclKind::Namespace
                                    | DeclKind::NamespaceAlias
                                    | DeclKind::Var
                                    | DeclKind::CXXRecord
                                    | DeclKind::Enum
                                    | DeclKind::EnumConstant
                                    | DeclKind::Typedef
                                    | DeclKind::TypeAlias
                                    | DeclKind::Concept
                            )
                    }
                    // A concept against a concept is
                    // `Sema::act_concept`'s redefinition.
                    _ => k != DeclKind::Concept,
                }
            });
            if let Some(d) = found {
                return Some(KindHit::Decl(d));
            }
        }
        let shadow = self.current_scope_shadows(name).into_iter().find(|&s| {
            if self.ast.decls.hidden_shadow(s).is_some() {
                return false;
            }
            let t = self.kind_of(self.ast.strip_shadow(s));
            match new {
                NewForm::Namespace | NewForm::Concept => true,
                NewForm::ClassTemplate => {
                    t.is_function()
                        || matches!(
                            t,
                            DeclKind::Var | DeclKind::EnumConstant | DeclKind::FunctionTemplate
                        )
                }
                NewForm::VarTemplate => is_tag_kind(t),
                _ => false,
            }
        });
        if let Some(s) = shadow {
            return Some(KindHit::Shadow(s));
        }
        // A block-scope declaration redeclared in the scope is the scope's
        // declaration, checked by the form itself. A hidden friend is not:
        // the form does not see it.
        let redeclared = |e: DeclId| {
            scope.iter().any(|&d| {
                self.ast.first(d) == self.ast.first(e)
                    && self.ast.decls.get(d).misc().friend() != FriendKind::Undeclared
            })
        };
        self.local_externs_named(ns, name)
            .find(|&e| {
                !redeclared(e)
                    && (new != NewForm::FunctionTemplate || self.kind_of(e) == DeclKind::Var)
            })
            .map(KindHit::Decl)
    }

    /// [`Sema::form_kind_conflict`] for a block-scope `extern` variable
    /// (`var`) or function declaration: a namespace, enumerator, class,
    /// variable or alias template or concept (a function template too, for
    /// a variable) of the innermost enclosing namespace's own scope.
    fn block_kind_conflict(&self, name: Symbol, var: bool) -> Option<KindHit> {
        if !self.in_local_scope() || self.in_template() {
            return None;
        }
        let ns = self.enclosing_namespace()?;
        self.ast
            .lookup_local(ns, DeclName::ident(name))
            .iter_with_inline()
            .filter(|&(_, via_inline)| !via_inline)
            .map(|(d, _)| d)
            .find(|&d| {
                if self.ast.decls.get(d).misc().friend() == FriendKind::Undeclared {
                    return false;
                }
                let k = self.kind_of(d);
                matches!(
                    k,
                    DeclKind::Namespace
                        | DeclKind::EnumConstant
                        | DeclKind::ClassTemplate
                        | DeclKind::VarTemplate
                        | DeclKind::TypeAliasTemplate
                        | DeclKind::Concept
                ) || var && k == DeclKind::FunctionTemplate
            })
            .map(KindHit::Decl)
    }

    /// Reports [`Sema::form_kind_conflict`] for a new declaration of
    /// `name` at `loc`: clang's "redefinition of 'x' as different kind of
    /// symbol" noted at the earlier declaration (or using-declarator); a
    /// class or variable template against a using-shadow is "declaration
    /// conflicts with target of using declaration already in scope"
    /// (clang `checkUsingShadowRedecl`); an enumerator against a block
    /// `extern` is a plain "redefinition" (clang `ActOnEnumConstant`).
    /// True when diagnosed.
    pub(crate) fn diagnose_form_kind_conflict(
        &mut self,
        name: Symbol,
        new: NewForm,
        loc: Loc,
    ) -> bool {
        let Some(hit) = self.form_kind_conflict(name, new) else { return false };
        self.report_form_kind_conflict(name, new, hit, loc);
        true
    }

    /// The diagnostic of [`Sema::diagnose_form_kind_conflict`] for `hit`.
    pub(crate) fn report_form_kind_conflict(
        &mut self,
        name: Symbol,
        new: NewForm,
        hit: KindHit,
        loc: Loc,
    ) {
        let msg = match hit {
            KindHit::Shadow(s) if matches!(new, NewForm::ClassTemplate | NewForm::VarTemplate) => {
                let t = self.ast.strip_shadow(s);
                self.diag(DiagId::sema_using_decl_conflict_reverse, loc)
                    .with_note(self.diag(DiagId::note_using_decl_target, self.decl_loc(t)))
                    .with_note(self.diag(DiagId::note_using_decl, self.decl_loc(s)))
            }
            KindHit::Shadow(p) | KindHit::Decl(p) => {
                let id = if new == NewForm::Enumerator {
                    DiagId::sema_redefinition
                } else {
                    DiagId::sema_redefinition_different_kind
                };
                let at = match hit {
                    KindHit::Shadow(s) => self.decl_loc(s),
                    KindHit::Decl(_) => self.conflict_loc(p),
                };
                self.diag(id, loc)
                    .arg(sym_str(self, name))
                    .with_note(self.diag(DiagId::note_previous_definition, at))
            }
        };
        self.emit(msg);
    }

    /// The declaration of the current scope a new declaration `new` of
    /// `name` conflicts with, by kind (clang's IDNS-filtered redeclaration
    /// lookup): a class template conflicts with anything but a class
    /// template; a tag with a class, variable or alias template, a
    /// concept or a namespace; a variable with any template or concept; a
    /// function with any template but a function template (overloads).
    /// Friends not yet declared in the scope are not found.
    pub(crate) fn template_kind_conflict(&self, name: Symbol, new: NewKind) -> Option<DeclId> {
        self.lookup_current_scope(name).into_iter().rev().find(|&d| {
            if self.ast.decls.get(d).misc().friend() == FriendKind::Undeclared {
                return false;
            }
            let k = self.kind_of(d);
            let templ = matches!(
                k,
                DeclKind::ClassTemplate
                    | DeclKind::VarTemplate
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::Concept
            );
            match new {
                NewKind::ClassTemplate => {
                    k != DeclKind::ClassTemplate && self.ast.described_template(d).is_none()
                }
                NewKind::Tag => {
                    templ || matches!(k, DeclKind::Namespace | DeclKind::NamespaceAlias)
                }
                NewKind::Var => templ || k == DeclKind::FunctionTemplate,
                NewKind::Function => templ,
            }
        })
    }

    /// Reports a declaration of `name` at `loc` conflicting by kind with
    /// one of its scope ([`Sema::template_kind_conflict`]). True when
    /// diagnosed.
    pub(crate) fn diagnose_template_kind_conflict(
        &mut self,
        name: Symbol,
        new: NewKind,
        loc: Loc,
    ) -> bool {
        let Some(p) = self.template_kind_conflict(name, new) else { return false };
        let msg = self.diag(DiagId::sema_redefinition_different_kind, loc).arg(sym_str(self, name));
        let msg = msg.with_note(self.diag(DiagId::note_previous_definition, self.conflict_loc(p)));
        self.emit(msg);
        true
    }

    /// A non-template class or enumeration declared or defined as `name`
    /// where its scope has a typedef of that name that names no tag
    /// `name` of the typedef's scope ([dcl.typedef]/6: clang's
    /// `err_tag_definition_of_typedef`). True when diagnosed.
    pub(crate) fn diagnose_tag_typedef_conflict(&mut self, name: Symbol, loc: Loc) -> bool {
        let found = self.lookup_current_scope(name).into_iter().rev().find(|&d| {
            matches!(self.kind_of(d), DeclKind::Typedef | DeclKind::TypeAlias)
                && self.ast.decls.get(d).misc().friend() != FriendKind::Undeclared
        });
        let Some(td) = found else { return false };
        let underlying = self.ast.decls.typedef(td).map(|t| t.underlying);
        let tag = underlying.and_then(|u| {
            let t = self.ast.types.canonical(u);
            self.ast.types.as_record(t).or_else(|| self.ast.types.as_enum(t))
        });
        if let Some(tag) = tag
            && self.ast.decls.get(tag).name() == DeclName::ident(name)
            && self.ast.decls.get(tag).ctx().map(|c| self.ast.redecl_context(c))
                == self.ast.decls.get(td).ctx().map(|c| self.ast.redecl_context(c))
        {
            return false;
        }
        let alias = u32::from(self.kind_of(td) == DeclKind::TypeAlias);
        let quoted = format!("'{}'", sym_str(self, name));
        let note =
            self.diag(DiagId::note_entity_declared_here, self.ast.decls.get(td).loc()).arg(quoted);
        let msg = self
            .diag(DiagId::sema_tag_definition_of_typedef, loc)
            .arg(sym_str(self, name))
            .arg(alias)
            .with_note(note);
        self.emit(msg);
        true
    }

    /// The rule of [`LookupKind::Elaborated`] for `keyword name`, unqualified
    /// or a name of `qualifier`, whose tag lookup found `tag`: a typedef,
    /// type alias or type template that lookup finds instead of the tag, in a
    /// nearer scope, or beside it makes the reference ill-formed
    /// ([basic.lookup.elab]/1 ignores only non-type names,
    /// [dcl.type.elab]/2). Reported as clang does: with
    /// `err_tag_reference_non_tag` instead of the tag, and by
    /// [`Self::diagnose_ambiguous_tag`] beside it. True when diagnosed.
    pub(crate) fn diagnose_tag_hidden_by_type_name(
        &mut self,
        keyword: TagKeyword,
        (name, loc): (Symbol, Loc),
        qualifier: Option<DeclId>,
        tag: DeclId,
    ) -> bool {
        // C17 6.2.3p1: a typedef name never hides a tag in C. The lookup
        // below finds tags only there; this return saves it.
        if self.is_c() {
            return false;
        }
        let found = self.lookup_elaborated(name, qualifier);
        if found.decls.len() > 1 && self.diagnose_ambiguous_tag(name, qualifier, loc) {
            return true;
        }
        let first = self.ast.first(tag);
        // The tag itself, also beside a typedef-name that the tag was
        // diagnosed as redeclaring.
        if found.decls.iter().any(|&d| self.ast.first(d) == first) {
            return false;
        }
        if found.decls.iter().any(|&d| self.ast.typedef_names_own_tag(d)) {
            return false;
        }
        self.diagnose_tag_reference_non_tag(keyword, name, &found.decls, loc)
    }

    /// What an elaborated-type-specifier's name finds
    /// ([`LookupKind::Elaborated`]), for a check: the reference's own lookup
    /// has set the lookup-time mark (spec/ast.md §18.17.1).
    pub(crate) fn lookup_elaborated(&self, name: Symbol, qualifier: Option<DeclId>) -> Found {
        self.lmarks.suspend(true);
        let found = match qualifier {
            Some(q) => self.lookup_qualified(q, name, LookupKind::Elaborated),
            None => self.lookup_name(name, LookupKind::Elaborated),
        };
        self.lmarks.suspend(false);
        found
    }

    /// Reports the reference `keyword name`, unqualified or a name of
    /// `qualifier`, whose tag lookup found the several entities `tags`. A
    /// typedef-name or type template of a nearer scope hides them all
    /// ([`LookupKind::Elaborated`] finds it alone) and is reported instead.
    pub(crate) fn diagnose_ambiguous_tag_reference(
        &mut self,
        keyword: TagKeyword,
        (name, loc): (Symbol, Loc),
        qualifier: Option<DeclId>,
        tags: &[DeclId],
    ) {
        if self.diagnose_ambiguous_tag(name, qualifier, loc) {
            return;
        }
        let found = self.lookup_elaborated(name, qualifier).decls;
        if self.diagnose_tag_reference_non_tag(keyword, name, &found, loc) {
            return;
        }
        let mut tags = tags.to_vec();
        if qualifier.is_some() {
            tags.reverse();
        }
        self.diagnose_ambiguous_reference(DeclName::ident(name), &tags, qualifier.is_none(), loc);
    }

    /// Reports the reference to the tag `name`, unqualified or a name of
    /// `qualifier`, whose lookup finds several entities. Through the
    /// using-directives of a qualifying namespace, a tag of one namespace
    /// beside another name of a second one is clang's `err_hidden_tag`, also
    /// when a typedef-name designates that tag; otherwise two names for one
    /// type are no ambiguity ([basic.lookup.general]/4). True when diagnosed.
    fn diagnose_ambiguous_tag(
        &mut self,
        name: Symbol,
        qualifier: Option<DeclId>,
        loc: Loc,
    ) -> bool {
        let found = self.lookup_elaborated(name, qualifier);
        let dname = DeclName::ident(name);
        if self.diagnose_member_ambiguity(&found, dname, loc) {
            return true;
        }
        let is_tag = |d: DeclId| is_tag_kind(self.kind_of(d));
        // clang lists the declarations latest-nominated first, and resolves
        // each nominated namespace alone: one with a tag and a typedef-name
        // for it gives the tag.
        let nominated = qualifier.map_or(Vec::new(), |q| self.nominated_results(q, dname));
        let mut decls: Vec<DeclId> = Vec::new();
        for &d in nominated.iter().rev().flatten() {
            if found.decls.contains(&d) && !decls.contains(&d) {
                decls.push(d);
            }
        }
        if nominated.is_empty() {
            decls.clone_from(&found.decls);
        }
        let of_tag = |own: &[DeclId]| matches!(own, &[d] if is_tag(d));
        if nominated.iter().any(|own| of_tag(own)) && nominated.iter().any(|own| !of_tag(own)) {
            let mut msg = self.diag(DiagId::sema_hidden_tag, loc).arg(sym_str(self, name));
            for (tags, note) in
                [(true, DiagId::note_hidden_tag), (false, DiagId::note_hiding_object)]
            {
                for &d in decls.iter().filter(|&&d| is_tag(d) == tags) {
                    msg = msg.with_note(self.diag(note, self.conflict_loc(d)));
                }
            }
            self.emit(msg);
            return true;
        }
        if !self.is_ambiguous_lookup(&found) {
            return false;
        }
        self.diagnose_ambiguous_reference(dname, &decls, qualifier.is_none(), loc);
        true
    }

    /// What `struct q::name` finds in each namespace that `q` nominates, in
    /// the order of the lookup. Empty when `q` itself declares the name.
    fn nominated_results(&self, q: DeclId, name: DeclName) -> Vec<Vec<DeclId>> {
        // For symmetry with `lookup_elaborated`. No test can see it: this only
        // repeats a lookup that has left the same marks.
        self.lmarks.suspend(true);
        let hits = self.lookup_qualified_walk(q, name, LookupKind::Elaborated, true).1.udirs;
        self.lmarks.suspend(false);
        hits.chunk_by(|a, b| a.nominated == b.nominated)
            .map(|own| self.filter(own.iter().map(|h| h.decl), LookupKind::Elaborated).decls)
            .collect()
    }

    /// `friend class-key name;` whose ordinary lookup finds a typedef,
    /// type alias, class template or alias template (`found`, the last
    /// eligible type) that differs from the tag lookup's `prev`
    /// ([dcl.type.elab]/2-4, clang `ActOnTag`). True when diagnosed.
    pub(crate) fn diagnose_friend_tag_non_tag(
        &mut self,
        keyword: TagKeyword,
        name: Symbol,
        prev: Option<DeclId>,
        found: Option<DeclId>,
        loc: Loc,
    ) -> bool {
        let Some(t) = found else { return false };
        let non_tag = matches!(
            self.kind_of(t),
            DeclKind::Typedef
                | DeclKind::TypeAlias
                | DeclKind::ClassTemplate
                | DeclKind::TypeAliasTemplate
        );
        if !non_tag
            || prev.is_some_and(|p| self.ast.first(p) == self.ast.first(t))
            || self.ast.typedef_names_own_tag(t)
        {
            return false;
        }
        self.diagnose_tag_reference_non_tag(keyword, name, &[t], loc)
    }

    /// An elaborated-type-specifier `keyword name` whose tag lookup found
    /// `found`, a typedef, a type alias or a template rather than a class
    /// ([dcl.type.elab]/2: clang's `err_tag_reference_non_tag`). True when
    /// diagnosed.
    pub(crate) fn diagnose_tag_reference_non_tag(
        &mut self,
        keyword: TagKeyword,
        name: Symbol,
        found: &[DeclId],
        loc: Loc,
    ) -> bool {
        let pick = found.iter().rev().find_map(|&d| {
            let sel: u32 = match self.kind_of(d) {
                DeclKind::Typedef => 4,
                DeclKind::TypeAlias => 5,
                DeclKind::ClassTemplate => 6,
                DeclKind::TypeAliasTemplate => 7,
                DeclKind::TemplateTemplateParm => 8,
                _ => return None,
            };
            Some((d, sel))
        });
        let Some((d, sel)) = pick else { return false };
        if sel == 8 {
            // A template template parameter: clang's
            // `DiagnoseTemplateParameterShadow` ([temp.local]/6).
            self.check_template_param_shadow(name, loc);
            return true;
        }
        let note = self.diag(DiagId::note_declared_at, self.conflict_loc(d));
        let msg = self
            .diag(DiagId::sema_tag_reference_non_tag, loc)
            .arg(sel)
            .arg(sym_str(self, name))
            .arg(keyword.spelling())
            .with_note(note);
        self.emit(msg);
        true
    }
}

impl Sema<'_, '_> {
    /// Where clang's note for `d` points: its name, or for an alias
    /// template its `using` keyword.
    pub(crate) fn conflict_loc(&self, d: DeclId) -> Loc {
        (self.kind_of(d) == DeclKind::TypeAliasTemplate)
            .then(|| self.ast.template_info(d).and_then(|i| i.pattern))
            .flatten()
            .and_then(|p| self.templ.alias_using_loc.get(&p).copied())
            .unwrap_or_else(|| self.ast.decls.get(d).loc())
    }

    /// `template<> struct S;` naming the non-template class `prev`
    /// ([temp.expl.spec]/1 specializes a template or a member of one):
    /// clang's `err_spec_member_not_instantiated`, after the extraneous
    /// `template<>` error.
    pub(crate) fn diag_spec_member_not_instantiated(&mut self, prev: DeclId, loc: Loc) {
        let note = self.diag(DiagId::note_specialized_decl, self.ast.decls.get(prev).loc());
        let msg = self
            .diag(DiagId::sema_spec_member_not_instantiated, loc)
            .arg(self.qualified_decl_name(prev))
            .with_note(note);
        self.emit(msg);
    }
}
