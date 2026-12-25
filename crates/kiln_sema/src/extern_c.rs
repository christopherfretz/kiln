//! Entities with C language linkage across namespaces ([dcl.link]/6-7;
//! spec/sema.md §3, "Language linkage").
//!
//! Two declarations of a function or variable with C language linkage
//! and the same name declare the same entity, whatever namespace each is
//! in ([dcl.link]/6). Redeclaration lookup only sees the current scope,
//! so sema keeps clang's "extern C context": the latest namespace-scope
//! declaration of each C-linkage name ([`Sema::extern_c`]). A new
//! C-linkage declaration that ordinary redeclaration lookup did not pair
//! with a previous one redeclares the recorded entity (clang's
//! `checkForConflictWithNonVisibleExternC`); a variable in global scope
//! and a C-linkage entity of the same name in another namespace conflict
//! ([dcl.link]/7, clang's `checkGlobalOrExternCConflict`).

use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{DeclKind, LinkageLang, TlsKind, VarSpec, VarStorage};
use kiln_ast::names::DeclName;
use kiln_ast::{DeclId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::declspec::{DeclSpec, Declarator};

impl Sema<'_, '_> {
    /// Whether a declaration in context `ctx` has C language linkage
    /// (the innermost lexically enclosing linkage specification is
    /// `extern "C"`; class members and local entities never do), as
    /// `kiln_abi::mangle::is_extern_c` decides for a declared entity.
    /// Namespaces are walked through their lexical contexts: a namespace
    /// reopened inside `extern "C++"` within `extern "C"` has the
    /// first definition's semantic context but C++ linkage (libstdc++'s
    /// `bits/std_abs.h` overloading `std::abs` after `<stdlib.h>` was
    /// included inside `extern "C"`).
    pub(crate) fn ctx_is_extern_c(&self, ctx: DeclId) -> bool {
        let mut c = Some(ctx);
        for _ in 0..10_000 {
            let Some(x) = c else { return false };
            match self.kind_of(x) {
                DeclKind::LinkageSpec => {
                    return self
                        .ast
                        .decls
                        .scope(x)
                        .is_some_and(|s| s.linkage_lang() == Some(LinkageLang::C));
                }
                DeclKind::Namespace => {}
                _ => return false,
            }
            c = self.ast.decls.lexical_ctx(x);
        }
        false
    }

    /// Whether the declarator's written attributes or an active
    /// `#pragma clang attribute` group give the declaration
    /// `internal_linkage` (checked before attributes are attached so
    /// [`Self::extern_c_prev`] does not merge it into `Sema::extern_c`).
    pub(crate) fn has_written_internal_linkage(
        &self,
        ds: &DeclSpec,
        d: &Declarator,
        kind: DeclKind,
        ty: QualType,
        local: bool,
        tls: bool,
    ) -> bool {
        ds.attrs
            .iter()
            .chain(&d.attrs)
            .any(|&a| self.ast.attrs.get(a).kind == AttrKind::INTERNAL_LINKAGE)
            || self.pragma_has_internal_linkage(kind, Some(ty), local, tls)
    }

    /// Whether a namespace-scope variable with `(ty, spec, ext, lexical)` has
    /// internal linkage by `[basic.link]/3.2` (a non-volatile `const` variable
    /// that is neither `extern`, `inline`, in a braceless linkage
    /// specification, in C, nor attached to a named module), matching
    /// [`kiln_ast::Ast::internal_by_storage`] before the node exists.
    pub(crate) fn is_const_internal_var(
        &self,
        ty: QualType,
        spec: VarSpec,
        ext: bool,
        lexical: DeclId,
    ) -> bool {
        if self.is_c()
            || self.in_local_scope()
            || ext
            || spec.is_inline()
            || spec.storage() == VarStorage::Extern
            || (self.ast.modules.active && self.attaches_to_named_module(lexical))
        {
            return false;
        }
        let mut q = self.ast.types.canonical(ty);
        let mut quals = self.ast.types.effective_quals(q);
        while let Some(e) = self.ast.types.element(q) {
            q = self.ast.types.canonical(e);
            quals |= self.ast.types.effective_quals(q);
        }
        quals.is_const() && !quals.is_volatile()
    }

    /// Whether a variable declaration's storage, attributes, or `const` type
    /// give it internal linkage (so it has no C language linkage,
    /// `[dcl.link]/1`).
    pub(crate) fn var_decl_is_internal(
        &self,
        ds: &DeclSpec,
        d: &Declarator,
        ty: QualType,
        spec: VarSpec,
        ext: bool,
        lexical: DeclId,
    ) -> bool {
        spec.storage() == VarStorage::Static
            || self.has_written_internal_linkage(
                ds,
                d,
                DeclKind::Var,
                ty,
                self.in_local_scope() && spec.storage() != VarStorage::Extern,
                spec.tls() != TlsKind::None,
            )
            || self.is_const_internal_var(ty, spec, ext, lexical)
    }

    /// The previous declaration of the C-linkage entity named `name` a
    /// new unqualified declaration in the current context redeclares
    /// when redeclaration lookup found none it corresponds to
    /// ([dcl.link]/6). Applies to namespace-scope declarations,
    /// unqualified friend functions in a class, and block-scope function
    /// or `extern` variable declarations (callers filter out class
    /// members and non-`extern` locals). Diagnoses a conflict with a
    /// global variable ([dcl.link]/7) at `at` instead; `is_var` says
    /// whether the new declaration is a variable, `is_internal` whether
    /// it has internal linkage (`static`, `internal_linkage`, or a
    /// `const` variable in a braced specification — then it has no C
    /// language linkage, `[dcl.link]/1, /5`, though a global-scope
    /// variable still conflicts with an `extern "C"` entity in another
    /// namespace per `[dcl.link]/7`).
    pub(crate) fn extern_c_prev(
        &mut self,
        name: Symbol,
        is_var: bool,
        is_internal: bool,
        dependent: bool,
        at: Loc,
    ) -> Option<DeclId> {
        if self.is_c() || (self.in_template() && dependent) {
            return None;
        }
        let c = !is_internal && self.enclosing_linkage_lang(self.ctx) == Some(LinkageLang::C);
        let global = self.ast.enclosing_namespace_by_ctx(self.ctx) == self.ast.tu;
        if !c && (!global || self.in_template()) {
            return None;
        }
        if let Some(&prev) = self.extern_c.get(&name) {
            if c {
                // clang's notes name a function's first declaration, a
                // variable's latest.
                return Some(if is_var { prev } else { self.ast.first(prev) });
            }
            // A global, non-C declaration: only a variable conflicts
            // (a function overloads, as in clang).
            if is_var {
                self.extern_c_global_conflict(name, 1, at, prev);
            }
            return None;
        }
        if c && !global {
            let tu = self.ast.tu;
            let var = self
                .ast
                .lookup_local(tu, DeclName::ident(name))
                .iter()
                .find(|&d| self.kind_of(d) == DeclKind::Var)
                .or_else(|| {
                    self.local_externs
                        .iter()
                        .rev()
                        .find(|&&(ns, s, d)| {
                            ns == tu && s == name && self.kind_of(d) == DeclKind::Var
                        })
                        .map(|x| x.2)
                });
            if let Some(v) = var {
                self.extern_c_global_conflict(name, 0, at, v);
            }
        }
        None
    }

    /// clang's `err_extern_c_global_conflict`: `global` is 1 when the new
    /// declaration is the global one.
    fn extern_c_global_conflict(&mut self, name: Symbol, global: u8, at: Loc, prev: DeclId) {
        let prev = self.ast.first(prev);
        let ploc = self.ast.decls.get(prev).loc();
        let n = crate::decl::sym_str(self, name);
        let note = self.diag(DiagId::note_extern_c_global_conflict, ploc).arg(global);
        let d = self.diag(DiagId::sema_extern_c_global_conflict, at).arg(global).arg(n);
        self.emit(d.with_note(note));
    }

    /// Records `d`, a function or variable declaration named `name`
    /// (called after its attributes are attached), as the latest
    /// declaration of the C-linkage entity of that name when it has C
    /// language linkage (and redeclares the recorded one, if any).
    /// Covers namespace-scope declarations, unqualified friends, and
    /// block-scope function / `extern` variable declarations
    /// (`Ast::is_extern_c` excludes class members, non-`extern` locals,
    /// constrained friends, and internal-linkage entities).
    pub(crate) fn record_extern_c(&mut self, name: Symbol, d: DeclId) {
        if self.is_c()
            || (self.in_template()
                && self.ast.decls.get(d).ty().is_none_or(|t| self.ast.types.is_dependent(t)))
            || !matches!(self.kind_of(d), DeclKind::Function | DeclKind::Var)
            || self.ast.described_template(d).is_some()
            || self.ast.decls.get(d).flags().contains(kiln_ast::decl::DeclFlags::INVALID)
            || !self.ast.is_extern_c(d)
            || !self.ast.pass_object_size_params(d).is_empty()
        {
            return;
        }
        match self.extern_c.get(&name) {
            Some(&old) if self.ast.first(old) != self.ast.first(d) => {}
            _ => {
                self.extern_c.insert(name, d);
            }
        }
    }

    /// The language of the innermost linkage specification lexically
    /// enclosing context `ctx`, through any kind of context (clang's
    /// `isLinkageSpecContext`).
    pub(crate) fn enclosing_linkage_lang(&self, ctx: DeclId) -> Option<LinkageLang> {
        let ls = self.enclosing_linkage_spec(ctx)?;
        self.ast.decls.scope(ls)?.linkage_lang()
    }

    /// The innermost linkage specification lexically enclosing context
    /// `ctx` ([`Self::enclosing_linkage_lang`]).
    pub(crate) fn enclosing_linkage_spec(&self, ctx: DeclId) -> Option<DeclId> {
        let mut c = Some(ctx);
        for _ in 0..10_000 {
            let x = c?;
            match self.kind_of(x) {
                DeclKind::LinkageSpec => return Some(x),
                DeclKind::TranslationUnit => return None,
                _ => {}
            }
            // Lexically: a namespace first defined inside `extern "C"` and
            // reopened at file scope encloses no linkage specification there.
            c = self.ast.decls.lexical_ctx(x);
        }
        None
    }

    /// [dcl.link]/6: a redeclaration of namespace-scope function or
    /// variable `old` in the current context gives it a different
    /// language linkage: `old` has C++ language linkage and the new
    /// declaration is in an `extern "C"` specification, or `old` has C
    /// language linkage (its first declaration is in one) and the new
    /// one is in an `extern "C++"` specification (clang's
    /// `haveIncompatibleLanguageLinkages`). An entity with internal
    /// linkage has no language linkage; a redeclaration with no linkage
    /// specification keeps the old one.
    pub(crate) fn has_incompatible_language_linkage(&self, old: DeclId) -> bool {
        let first = self.ast.first(old);
        let in_record = self.ast.decls.get(first).ctx().is_some_and(|c| {
            matches!(
                self.kind_of(c),
                DeclKind::CXXRecord
                    | DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
            )
        });
        if in_record || kiln_abi::mangle::has_internal_linkage(&self.ast, first) {
            return false;
        }
        let old_c = kiln_abi::mangle::is_extern_c(&self.ast, first);
        match self.enclosing_linkage_lang(self.ctx) {
            Some(LinkageLang::C) => !old_c,
            Some(LinkageLang::Cxx) => old_c,
            None => false,
        }
    }

    /// Reports [`Self::has_incompatible_language_linkage`] for the
    /// redeclaration of `old` named `name` at `at`
    /// (`err_different_language_linkage`); `def` says whether the note
    /// calls `old` a definition. If not, the note is at the newest
    /// declaration that is no friend, if there is one, as in clang: a
    /// friend inherits the language linkage. True if reported.
    pub(crate) fn diagnose_language_linkage_redecl(
        &mut self,
        old: DeclId,
        name: &str,
        at: Loc,
        def: bool,
    ) -> bool {
        if !self.has_incompatible_language_linkage(old) {
            return false;
        }
        let msg = self.diag(DiagId::sema_different_language_linkage, at).arg(name);
        let at = if def { old } else { self.skip_friend_redecls(old) };
        let msg = self.note_prev(msg, at, def);
        self.emit(msg);
        true
    }

    /// Whether record `r` is eligible for `-Wextern-c-compat`: a non-lambda
    /// `struct` or `union` without bases inside an `extern "C"` context,
    /// neither dependent, templated, a specialization, nor instantiated.
    fn is_extern_c_compat_candidate(&self, r: DeclId, rec: &kiln_ast::decl::RecordData) -> bool {
        let first = self.ast.first(r);
        matches!(rec.tag, kiln_ast::decl::TagKind::Struct | kiln_ast::decl::TagKind::Union)
            && rec.lambda.is_none()
            && rec.bases == kiln_ast::ListId::EMPTY
            && !matches!(
                self.kind_of(r),
                DeclKind::ClassTemplateSpecialization
                    | DeclKind::ClassTemplatePartialSpecialization
            )
            && self.ast.spec_info(r).is_none()
            && self.ast.member_spec_info(first).is_none()
            && !self.in_template()
            && self.inst.stack.is_empty()
            && !self.ast.decls.get(r).has(kiln_ast::decl::DeclFlags::DEPENDENT_CTX)
            && self.ast.instantiated_from(r).is_none()
            && self.ast.described_template(first).is_none()
            && self.enclosing_linkage_lang(r) == Some(LinkageLang::C)
    }

    /// Whether record `r` itself satisfies the C++03-style POD header bits
    /// checked by clang's `CXXRecordDecl::isPOD()` (used by `isCLike()`).
    fn is_extern_c_pod_record_shallow(&self, r: DeclId, rec: &kiln_ast::decl::RecordData) -> bool {
        use kiln_ast::decl::DefinitionBits as B;
        let b = rec.defn;
        rec.bases == kiln_ast::ListId::EMPTY
            && b.contains(B::COMPLETE)
            && b.contains(B::TRIVIALLY_COPYABLE)
            && b.contains(B::STANDARD_LAYOUT)
            && !b.contains(B::HAS_PRIVATE_FIELDS)
            && !b.contains(B::HAS_PROTECTED_FIELDS)
            && self.has_special(r, crate::class::SpecialKind::DefaultCtor)
            && self.has_trivial(r, crate::class::SpecialKind::DefaultCtor)
    }

    /// Whether `ty` is a C++03-style POD type for `-Wextern-c-compat`
    /// (matching clang's `CXXRecordDecl::isPOD()` checked by `isCLike()`):
    /// `is_pod_type`, plus for records no base classes, no private/protected
    /// direct fields, and every non-static data member is itself POD.
    fn is_extern_c_pod_type(&self, ty: QualType, depth: usize) -> bool {
        if depth > 64 || !self.is_pod_type(ty) {
            return false;
        }
        let e = self.base_element(ty);
        let Some(r) = self.ast.types.as_record(e).and_then(|d| self.ast.definition(d)) else {
            return true;
        };
        let Some(rec) = self.ast.decls.record(r) else {
            return false;
        };
        if !self.is_extern_c_pod_record_shallow(r, rec) {
            return false;
        }
        self.ast.decls.members(r).all(|m| {
            self.kind_of(m) != DeclKind::Field
                || self
                    .ast
                    .decls
                    .get(m)
                    .ty()
                    .is_some_and(|ft| self.is_extern_c_pod_type(ft, depth + 1))
        })
    }

    /// clang `-Wextern-c-compat` (`Sema::CheckCompletedCXXClass`,
    /// `warn_extern_c_compat`): a C-like struct or union inside an
    /// `extern "C"` context that has size 0 in C (empty, or containing only
    /// zero-width unnamed bit-fields and zero-sized fields) warns that it
    /// has non-zero size in C++.
    pub(crate) fn check_extern_c_compat(&mut self, r: DeclId) {
        if self.is_c() || !self.diags.is_enabled(DiagId::sema_extern_c_compat) {
            return;
        }
        let Some(rec) = self.ast.decls.record(r).copied() else { return };
        if !self.is_extern_c_compat_candidate(r, &rec)
            || !self.is_extern_c_pod_record_shallow(r, &rec)
        {
            return;
        }
        let mut has_any_field = false;
        let mut non_bitfield_count: usize = 0;
        let members: Vec<DeclId> = self.ast.decls.members(r).collect();
        for m in members {
            let n = self.ast.decls.get(m);
            let kind = n.kind();
            if n.has(kiln_ast::decl::DeclFlags::IMPLICIT) && kind != DeclKind::Field {
                continue;
            }
            match kind {
                DeclKind::Field => {
                    if n.has(kiln_ast::decl::DeclFlags::INVALID) {
                        return;
                    }
                    let Some(fd) = self.ast.decls.field(m) else { return };
                    if fd.flags & kiln_ast::decl::FieldData::HAS_DEFAULT_INIT != 0
                        || fd.init.is_some()
                    {
                        return;
                    }
                    has_any_field = true;
                    if let Some(bw) = fd.bit_width {
                        if n.name().is_empty() && crate::conv::eval_width(self, bw) == Some(0) {
                            continue;
                        }
                        return;
                    }
                    let Some(ty) = n.ty() else { return };
                    if matches!(
                        self.ast.types.canonical_view(ty),
                        kiln_ast::types::TypeView::IncompleteArray(_)
                    ) {
                        return;
                    }
                    if self.query_type_size_align_ref(ty).is_none_or(|(s, _)| s != 0) {
                        return;
                    }
                    if !self.is_extern_c_pod_type(ty, 0) {
                        return;
                    }
                    non_bitfield_count += 1;
                }
                // C-like non-field declarations, plus variable/class/type-alias
                // member templates (which clang drops before adding to the
                // record in `extern "C"`, leaving an otherwise empty struct
                // C-like, whereas a member function template is still added
                // and disqualifies it).
                DeclKind::IndirectField
                | DeclKind::Enum
                | DeclKind::VarTemplate
                | DeclKind::ClassTemplate
                | DeclKind::TypeAliasTemplate => {}
                // Friend class templates are dropped by clang in `extern "C"`
                // before being added to the record (leaving an otherwise empty
                // struct C-like), whereas friend function templates and
                // non-template friends still disqualify it.
                DeclKind::Friend => {
                    if !matches!(
                        self.ast.decls.friend_target(m),
                        kiln_ast::decl::FriendTarget::Decl(t)
                            if self.kind_of(t) == DeclKind::ClassTemplate
                    ) {
                        return;
                    }
                }
                DeclKind::CXXRecord => {
                    if self
                        .ast
                        .decls
                        .record(m)
                        .is_none_or(|x| x.tag == kiln_ast::decl::TagKind::Class)
                    {
                        return;
                    }
                }
                _ => return,
            }
        }
        let at = self
            .ast
            .decls
            .cold
            .begin_loc
            .get(r)
            .copied()
            .unwrap_or_else(|| self.ast.decls.get(r).loc());
        let msg = self
            .diag(DiagId::sema_extern_c_compat, at)
            .arg(u8::from(!has_any_field))
            .arg(u8::from(rec.tag == kiln_ast::decl::TagKind::Union))
            .arg(u8::from(non_bitfield_count > 1));
        self.emit(msg);
    }
}
