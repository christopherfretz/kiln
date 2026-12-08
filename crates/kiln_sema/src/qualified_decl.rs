//! A declarator-id with a nested-name-specifier must be declared in a
//! scope that encloses the qualifier's ([dcl.meaning.general]/2, clang's
//! `Sema::diagnoseQualifiedDeclaration`; WP-191): `T(::a);` in a block
//! cannot redeclare the global `a`.

use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::{DeclId, NnsId};
use kiln_diag::{Diag, DiagId};
use kiln_source::{Loc, Span};

use crate::Sema;
use crate::decl::sym_str;
use crate::declspec::{DeclSpec, Declarator};

fn is_record(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
    )
}

/// The outcome of [`Sema::diagnose_qualified_declaration`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum QualifiedDecl {
    /// Declare as written.
    Keep,
    /// Diagnosed; declare it as if it were unqualified (clang's
    /// `SS.clear()`).
    Unqualify,
    /// Diagnosed; the declaration is dropped (clang marks it invalid).
    Drop,
    /// Diagnosed in a function: the variable is declared unqualified and
    /// invalid in the block, as clang pushes its invalid out-of-line
    /// declaration on the block's scope chain, so a later redeclaration of
    /// the name in the block is diagnosed against it (WP-235).
    DropLocal,
}

impl Sema<'_, '_> {
    /// A non-friend declarator-id qualified by a templated class that has
    /// no definition ([expr.prim.id.qual]/1, [class.mfct]/1: a member is
    /// defined out of line only for a defined class). A class that is
    /// not templated was reported as an incomplete nested-name-specifier
    /// already ([`Sema::require_complete_nns_ctx`]); here the class is a
    /// member of the current instantiation (`G<T>::H::`) or a member
    /// class template of a specialization (`A<int>::C<U>::`). A
    /// constructor name requires the class complete (clang
    /// `getConstructorName` → `RequireCompleteDeclContext`,
    /// `err_incomplete_nested_name_spec` printing the class's own name,
    /// at the last qualifier name under clang 19 and at the specifier's
    /// begin under clang 22, no note); any other declarator-id is clang's
    /// `err_member_def_undefined_record` at its name. Either way the
    /// declaration is dropped, so no "does not match" follows (clang's
    /// `HandleDeclarator` returns no declaration). True after the
    /// diagnostic.
    pub(crate) fn diagnose_undefined_qualifier(&mut self, ds: &DeclSpec, d: &Declarator) -> bool {
        use crate::declspec::SpecialName;
        let Some(dc) = d.qualifier else { return false };
        if ds.friend.is_some() || d.friend || !self.inst.stack.is_empty() {
            return false;
        }
        if self.kind_of(dc) != DeclKind::CXXRecord
            || self.ast.definition(dc).is_some()
            || !(self.is_dependent_ctx(dc) || self.ast.decls.get(dc).has(DeclFlags::DEPENDENT_CTX))
            || self
                .defining
                .iter()
                .chain(&self.suspended_defining)
                .any(|&x| self.ast.first(x) == self.ast.first(dc))
        {
            return false;
        }
        if let Some((SpecialName::Constructor(_), _)) = d.special {
            let last = if d.qual_last.is_valid() { d.qual_last } else { d.id_qual };
            let at = if self.clang_compat >= 22 && d.id_qual.is_valid() { d.id_qual } else { last };
            let name = format!("'{}'", self.decl_name(dc));
            let m = self.diag(DiagId::sema_incomplete_nested_name_spec, at).arg(name);
            self.emit(m);
            return true;
        }
        let Some((name, loc)) = self.qualified_declarator_name(d) else { return false };
        let class = self.class_context_str(dc);
        let m = self.diag(DiagId::sema_member_def_undefined_record, loc).arg(name).arg(class);
        self.emit(m);
        true
    }

    /// clang's `diagnoseQualifiedDeclaration` for a non-friend declarator
    /// whose declarator-id is qualified: what to do with the declaration.
    /// Every declarator-id is checked: an identifier, an
    /// operator-function-id, a conversion-function-id, a
    /// literal-operator-id, a constructor or destructor name (WP-235),
    /// also of a templated declaration (WP-1174). Only a template-id
    /// declarator's enclosing scope is checked elsewhere (clang's
    /// `CheckTemplateSpecializationScope`, [`Sema::check_spec_scope`]).
    pub(crate) fn diagnose_qualified_declaration(
        &mut self,
        ds: &DeclSpec,
        d: &Declarator,
    ) -> QualifiedDecl {
        let Some(dc) = d.qualifier else { return QualifiedDecl::Keep };
        if ds.friend.is_some() || d.friend || !self.inst.stack.is_empty() {
            return QualifiedDecl::Keep;
        }
        // [temp.class.general]/3, [temp.spec.partial.general]/7: a
        // dependent `P<T*>::` names no partial specialization (clang's
        // `err_template_qualified_declarator_no_match`; clang 22 prints
        // the specifier without its trailing `::`).
        if let Some((t, nns)) = self.templ.unmatched_qualifier.take()
            && t == dc
        {
            let mut q = self.nns_str(nns);
            if self.clang_compat >= 22 && q.ends_with("::") {
                q.truncate(q.len() - 2);
            }
            let m = self.diag(DiagId::sema_template_qualified_declarator_no_match, d.name_loc());
            self.emit(m.arg(q));
            return QualifiedDecl::Drop;
        }
        let cur = self.qualified_decl_scope();
        let cur_kind = self.kind_of(cur);
        if let Some(r) = self.diagnose_exported_qualified(d, dc, cur) {
            return r;
        }
        if self.ast.first(cur) == self.ast.first(dc) && !self.module_in_export_decl() {
            // DR482: a qualifier naming the scope the declaration is in.
            // `struct X { void X::f(); };` is an error (clang's
            // `err_member_extra_qualification`; the qualifier is
            // dropped), for constructor, destructor and operator names
            // too; `namespace N { void N::f(); }` is
            // `-Wextra-qualification`.
            let Some((n, loc)) = self.qualified_declarator_name(d) else {
                return QualifiedDecl::Keep;
            };
            let conversion =
                matches!(d.special, Some((crate::declspec::SpecialName::Conversion(_), _)));
            if is_record(cur_kind)
                && (conversion
                    || d.lit_suffix.is_some()
                    || matches!(
                        d.special,
                        Some((crate::declspec::SpecialName::LiteralOperator(_), _))
                    ))
            {
                // `struct X { X::operator int(); };` is clang's access
                // declaration parse, and a member literal operator is
                // rejected on its own; not diagnosed here.
                return QualifiedDecl::Keep;
            }
            if is_record(cur_kind) {
                let m = self.diag(DiagId::sema_member_extra_qualification, loc).arg(&n);
                self.emit(m);
                return QualifiedDecl::Unqualify;
            }
            // [temp.explicit]/2: an explicit instantiation may qualify a
            // namespace-scope entity with its enclosing namespace or `::`
            // without triggering `-Wextra-qualification` (clang
            // `ActOnExplicitInstantiation` skips `diagnoseQualifiedDeclaration`).
            if self.templ.explicit_inst.is_some() && self.at_explicit_head() {
                return QualifiedDecl::Keep;
            }
            let m = self.diag(DiagId::sema_namespace_member_extra_qualification, loc).arg(&n);
            self.emit(m);
            return QualifiedDecl::Keep;
        }
        let Some((n, loc)) = self.qualified_declarator_name(d) else {
            return QualifiedDecl::Keep;
        };
        let explicit_inst = self.templ.explicit_inst.is_some() && self.at_explicit_head();
        if !self.encloses(cur, dc) {
            // Only a template-id declarator is exempt from the
            // does-not-enclose error (clang passes
            // `IsMemberSpecialization = false` from `HandleDeclarator`):
            // its scope is checked as a specialization's
            // ([`Sema::check_spec_scope`]). A templated declaration, an
            // explicit specialization without a template-id and a member
            // specialization are all checked here (WP-1174).
            // An explicit instantiation's scope is checked against the
            // instantiated entity ([`Sema::check_explicit_inst_scope`],
            // clang's `CheckExplicitInstantiationScope`).
            if d.spec_id.is_none() && !explicit_inst {
                let m = self.not_enclosing_diag(cur, dc, &n, loc);
                self.emit(m);
                let var_like = !ds.is_typedef()
                    && !matches!(d.chunks.first(), Some(crate::declspec::Chunk::Function { .. }));
                if cur_kind.is_function() && !is_record(cur_kind) && var_like {
                    return QualifiedDecl::DropLocal;
                }
                return QualifiedDecl::Drop;
            }
            if is_record(cur_kind) {
                let m = self.diag(DiagId::sema_member_qualification, loc).arg(&n);
                self.emit(m);
                return QualifiedDecl::Keep;
            }
        } else if is_record(cur_kind) {
            // [class.mem.general]/7 (`struct A { struct B { void f(); };
            // void B::f(); };`): clang clears the qualifier after it has
            // chosen the nested class as the declaration's context, so the
            // declaration stays a member of `B`.
            let m = self.diag(DiagId::sema_member_qualification, loc).arg(&n);
            self.emit(m);
            return QualifiedDecl::Keep;
        }
        // [temp.names]/5: `template` cannot be used in or after a declarative
        // nested-name-specifier (clang `-Wtemplate-in-declaration-name`).
        // Emitted after DR482 extra-qualification and scope-error returns,
        // matching clang's `diagnoseQualifiedDeclaration`; friends returned
        // above and explicit instantiations are exempt.
        if !explicit_inst {
            let trailing = d.template_kw.then(|| d.template_kw_span.unwrap_or(Span::INVALID));
            self.diagnose_template_in_declaration_name(d.qualifier_nns, trailing, d.name_loc());
        }
        // [expr.prim.id.qual]/2-3: a declarative nested-name-specifier has no
        // computed-type-specifier (`void decltype(a)::g() {}`,
        // `template void decltype(a)::f<int>(int);`; clang
        // `err_decltype_in_declarator` at the name, the declaration is
        // kept). A friend's is accepted, as clang (WP-3141).
        if d.qualifier_nns.is_some_and(|q| self.nns_starts_with_decltype(q)) {
            self.error(DiagId::sema_decltype_in_declarator, loc);
        }
        QualifiedDecl::Keep
    }

    /// [temp.names]/5: diagnoses each `template` keyword after or inside a
    /// declarative nested-name-specifier (`-Wtemplate-in-declaration-name`).
    /// `trailing` is `Some(span)` when `template` appeared immediately after
    /// `nns` before the declaration's template-id.
    pub(crate) fn diagnose_template_in_declaration_name(
        &mut self,
        nns: Option<NnsId>,
        trailing: Option<Span>,
        loc: Loc,
    ) {
        use kiln_ast::types::Nns;
        if !self.inst.stack.is_empty() {
            return;
        }
        if let Some(s) = trailing {
            let mut m = self.diag(DiagId::sema_template_in_declaration_name, loc).allow_duplicate();
            if s.lo.is_valid() {
                m = m.range(s);
            }
            self.emit(m);
        }
        let Some(mut cur) = nns else { return };
        for _ in 0..1024 {
            let (has_kw, prefix) = match self.ast.types.nns_view(cur) {
                Nns::Type { prefix, template_kw, .. } => (template_kw, prefix),
                Nns::Identifier { prefix, .. }
                | Nns::Namespace { prefix, .. }
                | Nns::NamespaceAlias { prefix, .. } => (false, prefix),
                Nns::Global | Nns::Splice(_) => (false, None),
            };
            if has_kw {
                let m = self.diag(DiagId::sema_template_in_declaration_name, loc).allow_duplicate();
                self.emit(m);
            }
            match prefix {
                Some(p) => cur = p,
                None => break,
            }
        }
    }

    /// Whether the first component of `n` is a decltype-specifier
    /// (`decltype(e)::`).
    pub(crate) fn nns_starts_with_decltype(&self, n: NnsId) -> bool {
        use kiln_ast::types::{Nns, TypeView};
        let t = &self.ast.types;
        let mut cur = n;
        for _ in 0..1024 {
            let prefix = match t.nns_view(cur) {
                Nns::Type { prefix: None, ty, .. } => {
                    return matches!(t.view(ty.ty()), TypeView::Decltype { .. });
                }
                Nns::Type { prefix, .. }
                | Nns::Identifier { prefix, .. }
                | Nns::Namespace { prefix, .. }
                | Nns::NamespaceAlias { prefix, .. } => prefix,
                Nns::Global | Nns::Splice(_) => None,
            };
            match prefix {
                Some(p) => cur = p,
                None => return false,
            }
        }
        false
    }

    /// The scope a qualified declaration is in, as clang's `CurContext`
    /// for `diagnoseQualifiedDeclaration`: linkage specifications and
    /// export declarations are skipped.
    pub(crate) fn qualified_decl_scope(&self) -> DeclId {
        let mut cur = self.ctx;
        for _ in 0..10_000 {
            if !matches!(self.kind_of(cur), DeclKind::LinkageSpec | DeclKind::Export) {
                break;
            }
            match self.ast.decls.get(cur).ctx() {
                Some(p) => cur = p,
                None => break,
            }
        }
        cur
    }

    /// The error for a declaration in `cur` whose qualifier names `dc`,
    /// a scope `cur` does not enclose (clang's `diagnoseQualifiedDeclaration`).
    fn not_enclosing_diag(&self, cur: DeclId, dc: DeclId, n: &str, loc: Loc) -> Diag {
        let cur_kind = self.kind_of(cur);
        if is_record(cur_kind) {
            self.diag(DiagId::sema_member_qualification, loc).arg(n)
        } else if self.kind_of(dc) == DeclKind::TranslationUnit {
            self.diag(DiagId::sema_invalid_declarator_global_scope, loc).arg(n)
        } else if cur_kind.is_function() {
            self.diag(DiagId::sema_invalid_declarator_in_function, loc).arg(n)
        } else {
            self.diag(DiagId::sema_invalid_declarator_scope, loc)
                .arg(n)
                .arg(self.scope_name(cur))
                .arg(self.scope_name(dc))
        }
    }

    /// [dcl.meaning.general]/2, [namespace.memdef]/2 (WP-1174): a class,
    /// class template, class template specialization or enumeration defined
    /// or redeclared with a qualified name `dc::name` outside a class (clang's
    /// `diagnoseQualifiedDeclaration` from `ActOnTag`, `CheckClassTemplate`,
    /// and `ActOnClassTemplateSpecialization`) must be declared in a scope
    /// that encloses `dc`. Directly in an export, `export struct ::X {}`
    /// names the global scope ([module.interface]/1) and a class member is
    /// left to [`Sema::module_check_export_member`]. When `is_template_id` is
    /// true (a class template explicit/partial specialization or member class
    /// specialization), the does-not-enclose check is deferred to
    /// [`Sema::check_spec_scope`] / [`Sema::check_member_spec_scope`], matching
    /// clang. A qualifier naming the enclosing namespace itself is
    /// `-Wextra-qualification` (not in an export) and returns before
    /// `-Wtemplate-in-declaration-name`; scope errors likewise suppress
    /// `-Wtemplate-in-declaration-name`. The tag is still declared (clang
    /// marks it invalid and goes on).
    pub(crate) fn diagnose_qualified_tag(
        &mut self,
        dc: DeclId,
        n: &str,
        loc: Loc,
        nns: Option<NnsId>,
        trailing: Option<Span>,
        is_template_id: bool,
    ) {
        if !self.inst.stack.is_empty() {
            return;
        }
        let cur = self.qualified_decl_scope();
        if is_record(self.kind_of(cur)) {
            // In a class: `check_qualified_member_tag` (or
            // `check_member_tag_spec` for a member class specialization).
            return;
        }
        let dc_kind = self.kind_of(dc);
        if !is_template_id && self.module_in_export_decl() && dc_kind != DeclKind::Namespace {
            if dc_kind == DeclKind::TranslationUnit {
                let m = self.diag(DiagId::sema_invalid_declarator_global_scope, loc).arg(n);
                self.emit(m);
            }
            return;
        }
        if self.ast.first(cur) == self.ast.first(dc) {
            if !self.module_in_export_decl() {
                let m = self.diag(DiagId::sema_namespace_member_extra_qualification, loc).arg(n);
                self.emit(m);
                return;
            }
            if !is_template_id {
                return;
            }
        } else if !self.encloses(cur, dc) && !is_template_id {
            let m = self.not_enclosing_diag(cur, dc, n, loc);
            self.emit(m);
            return;
        }
        self.diagnose_template_in_declaration_name(nns, trailing, loc);
    }

    /// [module.interface]/1, /6 (WP-1159): directly in an export
    /// declaration clang's scope is the export, which encloses nothing. A
    /// member of a class is diagnosed and still declared; the global scope
    /// cannot be named; a namespace member is checked as an exported
    /// redeclaration (and gets no extra-qualification warning). A
    /// template-id declarator is exempt, as in clang. `None`: not in an
    /// export, or a namespace member of a scope other than `cur`, checked
    /// as usual.
    fn diagnose_exported_qualified(
        &mut self,
        d: &Declarator,
        dc: DeclId,
        cur: DeclId,
    ) -> Option<QualifiedDecl> {
        if d.spec_id.is_some() || !self.module_in_export_decl() {
            return None;
        }
        let Some((n, loc)) = self.qualified_declarator_name(d) else {
            return Some(QualifiedDecl::Keep);
        };
        match self.kind_of(dc) {
            DeclKind::TranslationUnit => {
                let m = self.diag(DiagId::sema_invalid_declarator_global_scope, loc).arg(&n);
                self.emit(m);
                Some(QualifiedDecl::Drop)
            }
            DeclKind::Namespace if self.ast.first(cur) == self.ast.first(dc) => {
                Some(QualifiedDecl::Keep)
            }
            DeclKind::Namespace => None,
            _ => {
                self.module_check_export_member(dc, &n, loc);
                Some(QualifiedDecl::Keep)
            }
        }
    }

    /// The declarator-id of `d` as clang prints it in the qualified
    /// declaration diagnostics, and where it is: an identifier, a
    /// constructor or destructor name, an operator-function-id, a
    /// conversion-function-id (`operator long`) or a literal-operator-id
    /// (`operator""_x`). Not a deduction-guide.
    fn qualified_declarator_name(&self, d: &Declarator) -> Option<(String, Loc)> {
        use crate::declspec::SpecialName;
        use kiln_ast::names::DeclName;
        match d.special {
            Some((SpecialName::Constructor(c), loc)) => Some((sym_str(self, c), loc)),
            Some((SpecialName::Destructor(c), loc)) => {
                Some((format!("~{}", sym_str(self, c)), loc))
            }
            Some((SpecialName::Operator(op), loc)) => {
                Some((self.decl_name_str(DeclName::operator(op)), loc))
            }
            Some((SpecialName::Conversion(t), loc)) => {
                Some((format!("operator {}", self.ty_str(t)), loc))
            }
            Some((SpecialName::LiteralOperator(x), loc)) => {
                Some((self.decl_name_str(DeclName::literal_operator(x)), loc))
            }
            Some((SpecialName::DeductionGuide(_), _)) => None,
            None => {
                let (name, loc) = d.name?;
                match (d.op_name, d.lit_suffix) {
                    (Some(op), _) => Some((self.decl_name_str(DeclName::operator(op)), loc)),
                    (None, Some(x)) => {
                        Some((self.decl_name_str(DeclName::literal_operator(x)), loc))
                    }
                    (None, None) => Some((sym_str(self, name), loc)),
                }
            }
        }
    }

    /// A scope as clang prints a `NamedDecl` argument here: unqualified,
    /// with a specialization's template arguments (`B`, `TT<int>`, an
    /// implicit `A<int>` too: clang's `getNameForDiagnostic`; WP-1178).
    fn scope_name(&self, d: DeclId) -> String {
        if self.ast.spec_info(d).is_some() {
            return self.name_for_diagnostic(d);
        }
        self.unqualified_decl_name(d)
    }
}
