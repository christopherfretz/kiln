//! Member declarations (spec/sema-class.md §3; WP-066b): member access,
//! static data members ([class.static.data]), static member function
//! qualifiers ([class.static.mfct]/2) and base-specifiers
//! ([class.derived.general]).

use kiln_ast::decl::{
    Access, BaseSpec, DeclFlags, DeclKind, DefinitionBits, TagKind, VarSpec, VarStorage,
};
use kiln_ast::names::DeclName;
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{Quals, RefQual, TypeView};
use kiln_ast::{DeclHead, DeclId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;
use kiln_source::fx::FxHashSet;
use kiln_source::symbol::Symbol;

use super::BaseSpecInfo;
use crate::Sema;
use crate::decl::sym_str;
use crate::declspec::{DeclSpec, Declarator, StorageSpec};
use crate::lookup::LookupKind;

impl Sema<'_, '_> {
    /// Gives member `d` its access ([class.access.spec]/1): the current
    /// access of the class being defined when declared inside it, else
    /// (an out-of-line definition) the access of its first declaration.
    pub(crate) fn set_member_access(&mut self, d: DeclId) {
        self.set_member_access_impl(d, false);
    }

    /// [`Sema::set_member_access`] for a class, enumeration or class
    /// template, which may be redeclared in its class: the redeclaration
    /// must keep the first declaration's access ([class.access.spec]/4).
    pub(crate) fn set_tag_member_access(&mut self, d: DeclId) {
        self.set_member_access_impl(d, true);
    }

    fn set_member_access_impl(&mut self, d: DeclId, check: bool) {
        let Some(ctx) = self.ast.decls.get(d).ctx() else { return };
        if self.kind_of(ctx) != DeclKind::CXXRecord {
            return;
        }
        let lexical = self.ast.decls.lexical_ctx(d).unwrap_or(ctx);
        let prev = self.ast.prev(d);
        let in_class = self.classes.last().filter(|c| c.record == lexical).map(|c| c.access);
        let access = match in_class {
            Some(cur) => {
                // [class.access.spec]/4: a member redeclared in its class
                // keeps the access of its first declaration (clang
                // `SetMemberAccessSpecifier`,
                // `err_class_redeclared_with_different_access`).
                if check
                    && let Some(p) = prev
                    && self.ast.decls.get(p).ctx() == Some(ctx)
                    && let old = self.ast.decls.get(p).misc().access()
                    && old != Access::None
                    && old != cur
                {
                    let sel = |a: Access| (a as u8).saturating_sub(1).to_string();
                    let ploc = self.ast.decls.get(p).loc();
                    let note =
                        self.diag(DiagId::note_previous_access_declaration, ploc).arg(sel(old));
                    let msg = self
                        .diag(
                            DiagId::sema_class_redeclared_with_different_access,
                            self.ast.decls.get(d).loc(),
                        )
                        .arg(self.decl_name(d))
                        .arg(sel(cur))
                        .with_note(note);
                    self.emit(msg);
                }
                cur
            }
            None => match prev {
                Some(p) => self.ast.decls.get(p).misc().access(),
                None => return,
            },
        };
        self.ast.decls.set_access(d, access);
    }

    /// The class `r` is local ([class.local]): nested (through classes)
    /// in a function.
    pub(crate) fn is_local_class(&self, r: DeclId) -> bool {
        let mut c = self.ast.decls.get(r).ctx();
        let mut depth = 0;
        while let Some(x) = c {
            match self.kind_of(x) {
                DeclKind::CXXRecord if depth < 1024 => {
                    c = self.ast.decls.get(x).ctx();
                    depth += 1;
                }
                DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion => return true,
                _ => return false,
            }
        }
        false
    }

    /// The innermost unnamed class enclosing (or being) `r`, through
    /// classes only (clang's anonymous-struct check for static members).
    fn unnamed_class_of(&self, r: DeclId) -> Option<DeclId> {
        let mut c = Some(r);
        let mut depth = 0;
        while let Some(x) = c {
            if self.kind_of(x) != DeclKind::CXXRecord || depth > 1024 {
                return None;
            }
            if self.ast.decls.get(x).name() == DeclName::EMPTY {
                return Some(x);
            }
            c = self.ast.decls.get(x).ctx();
            depth += 1;
        }
        None
    }

    pub(crate) fn tag_keyword(&self, r: DeclId) -> &'static str {
        match self.ast.decls.record(r).map(|x| x.tag) {
            Some(TagKind::Class) => "class",
            Some(TagKind::Union) => "union",
            _ => "struct",
        }
    }

    /// [class.static.mfct]/2: a static member function has no
    /// cv-qualifier or ref-qualifier. clang reports them in one
    /// diagnostic and drops them from the type.
    pub(crate) fn check_static_method_quals(
        &mut self,
        ty: QualType,
        d: &Declarator,
        begin: Loc,
    ) -> QualType {
        let Some(p) = self.ast.types.proto(ty).copied() else { return ty };
        let info = p.info();
        let (q, r) = (info.this_quals(), info.ref_qual());
        if q.is_empty() && r == RefQual::None {
            self.diag_nullability_only_fn_quals(DiagId::sema_static_member_fn_quals, d, begin);
            return ty;
        }
        let s = method_quals_spelling(q, r);
        // At the first qualifier written, else the parameter list's `)`.
        let loc = crate::decl::first_fn_qual_loc(d)
            .or_else(|| {
                d.chunks.iter().find_map(|c| match c {
                    crate::declspec::Chunk::Function { rparen, .. } => Some(*rparen),
                    _ => None,
                })
            })
            .unwrap_or(d.loc);
        let msg = self.diag(DiagId::sema_static_member_fn_quals, loc).arg(s);
        self.emit(msg);
        let params = self.ast.types.params(&p).to_vec();
        let exc = self.ast.types.exc_spec(&p);
        let info = info.with_this_quals(Quals::NONE).with_ref_qual(RefQual::None);
        self.ast.types.function(p.ret(), &params, info, exc)
    }

    /// A static data member: declared in its class ([class.static.data]/2),
    /// or defined out of line with the class as qualifier (/3).
    #[allow(
        clippy::too_many_lines,
        reason = "one check per paragraph of [class.static.data], in clang's order"
    )]
    pub(crate) fn act_on_static_member(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        d: &Declarator,
        name: Symbol,
        mut spec: VarSpec,
    ) -> DeclId {
        let (ctx, lexical) = self.decl_contexts(d);
        let ctx = self.ast.definition(ctx).unwrap_or(ctx);
        let loc = d.name_loc();
        let mut prev_ok = None;
        let mut explicit_member_spec = false;
        // The member an invalid redeclaration's attributes are still
        // checked against (`after_def_prev`).
        let mut attr_prev = None;
        let mut invalid = false;
        if d.qualifier.is_none() {
            // Clang rejects consteval on a variable, then checks the written
            // initializer as constexpr using the declaration's original type.
            if ds.consteval.is_some() && d.init_style.is_some() {
                spec = spec.with_constexpr(true);
            }
            if self.templ.local_template {
                invalid = true;
            } else if self.is_local_class(ctx) {
                let msg = self
                    .diag(DiagId::sema_static_member_local_class, loc)
                    .arg(sym_str(self, name))
                    .arg(self.tag_keyword(ctx))
                    .arg(self.decl_name(ctx));
                self.emit(msg);
                invalid = true;
            } else if let Some(anon) = self.unnamed_class_of(ctx) {
                let msg = self
                    .diag(DiagId::sema_static_member_anon_class, loc)
                    .arg(sym_str(self, name))
                    .arg(self.tag_keyword(anon));
                self.emit(msg);
                invalid = true;
            }
            // [dcl.constexpr]/1 (C++17, P0386): a constexpr static data
            // member is implicitly inline. Before C++17 the in-class
            // declaration is not a definition ([class.static.data]/3 in
            // N4140): the out-of-class one is, a strong one (WP-1517).
            if spec.is_constexpr() && !spec.is_inline() && self.implies_inline_static() {
                spec = spec.with_inline(true).with_inline_implied(true);
            }
            // A class or enumeration of the same name is hidden
            // ([basic.scope.hiding]/2).
            if let Some(&p) = self.lookup_in(ctx, name, LookupKind::Ordinary).decls.first()
                && !crate::lookup::is_tag_kind(self.kind_of(p))
                && !self.found_through_using_shadow(DeclName::ident(name), p)
            {
                let id = if self.kind_of(p) == DeclKind::Var
                    || self.kind_of(p) == DeclKind::Field
                    || self.kind_of(p) == DeclKind::Typedef
                {
                    DiagId::sema_duplicate_member
                } else {
                    DiagId::sema_redefinition_different_kind
                };
                let msg = self.diag(id, loc).arg(sym_str(self, name));
                let msg = self.note_prev(msg, p, id == DiagId::sema_redefinition_different_kind);
                self.emit(msg);
                invalid = true;
            }
        } else {
            // [class.static.data]/2-3: the out-of-class definition takes
            // no storage class (clang `err_static_out_of_line`,
            // `err_storage_class_for_static_member`); `mutable` was
            // diagnosed by `var_spec` and makes it invalid.
            match ds.storage {
                Some((StorageSpec::Static, sloc)) => {
                    self.error(DiagId::sema_static_out_of_class, sloc);
                }
                Some((StorageSpec::Extern | StorageSpec::Register, sloc)) => {
                    self.error(DiagId::sema_storage_class_for_static_member, sloc);
                }
                Some((StorageSpec::Mutable, _)) => invalid = true,
                _ => {}
            }
            spec = spec.with_storage(VarStorage::None);
            match self.find_prev(name, d.qualifier) {
                None => {
                    let msg = self
                        .diag(DiagId::sema_no_member, loc)
                        .arg(sym_str(self, name))
                        .arg(self.qualifier_desc(ctx));
                    self.emit(msg);
                    invalid = true;
                }
                Some(p) if self.kind_of(p) == DeclKind::Field => {
                    self.error(DiagId::sema_nonstatic_member_out_of_line, loc);
                    invalid = true;
                }
                // A declaration with no type (`S::m;`, after "a type
                // specifier is required") or an error type (e.g. from an
                // ambiguous current-instantiation rebuild) is invalid and
                // merged with nothing (clang's `MergeVarDecl`; WP-411).
                Some(_) if ds.type_error || !ds.has_type_specifier() || self.is_error_type(ty) => {
                    invalid = true;
                }
                Some(p) if self.kind_of(p) == DeclKind::Var => {
                    let p = self.ast.latest(p);
                    let first_p = self.ast.first(p);
                    let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
                    let compatible = self.redecl_var_types_compatible(pty, ty);
                    explicit_member_spec = self.is_explicit_member_var_spec_decl(ctx, p);
                    let prev_def = self.ast.redecls_of(p).find(|&x| self.ast.is_var_definition(x));
                    // [depr.static.constexpr]: an out-of-class declaration
                    // without an initializer of an inline (constexpr)
                    // static data member is a redundant redeclaration.
                    let redundant = d.init_style.is_none()
                        && prev_def.is_some_and(|x| self.ast.is_in_class_static(x));
                    // [temp.expl.spec]/14: `template<> int C<char>::n;`
                    // (and an out-of-class declaration of a static data member
                    // of a nested member class inside a class-scope explicit
                    // specialization) after the definition only redeclares it.
                    let spec_decl = d.init_style.is_none()
                        && explicit_member_spec
                        && self.ast.member_spec_info(first_p).is_some();
                    let prev_def = prev_def.filter(|_| !redundant);
                    // The errors follow the attributes' warnings when the
                    // attributes are still checked (WP-1848).
                    if compatible {
                        let implies_inline = spec.is_constexpr()
                            && !spec.is_inline()
                            && !explicit_member_spec
                            && self.implies_inline_static();
                        let n = sym_str(self, name);
                        let (late_inline, mut redecl_diags) = self.capturing(|s| {
                            let late_inline = (spec.is_inline() || implies_inline)
                                && !explicit_member_spec
                                && s.diagnose_inline_var_after_definition(p, &n, loc);
                            // [dcl.stc]/4: one thread storage kind.
                            s.check_tls_redecl(p, spec.tls(), prev_def.is_some(), loc, &n);
                            late_inline
                        });
                        if prev_def.is_none() || spec_decl {
                            self.hold_after_def(std::mem::take(&mut redecl_diags), false);
                        }
                        let replaced_deferred = if explicit_member_spec {
                            let r = self.act_on_explicit_member_var_spec(p, loc);
                            if r.is_none() {
                                invalid = true;
                            }
                            r
                        } else {
                            Some(false)
                        };
                        if let Some(replaced_deferred) = replaced_deferred {
                            if let Some(def) = prev_def.filter(|_| !spec_decl) {
                                if implies_inline && late_inline {
                                    // The first inline declaration of a constexpr
                                    // member gets the inline diagnostic here.
                                    spec = spec.with_inline(true).with_inline_implied(true);
                                } else {
                                    let msg = self.diag(DiagId::sema_redefinition, loc).arg(n);
                                    redecl_diags.push(self.note_prev(msg, def, true));
                                }
                                self.hold_after_def(std::mem::take(&mut redecl_diags), true);
                                invalid = true;
                                attr_prev = Some(p);
                            } else {
                                prev_ok = Some(p);
                                let pspec =
                                    self.ast.decls.var(p).map(|x| x.spec).unwrap_or_default();
                                if replaced_deferred && pspec.is_constexpr() && !spec.is_constexpr()
                                {
                                    self.ast.decls.clear_var_constexpr(self.ast.first(p));
                                }
                                // An explicit specialization of a static data
                                // member does not inherit `constexpr` or
                                // `inline` from the primary template's in-class
                                // declaration; later redeclarations of the
                                // explicit specialization still inherit from
                                // earlier ones ([temp.expl.spec]).
                                let inherit_prev = !(replaced_deferred
                                    || (explicit_member_spec && self.ast.is_in_class_static(p)));
                                if inherit_prev && pspec.is_constexpr() {
                                    spec = spec.with_constexpr(true);
                                }
                                // Inherited, or implied by `constexpr` from
                                // C++17 (an explicit specialization of a member
                                // whose in-class declaration is not inline
                                // yet): not written here unless `inline` is
                                // (clang `isInlineSpecified`, WP-1517).
                                let implied = (inherit_prev && pspec.is_inline())
                                    || (spec.is_constexpr() && self.implies_inline_static());
                                if implied && !spec.is_inline() {
                                    spec = spec.with_inline(true).with_inline_implied(true);
                                }
                            }
                        }
                    } else {
                        let msg = self
                            .diag(DiagId::sema_redefinition_different_type, loc)
                            .arg(sym_str(self, name))
                            .arg(self.ty_arg(ty))
                            .arg(self.ty_arg(pty));
                        let msg = self.note_prev(msg, p, prev_def.is_some());
                        self.hold_after_def(vec![msg], true);
                        invalid = true;
                        // Its attributes are still checked after the
                        // definition (WP-1840).
                        attr_prev = Some(p);
                    }
                }
                Some(p) => {
                    let msg = self
                        .diag(DiagId::sema_redefinition_different_kind, loc)
                        .arg(sym_str(self, name));
                    let msg = self.note_prev(msg, p, true);
                    self.emit(msg);
                    invalid = true;
                }
            }
        }
        let ty = prev_ok.map_or(ty, |p| self.redecl_var_type(p, ty));
        // [dcl.constinit]/1 (WP-1834); an explicit specialization declares
        // another variable.
        if let Some(p) = prev_ok
            && !explicit_member_spec
            && self.constinit_added_too_late(p, ds)
        {
            spec = spec.with_constinit(false);
        }
        let mut h = DeclHead::new(ctx, DeclName::ident(name), loc);
        h.lexical = Some(lexical);
        self.mark_pattern_next();
        let v = self.builder().var(h, ty, spec, prev_ok);
        if explicit_member_spec {
            self.note_spec_written_ns(v, d.qualifier, lexical);
        }
        if let Some(p) = attr_prev {
            self.after_def_prev = Some((v, Some(p)));
        }
        // The decl-specifiers' start, for the instantiation's written
        // locations (§5.8): `static int (*s)(typename T::type);`.
        if ds.loc.is_valid() && ds.loc != loc && self.is_instantiation_dependent_type(ty) {
            let _ = self.ast.decls.cold.begin_loc.insert(v, ds.loc);
            self.note_decl_type_span(v, ds.loc, ds.after, d.loc, d.after);
            self.note_type_spec_loc(v, ds, loc);
        }
        self.note_ref_loc(v, d, ty);
        self.lambda_mangle.var = Some(v);
        if let Some(l) = Self::placeholder_constraint_loc(ds, d) {
            // The constrained placeholder's diagnostics point here, as
            // for a namespace-scope variable (WP-1471).
            self.inst.concepts.placeholder_locs.insert(v, (l, Self::placeholder_auto_loc(ds, l)));
        }
        if invalid {
            self.invalidate(v);
        }
        self.check_sizeless_var(v, false);
        self.record_constinit(v, ds);
        self.check_constexpr_var_literal(v);
        if d.qualifier.is_some() {
            // [class.static.data]/3: the initializer is in the scope of
            // the class (and its access context, [class.access]/7).
            self.initializing = Some(v);
        }
        v
    }

    /// Whether an out-of-line declaration of static data member `p` in class
    /// `ctx` is an explicit member specialization ([temp.expl.spec]/1, /5, /14;
    /// WP-4159): either headed by `template<>`, or naming a member of an
    /// implicitly instantiated member class (such as `O<char>::I<int>::Nn::x`,
    /// where the enclosing class-scope explicit specialization `I<int>` takes
    /// no `template<>` header, yet `Nn` itself is an instantiated member class).
    fn is_explicit_member_var_spec_decl(&self, ctx: DeclId, p: DeclId) -> bool {
        if self.has_explicit_spec_head() {
            return true;
        }
        if self.templ.cur.is_some()
            || !self.inst.stack.is_empty()
            || self.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX)
        {
            return false;
        }
        let cfirst = self.ast.first(ctx);
        let pfirst = self.ast.first(p);
        self.ast.member_spec_info(pfirst).is_some()
            && self.ast.member_spec_info(cfirst).is_some_and(|(_, m)| {
                m.kind != SpecKind::ExplicitSpecialization
                    && !self.ast.has_written_out_of_class_member_def(cfirst)
            })
    }

    /// Whether `constexpr` makes a static data member inline here
    /// ([dcl.constexpr]/1 from C++17); not while a template's member is
    /// declared with its initializer deferred (it becomes inline with
    /// the initializer, [`Self::instantiate_static_member_init`]).
    pub(crate) fn implies_inline_static(&self) -> bool {
        self.std >= kiln_lex::Std::Cxx17 && !self.inst.deferring_init
    }

    /// Whether `t` is a literal type ([basic.types.general]/10), as far as
    /// kiln tracks it: scalars, references, arrays of literal types and
    /// classes with the `LITERAL` bit.
    pub(crate) fn is_literal_type(&self, t: QualType) -> bool {
        let types = &self.ast.types;
        match types.canonical_view(t) {
            TypeView::Record(r) => {
                self.ast.definition(r).and_then(|d| self.ast.decls.record(d)).is_some_and(|x| {
                    x.defn.contains(DefinitionBits::COMPLETE)
                        && x.defn.contains(DefinitionBits::LITERAL)
                })
            }
            TypeView::ConstantArray(_) | TypeView::IncompleteArray(_) => {
                types.element(t).is_some_and(|e| self.is_literal_type(e))
            }
            TypeView::VariableArray { .. } | TypeView::Function(_) | TypeView::Invalid => false,
            _ => true,
        }
    }

    /// `msg` (reporting that `ty` is not a literal type) with clang
    /// `RequireLiteralType`'s explanation of why the class element type
    /// of `ty` is not literal ([basic.types.general]/10): its virtual
    /// bases, the lack of a constexpr constructor, the first non-literal
    /// (or volatile) base or member, or a non-constexpr destructor.
    pub(crate) fn with_non_literal_notes(&self, mut msg: Diag, ty: QualType) -> Diag {
        let elem = self.base_element(ty);
        let Some(def) = self.ast.types.as_record(elem).and_then(|r| self.ast.definition(r)) else {
            return msg;
        };
        let Some(rec) = self.ast.decls.record(def) else { return msg };
        let bits = rec.defn;
        // clang streams the `CXXRecordDecl` (`getNameForDiagnostic`), not its type.
        // A closure type prints as its type, `'(lambda at F:L:C)'`.
        let rd = if rec.lambda.is_some() {
            format!("'{}'", self.ty_str(self.ast.types.canonical(elem).without_quals()))
        } else {
            format!("'{}'", self.name_for_diagnostic(def))
        };
        let def_loc = self.ast.decls.get(def).loc();
        // [expr.prim.lambda.closure]/3 before C++17 (P0170R1), ahead of
        // every other reason as in clang. WP-1225.
        if rec.lambda.is_some() && self.std < kiln_lex::Std::Cxx17 {
            return msg.with_note(self.diag(DiagId::note_non_literal_lambda, def_loc));
        }
        // Not a reason in C++26 (P3533R2).
        if self.vbases_forbid_constexpr(bits) {
            let vbases = self.virtual_bases(def);
            let tag = 2 * u8::from(rec.tag == TagKind::Class);
            msg = msg.with_note(
                self.diag(DiagId::note_non_literal_virtual_base, def_loc)
                    .arg(tag)
                    .arg(u8::from(vbases.len() != 1)),
            );
            for (_, b) in vbases {
                msg = msg.with_note(self.diag(DiagId::note_constexpr_virtual_base_here, b.loc));
            }
            return msg;
        }
        if !bits.contains(DefinitionBits::AGGREGATE)
            && !bits.contains(DefinitionBits::HAS_CONSTEXPR_CTOR)
            && !bits.contains(DefinitionBits::TRIVIAL_DEFAULT_CTOR)
        {
            return msg.with_note(
                self.diag(DiagId::note_non_literal_no_constexpr_ctors, def_loc).arg(rd),
            );
        }
        for b in self.ast.decls.bases(def, &self.ast.lists) {
            if !self.is_literal_type(b.ty) {
                return msg.with_note(
                    self.diag(DiagId::note_non_literal_base_class, b.loc)
                        .arg(&rd)
                        .arg(self.ty_arg(b.ty)),
                );
            }
        }
        let fields: Vec<DeclId> = self
            .ast
            .members(def)
            .filter(|&m| self.ast.decls.get(m).kind() == DeclKind::Field)
            .collect();
        for f in fields {
            let n = self.ast.decls.get(f);
            let Some(q) = n.ty() else { continue };
            let volatile = self.ast.types.effective_quals(q).is_volatile();
            if !self.is_literal_type(q) || volatile {
                let fname = if n.name().is_empty() { self.ty_arg(q) } else { self.decl_arg(f) };
                return msg.with_note(
                    self.diag(DiagId::note_non_literal_field, n.loc())
                        .arg(&rd)
                        .arg(fname)
                        .arg(self.ty_arg(q))
                        .arg(u8::from(volatile)),
                );
            }
        }
        let dtor = self
            .ast
            .members(def)
            .find(|&m| self.ast.decls.get(m).kind() == DeclKind::CXXDestructor);
        if let Some(dtor) = dtor
            && !self
                .ast
                .decls
                .function(dtor)
                .is_some_and(|f| f.spec.constexpr_kind() != kiln_ast::decl::ConstexprKind::None)
        {
            // Before C++20 the rule is a trivial destructor and clang
            // names a user-provided one (`RequireLiteralType`). WP-1123.
            let id = if self.std >= kiln_lex::Std::Cxx20 {
                Some(DiagId::note_non_literal_non_constexpr_dtor)
            } else if self.is_user_provided(dtor) {
                Some(DiagId::note_non_literal_user_provided_dtor)
            } else {
                None
            };
            if let Some(id) = id {
                msg = msg.with_note(self.diag(id, self.ast.decls.get(dtor).loc()).arg(rd));
            }
        }
        msg
    }

    /// clang's in-class initializer checks for a non-inline static data
    /// member ([class.static.data]/4): a const integral or enumeration
    /// member with a constant initializer, else `constexpr` is needed.
    pub(crate) fn check_in_class_static_init(&mut self, v: DeclId, e: kiln_ast::ExprId) {
        let vn = *self.ast.decls.get(v);
        let ty = vn.ty().unwrap_or(QualType::ERROR);
        if self.is_error_type(ty) || self.has_errors_in(e) {
            return;
        }
        if self.is_dependent_type(ty) || self.expr_is_value_dependent(e) {
            // Checked when instantiated ([temp.res.general]/6).
            return;
        }
        let quals = self.ast.types.effective_quals(ty);
        let int_like = self.ast.types.is_integral(ty) || self.ast.types.as_enum(ty).is_some();
        if !quals.is_const() || self.ast.types.is_reference(ty) {
            self.error(DiagId::sema_static_member_nonconst_init, vn.loc());
            self.invalidate(v);
        } else if int_like {
            if quals.is_volatile() {
                self.error(DiagId::sema_static_member_volatile_init, vn.loc());
                self.invalidate(v);
                return;
            }
            let loc = self.begin_loc(e);
            let ctx = kiln_oven::EvalContext::new(kiln_oven::EvalKind::Other, loc);
            // Any constant value of the member's type will do: not
            // `eval_int`, whose `i128` cannot hold every `unsigned
            // __int128` (`~(unsigned __int128)0`, WP-275).
            let r = self.eval_const_initializer(e, ctx);
            let rej = self.last_eval_rejected();
            // The value is the variable's evaluated value, as the
            // out-of-line form's constant-initialization check records
            // it (spec/ast.md §9.2, WP-2504).
            if self.ast.decls.begin_eval(v).is_ok() {
                self.ast.decls.finish_eval(v, r.as_ref().ok().copied());
                if r.is_ok() {
                    self.note_var_eval_rejected(v, rej);
                }
            }
            if let Err(f) = r {
                if self.clang_compat >= 22 {
                    // clang 22 reports at the member, with the
                    // evaluation's notes.
                    let d = self.diag(DiagId::sema_static_member_init_not_ice, vn.loc());
                    let d = Self::with_failure_notes(d, f);
                    self.emit(d);
                } else {
                    // clang 19 reports at the initializer's `getExprLoc`.
                    let at = self.culprit_loc(e);
                    self.error(DiagId::sema_static_member_init_not_ice, at);
                }
                self.invalidate(v);
            }
        } else if self.is_floating_or_complex_floating(ty) && self.std < kiln_lex::Std::Cxx11 {
            // C++98: a floating (or complex floating) member's in-class
            // initializer is a GNU extension when it folds to a constant
            // (clang `ext_in_class_initializer_float_type`, GCC accepts too).
            let msg = self.diag(DiagId::sema_static_float_init_gnu, vn.loc()).arg(self.ty_arg(ty));
            self.emit(msg);
            let loc = self.begin_loc(e);
            let ctx = kiln_oven::EvalContext::new(kiln_oven::EvalKind::Other, loc);
            if self.eval_const(e, ctx).is_err() {
                let at = self.culprit_loc(e);
                self.error(DiagId::sema_static_member_init_not_ice, at);
                self.invalidate(v);
            }
        } else if self.std >= kiln_lex::Std::Cxx11 && self.is_literal_type(ty) {
            if self.is_floating_or_complex_floating(ty) {
                // clang reports at the member's name (both 19 and 22).
                let msg = self.diag(DiagId::sema_static_float_init, vn.loc()).arg(self.ty_arg(ty));
                // clang points the note at the declaration's start; the
                // decl-specifiers' location is gone by now (spec gap).
                let msg = msg.with_note(self.diag(DiagId::note_add_constexpr, vn.loc()));
                self.emit(msg);
            } else {
                let msg = self
                    .diag(DiagId::sema_static_member_literal_init, vn.loc())
                    .arg(self.ty_arg(ty));
                self.emit(msg);
                self.invalidate(v);
            }
        } else {
            let msg = self.diag(DiagId::sema_static_member_bad_init, vn.loc()).arg(self.ty_arg(ty));
            self.emit(msg);
            self.invalidate(v);
        }
    }

    /// A floating type or a complex floating type (clang's
    /// `isFloatingType`, which the in-class initializer checks use).
    fn is_floating_or_complex_floating(&self, ty: QualType) -> bool {
        let t = &self.ast.types;
        t.is_floating(ty) || t.as_complex(ty).is_some_and(|el| t.is_floating(el))
    }

    /// The base-clause of class `r` (clang's `CheckBaseSpecifier` and
    /// `AttachBaseSpecifiers`). False when a specifier was dropped (an
    /// instantiated class is then invalid, clang `SubstBaseSpecifiers`).
    pub(crate) fn attach_bases(&mut self, r: DeclId, specs: &[BaseSpecInfo]) -> bool {
        self.attach_bases_annotated(r, specs, &[], &[])
    }

    /// The class template pattern whose injected-class-name type `ty`
    /// is (through sugar).
    fn injected_pattern(&self, ty: QualType) -> Option<DeclId> {
        let mut q = ty;
        for _ in 0..16 {
            if let TypeView::InjectedClassName { pattern, .. } = self.ast.types.view(q.ty()) {
                return Some(pattern);
            }
            let n = self.ast.types.desugar_once(q);
            if n == q {
                return None;
            }
            q = n;
        }
        None
    }

    /// Diagnoses dependent base `ty` (at `loc`) of `r` that names the
    /// current instantiation of a class still being defined (`struct C :
    /// B<U>` nested in `B<U>`), which is incomplete (clang
    /// `CheckBaseSpecifier`), and invalidates `r`'s definition.
    fn incomplete_current_base(&mut self, r: DeclId, ty: QualType, loc: Loc) -> bool {
        if !self.is_dependent_type(ty) {
            return false;
        }
        // The injected-class-name written alone (`struct N : B {}` in
        // `B<U>`) names the pattern too ([temp.local]/1).
        let Some(cur) = self
            .injected_pattern(ty)
            .map(|p| self.ast.definition(p).unwrap_or(p))
            .or_else(|| self.friend_current_instantiation(ty))
        else {
            return false;
        };
        if !self.defining.contains(&cur) {
            return false;
        }
        // The note prints the injected type (`B<U>`, clang 22 `A::B<U>`).
        let t = self.this_class_type(cur);
        let at = self.ast.decls.get(cur).loc();
        let note = self.diag(DiagId::note_definition_not_complete, at).arg(self.ty_arg(t));
        self.emit(self.diag(DiagId::sema_base_incomplete, loc).with_note(note));
        self.invalidate_defining(r);
        true
    }

    /// [`Sema::attach_bases`]; `inst[i]` are annotations of `specs[i]`
    /// already made (an instantiated base-specifier's, substituted from
    /// its pattern's), after those its own attributes give
    /// ([dcl.attr.annotation]/1; spec/annotations.md §3).
    #[allow(
        clippy::too_many_lines,
        reason = "attaches and validates each base specifier of a class definition"
    )]
    pub(crate) fn attach_bases_annotated(
        &mut self,
        r: DeclId,
        specs: &[BaseSpecInfo],
        inst: &[Vec<kiln_ast::AnnId>],
        places: &[Option<crate::performer::Performer>],
    ) -> bool {
        if specs.is_empty() {
            return true;
        }
        let tag = self.ast.decls.record(r).map_or(TagKind::Struct, |x| x.tag);
        if tag == TagKind::Union {
            self.error(DiagId::sema_union_has_base, self.ast.decls.get(r).loc());
            return false;
        }
        let mut dropped = false;
        let mut out: Vec<BaseSpec> = Vec::new();
        // (index in `out`, index in `specs`) of the kept specifiers.
        let mut kept: Vec<(u32, usize)> = Vec::new();
        let mut seen: Vec<DeclId> = Vec::new();
        for (si, s) in specs.iter().enumerate() {
            // The current instantiation of a class still being defined
            // as a base is incomplete.
            if self.is_error_type(s.ty) || self.incomplete_current_base(r, s.ty, s.loc) {
                dropped = true;
                continue;
            }
            // A dependent base ([temp.dep.type]/1) is checked at
            // instantiation (WP-070a); lookup does not look into it
            // ([temp.dep.general]/4). So is a pack expansion whose
            // pattern names a pack only in its sugar (`alias<Ts, 1>...`
            // of an alias template that ignores its parameter;
            // [temp.variadic]/5): it expands to one base per element.
            if self.is_dependent_type(s.ty) || s.pack_expansion && self.has_unexpanded_pack(s.ty) {
                kept.push((out.len() as u32, si));
                out.push(BaseSpec {
                    ty: s.ty,
                    loc: s.loc,
                    is_virtual: s.is_virtual,
                    access: s.access,
                    pack_expansion: s.pack_expansion,
                });
                continue;
            }
            // A pack expansion naming no pack was diagnosed, and made a
            // plain base, as it was parsed (`check_base_specifier_packs`).
            let Some(b) = self.ast.types.as_record(s.ty) else {
                self.error(DiagId::sema_base_not_class, s.loc);
                self.invalidate_defining(r);
                dropped = true;
                continue;
            };
            let btag = self.ast.decls.record(b).map_or(TagKind::Struct, |x| x.tag);
            if btag == TagKind::Union {
                self.error(DiagId::sema_base_is_union, s.loc);
                self.invalidate_defining(r);
                dropped = true;
                continue;
            }
            let base_place = places
                .get(si)
                .copied()
                .flatten()
                .or_else(|| self.base_performer(r, s.loc))
                .or_else(|| self.base_type_performer(r, b));
            // clang `CheckBaseSpecifier`'s `RequireCompleteType`: a base
            // whose instantiation fails here is dropped, quietly; lookup
            // in the derived class does not find its members.
            let collecting = self.push_attempt_collector();
            // Rule B (spec/ast.md §18.14.11): the base's own base-specifier
            // choice is read by the readers of this class's completion.
            let failed = self.with_selection_place(base_place, |sema| {
                sema.instantiation_fails_no_base_read(s.ty, s.loc)
            });
            let complete = !failed
                && self.with_selection_place(base_place, |sema| {
                    sema.require_complete_no_base_read(s.ty, s.loc)
                });
            let attempts = if collecting {
                self.pop_attempt_collector()
            } else {
                crate::written_keys::AttemptBuf::new()
            };
            if !attempts.is_empty() {
                let place = base_place.unwrap_or(crate::performer::Performer::unswept(
                    crate::performer::SiteKind::TypeHead,
                ));
                self.attach_selection_attempts(place, attempts);
            }
            if failed {
                self.invalidate_defining(r);
                dropped = true;
                continue;
            }
            if !complete {
                let msg = self.diag(DiagId::sema_base_incomplete, s.loc);
                // A class being defined gets clang's "not complete until
                // the closing '}'" note from `incomplete_note`.
                let msg = self.incomplete_note(msg, s.ty);
                self.emit(msg);
                self.invalidate_defining(r);
                dropped = true;
                continue;
            }
            let def = self.ast.definition(b).unwrap_or(b);
            // clang `CheckBaseSpecifier`: "if the base class is invalid
            // the derived class is as well" (spec/sema-class.md §2.3).
            if self.ast.decls.get(def).has(DeclFlags::INVALID) {
                self.invalidate_defining(r);
            }
            if self.ast.decls.record(def).is_some_and(|x| x.defn.contains(DefinitionBits::FINAL)) {
                let n = format!("'{}'", self.decl_name(def));
                let msg = self.diag(DiagId::sema_base_final, s.loc).arg(n.clone());
                let msg = msg.with_note(
                    self.diag(DiagId::note_entity_declared_here, self.ast.decls.get(def).loc())
                        .arg(n),
                );
                self.emit(msg);
                self.invalidate_defining(r);
                dropped = true;
                continue;
            }
            if seen.iter().any(|&x| self.ast.first(x) == self.ast.first(def)) {
                let unq = self.ast.types.canonical(s.ty).without_quals();
                let msg = self.diag(DiagId::sema_base_duplicate, s.loc).arg(self.ty_arg(unq));
                self.emit(msg);
                dropped = true;
                continue;
            }
            seen.push(def);
            kept.push((out.len() as u32, si));
            out.push(BaseSpec {
                ty: s.ty,
                loc: s.loc,
                is_virtual: s.is_virtual,
                access: s.access,
                pack_expansion: false,
            });
        }
        if !out.is_empty() {
            let ast = &mut self.ast;
            let _ = ast.decls.set_bases(r, &out, &mut ast.lists);
            self.check_inaccessible_bases(r, &out);
        }
        self.annotate_bases(r, specs, inst, &kept);
        !dropped
    }

    /// The annotations of the kept base-specifiers of `r` (`kept`: index
    /// in the base list, index in `specs`), recorded under `r`'s first
    /// declaration ([dcl.attr.annotation]/1).
    fn annotate_bases(
        &mut self,
        r: DeclId,
        specs: &[BaseSpecInfo],
        inst: &[Vec<kiln_ast::AnnId>],
        kept: &[(u32, usize)],
    ) {
        let first = self.ast.first(r);
        for &(i, si) in kept {
            let mut anns: Vec<kiln_ast::AnnId> = Vec::new();
            for &a in &specs[si].attrs {
                let n = *self.ast.attrs.get(a);
                if n.kind == kiln_ast::attr::AttrKind::ANNOTATION
                    && let Some(e) = <kiln_ast::ExprId as kiln_ast::ids::RawId>::from_raw(n.a)
                    && let Some(id) = self.annotate(r, e, n.loc)
                {
                    anns.push(id);
                }
            }
            anns.extend(inst.get(si).into_iter().flatten().copied());
            if !anns.is_empty() {
                let l = self.ast.lists.push(&anns);
                self.ast.annots.attach_base(first, i, l);
            }
        }
    }

    /// The access a base-specifier of `r` grants ([class.access.base]/2):
    /// as written, else `private` for a `class` and `public` otherwise,
    /// by the class-key of the definition (`class A; struct A : B {};`
    /// derives publicly).
    pub(crate) fn base_access(&self, r: DeclId, written: Access) -> Access {
        self.ast.effective_base_access(r, written)
    }

    /// [temp.dep.type]/7, [dcl.fct.default]/5: a parameter of (reference
    /// to) a class type that is dependent, such as a nested class of a
    /// class template, has its default argument checked only when the
    /// argument is instantiated, where the class is complete. Its
    /// constructors and default member initializers are not looked at
    /// in the template definition (clang keeps the argument as written).
    pub(crate) fn is_dependent_class_param(&self, pty: QualType) -> bool {
        let t = if self.ast.types.is_reference(pty) {
            self.ast.types.pointee(pty).unwrap_or(pty)
        } else {
            pty
        };
        self.ast.types.is_dependent(t) && self.ast.types.as_record(t).is_some()
    }

    /// The parameter's default argument ([dcl.fct.default]): copy-
    /// initialized to the parameter type, its own full-expression.
    pub(crate) fn attach_default_arg(&mut self, p: DeclId, e: kiln_ast::ExprId) {
        let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
        let ploc = self.ast.decls.get(p).loc();
        let param_perf = self.decl_type_performer(p);
        let param_place = param_perf.is_placed().then_some(param_perf);
        let collecting = self.push_attempt_collector();
        let c = self.with_selection_place(param_place, |s| {
            s.defer_default_arg_uses(|s| {
                let c = if s.is_dependent_class_param(pty) {
                    // Converted at instantiation, as for a variable of that
                    // type (`dependent_init_form`).
                    e
                } else if s.is_error_type(pty) || s.ast.types.is_dependent(pty) {
                    let loc = s.ast.exprs.get(e).loc();
                    s.perform_init(pty, crate::init::Initializer::Expr(e), loc, false)
                } else {
                    let note = s.param_decl_note(p);
                    s.convert_default_arg(e, pty, ploc, note)
                };
                s.note_default_init_full_expr();
                s.act_on_full_expr(c)
            })
        });
        if collecting {
            let attempts = self.pop_attempt_collector();
            let udc = self.udc_performer_of_expr(c, e);
            self.finish_param_default_attempts(Some(p), ploc, param_place, udc, attempts);
        }
        if !self.check_default_arg_locals(c) {
            self.invalidate(p);
        }
        let _ = self.ast.decls.set_default_arg(p, c);
    }

    /// On entering the definition of function `f`: the scopes of the
    /// contexts between its lexical and its semantic context
    /// ([basic.lookup.unqual]/1: names after the declarator-id of an
    /// out-of-line member or qualified definition are looked up in the
    /// scopes of its class and namespaces), outermost first, and the
    /// implicit `inline` of a function defined in its class when it is
    /// attached to the global module ([class.mfct]/1, [class.friend]/7;
    /// one attached to a named module is not inline, spec/modules.md §7).
    /// An instantiation is inline exactly when its pattern's definition
    /// is (clang `InstantiateFunctionDefinition` copies `isInlined`): an
    /// instantiated member is declared in its class, but one defined out
    /// of class from a non-inline pattern is not inline
    /// ([temp.explicit]/12 depends on it). Returns how many scopes were
    /// pushed.
    pub(crate) fn enter_definition_scopes(&mut self, f: DeclId) -> usize {
        let Some(ctx) = self.ast.decls.get(f).ctx() else { return 0 };
        let lexical = self.ast.decls.lexical_ctx(f).unwrap_or(ctx);
        if let Some(inline) = self.instantiated_pattern_inline(f) {
            if inline && !self.ast.decls.function(f).is_some_and(|x| x.spec.is_inline()) {
                self.ast
                    .decls
                    .mark_function(f, kiln_ast::decl::FnSpec::new().with_implicit_inline(true));
            }
        } else if self.implicit_inline_member_definition(f, lexical) {
            self.ast
                .decls
                .mark_function(f, kiln_ast::decl::FnSpec::new().with_implicit_inline(true));
        }
        self.push_scopes_between(ctx, lexical)
    }

    /// A function defined in its class is implicitly inline when that
    /// class is attached to the global module.
    pub(crate) fn implicit_inline_member_definition(&self, f: DeclId, lexical: DeclId) -> bool {
        self.kind_of(lexical) == DeclKind::CXXRecord
            && matches!(
                self.kind_of(f),
                DeclKind::CXXMethod
                    | DeclKind::Function
                    | DeclKind::CXXConstructor
                    | DeclKind::CXXDestructor
                    | DeclKind::CXXConversion
            )
            && self.ast.module_attachment(lexical).is_none()
    }

    /// For a function instantiated from a template pattern: whether the
    /// pattern's definition is inline (clang `FunctionDecl::isInlined`:
    /// `inline` on a redeclaration of the pattern, or defined in its
    /// class). `None` when `f` is not an instantiation (also when it is
    /// explicitly specialized: [temp.expl.spec]/12, inline only as
    /// declared) or its pattern has no definition.
    pub(crate) fn instantiated_pattern_inline(&self, f: DeclId) -> Option<bool> {
        let first = self.ast.first(f);
        let explicit_spec = |k: SpecKind| k == SpecKind::ExplicitSpecialization;
        if self.ast.member_spec_info(first).is_some_and(|(_, x)| explicit_spec(x.kind))
            || (self.ast.spec_info(first).is_some_and(|(_, x)| explicit_spec(x.kind))
                && self.ast.class_scope_specialization_pattern(first).is_none())
        {
            return None;
        }
        let pattern = self.ast.instantiated_from(first)?;
        let pdef = self.ast.definition(pattern)?;
        let spec = |d: DeclId| self.ast.decls.function(d).map(|x| x.spec);
        let plex = self.ast.decls.lexical_ctx(pdef).or_else(|| self.ast.decls.get(pdef).ctx());
        let in_class = plex.is_some_and(|l| {
            self.kind_of(l) == DeclKind::CXXRecord && self.ast.module_attachment(l).is_none()
        });
        Some(
            in_class
                || spec(pdef).is_some_and(kiln_ast::decl::FnSpec::implicit_inline)
                || self
                    .ast
                    .redecls_of(pattern)
                    .any(|r| spec(r).is_some_and(kiln_ast::decl::FnSpec::is_inline)),
        )
    }

    /// The scope that re-entering context `x` pushes, for an out-of-line
    /// definition or an instantiation: a class or namespace scope, or a
    /// transparent one for a linkage specification or `export` block, whose
    /// names belong to the enclosing namespace ([dcl.link]/5,
    /// [module.interface]/1), so lookup must not stop at it. `None` for a
    /// context lookup does not re-enter: a local class's function, whose
    /// scope is gone (WP-070b).
    pub(crate) fn reentered_scope(&self, x: DeclId) -> Option<crate::scope::Scope> {
        use crate::scope::{Scope, ScopeKind};
        let (kind, entity) = match self.kind_of(x) {
            DeclKind::CXXRecord => (ScopeKind::Record, self.ast.definition(x).unwrap_or(x)),
            DeclKind::Namespace => (ScopeKind::Namespace, x),
            DeclKind::LinkageSpec | DeclKind::Export => (ScopeKind::LinkageSpec, x),
            _ => return None,
        };
        Some(Scope::new(kind, Some(entity)))
    }

    /// Pushes the scopes of `ctx` and its enclosing contexts up to (not
    /// including) the first one that encloses `lexical`, outermost
    /// first ([`Sema::reentered_scope`]). Returns how many were pushed.
    pub(crate) fn push_scopes_between(&mut self, ctx: DeclId, lexical: DeclId) -> usize {
        let mut chain = Vec::new();
        let mut c = Some(ctx);
        while let Some(x) = c {
            if chain.len() > 1024 || self.encloses(x, lexical) {
                break;
            }
            chain.push(x);
            c = self.ast.decls.get(x).ctx();
        }
        let mut n = 0;
        for x in chain.into_iter().rev() {
            if let Some(s) = self.reentered_scope(x) {
                self.scopes.push(s);
                n += 1;
            }
        }
        n
    }

    /// The type of `this` in the body of `f` ([expr.prim.this]/2): `cv C*`
    /// for a non-static member function of `C` with cv-qualifiers `cv`.
    pub(crate) fn method_this_type(&mut self, f: DeclId) -> Option<QualType> {
        if !matches!(
            self.kind_of(f),
            DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
        ) {
            return None;
        }
        if self.ast.decls.function(f).is_some_and(|x| {
            x.spec.storage() == kiln_ast::decl::FnStorage::Static || x.spec.has_explicit_object()
        }) {
            return None;
        }
        let class = self.ast.decls.get(f).ctx()?;
        let fty = self.ast.decls.get(f).ty()?;
        let q = self.ast.types.proto(fty).map_or(Quals::NONE, |p| p.info().this_quals());
        let t = self.this_class_type(class);
        Some(self.this_pointer_type(t, q))
    }

    /// The type of `this` in a member function of class type `t` with
    /// method qualifiers `q` ([expr.prim.this]/2): pointer to cv `t`; a
    /// GNU `__restrict` method qualifier makes the pointer itself
    /// restrict-qualified (clang `getThisType`'s `X * __restrict`).
    pub(crate) fn this_pointer_type(&mut self, t: QualType, q: Quals) -> QualType {
        let cv = q - Quals::RESTRICT;
        let t = if cv.is_empty() { t } else { self.ast.types.qualify(t, cv) };
        let p = self.ast.types.pointer_to(t);
        if q.is_restrict() { self.ast.types.qualify(p, Quals::RESTRICT) } else { p }
    }

    /// The definition bits of class `r` at its `}` that depend on its
    /// bases, member access and default member initializers ([class.prop],
    /// [dcl.init.aggr]/1, [temp.param]/7), on top of `bits` (computed from
    /// the fields alone). clang's `CXXRecordDecl::setBases` / `addedMember`.
    #[allow(
        clippy::too_many_lines,
        reason = "one pass over bases and members, as clang's addedMember"
    )]
    pub(crate) fn class_bits(
        &self,
        r: DeclId,
        build: Option<&super::ClassBuild>,
        mut bits: DefinitionBits,
    ) -> DefinitionBits {
        const INHERITED: [DefinitionBits; 9] = [
            DefinitionBits::TRIVIALLY_COPYABLE,
            DefinitionBits::TRIVIAL_DEFAULT_CTOR,
            DefinitionBits::TRIVIAL_COPY_CTOR,
            DefinitionBits::TRIVIAL_MOVE_CTOR,
            DefinitionBits::TRIVIAL_COPY_ASSIGN,
            DefinitionBits::TRIVIAL_MOVE_ASSIGN,
            DefinitionBits::TRIVIAL_DTOR,
            DefinitionBits::LITERAL,
            DefinitionBits::STRUCTURAL,
        ];
        let and_with = |bits: &mut DefinitionBits, other: DefinitionBits| {
            for b in INHERITED {
                if !other.contains(b) {
                    *bits = bits.without(b);
                }
            }
            if other.contains(DefinitionBits::HAS_MUTABLE_FIELDS) {
                *bits = bits.with(DefinitionBits::HAS_MUTABLE_FIELDS);
            }
        };
        let not_sl =
            |bits: &mut DefinitionBits| *bits = bits.without(DefinitionBits::STANDARD_LAYOUT);
        // Bases ([class.prop]/3, [dcl.init.aggr]/1.4).
        let bases: Vec<BaseSpec> = self.ast.decls.bases(r, &self.ast.lists).copied().collect();
        let mut bases_with_fields = false;
        // Before C++17 (P0017R1) an aggregate has no base classes at all
        // (C++11/14 [dcl.init.aggr]/1; clang `setBases`; WP-1090).
        if self.std < kiln_lex::Std::Cxx17 && !bases.is_empty() {
            bits = bits.without(DefinitionBits::AGGREGATE);
        }
        for b in &bases {
            let Some(bd) = self.ast.types.as_record(b.ty).and_then(|d| self.ast.definition(d))
            else {
                continue;
            };
            let bb = self.ast.decls.record(bd).map(|x| x.defn).unwrap_or_default();
            and_with(&mut bits, bb);
            if b.is_virtual || self.base_access(r, b.access) != Access::Public {
                bits = bits.without(DefinitionBits::AGGREGATE);
            }
            if self.base_access(r, b.access) != Access::Public {
                bits = bits.without(DefinitionBits::STRUCTURAL);
            }
            if !bb.contains(DefinitionBits::EMPTY) {
                bits = bits.without(DefinitionBits::EMPTY);
            }
            if !bb.contains(DefinitionBits::STANDARD_LAYOUT) {
                not_sl(&mut bits);
            }
            if self.class_has_fields(bd) {
                if bases_with_fields {
                    not_sl(&mut bits);
                }
                bases_with_fields = true;
            }
        }
        // At most one base class subobject of any given type.
        let mut seen: Vec<DeclId> = Vec::new();
        if self.repeated_base(r, &mut seen, 0) {
            not_sl(&mut bits);
        }
        let empty_bases: Vec<DeclId> = seen
            .iter()
            .copied()
            .filter(|&b| {
                self.ast.decls.record(b).is_some_and(|x| x.defn.contains(DefinitionBits::EMPTY))
            })
            .collect();
        // Fields.
        let union = self.ast.decls.record(r).is_some_and(|x| x.tag == TagKind::Union);
        let mut accesses = [false; 3];
        let mut first = true;
        let mut any_literal_field = false;
        let fields: Vec<DeclId> = self.ast.decls.members(r).collect();
        for f in fields {
            if self.kind_of(f) != DeclKind::Field {
                continue;
            }
            let fd = self.ast.decls.field(f).copied();
            // C++11 [dcl.init.aggr]/1: an aggregate has no default member
            // initializers (N3653 lifted it in C++14; clang
            // `setHasInClassInitializer`).
            if self.std < kiln_lex::Std::Cxx14 && self.field_has_nsdmi(f) {
                bits = bits.without(DefinitionBits::AGGREGATE);
            }
            // [class.prop]/3.6 names bit-fields too: an unnamed one in a
            // class whose base has fields (CWG1813; clang checks
            // `HasBasesWithFields` before skipping it).
            if bases_with_fields {
                not_sl(&mut bits);
            }
            let unnamed_bf = fd.is_some_and(|x| x.bit_width.is_some())
                && self.ast.decls.get(f).name().is_empty();
            if unnamed_bf {
                continue;
            }
            match self.ast.decls.get(f).misc().access() {
                Access::Private => {
                    accesses[2] = true;
                    bits = bits.with(DefinitionBits::HAS_PRIVATE_FIELDS);
                }
                Access::Protected => {
                    accesses[1] = true;
                    bits = bits.with(DefinitionBits::HAS_PROTECTED_FIELDS);
                }
                _ => accesses[0] = true,
            }
            if fd.is_some_and(|x| x.flags & kiln_ast::decl::FieldData::MUTABLE != 0) {
                bits = bits.without(DefinitionBits::STRUCTURAL);
            }
            let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
            if self.ast.types.is_reference(fty) {
                not_sl(&mut bits);
            }
            let mut et = fty;
            for _ in 0..64 {
                match self.ast.types.element(et) {
                    Some(e) if self.ast.types.is_array(et) => et = e,
                    _ => break,
                }
            }
            // [basic.types.general]/10.5: the members of a literal class
            // are of non-volatile literal types; a union needs only one.
            let literal =
                self.is_literal_type(fty) && !self.ast.types.effective_quals(fty).is_volatile();
            if union {
                any_literal_field |= literal;
            } else if !literal {
                bits = bits.without(DefinitionBits::LITERAL).without(DefinitionBits::STRUCTURAL);
            }
            if let Some(fr) = self.ast.types.as_record(et).and_then(|d| self.ast.definition(d)) {
                let mut fb = self.ast.decls.record(fr).map(|x| x.defn).unwrap_or_default();
                if union {
                    fb = fb.with(DefinitionBits::LITERAL);
                    // P3074R7 [class.default.ctor]/3.4, [class.dtor]/8.3:
                    // a union's variant members do not make its default
                    // constructor or destructor non-trivial. An anonymous
                    // union member is not a variant member
                    // ([class.union.general]/2: its members are), so its
                    // own (already C++26) triviality counts (WP-1593).
                    // Nor does an anonymous struct member whose members
                    // have default member initializers: the union's
                    // default constructor initializes it (WP-4327).
                    if self.trivial_unions()
                        && !self.is_anonymous_union_member(f)
                        && !self.is_anonymous_struct_with_nsdmi(f)
                    {
                        fb = fb
                            .with(DefinitionBits::TRIVIAL_DEFAULT_CTOR)
                            .with(DefinitionBits::TRIVIAL_DTOR);
                    }
                }
                and_with(&mut bits, fb);
                if !fb.contains(DefinitionBits::STANDARD_LAYOUT) {
                    not_sl(&mut bits);
                }
                if (union || first)
                    && !empty_bases.is_empty()
                    && self.zero_offset_hits(fr, &empty_bases)
                {
                    not_sl(&mut bits);
                }
            }
            first = false;
        }
        if union && !first && !any_literal_field {
            bits = bits.without(DefinitionBits::LITERAL).without(DefinitionBits::STRUCTURAL);
        }
        if accesses.iter().filter(|&&a| a).count() > 1 {
            not_sl(&mut bits);
        }
        if accesses[1] || accesses[2] {
            bits = bits.without(DefinitionBits::AGGREGATE).without(DefinitionBits::STRUCTURAL);
        }
        if let Some(b) = build {
            bits = bits.with(b.bits);
            if b.bits.contains(DefinitionBits::HAS_IN_CLASS_INIT) {
                bits = bits.without(DefinitionBits::TRIVIAL_DEFAULT_CTOR);
            }
        }
        bits
    }

    /// Whether class `c` or one of its bases declares a non-static data
    /// member (clang's `HasBasesWithFields` and `field_empty`).
    /// Each class is looked at once (a virtual lattice is not walked
    /// per path; WP-400).
    fn class_has_fields(&self, c: DeclId) -> bool {
        let mut work = vec![c];
        let mut walked: FxHashSet<DeclId> = FxHashSet::default();
        while let Some(c) = work.pop() {
            if !walked.insert(c) || walked.len() > 4096 {
                continue;
            }
            if self.ast.decls.members(c).any(|m| self.kind_of(m) == DeclKind::Field) {
                return true;
            }
            work.extend(self.ast.decls.bases(c, &self.ast.lists).filter_map(|b| {
                self.ast.types.as_record(b.ty).and_then(|d| self.ast.definition(d))
            }));
        }
        false
    }

    /// Collects every base class subobject type of `c` into `seen`;
    /// true if one occurs twice.
    fn repeated_base(&self, c: DeclId, seen: &mut Vec<DeclId>, depth: usize) -> bool {
        if depth > 256 || seen.len() > 4096 {
            return false;
        }
        let bases: Vec<QualType> = self.ast.decls.bases(c, &self.ast.lists).map(|b| b.ty).collect();
        let mut rep = false;
        for t in bases {
            let Some(d) = self.ast.types.as_record(t).and_then(|d| self.ast.definition(d)) else {
                continue;
            };
            // A class seen before had its bases collected then: they all
            // repeat, so its subtree is not walked again (WP-400).
            if seen.contains(&d) {
                rep = true;
            } else {
                seen.push(d);
                rep |= self.repeated_base(d, seen, depth + 1);
            }
        }
        rep
    }

    /// Whether a subobject at offset zero of an object of class `x` has
    /// one of the types `empty_bases` (clang's
    /// `hasSubobjectAtOffsetZeroOfEmptyBaseType`, the set M(X) of
    /// [class.prop]/3).
    fn zero_offset_hits(&self, x: DeclId, empty_bases: &[DeclId]) -> bool {
        let mut work = vec![x];
        let mut seen = vec![x];
        while let Some(x) = work.pop() {
            if empty_bases.contains(&x) {
                return true;
            }
            if seen.len() > 4096 {
                return false;
            }
            let union = self.ast.decls.record(x).is_some_and(|r| r.tag == TagKind::Union);
            for f in self.ast.decls.members(x) {
                if self.kind_of(f) != DeclKind::Field {
                    continue;
                }
                let fd = self.ast.decls.field(f);
                if fd.is_some_and(|d| d.bit_width.is_some())
                    && self.ast.decls.get(f).name().is_empty()
                {
                    continue;
                }
                let mut t = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
                for _ in 0..64 {
                    match self.ast.types.element(t) {
                        Some(e) if self.ast.types.is_array(t) => t = e,
                        _ => break,
                    }
                }
                if let Some(rd) = self.ast.types.as_record(t).and_then(|d| self.ast.definition(d))
                    && !seen.contains(&rd)
                {
                    seen.push(rd);
                    work.push(rd);
                }
                if !union {
                    break;
                }
            }
        }
        false
    }
}

/// A function type's cv-qualifiers and ref-qualifier as clang spells them
/// in diagnostics (`getFunctionQualifiersAsString`): `const volatile &&`.
pub(crate) fn method_quals_spelling(q: Quals, r: RefQual) -> String {
    let mut s = String::new();
    if q.contains(Quals::CONST) {
        s.push_str("const");
    }
    if q.contains(Quals::VOLATILE) {
        if !s.is_empty() {
            s.push(' ');
        }
        s.push_str("volatile");
    }
    if q.contains(Quals::RESTRICT) {
        if !s.is_empty() {
            s.push(' ');
        }
        s.push_str("__restrict");
    }
    let rs = match r {
        RefQual::None => "",
        RefQual::LValue => "&",
        RefQual::RValue => "&&",
    };
    if !rs.is_empty() {
        if !s.is_empty() {
            s.push(' ');
        }
        s.push_str(rs);
    }
    s
}
