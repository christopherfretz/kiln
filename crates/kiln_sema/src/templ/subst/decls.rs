//! Substitution into declarations (spec/sema-templates.md §5.6): the
//! members of a class template's pattern and the local declarations of
//! a function body are re-declared through the actions the parser uses,
//! from a decl-specifier and a declarator rebuilt out of the pattern
//! declaration with substituted types.

use kiln_ast::attr::AttrKind;
use kiln_ast::decl::{
    ConstexprKind, DeclFlags, DeclKind, EnumData, FieldData, FnStorage, FriendKind, FriendTarget,
    ParamData, TagKind, TlsKind, VarStorage,
};
use kiln_ast::ids::TemplateParamListId;
use kiln_ast::names::DeclNameKind;
use kiln_ast::types::{TagKeyword, TemplateArg, TypeFlags, TypeView};
use kiln_ast::written_refs::{RegionPart, SkipReason};
use kiln_ast::{AttrId, DeclHead, DeclId, QualType};
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use super::friend_defaults::FriendDefaults;
use super::{DeclOrPack, SubstFail, SubstResult, Substituter};
use crate::declspec::{
    Chunk, DeclSpec, Declarator, DeclaratorContext, DefaultArg, ParamInfo, SpecialName,
    StorageSpec, TypeSpecKind,
};
use crate::templ::stack::FrameKind;
use crate::templ::written::{WrittenScope, WrittenSide};

impl Substituter<'_, '_, '_> {
    /// The decl-specifiers of pattern declaration `d` naming type `ty`.
    pub(crate) fn pattern_declspec(&self, d: DeclId, ty: QualType) -> DeclSpec {
        let ast = &self.sema.ast;
        let n = *ast.decls.get(d);
        let loc = n.loc();
        let mut ds = DeclSpec::new(loc);
        ds.base = TypeSpecKind::Named;
        ds.named = Some(ty);
        ds.type_loc = Some(loc);
        if let Some(v) = ast.decls.var(d) {
            let s = v.spec;
            match s.storage() {
                VarStorage::Static => ds.storage = Some((StorageSpec::Static, loc)),
                VarStorage::Extern => ds.storage = Some((StorageSpec::Extern, loc)),
                VarStorage::Register | VarStorage::None => {}
            }
            if s.tls() != TlsKind::None {
                ds.thread_local = Some(loc);
                ds.thread_kind = s.tls();
            }
            if s.is_constexpr() {
                ds.constexpr = Some(loc);
            }
            if s.is_constinit() {
                ds.constinit = Some(loc);
            }
            if s.is_inline() && !s.is_inline_implied() {
                ds.inline = Some(loc);
            }
        } else if let Some(f) = ast.decls.function(d) {
            let s = f.spec;
            match s.storage() {
                FnStorage::Static => ds.storage = Some((StorageSpec::Static, loc)),
                FnStorage::Extern => ds.storage = Some((StorageSpec::Extern, loc)),
                FnStorage::None => {}
            }
            if s.is_inline() {
                ds.inline = Some(loc);
            }
            match s.constexpr_kind() {
                ConstexprKind::Constexpr => ds.constexpr = Some(loc),
                ConstexprKind::Consteval => ds.consteval = Some(loc),
                ConstexprKind::None => {}
            }
            if s.virtual_written() {
                ds.virtual_ = Some(loc);
            }
            if s.is_explicit() {
                ds.explicit = Some(loc);
            }
        } else if let Some(f) = ast.decls.field(d)
            && f.is_mutable()
        {
            ds.storage = Some((StorageSpec::Mutable, loc));
        }
        ds
    }

    /// The declarator-id of pattern declaration `d` in context `ctx`.
    pub(crate) fn pattern_declarator(
        &mut self,
        d: DeclId,
        ctx: DeclaratorContext,
    ) -> SubstResult<Declarator> {
        let n = *self.sema.ast.decls.get(d);
        let loc = n.loc();
        let mut dr = Declarator::new(ctx, loc);
        let name = n.name();
        match name.kind() {
            DeclNameKind::Identifier => {
                if let Some(s) = name.as_ident()
                    && !name.is_empty()
                {
                    dr.name = Some((s, loc));
                }
            }
            DeclNameKind::Operator => {
                if let Some(op) = name.as_operator() {
                    dr.special = Some((SpecialName::Operator(op), loc));
                }
            }
            DeclNameKind::Constructor | DeclNameKind::Destructor => {
                let class = n.ctx().unwrap_or(self.sema.ast.tu);
                let s = self.class_symbol(class);
                dr.special = Some((
                    if name.kind() == DeclNameKind::Constructor {
                        SpecialName::Constructor(s)
                    } else {
                        SpecialName::Destructor(s)
                    },
                    loc,
                ));
            }
            DeclNameKind::Conversion => {
                let t = self.decl_ty(d);
                let ret = match self.sema.ast.types.view(t.ty()) {
                    TypeView::Function(p) => p.ret(),
                    _ => return Err(SubstFail),
                };
                // Written after `operator` (spec/sema-templates.md §5.8).
                let (scope, _) = self.ret_written_scope(d, false, loc);
                let ret = self.with_written_scope(scope, |s| s.ty(ret, loc))?;
                dr.special = Some((SpecialName::Conversion(ret), loc));
            }
            DeclNameKind::LiteralOperator => {
                if let Some(s) = name.as_literal_operator() {
                    dr.special = Some((SpecialName::LiteralOperator(s), loc));
                }
            }
            // A member class template's guide ([temp.deduct.guide]/3):
            // for the member template of the instantiated class (WP-134).
            DeclNameKind::DeductionGuide => {
                let kiln_ast::names::DeclNameView::DeductionGuide(t) =
                    self.sema.ast.names.view(name)
                else {
                    return Err(SubstFail);
                };
                let t = self.find_instantiated_decl(t, loc)?;
                dr.special = Some((SpecialName::DeductionGuide(t), loc));
            }
        }
        Ok(dr)
    }

    fn class_symbol(&self, class: DeclId) -> Symbol {
        self.sema.ast.decls.get(class).name().as_ident().unwrap_or(Symbol::from_index(0))
    }

    /// The type of declaration `d` as declared.
    pub(crate) fn decl_ty(&self, d: DeclId) -> QualType {
        self.sema.ast.decls.get(d).ty().unwrap_or(QualType::ERROR)
    }

    /// Makes pattern declaration `d`'s written outermost `&`/`&&`
    /// ([`crate::Sema::ref_locs`]) the next reference rebuilt, and its
    /// innermost `*`/`[` ([`crate::Sema::inner_chunk_locs`]) the next
    /// pointer or array; returns the ones they replace.
    fn swap_ref_loc(&mut self, d: DeclId) -> (Option<Loc>, Option<Loc>) {
        let l = self.sema.ref_locs.get(&d).copied();
        let c = self.sema.inner_chunk_locs.get(&d).copied();
        (std::mem::replace(&mut self.ref_loc, l), std::mem::replace(&mut self.chunk_loc, c))
    }

    /// `t`, the type of pattern declaration `d`, substituted with `d`'s
    /// name available to diagnostics.
    pub(crate) fn named_decl_ty(
        &mut self,
        d: DeclId,
        t: QualType,
        loc: Loc,
    ) -> SubstResult<QualType> {
        // clang substitutes an exception-declaration's `TypeSourceInfo` with
        // an empty entity name (`'type name' declared as array of functions`,
        // `array size is negative`) rather than the handler variable's name.
        let name = if self.sema.ast.decls.var(d).is_some_and(|v| v.spec.is_exception_var()) {
            None
        } else {
            self.sema.ast.decls.get(d).name().as_ident().map(|n| (n, loc))
        };
        let saved = std::mem::replace(&mut self.declarator_name, name);
        let begin = self.decl_begin(d);
        let outer = self.type_begin.replace(begin);
        let outer_ref = self.swap_ref_loc(d);
        let scope = self.decl_written_scope(d, loc);
        let r = self.with_written_scope(scope, |s| s.ty(t, loc));
        self.declarator_name = saved;
        self.type_begin = outer;
        (self.ref_loc, self.chunk_loc) = outer_ref;
        r
    }

    /// Where pattern declaration `d`'s type begins: its first
    /// type-specifier when recorded, else its name.
    fn decl_begin(&self, d: DeclId) -> Loc {
        let s = &self.sema;
        s.type_spec_locs.get(&d).copied().unwrap_or_else(|| s.ast.decls.get(d).loc())
    }

    /// Copies the pattern variable's `Ast::local_index` (spec/ast.md §4.2;
    /// WP-4833) onto instantiated variable `inst` so instantiations always
    /// carry the pattern's stable local index (unaffected by discarded
    /// `if constexpr` branches or `template for` expansions).
    pub(crate) fn copy_local_index(&mut self, inst: DeclId, pattern: DeclId) {
        if self.sema.ast.decls.var(inst).is_some()
            && let Some(pat) = self.sema.ast.decls.var(pattern)
        {
            self.sema.ast.decls.set_local_index(inst, pat.local_index);
        }
    }

    /// A variable of the pattern (local or static data member): declared
    /// with the substituted type, then initialized (§5.6).
    pub(crate) fn var_decl(&mut self, d: DeclId, ctx: DeclaratorContext) -> SubstResult<DeclId> {
        let loc = self.sema.ast.decls.get(d).loc();
        let t = self.decl_ty(d);
        let outer = self.ctad_typename.replace(t.without_quals());
        let ty = self.named_decl_ty(d, t, loc);
        self.ctad_typename = outer;
        let ty = self.sema.apply_pattern_mode(d, ty?);
        let var_place = self.sema.decl_type_performer(d);
        self.var_function_type(ty, loc, ctx)?;
        let ds = self.pattern_declspec(d, ty);
        let mut dr = self.pattern_declarator(d, ctx)?;
        // The initialization's form as written (`T v{...}` is
        // direct-list-initialization, which may choose an explicit
        // constructor; [dcl.init.general]/16).
        if let Some(x) = self.sema.ast.decls.var(d)
            && x.init.is_some()
        {
            dr.init_style = Some(x.spec.init_style());
        }
        let Some(v) =
            self.sema.with_selection_place(Some(var_place), |s| s.act_on_declarator(&ds, ty, &dr))
        else {
            return Err(SubstFail);
        };
        if var_place.is_placed() {
            self.sema.note_decl_type_place(v, Some(var_place));
        }
        self.copy_local_index(v, d);
        self.copy_begin_loc(d, v, ty);
        self.copy_deduced_written_type(d, v, t, loc);
        self.locals.insert(d, DeclOrPack::Decl(v));
        self.sema.note_written_tl_pattern(v, d);
        self.sema.note_verified_inst_pattern(v, d);
        if ctx == DeclaratorContext::Member {
            // A static data member's attributes, `[[deprecated]]` among
            // them ([dcl.attr.deprecated]/4 warns a use of
            // `C<int>::x`; clang `InstantiateAttrs`).
            let pushed = self.sema.push_selection_place(Some(var_place));
            self.class_attrs(v, d);
            self.sema.pop_selection_place(pushed);
        } else {
            let pushed = self.sema.push_selection_place(Some(var_place));
            self.var_align_attrs(v, d);
            self.sema.pop_selection_place(pushed);
        }
        self.var_init_with_place(d, v, Some(var_place))?;
        self.sema.diagnose_unused_inst_var(d, v);
        Ok(v)
    }

    /// Pattern decomposition `d` ([dcl.struct.bind], clang
    /// `TemplateDeclInstantiator::VisitDecompositionDecl`): its bindings
    /// anew, then the variable from its declared type, initialized and
    /// decomposed as written.
    pub(crate) fn decomp_decl(&mut self, d: DeclId, ctx: DeclaratorContext) -> SubstResult<DeclId> {
        let (_, v) = self.decomp_declare(d, ctx)?;
        self.var_init(d, v)?;
        self.remap_binding_pack(d);
        self.sema.diagnose_unused_inst_var(d, v);
        Ok(v)
    }

    /// Once instantiated decomposition of pattern `d` is complete, its
    /// structured binding pack (P1061) names the bindings it expanded
    /// into (spec/sema-templates.md §7.1); a pack whose decomposition
    /// failed makes every use fail (already diagnosed). A pack that is
    /// still dependent (a generic lambda's, its levels retained) stays.
    pub(crate) fn remap_binding_pack(&mut self, d: DeclId) {
        let old = self.sema.decomp_binding_list(d);
        let Some(&p) = old.iter().find(|b| self.sema.binding_packs.contains(b)) else { return };
        let Some(&DeclOrPack::Decl(np)) = self.locals.get(&p) else { return };
        if let Some(&l) = self.sema.binding_pack_elems.get(&np) {
            self.locals.insert(p, DeclOrPack::Pack(l));
        } else if !self.sema.is_pack_decl(np) {
            self.locals.remove(&p);
            self.failed_locals.push(p);
        }
    }

    /// Declares pattern decomposition `d` uninitialized: the declaration
    /// specifiers used and the variable.
    pub(crate) fn decomp_declare(
        &mut self,
        d: DeclId,
        ctx: DeclaratorContext,
    ) -> SubstResult<(DeclSpec, DeclId)> {
        let loc = self.sema.ast.decls.get(d).loc();
        let t = self.sema.decomp_written.get(&d).copied().unwrap_or_else(|| self.decl_ty(d));
        let ty = self.named_decl_ty(d, t, loc)?;
        let ds = self.pattern_declspec(d, ty);
        let mut dr = Declarator::new(ctx, loc);
        // `auto [a, b]{x}` is direct-list-initialized: `e` deduces the
        // type of `x`, not `std::initializer_list` ([dcl.struct.bind]/1,
        // [dcl.type.auto.deduct]/2.1).
        if let Some(x) = self.sema.ast.decls.var(d)
            && x.init.is_some()
        {
            dr.init_style = Some(x.spec.init_style());
        }
        let old = self.sema.decomp_binding_list(d);
        let ids = old
            .iter()
            .map(|&b| {
                let n = self.sema.ast.decls.get(b);
                crate::declspec::BindingId {
                    name: n.name().as_ident().unwrap_or(Symbol::from_index(0)),
                    loc: n.loc(),
                    ellipsis: self.sema.binding_packs.contains(&b).then_some(n.loc()),
                    attrs: Vec::new(),
                }
            })
            .collect();
        let dc = crate::declspec::Decomposition { lbracket: loc, rbracket: loc, ids };
        dr.decomp = Some(dc.clone());
        let invalid = self.sema.is_error_type(ty);
        let v = self.sema.declare_decomposition(&ds, ty, &dr, &dc, invalid);
        self.copy_local_index(v, d);
        for (&b, nb) in old.iter().zip(self.sema.decomp_binding_list(v)) {
            self.locals.insert(b, DeclOrPack::Decl(nb));
        }
        self.locals.insert(d, DeclOrPack::Decl(v));
        self.sema.note_written_tl_pattern(v, d);
        self.sema.note_verified_inst_pattern(v, d);
        Ok((ds, v))
    }

    /// Whether pattern static data member `d` is declared without its
    /// initializer or inline definition ([temp.inst]/4): an inline one
    /// (including C++17+ implicitly-inline `constexpr`) whose type does not
    /// come from the initializer (`auto`, an array of unknown bound). Before
    /// C++17, a `constexpr` static data member is not inline, so its in-class
    /// initializer is instantiated with the class definition (matching clang).
    pub(crate) fn defers_init(&self, d: DeclId) -> bool {
        self.sema.ast.decls.var(d).is_some_and(|v| v.spec.storage() == VarStorage::Static)
            && self.defers_inline_member_init(d)
    }

    /// Shared `[temp.inst]/4` inline-member deferral check for
    /// [`Self::defers_init`] and class-scope explicit specializations of
    /// member variable templates ([`Self::member_explicit_var_spec`], where
    /// `static` is usually omitted).
    pub(crate) fn defers_inline_member_init(&self, d: DeclId) -> bool {
        let ast = &self.sema.ast;
        let Some(v) = ast.decls.var(d) else { return false };
        let t = self.decl_ty(d);
        v.spec.is_inline()
            && !Self::has_placeholder(ast, t)
            && !matches!(ast.types.view(ast.types.canonical(t).ty()), TypeView::IncompleteArray(_))
    }

    /// Whether `t` is a placeholder under pointer, member-pointer and
    /// reference declarators and function return types (`auto`, `auto*`,
    /// `const auto&`, `auto T::*`, `auto (*)(int) -> auto`), or a deduced class
    /// type (`std::array const`, [dcl.type.class.deduct]; clang's
    /// `isUndeducedType`).
    fn has_placeholder(ast: &kiln_ast::Ast, t: QualType) -> bool {
        let mut cur = t;
        for _ in 0..256 {
            if matches!(
                ast.types.canonical_view(cur),
                TypeView::DeducedTemplateSpecialization { .. }
            ) {
                return true;
            }
            match ast.types.view(cur.ty()) {
                TypeView::Auto { .. } | TypeView::DeducedTemplateSpecialization { .. } => {
                    return true;
                }
                TypeView::Pointer(p)
                | TypeView::LValueRef(p)
                | TypeView::RValueRef(p)
                | TypeView::Paren(p)
                | TypeView::MemberPointer { pointee: p, .. } => cur = p,
                TypeView::Function(f) => cur = f.ret(),
                _ => return false,
            }
        }
        false
    }

    /// Declares pattern static data member `d` with its initializer
    /// deferred (see [`Self::defers_init`]); not `inline` until then.
    pub(crate) fn deferred_static_member(&mut self, d: DeclId) -> SubstResult<DeclId> {
        let loc = self.sema.ast.decls.get(d).loc();
        let t = self.decl_ty(d);
        let ty = self.named_decl_ty(d, t, loc)?;
        let var_place = self.sema.decl_type_performer(d);
        self.var_function_type(ty, loc, DeclaratorContext::Member)?;
        let mut ds = self.pattern_declspec(d, ty);
        ds.inline = None;
        let dr = self.pattern_declarator(d, DeclaratorContext::Member)?;
        let saved = std::mem::replace(&mut self.sema.inst.deferring_init, true);
        let v =
            self.sema.with_selection_place(Some(var_place), |s| s.act_on_declarator(&ds, ty, &dr));
        self.sema.inst.deferring_init = saved;
        let Some(v) = v else { return Err(SubstFail) };
        if var_place.is_placed() {
            self.sema.note_decl_type_place(v, Some(var_place));
        }
        self.copy_begin_loc(d, v, ty);
        self.locals.insert(d, DeclOrPack::Decl(v));
        let pushed = self.sema.push_selection_place(Some(var_place));
        self.class_attrs(v, d);
        self.sema.pop_selection_place(pushed);
        if self.sema.kind_of(v) == DeclKind::Var {
            self.sema.inst.deferred_inits.insert(v);
            // A `constexpr` member before C++17 is not inline: its
            // definition is the pattern's out-of-line one (WP-1517).
            if !self.sema.ast.decls.var(d).is_some_and(|x| x.spec.is_inline()) {
                self.sema.inst.member_defs.insert(v);
            }
        }
        Ok(v)
    }

    /// When pattern variable `d` was already deduced from a placeholder
    /// (non-dependent initializer in a template), carries its placeholder
    /// kind and substitutes its `written_decl_type` onto `v` (WP-3640).
    fn copy_deduced_written_type(&mut self, d: DeclId, v: DeclId, pty: QualType, loc: Loc) {
        use kiln_ast::decl::{VarPlaceholder, VarSpec};
        if self.sema.contains_placeholder(pty) {
            return;
        }
        let Some(kind) = self
            .sema
            .ast
            .decls
            .var(d)
            .map(|x| x.spec.placeholder())
            .filter(|&k| k != VarPlaceholder::None)
        else {
            return;
        };
        if self.sema.ast.decls.var(v).is_none() {
            return;
        }
        self.sema.ast.decls.mark_var(v, VarSpec::new().with_placeholder(kind));
        if let Some(pw) = self.sema.ast.decls.written_decl_type(d)
            && let Ok(sw) = self.ty(pw, loc)
            && self.sema.ast.types.has_written_exprs(sw)
        {
            self.sema.builder().set_written_decl_type(v, sw);
        }
    }

    /// [dcl.meaning.general]/5 ([temp.inst]/17): a variable or static data
    /// member whose type substitutes to a function type is not declared
    /// (clang `VisitVarDecl`'s `err_variable_instantiates_to_function`, at
    /// its name).
    fn var_function_type(
        &mut self,
        ty: QualType,
        loc: Loc,
        ctx: DeclaratorContext,
    ) -> SubstResult<()> {
        if !self.sema.ast.types.is_function(ty) {
            return Ok(());
        }
        let m = self
            .sema
            .diag(kiln_diag::DiagId::sema_var_instantiates_to_function, loc)
            .arg(u8::from(ctx == DeclaratorContext::Member))
            .arg(self.sema.ty_arg(ty));
        self.sema.emit(m);
        Err(SubstFail)
    }

    /// Initializes `v` as pattern variable `d` is.
    pub(crate) fn var_init(&mut self, d: DeclId, v: DeclId) -> SubstResult<()> {
        // A static data member's own record of the uses in template
        // arguments (`Sema::note_template_arg_vars`).
        let recorded = !self.sema.inst.template_arg_uses.is_empty()
            && self.sema.inst.template_arg_uses.contains_key(&self.sema.ast.first(d));
        if !recorded {
            return self.var_init_with_place(d, v, None);
        }
        let outer = self.sema.begin_template_arg_uses(d);
        let r = self.var_init_with_place(d, v, None);
        self.sema.end_template_arg_uses(outer);
        r
    }

    #[allow(
        clippy::too_many_lines,
        reason = "substitutes variable initializer with optional VarInit key scope"
    )]
    fn var_init_with_place(
        &mut self,
        d: DeclId,
        v: DeclId,
        place_hint: Option<crate::performer::Performer>,
    ) -> SubstResult<()> {
        let Some(data) = self.sema.ast.decls.var(d).copied() else { return Ok(()) };
        if self.sema.kind_of(v) != DeclKind::Var {
            return Ok(());
        }
        // A constrained placeholder's diagnostics point at its
        // type-constraint, as in the pattern (a static data member and a
        // variable template specialization alike, WP-1471).
        if let Some(&l) = self.sema.inst.concepts.placeholder_locs.get(&d) {
            self.sema.inst.concepts.placeholder_locs.insert(v, l);
        }
        if let Some(&l) = self.sema.templ.ctad_var_type_locs.get(&d) {
            let _ = self.sema.templ.ctad_var_type_locs.insert(v, l);
        }
        let var_place = place_hint
            .filter(|p| p.is_placed())
            .or_else(|| {
                let p = self.sema.decl_type_performer(v);
                p.is_placed().then_some(p)
            })
            .or_else(|| {
                let p = self.sema.decl_type_performer(d);
                p.is_placed().then_some(p)
            });
        let Some(init) = data.init else {
            if self.sema.undeduced_var_spec_without_init(v) {
                return Ok(());
            }
            let uninit_place = var_place.unwrap_or(crate::performer::Performer::unswept(
                crate::performer::SiteKind::TypeHead,
            ));
            self.sema.with_selection_place(Some(uninit_place), |s| s.act_on_uninit(v));
            return Ok(());
        };
        let style = data.spec.init_style();
        // A lambda in the initializer is numbered in `v`'s context
        // (spec/sema-lambda.md; clang `TemplatedVariable`).
        let saved = self.sema.lambda_mangle.var.replace(v);
        let errors = self.sema.diags.error_count();
        let outer = self.sema.note_var_init_subst(Some(v));
        let recovery = self.sema.call_recovery.take();
        let last = self.recovered_call.take();
        let var_init_key_scope = if self.sema.ast.written_refs.subst_keys_on()
            && self.sema.inst.stack.frames.last().is_some_and(|f| {
                f.key_scope == 0
                    && matches!(
                        f.kind,
                        FrameKind::ClassInstantiation
                            | FrameKind::MemberClass
                            | FrameKind::StaticDataMember
                            | FrameKind::VarTemplateInit
                    )
            })
            && self
                .sema
                .ast
                .written_refs
                .has_subst_region_for(d, kiln_ast::written_refs::SubstKind::VarInit)
            && self.sema.expr_is_value_dependent(init)
            && !self.sema.is_pure_var_init(init, None)
            && let Some((template, args)) = self.sema.var_init_key_identity_with_pattern(v, Some(d))
        {
            self.sema.key_scope_open_with_region(
                kiln_ast::written_refs::SubstKind::VarInit,
                template,
                d,
                args,
                0,
                None,
            )
        } else {
            None
        };
        let reads = self.sema.begin_written_var_init_reads(Some(v));
        let claimant = self.sema.enter_written_tl_claimant(v);
        let eval = self.sema.enter_declaration_initializer();
        let i = self.initializer(init, style);
        self.sema.written_tl_claimant = claimant;
        let depth = self.sema.inst.stack.len();
        let recovered = std::mem::replace(&mut self.sema.call_recovery, recovery);
        let top = std::mem::replace(&mut self.recovered_call, last);
        self.sema.note_var_init_subst(outer);
        self.sema.lambda_mangle.var = saved;
        if let Ok(i) = i {
            // The initialization's conversions are the initializer's too.
            let claimant = self.sema.enter_written_tl_claimant(v);
            self.sema.with_selection_place(var_place, |s| match i {
                Some(i) => s.act_on_init(v, i),
                None => s.act_on_uninit(v),
            });
            self.sema.exit_declaration_initializer(eval);
            self.sema.written_tl_claimant = claimant;
            self.sema.end_var_init_reads(reads, v);
            if let Some(ks) = var_init_key_scope {
                let concrete = self.sema.ast.decls.var(v).and_then(|x| x.init);
                let ok = concrete.is_some_and(|c| !self.sema.is_pure_var_init(init, Some(c)));
                if ok && let Some(c) = concrete {
                    self.sema.close_var_init_scope(ks, v, init, c);
                }
                self.sema.key_scope_close_as(
                    ks,
                    ok,
                    kiln_ast::written_refs::SubstOutcome::Substituted,
                );
            }
            Ok(())
        } else if let Some((d, ty)) = recovered
            && d == depth
            && self.sema.diags.error_count() > errors
            && !self.sema.has_undeduced_type(v)
            && !self.sema.ast.decls.get(v).ty().is_some_and(|t| self.sema.is_ctad_placeholder(t))
        {
            self.sema.end_var_init_reads(reads, v);
            if let Some(ks) = var_init_key_scope {
                self.sema.key_scope_close_as(
                    ks,
                    false,
                    kiln_ast::written_refs::SubstOutcome::Substituted,
                );
            }
            // A call of the initializer failed where clang builds a
            // `RecoveryExpr` (an overloaded call, a member function call;
            // never under SFINAE): its initializer still substitutes, and
            // only a placeholder type is invalidated by it
            // (`DeduceVariableDeclarationType`). The variable stays valid:
            // later uses are checked and diagnosed (spec/sema.md §1.2).
            // A `void` recovery that is the whole initializer initializes
            // nothing: clang's "cannot initialize ... with an rvalue of
            // type 'void'".
            let peeled = self.peel_initializer(init);
            let at = self.sema.begin_loc(peeled);
            let e = if top == Some(peeled) && ty.is_some_and(|t| self.sema.ast.types.is_void(t)) {
                self.sema.builder().opaque_value_of(
                    QualType::VOID,
                    kiln_ast::expr::ValueCategory::PRValue,
                    at,
                )
            } else {
                self.sema.recover_err(&[], at)
            };
            self.sema.act_on_init(v, crate::init::Initializer::Expr(e));
            self.sema.exit_declaration_initializer(eval);
            Ok(())
        } else {
            self.sema.exit_declaration_initializer(eval);
            self.sema.end_var_init_reads(reads, v);
            if let Some(ks) = var_init_key_scope {
                self.sema.key_scope_close_as(
                    ks,
                    false,
                    kiln_ast::written_refs::SubstOutcome::Substituted,
                );
            }
            // clang marks the declaration invalid: no follow-up
            // "must be initialized" diagnostic.
            self.sema.invalidate(v);
            self.sema.report_deferred_immediates(v, false);
            self.init_failures += 1;
            // Only an error of this instantiation: an error of the
            // pattern's initializer leaves its uses `RecoveryExpr`s.
            if self.sema.diags.error_count() > errors {
                self.failed_inits.push(v);
            }
            Err(SubstFail)
        }
    }

    /// Maps the parameters of pattern function `f` to parameters with
    /// substituted types, for a constraint of `f` that names them (its
    /// trailing requires-clause, [basic.scope.param]; clang's
    /// `addInstantiatedParametersToScope`).
    pub(crate) fn seed_function_params(&mut self, f: DeclId) -> SubstResult<()> {
        for p in self.param_infos(f)? {
            if let Some(d) = p.decl {
                self.sema.unowned_params.remove(&d);
            }
        }
        Ok(())
    }

    /// A substituted function parameter type: `void` fails
    /// ([temp.deduct.general]/11.10, clang `SubstParmVarDecl`'s
    /// `err_param_with_void_type`), any other type is adjusted
    /// ([dcl.fct]/5).
    pub(crate) fn param_type(&mut self, ty: QualType, loc: Loc) -> SubstResult<QualType> {
        if self.sema.ast.types.is_void(ty) {
            self.sema.error(kiln_diag::DiagId::sema_param_with_void_type, loc);
            return Err(SubstFail);
        }
        // A dependent address space made concrete (WP-1811; clang
        // `SubstParmVarDecl` → `CheckParameter`), on the type as declared:
        // an array's elements (WP-1823).
        if self.sema.check_addr_space_param(ty, loc) {
            return Err(SubstFail);
        }
        Ok(self.sema.adjust_param_type(ty))
    }

    /// The parameters of pattern function `f` with substituted types,
    /// their attributes those of `f`'s or, for the specialization of a
    /// function template, of its latest declaration's
    /// ([`Substituter::param_attrs_from`]).
    /// Before C++17 a redeclaration may differ in parameter exception
    /// specifications (`void(*)() noexcept(T::v)` vs `void(*)()`): use the
    /// latest visible declaration's parameter type when either declaration
    /// carries pre-C++17 exception-specification sugar (WP-4238).
    fn param_type_source(
        &self,
        p: DeclId,
        ap: DeclId,
        pd: Option<ParamData>,
    ) -> (DeclId, kiln_ast::decl::DeclNode, QualType) {
        let tp = pd.and_then(|x| x.original_ty).unwrap_or_else(|| self.decl_ty(p));
        let (decl, ty) = if ap != p && !self.sema.ast.types.options().noexcept_in_type {
            let tap = self
                .sema
                .ast
                .decls
                .param(ap)
                .and_then(|x| x.original_ty)
                .unwrap_or_else(|| self.decl_ty(ap));
            let types = &self.sema.ast.types;
            if types.without_exc_sugar(tp) != tp || types.without_exc_sugar(tap) != tap {
                (ap, tap)
            } else {
                (p, tp)
            }
        } else {
            (p, tp)
        };
        (decl, *self.sema.ast.decls.get(decl), ty)
    }

    pub(crate) fn param_infos(&mut self, f: DeclId) -> SubstResult<Vec<ParamInfo>> {
        let params = self.params_of(f);
        let from = self.param_attrs_params(f, &params);
        let written = self.signature_source_params(f);
        let mut out = Vec::with_capacity(params.len());
        for (i, (p, ap)) in params.iter().copied().zip(from).enumerate() {
            self.at_param = u16::try_from(i).ok();
            let an = *self.sema.ast.decls.get(ap);
            let at = an.loc();
            let pd = self.sema.ast.decls.param(p).copied();
            // The function-scope depth stays (`ParamData::scope_depth`).
            let depth = pd.map_or(0, |x| x.flags & ParamData::SCOPE_DEPTH_MASK);
            let (ty_decl, ty_n, t) = self.param_type_source(p, ap, pd);
            let loc = ty_n.loc();
            let (src_param, scope) =
                self.param_written_source_and_scope(&params, written.as_deref(), i, ty_decl);
            let name = an.name().as_ident().filter(|_| !an.name().is_empty()).map(|s| (s, at));
            // The attributes of `ap` (`p`, or its counterpart in the
            // declaration the attributes come from) are instantiated onto
            // each new parameter (`Substituter::param_attrs`); its Swift
            // parameter ABI (the same in every declaration) is
            // re-checked on the substituted type (clang `SubstParmVarDecl`
            // → `AddParameterABIAttr`, in the immediate context).
            if pd.is_some_and(|x| x.flags & ParamData::PACK != 0)
                && let Some(pat) = crate::templ::pack::type_pattern(self.sema, t)
            {
                // A function parameter pack ([temp.variadic]/2): one
                // parameter per element (§7.1).
                let tys = match self.with_written_expr_scope(scope, |s| {
                    s.pack.cut_reason = SkipReason::PackElement;
                    s.expand_type_pattern(pat, loc, None, false, |s| s.element_ty(pat, loc))
                })? {
                    crate::templ::pack::Expansion::Elements(v) => v,
                    crate::templ::pack::Expansion::Unexpanded(x) => {
                        // Still a pack: a parameter pack of a template
                        // being redeclared (a generic lambda's) whose
                        // own levels stay.
                        let ty = self.sema.ast.types.pack_expansion(x, None);
                        let idx = u16::try_from(out.len()).unwrap_or(u16::MAX);
                        let np = self.build_subst_param(
                            an.name(),
                            at,
                            ty,
                            idx,
                            ParamData::PACK | depth,
                            src_param,
                        );
                        self.locals.insert(p, DeclOrPack::Decl(np));
                        let attrs = self.instantiate_param_attrs(np, ap)?;
                        out.push(ParamInfo { attrs, ..subst_param_info(name, ty, at, np, None) });
                        continue;
                    }
                };
                let mut decls = Vec::with_capacity(tys.len());
                for ty in tys {
                    let declared = self.sema.apply_pattern_mode(p, ty);
                    let ty = self.param_type(declared, loc)?;
                    let idx = u16::try_from(out.len()).unwrap_or(u16::MAX);
                    let np = self.build_subst_param(an.name(), at, ty, idx, depth, src_param);
                    decls.push(np);
                    let mut attrs = self.instantiate_param_attrs(np, ap)?;
                    if !self.sema.check_param_abi_attrs(ty, &mut attrs) {
                        return Err(SubstFail);
                    }
                    // Each element keeps its type as declared, as a
                    // parameter that is no pack does (WP-3581).
                    let original_ty = (declared != ty).then_some(declared);
                    if let Some(o) = original_ty {
                        self.sema.ast.decls.set_param_original_ty(np, o);
                    }
                    // The elements share the pack's name (carried by
                    // `np`); it is not a redefinition ([temp.variadic]/5).
                    out.push(ParamInfo {
                        original_ty,
                        attrs,
                        ..subst_param_info(None, ty, at, np, None)
                    });
                }
                let l = self.sema.ast.lists.push(&decls);
                self.locals.insert(p, DeclOrPack::Pack(l));
                continue;
            }
            let begin = self.decl_begin(ty_decl);
            let outer = self.type_begin.replace(begin);
            let outer_ref = self.swap_ref_loc(ty_decl);
            let named = ty_n.name().as_ident().map(|x| (x, ty_n.loc()));
            let outer_name = std::mem::replace(&mut self.declarator_name, named);
            let ty = self.with_written_expr_scope(scope, |s| s.ty(t, loc));
            self.type_begin = outer;
            (self.ref_loc, self.chunk_loc) = outer_ref;
            self.declarator_name = outer_name;
            let declared = self.sema.apply_pattern_mode(p, ty?);
            let ty = self.param_type(declared, ty_n.loc())?;
            // Created now, so that the rest of the signature (a trailing
            // return type, the exception specification) refers to it
            // ([basic.scope.param]); the function adopts it.
            let idx = u16::try_from(out.len()).unwrap_or(u16::MAX);
            let eo = pd.map_or(0, |x| x.flags & ParamData::EXPLICIT_OBJECT);
            let np = self.build_subst_param(an.name(), at, ty, idx, eo | depth, src_param);
            self.locals.insert(p, DeclOrPack::Decl(np));
            let mut attrs = self.instantiate_param_attrs(np, ap)?;
            if !self.sema.check_param_abi_attrs(ty, &mut attrs) {
                return Err(SubstFail);
            }
            // The type as declared, whenever adjusting changed it, as for a
            // parameter written in plain code (clang's instantiated
            // `ParmVarDecl` keeps its substituted `TypeSourceInfo`): the
            // next substitution's invalid-type check (§5.7.2) when still
            // dependent, and the readers of the original type (a
            // range-`for` or `sizeof` over an array parameter, a variable
            // length array's bounds at entry) in an instance (WP-3581).
            let original_ty = (declared != ty).then_some(declared);
            if let Some(o) = original_ty {
                self.sema.ast.decls.set_param_original_ty(np, o);
            }
            let eo_loc = (eo != 0).then_some(at);
            out.push(ParamInfo {
                original_ty,
                attrs,
                ..subst_param_info(name, ty, at, np, eo_loc)
            });
        }
        Ok(out)
    }

    /// The parameters of function `f`.
    pub(super) fn params_of(&self, f: DeclId) -> Vec<DeclId> {
        let ast = &self.sema.ast;
        ast.decls
            .function(f)
            .map(|x| ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default()
    }

    fn signature_source_params(&self, f: DeclId) -> Option<Vec<DeclId>> {
        let source = self.sema.signature_source(f);
        (source != f).then(|| self.params_of(source))
    }

    fn signature_source_param(
        &self,
        params: &[DeclId],
        written: Option<&[DeclId]>,
        index: usize,
    ) -> Option<DeclId> {
        let p = params[index];
        let Some(written) = written else { return Some(p) };
        let decls = &self.sema.ast.decls;
        let at = decls.get(p).loc();
        if params.len() == written.len() && decls.get(written[index]).loc() == at {
            return Some(written[index]);
        }
        // An enclosing class pack can change the number of parameters.
        // Instantiated parameters still retain their source locations.
        let mut matches = written.iter().copied().filter(|&w| decls.get(w).loc() == at);
        let source = matches.next()?;
        matches.next().is_none().then_some(source)
    }

    /// The parameters whose attributes, names and locations the
    /// substituted parameters of pattern function `f` (`params`) take:
    /// those of [`Substituter::param_attrs_from`]'s redeclaration of `f`,
    /// else `params`.
    fn param_attrs_params(&self, f: DeclId, params: &[DeclId]) -> Vec<DeclId> {
        let from = match self.param_attrs_from {
            Some((pat, from)) if pat == f => self.params_of(from),
            _ => Vec::new(),
        };
        if from.len() == params.len() { from } else { params.to_vec() }
    }

    /// The attributes of pattern parameter `p` instantiated onto `np`
    /// ([`Substituter::param_attrs`]), attached; its Swift parameter ABI
    /// attributes, which the function type records
    /// ([`Sema::info_with_param_abis`]). An argument whose substitution
    /// fails fails the substitution (clang's `InstantiateAttrs` in the
    /// immediate context: `align_value(N)` with `N` not a power of two).
    fn instantiate_param_attrs(&mut self, np: DeclId, p: DeclId) -> SubstResult<Vec<AttrId>> {
        let errs = (self.sema.diags.error_count(), self.sema.sfinae_errors());
        let attrs = self.param_attrs(np, p);
        if (self.sema.diags.error_count(), self.sema.sfinae_errors()) != errs {
            return Err(SubstFail);
        }
        if !attrs.is_empty() {
            self.sema.ast.attrs.mark_checked(&attrs);
            let _ = self.sema.builder().attach_attrs(np, &attrs);
        }
        Ok(attrs
            .into_iter()
            .filter(|&a| self.sema.ast.attrs.get(a).kind == AttrKind::SWIFT_PARAM_ABI)
            .collect())
    }

    /// The occurrence rule of pattern declaration `d`'s type at `loc`
    /// (§5.8): the token-order declaration type extent
    /// `Sigma(D) = [S, spec_end) U [begin, end)` when recorded (WP-4477);
    /// else the first occurrence from its decl-specifiers when their start
    /// precedes `loc`, or the last one before the declarator-id.
    pub(crate) fn decl_written_scope(&self, d: DeclId, loc: Loc) -> WrittenScope {
        if let Some(&begin) = self.sema.ast.decls.cold.begin_loc.get(d)
            && let Some(&span) = self.sema.templ.decl_type_spans.get(&d)
        {
            return WrittenScope {
                anchor: loc,
                side: WrittenSide::Extent { decl: d, spec_end: span.spec_end, begin: span.begin },
                bound: begin,
                limit: span.end,
            };
        }
        match self.sema.ast.decls.cold.begin_loc.get(d) {
            Some(&begin) if begin < loc => WrittenScope {
                anchor: loc,
                side: WrittenSide::After,
                bound: begin,
                limit: Loc::INVALID,
            },
            _ => WrittenScope {
                anchor: loc,
                side: WrittenSide::Before,
                bound: loc,
                limit: Loc::INVALID,
            },
        }
    }

    fn build_subst_param(
        &mut self,
        name: kiln_ast::names::DeclName,
        at: Loc,
        ty: QualType,
        idx: u16,
        flags: u16,
        src_param: Option<DeclId>,
    ) -> DeclId {
        let ctx = self.sema.ctx;
        let np = self.sema.builder().prototype_param(ctx, name, at, ty, idx, flags);
        self.sema.unowned_params.insert(np);
        if let Some(src) = src_param {
            self.sema.note_verified_inst_pattern(np, src);
        }
        np
    }

    fn param_written_source_and_scope(
        &self,
        params: &[DeclId],
        written: Option<&[DeclId]>,
        index: usize,
        type_source: DeclId,
    ) -> (Option<DeclId>, WrittenScope) {
        let src = if type_source == params[index] {
            self.signature_source_param(params, written, index)
        } else {
            Some(type_source)
        };
        let loc = self.sema.ast.decls.get(type_source).loc();
        let scope = match src {
            Some(d) => self.decl_written_scope(d, loc),
            // An empty range forbids attribution to another parameter.
            None => {
                WrittenScope { bound: loc.with_offset(1), limit: loc, ..WrittenScope::after(loc) }
            }
        };
        (src, scope)
    }

    /// The occurrence rule of pattern function `d`'s return type (§5.8),
    /// and whether it is substituted before the parameters: a leading
    /// return type is written before the declarator-id; a conversion
    /// function's type after `operator`; a trailing return type after the
    /// last parameter.
    pub(crate) fn ret_written_scope(
        &self,
        d: DeclId,
        trailing: bool,
        loc: Loc,
    ) -> (WrittenScope, bool) {
        let ast = &self.sema.ast;
        let source = self.sema.signature_source(d);
        let conversion = ast.decls.get(d).name().kind() == DeclNameKind::Conversion;
        if !trailing && !conversion {
            let side =
                self.sema.leading_type_source(d).map_or(WrittenSide::Before, WrittenSide::Leading);
            return (WrittenScope { anchor: loc, side, bound: loc, limit: Loc::INVALID }, true);
        }
        // After the `->` when it was recorded: the last parameter's own
        // type may name the same entity after its name.
        let source_loc = if source == d { loc } else { ast.decls.get(source).loc() };
        let last =
            ast.decls.function(source).and_then(|f| ast.lists.iter::<DeclId>(f.params).last());
        let bound = match self.sema.templ.trailing_arrow.get(&source) {
            Some(&arrow) if trailing => arrow,
            _ if conversion => source_loc,
            _ => last.map_or(source_loc, |p| {
                let pl = ast.decls.get(p).loc();
                if crate::templ::written::token_cmp(self.sema.diags.sm(), pl, source_loc).is_gt() {
                    pl
                } else {
                    source_loc
                }
            }),
        };
        (
            WrittenScope {
                anchor: loc,
                side: WrittenSide::Expansion { include_end: true, or_nearest: true },
                bound,
                limit: Loc::INVALID,
            },
            false,
        )
    }

    /// The occurrence rule (§5.8) of pattern function `d`'s return type
    /// (`part` `None`) or of its parameter `part`'s type, for a
    /// substitution of it at `anchor` (a call substituting explicit
    /// template arguments, a deduction's whole function type).
    pub(crate) fn signature_scope(
        &self,
        d: DeclId,
        part: Option<usize>,
        anchor: Loc,
    ) -> WrittenScope {
        let ast = &self.sema.ast;
        let sc = match part {
            None => {
                let trailing = ast
                    .decls
                    .get(d)
                    .ty()
                    .and_then(|t| ast.types.proto_of(t.ty()))
                    .is_some_and(|p| p.info().trailing_return());
                self.ret_written_scope(d, trailing, ast.decls.get(d).loc()).0
            }
            Some(j) => {
                let params = self.params_of(d);
                match params.get(j) {
                    Some(&p) => {
                        self.param_written_source_and_scope(
                            &params,
                            self.signature_source_params(d).as_deref(),
                            j,
                            p,
                        )
                        .1
                    }
                    None => WrittenScope { anchor: Loc::INVALID, ..WrittenScope::after(anchor) },
                }
            }
        };
        WrittenScope { anchor, ..sc }
    }

    /// Return type `ret` of pattern function `d` substituted, with `d`'s
    /// name and innermost written `*`/`[` ([`crate::Sema::inner_chunk_locs`])
    /// available to declarator diagnostics, as clang names them.
    fn ret_ty(&mut self, d: DeclId, ret: QualType, loc: Loc) -> SubstResult<QualType> {
        let name = self.sema.ast.decls.get(d).name().as_ident().map(|n| (n, loc));
        let chunk = self.sema.inner_chunk_locs.get(&d).copied();
        let outer_name = std::mem::replace(&mut self.declarator_name, name);
        let outer_chunk = std::mem::replace(&mut self.chunk_loc, chunk);
        let r = self.ty(ret, loc);
        (self.declarator_name, self.chunk_loc) = (outer_name, outer_chunk);
        r
    }

    /// The substituted parameters, return type and exception
    /// specification of pattern function `d` of type `p`. On failure the
    /// pattern's parameters are forgotten.
    /// clang `BuildFunctionType` → `checkExtParameterInfos`: the Swift
    /// parameter ABIs of a substituted declaration's expanded parameters
    /// `params`, in order, with its convention, every one at `at`
    /// (WP-1839; a nested function type's are checked in
    /// `Substituter::ty`).
    fn check_sig_param_abis(
        &mut self,
        info: kiln_ast::types::FuncInfo,
        params: &[ParamInfo],
        at: Loc,
    ) -> SubstResult<()> {
        if info.param_abis() == 0 {
            return Ok(());
        }
        let abis = self.sema.declarator_param_abis(params);
        let locs = vec![at; abis.len()];
        if abis.is_empty() || self.sema.check_ext_param_infos(info.cc(), &abis, &locs) {
            Ok(())
        } else {
            Err(SubstFail)
        }
    }

    fn function_sig(
        &mut self,
        d: DeclId,
        p: &kiln_ast::types::FuncProto,
        friend: Option<Loc>,
        loc: Loc,
    ) -> SubstResult<(Vec<ParamInfo>, QualType, kiln_ast::types::ExcSpec)> {
        let info = p.info();
        let fn_ty = self.sema.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
        // A leading return type first, as written (clang
        // `TransformFunctionProtoType`: the first error is the first
        // written); otherwise the parameters first: a trailing return type
        // and the exception specification may name them
        // ([basic.scope.param]), and `this` ([expr.prim.this]/2).
        let (ret_scope, leading) = self.ret_written_scope(d, info.trailing_return(), loc);
        let early_ret =
            leading.then(|| self.with_written_scope(ret_scope, |s| s.ret_ty(d, p.ret(), loc)));
        let params = match early_ret {
            Some(Err(e)) => Err(e),
            _ => self.param_infos(d),
        };
        let method = friend.is_none() && self.sema.kind_of(d) == DeclKind::CXXMethod;
        // A local class member's waits for the outermost local class
        // (`LocalLate::ExcSpec`, WP-905).
        let lazy_exc = self.sema.lazy_exc_spec(d, p)
            || (friend.is_none()
                && self.defers_to_local_late(d)
                && self.sema.noexcept_needs_subst(self.sema.ast.types.exc_spec(p)));
        let this = self.sema.act_on_start_this_scope(method, info.this_quals());
        // A static member function's substituted declaration may not use
        // `this` either ([expr.prim.this]/3): reported per instantiation,
        // as clang's `checkThisInStaticMemberFunctionType` (WP-1572). The
        // watch is this declaration's own: a non-static member's signature
        // substituted while an enclosing static one's is (a class
        // template instantiated from its trailing return type) is not
        // watched (WP-1723).
        let watch = if this && self.sema.is_static_method(d) {
            self.sema.act_on_start_this_watch()
        } else {
            std::mem::take(&mut self.sema.this_watch)
        };
        let sig = params.and_then(|params| {
            let ret = match early_ret {
                Some(r) => r?,
                None => self.with_written_scope(ret_scope, |s| s.ret_ty(d, p.ret(), loc))?,
            };
            // [dcl.fct]/11, at the return type as written (clang's
            // `BuildFunctionType` after the parameters).
            let ret_loc = self.sema.type_spec_locs.get(&d).copied().unwrap_or(loc);
            self.check_return_type(ret, ret_loc)?;
            self.check_volatile_return(p.ret(), ret, ret_loc);
            let ptys: Vec<QualType> = params.iter().map(|p| p.ty).collect();
            self.check_volatile_params(fn_ty, &ptys, ret_loc);
            self.check_param_types(&ptys, ret_loc)?;
            self.check_sig_param_abis(info, &params, ret_loc)?;
            // A dependent `noexcept(expr)` waits until needed (WP-112).
            let exc = if lazy_exc {
                kiln_ast::types::ExcSpec::Deferred(d)
            } else {
                self.exc_spec(p, d, loc)?
            };
            Ok((params, ret, exc))
        });
        if let Some((at, implicit)) = self.sema.act_on_end_this_watch(watch)
            && sig.is_ok()
        {
            self.sema.report_this_in_static_declarator(at, implicit);
        }
        self.sema.act_on_end_this_scope(this);
        if sig.is_err() {
            self.forget_pattern_params(d);
        }
        sig
    }

    /// A function of the pattern (member or friend): declared with the
    /// substituted signature; its definition is instantiated when used
    /// (§4.4). Default arguments are substituted now (a gap: clang
    /// instantiates them when a call uses them).
    #[allow(
        clippy::too_many_lines,
        reason = "the 112 lazy exception specs and the 109 constrained/friend members meet here"
    )]
    pub(crate) fn function_decl(
        &mut self,
        d: DeclId,
        ctx: DeclaratorContext,
        friend: Option<Loc>,
    ) -> SubstResult<DeclId> {
        let loc = self.sema.ast.decls.get(d).loc();
        let t = self.decl_ty(d);
        // `F m;` with `typedef R F(P...)` (no function declarator,
        // [dcl.fct]/13): the function type is substituted with its sugar
        // (clang `TransformTypedefType`) and declared again the same way,
        // so the declaration builds the parameters from it.
        let (p, sig) = match self.sema.ast.types.view(t.ty()) {
            TypeView::Function(p) => (p, Some(self.function_sig(d, &p, friend, loc)?)),
            _ => (self.fn_proto(t), None),
        };
        let info = p.info();
        let via_typedef = sig.is_none();
        let (params, ret, exc) = match sig {
            Some(sig) => sig,
            None => (Vec::new(), self.ty(t, loc)?, kiln_ast::types::ExcSpec::None),
        };
        let lazy_exc = matches!(exc, kiln_ast::types::ExcSpec::Deferred(x) if x == d);
        let copied_exc = exc;
        let mut ds = self.pattern_declspec(d, ret);
        // `explicit(expr)`: substituted, so the declaration resolves it
        // when it no longer depends on these levels ([dcl.fct.spec]/3,
        // [temp.inst]/3; clang `InstantiateExplicitSpecifier`). Also
        // substituted when `explicit(expr)` evaluated to `false` at
        // definition time with an instantiation-dependent operand (CWG 1558).
        if let Some(&e) = self.sema.ast.decls.cold.explicit_expr.get(d)
            && (ds.explicit.is_some() || self.needs_rebuild(e))
        {
            ds.explicit = ds.explicit.or(Some(loc));
            // Resolved here once it no longer depends on anything: an
            // invalid one drops the member ([temp.inst]/3, clang
            // `InstantiateExplicitSpecifier`), the declaration then sees
            // the converted constant.
            match self.constant_operand(e).map(|e| (e, self.sema.resolve_explicit(e))) {
                Ok((e, Ok(None))) => ds.explicit_expr = Some(e),
                Ok((_, Ok(Some((c, _))))) => ds.explicit_expr = Some(c),
                Ok((_, Err(()))) | Err(_) => {
                    self.forget_pattern_params(d);
                    return Err(SubstFail);
                }
            }
        }
        ds.friend = friend;
        // A friend redeclaring a static member function takes its storage
        // from the member; none is written ([class.friend]/6). Keep its
        // written decl-specifier token locations when available so a friend
        // that stays dependent preserves them (WP-3732).
        if friend.is_some() {
            ds.storage = None;
            if let Some(locs) = self.sema.friend_form_spec_locs(d) {
                if ds.constexpr.is_some() && locs.constexpr_loc.is_valid() {
                    ds.constexpr = Some(locs.constexpr_loc);
                }
                if ds.consteval.is_some() && locs.consteval_loc.is_valid() {
                    ds.consteval = Some(locs.consteval_loc);
                }
                if ds.inline.is_some() && locs.inline_loc.is_valid() {
                    ds.inline = Some(locs.inline_loc);
                }
            }
        }
        let mut dr = self.pattern_declarator(d, ctx)?;
        if friend.is_some() {
            let form = self.sema.qualified_friend_form(d);
            let dependent_nns = form.filter(|&(n, _, deferred)| {
                deferred && self.sema.ast.types.nns_flags(n).intersects(TypeFlags::DEPENDENT)
            });
            dr.qualifier = if let Some((orig_n, qloc, _)) = dependent_nns {
                // A method friend matched at instantiation (WP-1110): the
                // class its substituted specifier names (its row's
                // qualifier, spec/ast.md §23).
                let n = self.nns(orig_n, qloc)?;
                if self.nns_still_dependent(n) {
                    // Still dependent (a local class of a generic lambda
                    // in the template being instantiated): deferred again,
                    // to the instantiation that makes it a class
                    // ([temp.dep.type]/6, [temp.friend]/1).
                    dr.qualifier_nns = Some(n);
                    Some(self.sema.decltype_scope_marker())
                } else {
                    let nns_loc =
                        self.written(crate::templ::written::WrittenKey::Nns(orig_n), qloc);
                    let nns_head = self.nns_component_head(orig_n, nns_loc);
                    let nns_place = self
                        .sema
                        .pattern_qualifier_performer(
                            kiln_ast::written_refs::PatternNode::DeclType(self.sema.ast.first(d)),
                            nns_head,
                            loc,
                        )
                        .or_else(|| Some(self.sema.decl_type_performer(d)));
                    Some(self.nns_context_with_place(n, qloc, nns_place)?)
                }
            } else {
                // The namespace or class its qualifier names.
                match form.and_then(|(n, _, _)| self.sema.nns_last_context(n)) {
                    Some(q) => Some(q),
                    None => self.friend_member_class(d, loc),
                }
            };
            let first = self.sema.ast.first(d);
            dr.dependent_friend_class =
                self.friend_class_dependent(form.map(|(n, _, _)| n), Some(first));
        }
        if matches!(
            self.sema.ast.decls.get(d).name().kind(),
            DeclNameKind::Constructor | DeclNameKind::Destructor | DeclNameKind::Conversion
        ) {
            ds.base = TypeSpecKind::None;
            ds.named = None;
        }
        // A trailing return type is declared again as written, `auto`
        // then `-> R` ([dcl.fct]/2), so the instantiation's type keeps the
        // trailing form (`auto (int) -> int`, clang's
        // `TransformFunctionProtoType`; WP-318).
        let trailing = (info.trailing_return() && ds.base != TypeSpecKind::None && !via_typedef)
            .then(|| {
                let arrow = self.sema.templ.trailing_arrow.get(&d).copied().unwrap_or(loc);
                (ret, arrow)
            });
        if trailing.is_some() {
            ds.named = Some(self.sema.plain_auto_type());
        }
        if !via_typedef {
            dr.chunks.push(Chunk::Function {
                params,
                variadic: info.variadic(),
                loc,
                rparen: loc,
                exc,
                quals: info.this_quals(),
                ref_qual: info.ref_qual(),
                trailing,
                ambiguous: false,
                no_proto: false,
            });
        }
        let fs = self.sema.ast.decls.function(d).map(|x| x.spec);
        if let Some(s) = fs {
            // Where the pattern's specifiers were written, when its
            // override control was deferred (`virt_spec_locs`).
            let (ol, fl) = self.sema.virt_spec_locs.get(&d).copied().unwrap_or_default();
            if s.is_override() {
                dr.virt_override = Some(ol.unwrap_or(loc));
            }
            if s.is_final() {
                dr.virt_final = Some(fl.unwrap_or(loc));
            }
            // The pure-specifier: declared again so the instantiation is
            // created pure (`is_pure` is not a late bit; [class.abstract]/2).
            // A friend declaration has no pure-specifier of its own: its
            // bit is the one of the member it redeclares.
            if s.is_pure() && friend.is_none() {
                dr.pure = Some(loc);
            }
        }
        // The pattern's trailing requires-clause, unsubstituted: checked
        // with this instantiation's levels ([temp.inst]/17, clang
        // `InstantiateFunctionDeclaration` keeps it).
        let requires = self.sema.ast.templates.trailing_requires.get(d).copied();
        dr.trailing_requires = requires;
        let class_scope_spec = friend.is_none() && ctx == DeclaratorContext::Member;
        if class_scope_spec {
            dr.spec_id = self.member_explicit_fn_spec_id(d, loc)?;
        }
        let class_scope_spec = class_scope_spec && dr.spec_id.is_some();
        let base = match ds.named {
            _ if ds.base == TypeSpecKind::None => QualType::VOID,
            Some(auto) if trailing.is_some() => auto,
            _ => ret,
        };
        // Its `enable_if` conditions, for the redeclaration check: the
        // instantiation's own are copied after it is declared.
        let ei = self.sema.enable_if_list_of(d);
        self.sema.inst_enable_if = (ei != kiln_ast::ids::ListId::EMPTY).then_some(ei);
        let r = match friend {
            Some(fl) => self.sema.act_on_friend(&ds, base, Some(&dr), fl),
            None => self.sema.act_on_declarator(&ds, base, &dr),
        };
        self.sema.inst_enable_if = None;
        self.forget_pattern_params(d);
        let Some(r) = r else { return Err(SubstFail) };
        // The befriended function (act_on_friend returns the FriendDecl).
        let f = if self.sema.kind_of(r) == DeclKind::Friend {
            match self.sema.ast.decls.friend_target(r) {
                FriendTarget::Decl(f) => f,
                FriendTarget::Type { .. } => return Ok(r),
            }
        } else {
            r
        };
        // A befriended function template (`template<class U> friend R
        // g(U) { ... }`, via `friend_function_template`): the rest applies
        // to its pattern, the function.
        let f = if self.sema.kind_of(f) == DeclKind::FunctionTemplate {
            match self.sema.pattern_of(f) {
                Some(p) => p,
                None => return Ok(r),
            }
        } else {
            f
        };
        if self.sema.ast.decls.function(f).is_none() {
            // Recovery declared something else (an invalid redeclaration).
            return Ok(r);
        }
        // A friend whose substituted type deduced a specialization of a
        // function template ([temp.friend]/1.3) declares nothing: the
        // specialization keeps its own attributes, type and definition.
        // Its exception specification is instantiated now and must agree
        // ([except.spec]/4), as `instantiate_friend_spec` does for a
        // template-id; not for a member of a class that depends on a
        // template parameter (`declare_deduced_spec_friend`).
        if friend.is_some() && self.sema.is_function_spec(f) {
            if lazy_exc
                && !dr.dependent_friend_class
                && let Some(ty) = self.sema.declared_fn_type(f)
            {
                let exc = self.exc_spec(&p, d, loc)?;
                let ty = self.sema.with_exc_spec(ty, exc);
                let _ = self.sema.check_spec_exc_spec(f, ty, loc, None);
            }
            if self.sema.kind_of(f) == DeclKind::Function
                && let Some(ty) = self.sema.declared_fn_type(f)
            {
                let written = |i: kiln_ast::types::FuncInfo| {
                    let cc = Some(info.cc()).filter(|&c| c != kiln_ast::types::CallConv::Default);
                    i.with_cc(cc.unwrap_or(i.cc()))
                        .with_no_caller_saved_regs(info.no_caller_saved_regs())
                        .with_sme(info.sme())
                };
                if let Some(ty) = self.sema.with_fn_info(ty, &written, false) {
                    self.sema.check_spec_friend_cc(f, ty, loc);
                }
            }
            return Ok(r);
        }
        // A class-scope explicit specialization is defined by the pattern
        // class's (CWG 727; clang's member specialization info of a
        // function template specialization): its definition is
        // instantiated from `d`, not from the member template's pattern.
        if class_scope_spec
            && let Some((i, info)) = self.sema.ast.spec_info(f).map(|(i, s)| (i, *s))
            && info.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
        {
            self.sema.ast.templates.update_spec(i, |s| s.from = d);
        }
        // The pattern's attributes (`const`, `pure`, `[[noreturn]]`,
        // `[[nodiscard]]`, ...), as clang `InitFunctionInstantiation` →
        // `InstantiateAttrs` (WP-182). A befriended function gets them
        // too (`[[nodiscard]] friend It operator+(It, int)`, a hidden
        // friend found by ADL, [dcl.attr.nodiscard]/2; WP-491); one
        // redeclaring a function keeps that function's own as well, on
        // its earlier declarations.
        if ctx == DeclaratorContext::Member && friend.is_none() {
            self.member_function_attrs(f, d);
        } else {
            self.class_attrs(f, d);
        }
        if friend.is_none() && self.sema.is_static_method(f) {
            self.static_member_index_attrs(f, d);
        }
        // A `weak` attribute written on an out-of-line redeclaration or
        // definition of the pattern already seen when the class
        // specialization is instantiated makes the instantiated member
        // declaration weak too (`extern_weak` under `extern template`,
        // WP-3952), as clang's `mergeDeclAttributes` + `InstantiateAttrs`.
        if !self.sema.ast.is_weak_decl(f) {
            let ast = &self.sema.ast;
            let weak = ast.redecls_of(d).filter(|&r| r != d).find_map(|r| {
                ast.lists
                    .iter::<AttrId>(ast.attrs.of_decl(r))
                    .map(|a| *ast.attrs.get(a))
                    .find(|n| n.kind == AttrKind::WEAK)
            });
            if let Some(n) = weak {
                let a = self.sema.ast.attrs.push(n);
                self.sema.builder().append_attrs(f, &[a]);
            }
        }
        // Similarly, `optnone` (explicit or from `#pragma clang optimize off`)
        // on an out-of-line redeclaration or definition of the pattern already
        // seen when the class specialization is instantiated carries onto `f`
        // (WP-4111), unless `f` already has `optnone`, `always_inline`, or
        // `minsize`.
        let has_opt_attr =
            self.sema.ast.lists.iter::<AttrId>(self.sema.ast.attrs.of_decl(f)).any(|a| {
                matches!(
                    self.sema.ast.attrs.get(a).kind,
                    AttrKind::OPTNONE | AttrKind::ALWAYS_INLINE | AttrKind::MINSIZE
                )
            });
        if !has_opt_attr {
            let ast = &self.sema.ast;
            let optnone = ast.redecls_of(d).filter(|&r| r != d).find_map(|r| {
                ast.lists
                    .iter::<AttrId>(ast.attrs.of_decl(r))
                    .map(|a| *ast.attrs.get(a))
                    .find(|n| n.kind == AttrKind::OPTNONE)
            });
            if let Some(n) = optnone {
                let a = self.sema.ast.attrs.push(n);
                self.sema.builder().append_attrs(f, &[a]);
            }
        }
        // The pattern's GNU `noreturn` function type (spec/types.md §5.4;
        // clang's `TransformFunctionProtoType` keeps the `ExtInfo`): the
        // rebuilt declarator carries no attributes, so the bit is set on
        // the instantiation's type here (WP-749).
        // So are its calling convention and `no_caller_saved_registers`
        // (WP-808), and its SME attributes (WP-1426).
        let keep = move |i: kiln_ast::types::FuncInfo| {
            i.with_noreturn(i.noreturn() || info.noreturn())
                .with_cc(info.cc())
                .with_no_caller_saved_regs(info.no_caller_saved_regs())
                .with_sme(info.sme())
        };
        if let Some(ft) = self.sema.ast.decls.get(f).ty()
            && let Some(nt) = self.sema.with_fn_info(ft, &keep, false)
        {
            self.sema.ast.decls.set_ty(f, nt);
        }
        // [expr.prim.this]/3: `this` in a static member function's
        // *noexcept-specifier* is diagnosed again in each instantiation
        // of the class, at the pattern's `this` (clang
        // `checkThisInStaticMemberFunctionExceptionSpec` from
        // `InitMethodInstantiation`).
        if friend.is_none()
            && self.sema.is_static_method(d)
            && let kiln_ast::types::ExcSpec::NoexceptExpr { expr, .. } =
                self.sema.ast.types.exc_spec(&p)
        {
            self.sema.check_this_in_static_exception_spec(expr);
        }
        // A local class member's is substituted with the outermost local
        // class's complete-class contexts; meanwhile it is unparsed, as
        // the parser leaves one (spec/sema-templates.md §4.4, WP-905).
        let local_exc = lazy_exc && friend.is_none() && self.defers_to_local_late(f);
        if local_exc {
            if let Some(ty) = self.sema.ast.decls.get(f).ty() {
                let t = self.sema.with_exc_spec(ty, kiln_ast::types::ExcSpec::Deferred(f));
                self.sema.ast.decls.set_ty(f, t);
                self.sema.unparsed_exc.insert(f);
            }
        } else if lazy_exc {
            let first = self.sema.ast.first(f);
            if first == f {
                self.sema.uninstantiated_exc.insert(first, d);
            } else {
                // A friend redeclaring a function: its specification is
                // instantiated now and must match the earlier
                // declaration's ([except.spec]/5; clang
                // `CheckEquivalentExceptionSpec` resolves an
                // `EST_Uninstantiated` one first). The pair was queued
                // by `act_on_friend` while the spec was `Deferred`; it
                // is re-aimed at the first declaration, which clang's
                // note names, so an earlier mismatched friend (itself
                // diagnosed) is not the reference.
                self.sema.delayed_exc_equiv.retain(|&(n, _)| n != f);
                self.sema.delayed_exc_equiv.push((f, first));
                self.sema.uninstantiated_exc.insert(f, d);
                self.sema.instantiate_exception_spec(f, loc);
                self.sema.check_delayed_exc_equiv(f);
            }
        } else {
            self.sema.note_copied_exc_spec(f, d, copied_exc);
        }
        if requires.is_some() {
            let args = self.args.clone();
            self.record_member_constraints(f, d, args, loc)?;
        }
        let mut defaults = FriendDefaults::Accepted;
        if friend.is_some() {
            // [dcl.contract.func]/7 on the redeclaration it now is: a
            // parameter of dependent type was not checked on the pattern.
            self.sema.check_friend_post_params(f);
            defaults = self.check_friend_defaults(d, f);
            if defaults != FriendDefaults::Redefined || !self.friend_defined_before(d, f) {
                self.friend_definition(f, d);
            }
        }
        // Defined in its class: inline before its body is instantiated.
        if fs.is_some_and(kiln_ast::decl::FnSpec::implicit_inline) {
            self.sema
                .ast
                .decls
                .mark_function(f, kiln_ast::decl::FnSpec::new().with_implicit_inline(true));
        }
        if defaults == FriendDefaults::Accepted {
            self.defer_default_args(d, f);
        }
        if local_exc {
            self.push_local_late(super::local::LocalLate::ExcSpec { pat: d, f });
        }
        // `= delete` / `= default` on the pattern's declaration: declared
        // again on the instantiation, where its checks run with the class
        // (clang `InstantiateFunctionDeclaration` → `SetDeclDeleted` /
        // `SetDeclDefaulted`; spec/sema-class.md §4.4).
        if let Some(s) = fs {
            if s.is_deleted() {
                let msg = self.sema.ast.decls.cold.delete_message.get(d).copied();
                self.sema.act_on_deleted(f, loc, msg);
            } else if s.defaulted() == kiln_ast::decl::Defaulted::Explicit
                && (friend.is_none() || self.sema.cmp_kind(f).is_some())
            {
                // A comparison's synthesized body is located at the
                // pattern's `default` keyword.
                let first = self.sema.ast.first(d);
                let at = self.sema.special.cmp.default_loc.get(&first).map_or(loc, |&(_, l)| l);
                self.map_cmp_lookups(f, d, loc);
                self.sema.act_on_instantiated_defaulted(f, d, at);
            }
        }
        Ok(r)
    }

    /// The operator lookups captured at pattern comparison `d`'s
    /// `= default` are instantiation `f`'s too ([class.compare.default]/1;
    /// `Sema::cmp_lookups_of`). Where they name an operator declared in a
    /// block of the pattern, `f` gets its own list, naming this
    /// instantiation's declaration (clang `SubstDefaultedFunction`).
    fn map_cmp_lookups(&mut self, f: DeclId, d: DeclId, loc: Loc) {
        let (pfirst, first) = (self.sema.ast.first(d), self.sema.ast.first(f));
        let Some(mut found) = self.sema.cmp_lookups_of(pfirst).map(<[_]>::to_vec) else { return };
        let mut mapped = false;
        for (t, x) in &mut found {
            // Only the function, as clang: a using-declarator's shadow in
            // a block is not a declaration of the instantiation.
            let Some(own) = self.find_instantiated_decl(*t, loc).ok().filter(|n| n != t) else {
                continue;
            };
            if *x == *t {
                *x = own;
            }
            *t = own;
            mapped = true;
        }
        if mapped {
            let _ = self.sema.special.cmp.lookups.insert(first, found);
        }
    }

    /// A friend defined in the class: its definition is instantiated
    /// from the pattern `d` when used ([temp.inst]/4, clang's
    /// `isThisDeclarationInstantiatedFromAFriendDefinition`).
    fn friend_definition(&mut self, f: DeclId, d: DeclId) {
        if self.sema.ast.decls.function(d).is_none_or(|x| x.body.is_none()) {
            return;
        }
        if let Some(prev) = self.friend_prior_definition(f) {
            // [temp.inst]/4, [basic.def.odr]/1: the function was
            // already defined, or will be by another friend
            // definition already instantiated (clang
            // `TemplateDeclInstantiator::VisitFunctionDecl`).
            let msg = self
                .sema
                .diag(kiln_diag::DiagId::sema_redefinition, self.sema.ast.decls.get(f).loc())
                .arg(self.sema.decl_name(f));
            let msg = self.sema.note_prev(msg, prev, true);
            self.sema.emit(msg);
        } else if self.sema.ast.instantiated_from(f).is_none() {
            self.member_link(f, d);
            // [temp.inst]/4: a function already odr-used (through an
            // earlier declaration) gets its definition now.
            let first = self.sema.ast.first(f);
            if self.sema.ast.decls.get(first).has(DeclFlags::USED) {
                let loc = self.sema.ast.decls.get(f).loc();
                self.sema.note_used_for_instantiation(f, loc);
            }
        }
    }

    /// The prototype of function type `t`, a function declaration's,
    /// through its sugar (a typedef, alias or `decltype` naming the
    /// function type, [dcl.fct]/13).
    fn fn_proto(&self, t: QualType) -> kiln_ast::types::FuncProto {
        match self.sema.sugared_proto(t) {
            Some(p) => p,
            None => unreachable!(
                "a function declaration's canonical type is a prototype: every C++ function \
                 type has one and the builder declares functions only with function types"
            ),
        }
    }

    /// The parameters substituted before a signature failure belong to
    /// specialization `spec`, which was not formed, though it lists none
    /// (spec/ast.md §4.1 rule A): none is left without an owner.
    fn own_failed_params(&mut self, spec: DeclId) {
        let spec_index = spec.index();
        let mut built: Vec<DeclId> = self
            .sema
            .unowned_params
            .iter()
            .copied()
            .filter(|&d| d.index() > spec_index && self.sema.kind_of(d) == DeclKind::ParmVar)
            .collect();
        built.sort_unstable_by_key(|d| d.index());
        for d in built {
            self.sema.unowned_params.remove(&d);
            self.sema.ast.decls.set_param_owner(d, spec);
        }
    }

    /// The written types of variable template specialization `spec`,
    /// substituted from pattern `pattern` (declared type `pty` at
    /// `ploc`): its written declared type when it has expressions, then
    /// the types written in the pattern's other declarations (spec/ast.md
    /// §18.9.1): all but `pattern` itself, or all but the first for a
    /// member (`member`), whose first one its class's instantiation
    /// substituted.
    pub(crate) fn var_written_types(
        &mut self,
        spec: DeclId,
        pattern: DeclId,
        (pty, ploc): (QualType, Loc),
        member: bool,
    ) {
        let scope = self.decl_written_scope(pattern, ploc);
        if !self.sema.contains_placeholder(pty)
            && !self.sema.is_ctad_placeholder(pty)
            && let Some(pw) = self.sema.ast.decls.written_decl_type(pattern)
            && let Ok(sw) = self.with_written_scope(scope, |sub| sub.ty(pw, ploc))
            && self.sema.ast.types.has_written_exprs(sw)
        {
            self.sema.builder().set_written_decl_type(spec, sw);
        }
        if !self.sema.ast.written_refs.has_pattern_nodes() {
            return;
        }
        let skip = [if member { self.sema.ast.first(pattern) } else { pattern }];
        for r in self.other_redecls(pattern, &skip) {
            self.written_types_of(spec, r);
        }
    }

    /// The types written in the redeclarations of `pdef`, the
    /// definition an instantiation of `key` is made from, other than the
    /// first declaration (an out-of-line member definition, a function
    /// template declared and then defined, a declaration between them):
    /// the instantiation declared `key` from the first declaration, so
    /// these occurrences are substituted here, quietly, only for their
    /// per-specialization rows (spec/ast.md §18.9.1 "Completeness").
    pub(crate) fn redecl_written_types(&mut self, key: DeclId, pdef: DeclId) {
        if !self.sema.ast.written_refs.has_pattern_nodes() {
            return;
        }
        let first = self.sema.ast.first(pdef);
        for r in self.other_redecls(pdef, &[first]) {
            self.written_types_of(key, r);
        }
    }

    /// The declarations of `d`'s entity but those of `skip`, in the
    /// same semantic scope as `d`, through linkage and export declarations
    /// or other openings of its namespace, written outside a class or as a
    /// friend of a class that is not templated. A friend declared in a class
    /// template (or a member class of one, or of a specialization) is substituted
    /// with that class's arguments, which an instantiation of `d`'s
    /// entity does not have: it is not one of them (spec/ast.md §18.9.1
    /// "Not covered yet").
    pub(crate) fn other_redecls(&self, d: DeclId, skip: &[DeclId]) -> Vec<DeclId> {
        let ast = &self.sema.ast;
        let semantic_context =
            |ctx: Option<DeclId>| ctx.map(|c| ast.primary_context(ast.redecl_context(c)));
        let ctx = semantic_context(ast.decls.get(d).ctx());
        let plain_class = |l: DeclId| {
            self.sema.kind_of(l) == DeclKind::CXXRecord
                && ast.instantiated_from(l).is_none()
                && !self.sema.in_templated_class(Some(l))
        };
        ast.redecls_of(d)
            .filter(|&r| {
                let rc = ast.decls.get(r).ctx();
                let lex = ast.decls.lexical_ctx(r);
                !skip.contains(&r)
                    && semantic_context(rc) == ctx
                    && (lex == rc
                        || lex.is_none_or(|l| {
                            !kiln_ast::assoc::is_class_kind(self.sema.kind_of(l)) || plain_class(l)
                        }))
            })
            .collect()
    }

    /// The types written in declaration `pdef` of `key`'s pattern: a
    /// function's return and parameter types (the definition's parameters
    /// already mapped, for a trailing return type that names them); a
    /// variable's type. A substitution that fails drops what it recorded
    /// and notes a miss at `pdef` instead.
    pub(crate) fn written_types_of(&mut self, key: DeclId, pdef: DeclId) {
        let Some(mark) = self.sema.written_spec_mark() else { return };
        let frame = self.sema.inst.stack.frames.last_mut().map(|f| f.sfinae.replace(true));
        self.sema.push_sfinae_state();
        // Check access in the specialization's own context (matching
        // `get_function_spec_signature`, WP-4145): a friend redeclaration's
        // trailing return type (`decltype(t.secret)`) needs the friendship
        // granted to `key`, which the enclosing namespace context lacks.
        let saved_access = self
            .sema
            .kind_of(key)
            .is_function()
            .then(|| self.sema.access_ctx.replace(self.sema.friend_template_access_ctx(key)));
        let loc = self.sema.ast.decls.get(pdef).loc();
        let t = self.decl_ty(pdef);
        let ok = if let TypeView::Function(p) = self.sema.ast.types.view(t.ty()) {
            // Map this redeclaration's own parameters onto `key`'s so a
            // trailing return type naming them resolves directly without
            // re-substituting parameter types under the return scope.
            let pp = self.params_of(pdef);
            let fp = self.params_of(key);
            let saved_locals: Vec<_> =
                pp.iter().map(|&q| (q, self.locals.get(&q).copied())).collect();
            self.map_params(&pp, &fp);
            let (ret_scope, _) = self.ret_written_scope(pdef, p.info().trailing_return(), loc);
            let r = self.sema.templ.conv_written_ret.get(&pdef).copied().unwrap_or(p.ret());
            let ret = self.with_written_scope(ret_scope, |s| s.ty(r, loc)).is_ok();
            let params_ok = ret
                && pp.into_iter().all(|q| {
                    let at = self.sema.ast.decls.get(q).loc();
                    let pd = self.sema.ast.decls.param(q).copied();
                    let t = pd.and_then(|x| x.original_ty).unwrap_or_else(|| self.decl_ty(q));
                    let scope = self.decl_written_scope(q, at);
                    let pack = pd.is_some_and(|x| x.flags & ParamData::PACK != 0);
                    self.with_written_scope(scope, |s| {
                        match crate::templ::pack::type_pattern(s.sema, t).filter(|_| pack) {
                            Some(pat) => s
                                .expand_type_pattern(pat, at, None, false, |s| {
                                    s.element_ty(pat, at)
                                })
                                .is_ok(),
                            None => s.ty(t, at).is_ok(),
                        }
                    })
                });
            for (q, old) in saved_locals {
                match old {
                    Some(v) => {
                        let _ = self.locals.insert(q, v);
                    }
                    None => {
                        let _ = self.locals.remove(&q);
                    }
                }
            }
            params_ok
        } else {
            let scope = self.decl_written_scope(pdef, loc);
            self.with_written_scope(scope, |s| s.ty(t, loc)).is_ok()
        };
        if let Some(old) = saved_access {
            self.sema.access_ctx = old;
        }
        let st = self.sema.pop_sfinae_state();
        if let (Some(old), Some(f)) = (frame, self.sema.inst.stack.frames.last_mut()) {
            f.sfinae = old;
        }
        if !ok || st.errors > 0 {
            let refs = &mut self.sema.ast.written_refs;
            refs.drop_specs_since(mark.specs, |k| k == key);
            refs.drop_token_less_since(mark.token_less, |k| k == key);
            self.sema.note_written_spec_miss(loc, false);
        }
    }

    /// Before C++17 a redeclaration may differ in return-type exception
    /// specifications (`void(*)() noexcept(T::v)` vs `void(*)()`): take the
    /// return type from the latest visible declaration when either declaration
    /// carries pre-C++17 exception-specification sugar (WP-4238).
    fn ret_type_source(
        &self,
        pat: DeclId,
        p: &kiln_ast::types::FuncProto,
        loc: Loc,
    ) -> (DeclId, QualType, bool, Loc) {
        if !self.sema.ast.types.options().noexcept_in_type
            && let Some((from_pat, latest)) = self.param_attrs_from
            && from_pat == pat
            && latest != pat
        {
            let lt = self.decl_ty(latest);
            let lp = self.fn_proto(lt);
            let types = &self.sema.ast.types;
            if types.without_exc_sugar(p.ret()) != p.ret()
                || types.without_exc_sugar(lp.ret()) != lp.ret()
            {
                return (
                    latest,
                    lp.ret(),
                    lp.info().trailing_return(),
                    self.sema.ast.decls.get(latest).loc(),
                );
            }
        }
        (pat, p.ret(), p.info().trailing_return(), loc)
    }

    /// The signature of function template specialization `spec` of
    /// pattern `pat` (§6.1 step 4, clang's `SubstFunctionType` under
    /// `FinishTemplateArgumentDeduction`): parameters, return type and
    /// exception specification substituted, parameter types adjusted
    /// ([dcl.fct]/5), default arguments substituted.
    #[expect(clippy::too_many_lines, reason = "one signature, substituted in clang order")]
    pub(crate) fn function_spec_signature(&mut self, pat: DeclId, spec: DeclId) -> SubstResult<()> {
        let loc = self.sema.ast.decls.get(pat).loc();
        let t = self.decl_ty(pat);
        // `template<class T> F f;` with `typedef R F(P...)` or through
        // `decltype` ([dcl.fct]/13): the prototype under the sugar, whose
        // parameters are the pattern's unnamed ones
        // (`Sema::typedef_fn_params`, clang `BuildParmVarDeclForTypedef`).
        let p = self.fn_proto(t);
        let info = p.info();
        // [temp.deduct.general]/7: substitution proceeds in lexical order
        // and stops at the first failure, so a leading return type is
        // substituted before the parameters and a trailing one after
        // (clang `TransformFunctionProtoType`).
        // Each return type's dependent names are its own occurrences
        // (§5.8), as when the declaration is instantiated.
        let (ret_pat, ret_raw, ret_trailing, ret_loc_src) = self.ret_type_source(pat, &p, loc);
        let (ret_scope, _) = self.ret_written_scope(ret_pat, ret_trailing, ret_loc_src);
        let leading_ret = (!ret_trailing).then(|| {
            self.with_written_scope(ret_scope, |s| s.ret_ty(ret_pat, ret_raw, ret_loc_src))
        });
        self.at_param = None;
        let (params, leading_ret) = match leading_ret {
            Some(Err(e)) => {
                self.sema.note_failed_part(RegionPart::ReturnType, 0);
                (Err(e), None)
            }
            ret => {
                let params = self.param_infos(pat);
                if params.is_err()
                    && let Some(i) = self.at_param
                {
                    self.sema.note_failed_part(RegionPart::ParamType, i);
                }
                (params, ret.and_then(Result::ok))
            }
        };
        // [expr.prim.this]/3: no `this` in a static member function's
        // declaration, so an implicit member access in its substituted
        // signature has no object: a deduction failure (GCC 16.1; clang
        // 22 substitutes with `this` and reports the use after
        // deduction; WP-1572).
        let method =
            self.sema.kind_of(pat) == DeclKind::CXXMethod && !self.sema.is_static_method(pat);
        let this = self.sema.act_on_start_this_scope(method, info.this_quals());
        // Deduction for a call in a static member function's declarator
        // substitutes another function's signature: its `this` is not the
        // watched declarator's (WP-1723).
        let watch = std::mem::take(&mut self.sema.this_watch);
        let sig = params.and_then(|params| {
            let ret = match leading_ret {
                Some(r) => r,
                None => self
                    .with_written_scope(ret_scope, |s| s.ret_ty(ret_pat, ret_raw, ret_loc_src))
                    .inspect_err(|_| {
                        self.sema.note_failed_part(RegionPart::ReturnType, 0);
                    })?,
            };
            self.check_return_type(ret, loc)?;
            let ret_loc = self.sema.type_spec_locs.get(&pat).copied().unwrap_or(loc);
            self.check_volatile_return(ret_raw, ret, ret_loc);
            let ptys: Vec<QualType> = params.iter().map(|p| p.ty).collect();
            self.check_volatile_params(t, &ptys, ret_loc);
            self.check_param_types(&ptys, loc)?;
            self.check_sig_param_abis(info, &params, loc)?;
            // DR1330 ([temp.inst]/14): a dependent `noexcept(expr)` is
            // not part of deduction; it is substituted when needed (clang
            // `InitFunctionInstantiation` -> `EST_Uninstantiated`), from
            // the specialization's own context. A local-scope pattern's is
            // substituted now, as clang.
            let exc = if (self.sema.noexcept_needs_subst(self.sema.ast.types.exc_spec(&p))
                || self.sema.deferred_dynamic_exc_spec(&p))
                && !self.sema.decl_in_local_scope(pat)
            {
                self.sema.uninstantiated_exc.insert(spec, pat);
                kiln_ast::types::ExcSpec::Deferred(spec)
            } else {
                self.exc_spec(&p, pat, loc)?
            };
            Ok((params, ret, exc))
        });
        self.sema.act_on_end_this_scope(this);
        self.sema.this_watch = watch;
        // A pattern whose specification waits (a member template's
        // redeclared pattern, or one awaiting its complete-class context):
        // so does the specialization's ([`Sema::defer_spec_exception_spec`]).
        let sig = sig.map(|(params, ret, exc)| match exc {
            kiln_ast::types::ExcSpec::Deferred(_)
                if self.sema.defer_spec_exception_spec(pat, spec) =>
            {
                (params, ret, kiln_ast::types::ExcSpec::Deferred(spec))
            }
            _ => (params, ret, exc),
        });
        let (params, ret, exc) = match sig {
            Ok(x) => x,
            Err(e) => {
                self.forget_pattern_params(pat);
                self.own_failed_params(spec);
                return Err(e);
            }
        };
        self.sema.note_copied_exc_spec(spec, pat, exc);
        let mut ptys = Vec::with_capacity(params.len());
        let mut ids = Vec::with_capacity(params.len());
        for pi in &params {
            let types = &mut self.sema.ast.types;
            let mut ty = pi.ty;
            if types.is_array(ty) {
                let e = types.element(ty).unwrap_or(QualType::ERROR);
                ty = types.pointer_to(e);
            } else if types.is_function(ty) {
                ty = types.pointer_to(ty);
            }
            ptys.push(ty);
            if let Some(d) = pi.decl {
                self.sema.unowned_params.remove(&d);
                self.sema.ast.decls.set_param_owner(d, spec);
                self.sema.ast.decls.set_ty(d, ty);
                ids.push(d);
            }
        }
        let info = self.sema.info_with_param_abis(info, &params);
        let fty = self.sema.fn_type(ret, &ptys, info, exc);
        self.sema.ast.decls.set_ty(spec, fty);
        if self.sema.kind_of(spec) == DeclKind::CXXConversion {
            // Its printed name (`operator int<int>`); the declaration
            // keeps the pattern's name for the mangling.
            let target = self.sema.ast.types.canonical(ret);
            let _ = self.sema.ast.decls.cold.conversion_spec_target.insert(spec, target);
        }
        let _ = self.sema.builder().set_params(spec, &ids);
        self.forget_pattern_params(pat);
        self.defer_default_args(pat, spec);
        // The pattern's attributes (clang `InitFunctionInstantiation` →
        // `InstantiateAttrs`; WP-182), merged with its other
        // declarations' unused-result attributes (WP-491).
        self.function_spec_attrs(spec, pat);
        Ok(())
    }

    /// The explicit-specifier of function template specialization
    /// `spec`: the pattern's `explicit(expr)` substituted, as part of
    /// deduction ([temp.deduct.general]/7, so a failure is a deduction
    /// failure), and resolved ([dcl.fct.spec]/3): `explicit(false)` makes
    /// the specialization a converting constructor (conversion function).
    pub(crate) fn function_spec_explicit(&mut self, pat: DeclId, spec: DeclId) -> SubstResult<()> {
        let Some(&e) = self.sema.ast.decls.cold.explicit_expr.get(pat) else { return Ok(()) };
        if !self.needs_rebuild(e) {
            return Ok(());
        }
        let e = self.constant_operand(e)?;
        match self.sema.resolve_explicit(e) {
            Ok(Some((_, v))) => {
                let s = self.sema.fn_spec(spec).with_explicit(v);
                self.sema.ast.decls.respecify_function(spec, s);
            }
            Ok(None) => {
                let s = self.sema.fn_spec(spec).with_explicit(true);
                self.sema.ast.decls.respecify_function(spec, s);
                let _ = self.sema.ast.decls.cold.explicit_expr.insert(spec, e);
            }
            Err(()) => return Err(SubstFail),
        }
        Ok(())
    }

    /// Drops the mapping of pattern function `pat`'s parameters
    /// ([`Self::param_infos`]).
    pub(crate) fn forget_pattern_params(&mut self, pat: DeclId) {
        let pp: Vec<DeclId> = self
            .sema
            .ast
            .decls
            .function(pat)
            .map(|x| self.sema.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        for a in pp {
            self.locals.remove(&a);
        }
    }

    /// The exception specification of function type `p`.
    pub(crate) fn exc_spec(
        &mut self,
        p: &kiln_ast::types::FuncProto,
        pat: DeclId,
        loc: Loc,
    ) -> SubstResult<kiln_ast::types::ExcSpec> {
        use kiln_ast::types::{ExcSpec, NoexceptValue};
        Ok(match self.sema.ast.types.exc_spec(p) {
            ExcSpec::NoexceptExpr { expr, value }
                if matches!(value, NoexceptValue::Dependent(_)) || self.needs_rebuild(expr) =>
            {
                let e = self.constant_operand(expr)?;
                self.sema.act_on_noexcept_spec(e, loc, loc)
            }
            // The type-id-list of a dynamic exception specification is
            // substituted.
            // Each substituted type is checked ([except.spec]/2); an
            // invalid one drops the specification (clang
            // `SubstExceptionSpec`). While deducing (a C++98 function
            // template specialization's, substituted with its declaration)
            // the check is a hard error in the specialization's
            // instantiation, not a deduction failure: clang's
            // `InitFunctionInstantiation` turns the deduction context into
            // one (WP-1137).
            ExcSpec::Dynamic(l) => {
                let tys = self.sema.ast.types.type_list_types(l).to_vec();
                let tys = self.expand_types(&tys, loc)?;
                let spec = self.entity.filter(|_| self.sema.inst.stack.is_sfinae());
                // A member template of a class template specialization
                // whose list was dropped there (a type failed when the
                // class was instantiated) has none: clang substitutes the
                // specialization from that member, kiln from the original
                // pattern.
                let own = spec
                    .and_then(|s| self.sema.spec_args(s))
                    .and_then(|(t, _)| self.sema.templated_function(t))
                    .filter(|&own| own != pat);
                if let Some(ty) = own.and_then(|o| self.sema.ast.decls.get(o).ty())
                    && self.sema.written_exc_spec(ty) == ExcSpec::None
                {
                    return Ok(ExcSpec::None);
                }
                let checked = match spec {
                    Some(spec) => self.sema.as_spec_instantiation(spec, |s| {
                        s.finish_substituted_dynamic_exc(l, &tys, pat, loc)
                    }),
                    None if !self.sema.inst.stack.is_sfinae() => {
                        Some(self.sema.finish_substituted_dynamic_exc(l, &tys, pat, loc))
                    }
                    None => None,
                };
                match checked {
                    Some(e) => e,
                    None if tys.is_empty() => ExcSpec::DynamicNone,
                    None => ExcSpec::Dynamic(self.sema.ast.types.type_list(&tys)),
                }
            }
            // The canonical form of a value-dependent `noexcept(expr)`:
            // its operand is the profile's first expression.
            ExcSpec::DependentNoexcept(pr) => {
                let e = self.sema.ast.types.profile_expr(pr).ok_or(SubstFail)?;
                let e = self.constant_operand(e)?;
                self.sema.act_on_noexcept_spec(e, loc, loc)
            }
            other => other,
        })
    }

    /// The default arguments of pattern function `pat` on `f`, recorded
    /// to be instantiated at their first use ([temp.inst]/12, clang
    /// `setUninstantiatedDefaultArg`): `f`'s parameter is marked
    /// `DEFAULT_ARG_PENDING` and mapped to the pattern's parameter
    /// (the original pattern's, when `pat`'s default is itself pending).
    /// The source can still await parsing in its complete-class context.
    /// A function in a local scope (a local class's member) gets them now,
    /// as clang (`isInLocalScopeForInstantiation`).
    /// `f`'s parameter list is set first, so its recorded minimum argument
    /// count is refreshed after (`Ast::refresh_min_args`, WP-663).
    pub(crate) fn defer_default_args(&mut self, pat: DeclId, f: DeclId) {
        self.defer_default_args_to(pat, f);
        self.sema.ast.refresh_min_args(f);
    }

    /// [`Self::defer_default_args`] without the refresh.
    fn defer_default_args_to(&mut self, pat: DeclId, f: DeclId) {
        if self.sema.decl_in_local_scope(f) {
            if self.defers_to_local_late(f) {
                self.defer_local_default_args(pat, f);
            } else {
                self.default_args(pat, f);
            }
            return;
        }
        for (a, b) in self.paired_params(pat, f) {
            let Some(src) = self.default_source(pat, a) else { continue };
            self.sema.ast.decls.mark_default_arg_pending(b);
            self.sema.inst.lazy_defaults.insert(b, src);
        }
    }

    /// The parameters of pattern `pat`, each with the one of its
    /// instantiation `f` it became.
    pub(super) fn paired_params(&mut self, pat: DeclId, f: DeclId) -> Vec<(DeclId, DeclId)> {
        let pp = self.params_of(pat);
        let fp = self.params_of(f);
        // A pack expanded (to any length, none included): the parameters
        // around it pair up as `map_params` maps them, so an explicit
        // argument before an empty pack does not instantiate its
        // parameter's default ([temp.inst]/12; EnTT's `sort(Compare =
        // Compare{}, Args&&...)` with a lambda `Compare`).
        if pp.len() == fp.len() {
            return pp.into_iter().zip(fp).collect();
        }
        let saved: Vec<_> = pp.iter().map(|&a| (a, self.locals.get(&a).copied())).collect();
        let pairs = self.param_pairs(&pp, &fp);
        for (a, old) in saved {
            match old {
                Some(v) => self.locals.insert(a, v),
                None => self.locals.remove(&a),
            };
        }
        pairs
    }

    /// Where the default argument of parameter `a` of pattern `pat` comes
    /// from, if it has one: a parameter whose default is itself pending
    /// names the original pattern's.
    pub(super) fn default_source(&self, pat: DeclId, a: DeclId) -> Option<(DeclId, DeclId)> {
        if let Some(&src) = self.sema.inst.lazy_defaults.get(&a) {
            return Some(src);
        }
        // A member template can be matched against its explicit
        // specialization before class completion replays its default.
        if self.sema.unparsed_default_args.contains_key(&a)
            // A declaration image's parameter whose default comes with
            // the image's bodies (WP-5040, `bmi_image/protoparams.rs`).
            || self.sema.image_texprs.pending_defaults.contains(&a)
        {
            return Some((pat, a));
        }
        let def = self.sema.ast.decls.param(a)?.default_arg?;
        (self.sema.ast.exprs.get(def).kind() != kiln_ast::expr::ExprKind::CXXDefaultArgExpr)
            .then_some((pat, a))
    }

    /// The default arguments of local class member `f` (from pattern
    /// `pat`) wait for the outermost local class's completion
    /// (`LocalLate::DefaultArgs`): each parameter that will have one is
    /// pending meanwhile, as the parser leaves an unparsed one, so a use
    /// before is diagnosed ([class.mem.general]/7, WP-905).
    fn defer_local_default_args(&mut self, pat: DeclId, f: DeclId) {
        let params = |s: &Self, x: DeclId| -> Vec<DeclId> {
            s.sema
                .ast
                .decls
                .function(x)
                .map(|fd| s.sema.ast.lists.iter::<DeclId>(fd.params).collect())
                .unwrap_or_default()
        };
        let (pp, fp) = (params(self, pat), params(self, f));
        if pp.len() != fp.len() {
            self.default_args(pat, f);
            return;
        }
        let mut any = false;
        for (a, b) in pp.into_iter().zip(fp) {
            let Some(def) = self.sema.ast.decls.param(a).and_then(|x| x.default_arg) else {
                continue;
            };
            if self.sema.ast.exprs.get(def).kind() == kiln_ast::expr::ExprKind::CXXDefaultArgExpr {
                continue;
            }
            let at = self.sema.ast.exprs.get(def).loc();
            self.sema.ast.decls.mark_default_arg_pending(b);
            self.sema.unparsed_default_args.insert(b, at);
            any = true;
        }
        if any {
            self.push_local_late(super::local::LocalLate::DefaultArgs { pat, f });
        }
    }

    /// The default argument of parameter `b` of `f`, from parameter `a`
    /// of pattern function `pat` (`f`'s parameters are mapped to
    /// `pat`'s, so the default can name an earlier parameter).
    pub(crate) fn lazy_default_arg(&mut self, pat: DeclId, a: DeclId, f: DeclId, b: DeclId) {
        let params = |s: &Self, x: DeclId| -> Vec<DeclId> {
            s.sema
                .ast
                .decls
                .function(x)
                .map(|fd| s.sema.ast.lists.iter::<DeclId>(fd.params).collect())
                .unwrap_or_default()
        };
        let pp = params(self, pat);
        let fp = params(self, f);
        self.map_params(&pp, &fp);
        self.default_arg_one(a, b);
        for a in pp {
            self.locals.remove(&a);
        }
    }

    /// Substitutes the default argument of pattern parameter `a` onto `b`.
    /// It keeps the FP pragma state `a`'s was parsed in, as clang's
    /// rebuilt expressions keep their pattern's `FPOptionsOverride`
    /// (WP-1919).
    fn default_arg_one(&mut self, a: DeclId, b: DeclId) {
        let Some(def) = self.sema.ast.decls.param(a).and_then(|x| x.default_arg) else {
            return;
        };
        let fp = self.sema.ast.default_arg_fp(a);
        if fp != kiln_ast::fp::FpOverride::NONE {
            let _ = self.sema.ast.decls.cold.init_fp.insert(b, fp);
        }
        match self.sema.ast.exprs.get(def).kind() {
            kiln_ast::expr::ExprKind::CXXDefaultArgExpr => {}
            // A deduction guide's placeholder ([`Sema::guide_default_placeholder`]):
            // another placeholder, of the substituted type.
            kiln_ast::expr::ExprKind::OpaqueValueExpr
                if self.sema.ast.exprs.opaque_source(def).is_none() =>
            {
                let ty = self.sema.ast.decls.get(b).ty().unwrap_or(QualType::ERROR);
                let loc = self.sema.ast.exprs.get(def).loc();
                let ph = self.sema.guide_default_placeholder(ty, loc);
                let _ = self.sema.ast.decls.set_default_arg(b, ph);
            }
            // `= {...}` with a dependent type or element: the list
            // as written, list-initializing the substituted type.
            // (A `void` list was kept as written for a dependent
            // parameter type, even with non-dependent elements.)
            kiln_ast::expr::ExprKind::InitListExpr
                if self.needs_rebuild(def)
                    || self.sema.ast.exprs.get(def).ty() == QualType::VOID =>
            {
                if let Ok(l) = self.init_list(def) {
                    self.sema.act_on_param_default_list(b, &l);
                }
            }
            _ => {
                let mark = self.sema.begin_operand_default_arg();
                let e = self.expr(self.without_cleanups(def));
                if let Ok(e) = e {
                    // (A pattern's pack has no default argument to
                    // substitute.)
                    self.sema.act_on_param_default_arg(b, e, Loc::INVALID);
                }
                if let Some(mark) = mark {
                    let arg = self.sema.ast.decls.param(b).and_then(|x| x.default_arg);
                    self.sema.end_default_arg_uses(mark, arg);
                }
            }
        }
    }

    /// The default arguments of pattern function `pat` on `f`.
    pub(crate) fn default_args(&mut self, pat: DeclId, f: DeclId) {
        let pp: Vec<DeclId> = self
            .sema
            .ast
            .decls
            .function(pat)
            .map(|x| self.sema.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        let fp: Vec<DeclId> = self
            .sema
            .ast
            .decls
            .function(f)
            .map(|x| self.sema.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        // Each default argument is substituted under a frame of its own
        // (clang `SubstDefaultArgument`): "in instantiation of default
        // function argument expression for 'f<X>'", and never in the
        // immediate context of a deduction that reached the closure or
        // local class ([temp.deduct.general]/8, P4149R1).
        let frame_args = self.args.levels.last().map(|l| l.args);
        for (a, b) in self.param_pairs(&pp, &fp) {
            let Some(def) = self.sema.ast.decls.param(a).and_then(|x| x.default_arg) else {
                continue;
            };
            let poi = self.sema.ast.exprs.get(def).loc();
            if !self.sema.push_inst_frame(FrameKind::DefaultFunctionArg, f, pat, poi) {
                break;
            }
            if let Some(l) = frame_args.filter(|&l| l != kiln_ast::ids::ArgListId::EMPTY) {
                self.sema.set_frame_args(l);
            }
            // A closure type created in it is numbered per parameter `b`
            // (clang `SubstDefaultArgument`; a lambda's parameter: the
            // instantiated call operator's `Ed_`), as at a lazy
            // instantiation (`Sema::instantiate_lazy_default`).
            let saved = self.sema.lambda_mangle.default_arg.replace(b);
            if self.discarded_defaults_of == Some(f) {
                // As in in_default_context, keep the uses for a later call.
                let outer = self.sema.set_default_instantiation(Some(true));
                let mark = self.sema.begin_default_arg_uses();
                self.default_arg_one(a, b);
                let arg = self.sema.default_init_of(b);
                self.sema.end_default_arg_uses(mark, arg);
                let _ = self.sema.set_default_instantiation(outer);
            } else {
                self.default_arg_one(a, b);
            }
            self.sema.lambda_mangle.default_arg = saved;
            self.sema.pop_inst_frame();
        }
        for a in pp {
            self.locals.remove(&a);
        }
    }

    /// Maps pattern parameters `pp` onto `fp` ([`Self::map_params`]) and
    /// returns the non-pack pairs: a parameter after an expanded pack
    /// pairs with its shifted counterpart, not the one at its index.
    fn param_pairs(&mut self, pp: &[DeclId], fp: &[DeclId]) -> Vec<(DeclId, DeclId)> {
        self.map_params(pp, fp);
        pp.iter()
            .filter_map(|&a| match self.locals.get(&a) {
                Some(&DeclOrPack::Decl(b)) => Some((a, b)),
                _ => None,
            })
            .collect()
    }

    /// A field of the pattern; its default member initializer is
    /// substituted after the class is complete (§4.6).
    pub(crate) fn field_decl(&mut self, d: DeclId) -> SubstResult<DeclId> {
        let loc = self.sema.ast.decls.get(d).loc();
        let t = self.decl_ty(d);
        // clang `VisitFieldDecl`: a field whose type fails to substitute
        // is still declared, invalid, so lookup finds it and its uses are
        // silent; the specialization is invalid ([temp.inst]/3, §4.3).
        let ty = self.named_decl_ty(d, t, loc);
        let field_place = self.sema.decl_type_performer(d);
        // clang `VisitFieldDecl`: a field whose type substitutes to a
        // function type is declared invalid ([dcl.meaning.general]/5).
        let to_function = ty.is_ok_and(|t| self.sema.ast.types.is_function(t));
        if let (true, Ok(t)) = (to_function, ty) {
            let m = self
                .sema
                .diag(kiln_diag::DiagId::sema_field_instantiates_to_function, loc)
                .arg(self.sema.ty_arg(t));
            self.sema.emit(m);
        }
        let failed = ty.is_err() || to_function;
        let ty = if to_function { QualType::ERROR } else { ty.unwrap_or(QualType::ERROR) };
        let ty = self.sema.apply_pattern_mode(d, ty);
        let ds = self.pattern_declspec(d, ty);
        let mut dr = self.pattern_declarator(d, DeclaratorContext::Member)?;
        if failed {
            let f = self
                .sema
                .with_selection_place(Some(field_place), |s| s.act_on_declarator(&ds, ty, &dr))
                .ok_or(SubstFail)?;
            self.sema.invalidate(f);
            return Ok(f);
        }
        let fd: Option<FieldData> = self.sema.ast.decls.field(d).copied();
        if let Some(mut w) = fd.and_then(|x| x.bit_width) {
            // A non-dependent width is already a `ConstantExpr`, which
            // the declarator adds again (clang `TransformConstantExpr`
            // transforms the operand).
            if self.sema.ast.exprs.get(w).kind() == kiln_ast::expr::ExprKind::ConstantExpr {
                w = self.sema.ast.exprs.operand(w);
            }
            dr.bit_width = Some(self.constant_operand(w)?);
        }
        if let Some(x) = fd.filter(|x| x.init.is_some()) {
            dr.init_style = Some(x.init_style());
        }
        let f = self
            .sema
            .with_selection_place(Some(field_place), |s| s.act_on_declarator(&ds, ty, &dr))
            .ok_or(SubstFail)?;
        if field_place.is_placed() {
            self.sema.note_decl_type_place(f, Some(field_place));
        }
        // Its attributes (`[[no_unique_address]]`, `alignas`, ...) as for
        // the class (clang `InstantiateAttrs`).
        let pushed = self.sema.push_selection_place(Some(field_place));
        self.class_attrs(f, d);
        self.sema.pop_selection_place(pushed);
        // Where the declaration begins ("declared here" for its default
        // member initializer).
        if let Some(&b) = self.sema.ast.decls.cold.begin_loc.get(d) {
            let _ = self.sema.ast.decls.cold.begin_loc.insert(f, b);
        }
        if let Some(&span) = self.sema.templ.decl_type_spans.get(&d)
            && self.sema.is_instantiation_dependent_type(ty)
        {
            self.sema.templ.decl_type_spans.insert(f, span);
        }
        Ok(f)
    }

    /// A typedef or alias-declaration of the pattern.
    pub(crate) fn typedef_decl(&mut self, d: DeclId) -> SubstResult<DeclId> {
        self.typedef_decl_in(d, DeclaratorContext::Member)
    }

    /// A typedef or alias-declaration of the pattern in context `ctx`.
    pub(crate) fn typedef_decl_in(
        &mut self,
        d: DeclId,
        ctx: DeclaratorContext,
    ) -> SubstResult<DeclId> {
        let n = *self.sema.ast.decls.get(d);
        let loc = n.loc();
        let u = self.sema.ast.decls.typedef(d).map(|x| x.underlying).ok_or(SubstFail)?;
        // `typedef T x;` names its type from its decl-specifiers (or
        // before `x`), `using x = T;` after `x`.
        let scope = if n.kind() == DeclKind::TypeAlias {
            WrittenScope::expansion(loc)
        } else {
            self.decl_written_scope(d, loc)
        };
        let begin = self.decl_begin(d);
        let outer = self.type_begin.replace(begin);
        let outer_ref = self.swap_ref_loc(d);
        let named = n.name().as_ident().map(|x| (x, loc));
        let outer_name = std::mem::replace(&mut self.declarator_name, named);
        let ty = self.with_written_scope(scope, |s| s.ty(u, loc));
        (self.ref_loc, self.chunk_loc) = outer_ref;
        self.type_begin = outer;
        self.declarator_name = outer_name;
        // clang `VisitTypedefNameDecl`: a member typedef whose type fails
        // to substitute is still declared, invalid (lookup finds it, its
        // uses are silent, the specialization is invalid). A block-scope
        // one is declared invalid as `int` (clang
        // `InstantiateTypedefNameDecl`'s recovery): its uses are checked
        // with that type and diagnosed (spec/sema.md §1.2).
        let failed = ty.is_err();
        let ty = match ty {
            Ok(t) => t,
            Err(_) if ctx == DeclaratorContext::Member => QualType::ERROR,
            Err(_) if ctx == DeclaratorContext::Block && !self.sema.inst.stack.is_sfinae() => {
                QualType::INT
            }
            Err(f) => return Err(f),
        };
        let ty = self.sema.apply_pattern_mode(d, ty);
        let td = if n.kind() == DeclKind::TypeAlias {
            let name = n.name().as_ident().ok_or(SubstFail)?;
            let outer = std::mem::replace(&mut self.sema.in_typedef_instantiation, true);
            let a = self.sema.act_on_alias_decl(
                name,
                loc,
                ty,
                &[],
                0,
                Loc::INVALID,
                Loc::INVALID,
                None,
            );
            self.sema.in_typedef_instantiation = outer;
            a
        } else {
            let mut ds = self.pattern_declspec(d, ty);
            ds.storage = Some((StorageSpec::Typedef, loc));
            let dr = self.pattern_declarator(d, ctx)?;
            let outer = std::mem::replace(&mut self.sema.in_typedef_instantiation, true);
            let td = self.sema.act_on_declarator(&ds, ty, &dr);
            self.sema.in_typedef_instantiation = outer;
            td.ok_or(SubstFail)?
        };
        // clang `InstantiateTypedefNameDecl`: inferred again only for a
        // `typename T::iterator` pattern.
        self.sema.infer_gsl_instantiated_typedef(d, td);
        if failed {
            self.sema.invalidate(td);
        } else {
            // `typedef enum { } D;` / `using D = enum { };` in a template: the
            // instantiated unnamed tag takes the instantiated typedef-name for
            // linkage purposes as the pattern's did ([dcl.typedef]/9; clang
            // `VisitTypedefNameDecl`), so `S<false>::D` mangles as
            // `N1SILb0EE1DE`, not as the unnamed type `Ut_`.
            self.propagate_typedef_for_anon(d, td, u, ty);
        }
        // Instantiate the pattern typedef/alias's attributes (`[[deprecated]]`,
        // `availability`, `aligned`, `warn_unused_result`, etc.; clang
        // `TemplateDeclInstantiator::VisitTypedefNameDecl` -> `InstantiateAttrs`,
        // WP-4835).
        self.class_attrs(td, d);
        if n.kind() != DeclKind::TypeAlias {
            self.copy_begin_loc(d, td, ty);
        }
        self.sema.note_verified_inst_pattern(td, d);
        Ok(td)
    }

    /// Transfers `typedef_for_anon` from pattern typedef/alias `d` to
    /// instantiated `td` when `u` names an unnamed tag whose linkage name was
    /// `d` ([dcl.typedef]/9), and closes any open WP-4263 window on `new`.
    fn propagate_typedef_for_anon(&mut self, d: DeclId, td: DeclId, u: QualType, ty: QualType) {
        let types = &self.sema.ast.types;
        let tag_of = |q: QualType| types.as_record(q).or_else(|| types.as_enum(q));
        if let Some(old) = tag_of(u)
            && self.sema.ast.decls.typedef_for_anon(old) == Some(d)
            && let Some(new) = tag_of(ty)
            && new != old
            && self.sema.ast.decls.get(new).name().is_empty()
            && self.sema.ast.decls.typedef_for_anon(new).is_none()
        {
            let _ = self.sema.ast.decls.set_typedef_for_anon(new, td);
            self.sema.close_anon_window(new);
        }
    }

    /// Keeps pattern `d`'s decl-specifier start on its instantiation `new`
    /// while the type `ty` is still dependent (a member of a member
    /// template is substituted again, §5.8).
    pub(crate) fn copy_begin_loc(&mut self, d: DeclId, new: DeclId, ty: QualType) {
        if let Some(&b) = self.sema.ast.decls.cold.begin_loc.get(d)
            && self.sema.is_instantiation_dependent_type(ty)
        {
            let _ = self.sema.ast.decls.cold.begin_loc.insert(new, b);
            if let Some(&span) = self.sema.templ.decl_type_spans.get(&d) {
                self.sema.templ.decl_type_spans.insert(new, span);
            }
        }
    }

    /// A `static_assert` of the pattern: evaluated now ([temp.inst]/3).
    /// With whether it failed ([`Sema::static_assert_checked`]).
    pub(crate) fn static_assert_decl(&mut self, d: DeclId) -> SubstResult<(DeclId, bool)> {
        let loc = self.sema.ast.decls.get(d).loc();
        let Some(sa) = self.sema.ast.decls.static_assert(d).copied() else { return Err(SubstFail) };
        let no_value = self.sema.begin_no_value_assert();
        let res = (|| {
            // Manifestly constant-evaluated, as where it was written (clang
            // `TransformStaticAssertDecl`'s `ConstantEvaluated` context): its
            // invocations are not immediate invocations, nor its
            // consteval-only values leaves (WP-1328).
            let context = self.sema.enter_constant_expression();
            let c = self.expr(sa.cond);
            self.sema.exit_constant_expression(c.as_ref().ok().copied(), context);
            let c = c?;
            // The static_assert-message is parsed as a constant-expression
            // (`parse_constant_expr`) and is an unevaluated operand when the
            // condition holds or manifestly constant-evaluated when it fails
            // ([dcl.pre]/12, P2741R3; clang `TransformStaticAssertDecl`'s
            // `ConstantEvaluated` context): substitute it in a
            // constant-evaluated context so shared or rebuilt immediate calls
            // are never evaluated as immediate invocations.
            let m = match sa.message {
                Some(msg) => {
                    let context = self.sema.enter_constant_expression();
                    let m = self.expr(msg);
                    self.sema.exit_constant_expression(m.as_ref().ok().copied(), context);
                    Some(m?)
                }
                None => None,
            };
            // The errors of the check itself (a failed assertion, a condition
            // that is not constant) leave a declaration; those of a body
            // instantiated by its evaluation are counted there.
            let (errors, body_errors) = (self.sema.diags.error_count(), self.sema.inst.body_errors);
            let r = self.sema.static_assert_checked(c, m, loc);
            let nested = self.sema.inst.body_errors.saturating_sub(body_errors);
            let own = self.sema.diags.error_count().saturating_sub(errors).saturating_sub(nested);
            self.sema.inst.checked_decl_errors += own;
            Ok(r)
        })();
        self.sema.end_no_value_assert(no_value);
        res
    }

    /// A consteval block of the pattern: substituted and evaluated once
    /// per instantiation (spec/consteval-blocks.md §2). With whether it
    /// failed ([`Sema::consteval_block_checked`]).
    pub(crate) fn consteval_block_decl(&mut self, d: DeclId) -> SubstResult<(DeclId, bool)> {
        let loc = self.sema.ast.decls.get(d).loc();
        let Some(sa) = self.sema.ast.decls.static_assert(d).copied() else { return Err(SubstFail) };
        let context = self.sema.enter_constant_expression();
        let c = self.expr(sa.cond);
        self.sema.exit_constant_expression(c.as_ref().ok().copied(), context);
        let c = c?;
        // As for a `static_assert`: a failed evaluation leaves the
        // declaration, so the errors of the check are no error of the
        // enclosing body (a lambda's stays valid; WP-1257).
        let (errors, body_errors) = (self.sema.diags.error_count(), self.sema.inst.body_errors);
        let r = self.sema.consteval_block_checked(c, loc);
        let nested = self.sema.inst.body_errors.saturating_sub(body_errors);
        let own = self.sema.diags.error_count().saturating_sub(errors).saturating_sub(nested);
        self.sema.inst.checked_decl_errors += own;
        Ok(r)
    }

    /// An enumeration of the pattern: an unscoped one is defined now
    /// (§4.6; clang defines member enumerations with the class), a scoped
    /// member enumeration only when it is required
    /// ([temp.inst]/3: "the declarations, but not the definitions, of
    /// scoped member enumerations"; `Sema::instantiate_member_enum`).
    pub(crate) fn enum_decl(&mut self, d: DeclId) -> SubstResult<DeclId> {
        let n = *self.sema.ast.decls.get(d);
        let loc = n.loc();
        let Some(data) = self.sema.ast.decls.enumeration(d).copied() else { return Err(SubstFail) };
        // clang `VisitEnumDecl`: an underlying type that fails to
        // substitute leaves an invalid enumeration of underlying type
        // `int`, whose enumerators are still declared.
        let mut failed = false;
        let fixed = if data.is_fixed() {
            // Written after the enumeration's name (§5.8).
            data.int_type.map(|t| {
                self.with_written_scope(WrittenScope::expansion(loc), |s| s.ty(t, loc))
                    .unwrap_or_else(|_| {
                        failed = true;
                        QualType::INT
                    })
            })
        } else {
            None
        };
        let scoped = data.flags & (EnumData::SCOPED | EnumData::SCOPED_STRUCT);
        let name = n.name().as_ident().filter(|_| !n.name().is_empty()).map(|s| (s, loc));
        // A member enumeration defined out of line before the class is
        // instantiated (`template<class T> enum class A<T>::E { ... }`,
        // [temp.mem.enum]) is defined from that definition.
        // An opaque-enum-declaration redeclared by a later enum-specifier
        // of the same class ([class.mem.general]/6) is only declared here:
        // that member defines it when its turn comes, so its enumerators
        // are declared once, in member order.
        let src = self.sema.ast.definition(d).filter(|&x| {
            x == d
                || (self.sema.ast.decls.get(x).ctx() == self.sema.ast.decls.get(d).ctx()
                    && !n.ctx().is_some_and(|c| self.sema.ast.decls.members(c).any(|m| m == x)))
        });
        // A scoped member enumeration is defined on demand ([temp.inst]/3),
        // but one inside a function is defined with it (CWG1484; clang
        // `VisitEnumDecl`, `isDeclWithinFunction`), so `L::E::e` of a
        // local class `L` finds its enumerator.
        let member = n.ctx().is_some_and(|c| self.sema.kind_of(c) == DeclKind::CXXRecord)
            && !self.sema.is_local_class(d);
        let src = src.filter(|_| scoped == 0 || !member);
        // A block-scope enumeration ([dcl.enum]/3, [temp.inst]/3): each
        // of its declarations in the body is instantiated in statement
        // order, so an opaque-enum-declaration is only declared and the
        // enum-specifier after it defines the same enumeration (found by
        // lookup in the instantiation's block), once.
        let block = !n.ctx().is_some_and(|c| self.sema.kind_of(c) == DeclKind::CXXRecord)
            && self.sema.is_local_class(d);
        let src = src.filter(|&x| !block || x == d);
        let use_ = if src.is_some() {
            crate::decl::TagUse::Definition
        } else {
            crate::decl::TagUse::Declaration
        };
        let kw = TagKeyword::Enum;
        let e = self.sema.act_on_tag(kw, name, None, use_, scoped, fixed, loc);
        if failed {
            self.sema.invalidate(e);
        }
        // An enumeration is declared before its enumerator list
        // ([basic.scope.pdecl]), so `e` is recorded as the instance of `d`
        // before the enumerators are substituted: a value that names the
        // enumeration names `e` (WP-5944). The callers do not record it.
        let in_class = n.ctx().is_some_and(|c| self.sema.kind_of(c) == DeclKind::CXXRecord);
        if in_class {
            self.member_link(e, d);
        } else {
            self.locals.insert(d, DeclOrPack::Decl(e));
        }
        // clang `VisitEnumDecl` -> `InstantiateAttrs`, ahead of the
        // definition (a `packed` one's underlying type).
        self.class_attrs(e, d);
        if let Some(src) = src {
            let claimant = self.sema.written_tl_claimant;
            let defined = self.enum_definition(e, src, in_class);
            self.sema.written_tl_claimant = claimant;
            if let Err(f) = defined {
                // Half built: the next substitution of the pattern (the
                // first element after a pack's length probe) makes its own.
                if in_class {
                    if let Some(spec) = self.entity {
                        self.sema.ast.templates.forget_member(spec, d);
                    }
                } else {
                    self.locals.remove(&d);
                }
                return Err(f);
            }
        }
        Ok(e)
    }

    /// Defines enumeration `e` from the pattern's definition `src`: its
    /// enumerators are substituted in order ([temp.inst]/3). With `claim`
    /// a token-less row made in a value is held by the pattern's
    /// enumerator (spec/ast.md §18.15.1), and the caller restores
    /// `Sema::written_tl_claimant`.
    pub(crate) fn enum_definition(
        &mut self,
        e: DeclId,
        src: DeclId,
        claim: bool,
    ) -> SubstResult<()> {
        self.sema.act_on_start_enum_definition(e);
        self.sema.ast.decls.mark_open_enum_instance(e);
        let ens: Vec<DeclId> = self.sema.ast.decls.members(src).collect();
        for en in ens {
            let m = *self.sema.ast.decls.get(en);
            if m.kind() != DeclKind::EnumConstant {
                continue;
            }
            if claim {
                self.sema.enter_written_tl_claimant(en);
            }
            let init = self.sema.ast.decls.enumerator(en).and_then(|x| x.init);
            // Manifestly constant-evaluated, as where it was written
            // (clang `InstantiateEnumDefinition`'s `ConstantEvaluated`
            // context).
            let init = match init {
                Some(i) => match self.constant_operand(i) {
                    Ok(x) => Some(x),
                    Err(f) => {
                        self.sema.act_on_finish_enum_definition(e);
                        return Err(f);
                    }
                },
                None => None,
            };
            let Some(s) = m.name().as_ident() else { continue };
            let x = self.sema.act_on_enumerator(s, m.loc(), init, &[]);
            self.copy_annotations(x, en);
            self.locals.insert(en, DeclOrPack::Decl(x));
            self.member_link(x, en);
            // Found from the enumeration too (`FindInstantiatedDecl`
            // through the instantiated enum, as from a member class).
            self.sema.ast.templates.record_member(e, en, x);
        }
        self.sema.act_on_finish_enum_definition(e);
        Ok(())
    }

    /// Records that `inst` was instantiated from pattern member `pattern`
    /// of the specialization being instantiated.
    pub(crate) fn member_link(&mut self, inst: DeclId, pattern: DeclId) {
        if let Some(spec) = self.entity {
            self.sema.builder().member_of_spec(spec, inst, pattern);
        }
    }

    /// The definition of the function a friend definition instantiated
    /// as `f` redeclares, if there already is one: a declaration with a
    /// body, or another instantiated friend whose pattern has one.
    pub(super) fn friend_prior_definition(&self, f: DeclId) -> Option<DeclId> {
        if let Some(def) = self.sema.ast.definition(f)
            && def != f
        {
            return Some(def);
        }
        self.sema.instantiated_friend_definition(f)
    }

    /// [class.friend]/10: a friend that redeclares a member function
    /// names it (clang `CheckFriendAccess` in `VisitFunctionDecl`): the
    /// pattern's member, or its instantiation for a dependently-scoped
    /// `X<T>::f`. A failure the pattern already reported is not repeated
    /// at the same location. `f` is the pattern's friend function, `r`
    /// the instantiated friend declaration.
    fn check_member_friend_access(&mut self, f: DeclId, r: DeclId, loc: Loc) {
        let first = self.sema.ast.first(f);
        // A friend matched only here (WP-1110) redeclares the member its
        // instantiation found.
        if first == f && self.sema.friend_fn_decls.contains_key(&f) {
            if let FriendTarget::Decl(x) = self.sema.ast.decls.friend_target(r)
                && self.sema.ast.first(x) != x
                && !self.sema.ast.decls.get(x).has(DeclFlags::INVALID)
                && self.sema.declaring_class(x).is_some()
            {
                self.sema.check_friend_access(x, loc);
            }
            return;
        }
        if first != f
            && let Some(c) = self.sema.declaring_class(first)
            && !self.sema.ast.decls.get(f).has(DeclFlags::INVALID)
        {
            let member = if self.sema.in_dependent_class(c) {
                // The member the instantiated friend redeclares
                // (matched by signature when it was declared); a
                // qualifier that selected an explicit or partial
                // specialization has no instantiation of `first`
                // (WP-1071).
                match self.sema.ast.decls.friend_target(r) {
                    FriendTarget::Decl(x) if self.sema.ast.first(x) != x => Some(x),
                    _ => self.find_instantiated_decl(first, loc).ok(),
                }
            } else {
                Some(first)
            };
            if let Some(m) = member.filter(|&m| self.sema.declaring_class(m).is_some()) {
                self.sema.check_friend_access(m, loc);
            }
        }
    }

    /// The class whose member function the pattern's friend `d`
    /// redeclares (`friend R B<T>::f(W<T>&);`, matched to a member of
    /// `B`'s pattern when the friend was declared): the instantiation is
    /// declared with the instantiated class as its qualifier, so it
    /// redeclares the member of `B<A>` (or of the explicit or partial
    /// specialization `B<A>` names, looked up again), not a namespace
    /// function ([class.friend]/10, [temp.friend]/1; WP-1071).
    fn friend_member_class(&mut self, d: DeclId, loc: Loc) -> Option<DeclId> {
        let first = self.sema.ast.first(d);
        if first == d || self.sema.kind_of(first) != DeclKind::CXXMethod {
            return None;
        }
        let c = self.sema.declaring_class(first)?;
        if !self.sema.in_dependent_class(c) {
            return Some(c);
        }
        let m = self.find_instantiated_decl(first, loc).ok()?;
        self.sema.declaring_class(m)
    }

    /// The instantiation of `friend class n;` in a local class whose
    /// class `n` (pattern `t`) belongs to the block scope
    /// ([`Sema::act_on_local_friend_tag`]).
    fn local_friend_tag(&mut self, t: DeclId, loc: Loc) -> SubstResult<DeclId> {
        let n = *self.sema.ast.decls.get(t);
        let name = n.name().as_ident().ok_or(SubstFail)?;
        let kw = match self.sema.ast.decls.record(t).map(|r| r.tag) {
            Some(TagKind::Class) => TagKeyword::Class,
            Some(TagKind::Union) => TagKeyword::Union,
            _ => TagKeyword::Struct,
        };
        let x = self.sema.act_on_local_friend_tag(kw, name, loc, n.loc(), true).ok_or(SubstFail)?;
        self.locals.insert(t, DeclOrPack::Decl(x));
        let ty = self.sema.tag_type(x);
        let mut ds = DeclSpec::new(loc);
        ds.base = TypeSpecKind::Named;
        ds.named = Some(ty);
        ds.type_loc = Some(loc);
        ds.friend = Some(loc);
        self.sema.act_on_friend(&ds, ty, None, loc).ok_or(SubstFail)
    }

    /// A friend naming a type in the pattern (`friend struct Z;`,
    /// `friend Ts...;`; see `friend_decl`).
    fn friend_type(
        &mut self,
        ty: QualType,
        owned_tag: Option<DeclId>,
        binding: kiln_ast::FriendBinding,
        loc: Loc,
    ) -> SubstResult<Option<DeclId>> {
        // `friend struct Z;` that first declared `Z` in the enclosing
        // namespace ([namespace.memdef]/3; `act_on_friend_tag` declares
        // it there, also from a nested or linkage-specification scope):
        // the instantiation befriends the same class (not dependent), by
        // the type path below. One that a local class of a templated
        // function declared in the block scope ([class.friend]/11; the
        // only other place a friend class is declared) is declared again
        // in the instantiated block, where the instantiated definition
        // redeclares it.
        if let Some(t) = owned_tag
            && self.sema.enclosing_function(t).is_some()
        {
            if self.sema.is_hidden_local_friend(t) {
                return self.local_friend_tag(t, loc).map(Some);
            }
            // An invalid one was diagnosed in the pattern: like clang's
            // `InstantiateClass`, which skips invalid members, the
            // instantiation befriends nothing and reports nothing again.
            return Ok(None);
        }
        // `friend Ts...;` ([class.friend]/3, P2893): one friend
        // per element of the expansion.
        // Written after `friend` (§5.8).
        let tys = self.with_written_scope(WrittenScope::expansion(loc), |s| {
            if crate::templ::pack::type_pattern(s.sema, ty).is_some() {
                s.expand_types(&[ty], loc)
            } else {
                s.ty(ty, loc).map(|t| vec![t])
            }
        })?;
        let mut last = None;
        for ty in tys {
            let mut ds = DeclSpec::new(loc);
            ds.base = TypeSpecKind::Named;
            ds.named = Some(ty);
            ds.type_loc = Some(loc);
            ds.friend = Some(loc);
            if let Some(fd) = self.sema.act_on_friend(&ds, ty, None, loc) {
                let target = self.sema.friend_type_binding_target(ty);
                self.sema.write_friend_binding(
                    fd,
                    kiln_ast::FriendBinding {
                        bound: target,
                        introduces: false,
                        deferred_to_instantiation: false,
                        ..binding
                    },
                );
                last = Some(fd);
            }
        }
        Ok(last)
    }

    /// Whether the friend written with `qualifier`, or without one naming
    /// `member`, names a member of a class that depends on a template
    /// parameter (`O<T>`, `O<T>::I`).
    fn friend_class_dependent(
        &self,
        qualifier: Option<kiln_ast::NnsId>,
        member: Option<DeclId>,
    ) -> bool {
        match qualifier {
            Some(n) => self.sema.ast.types.nns_flags(n).intersects(TypeFlags::DEPENDENT),
            None => member
                .and_then(|m| self.sema.declaring_class(m))
                .is_some_and(|c| self.sema.in_dependent_class(c)),
        }
    }

    /// Adopts any prototype `ParmVar`s created while substituting a friend
    /// declaration's type (e.g., `decltype(p)` naming a pattern friend
    /// parameter) onto the instantiated `Friend` declaration (or `record` on
    /// failure; WP-4018).
    fn adopt_subst_friend_params(&mut self, after: u32, record: DeclId, fd: Option<DeclId>) {
        let owner = fd.unwrap_or(record);
        let len = self.sema.decl_count();
        for i in after + 1..=len {
            let d = DeclId::new(i);
            if self.sema.kind_of(d) == DeclKind::ParmVar
                && self.sema.ast.decls.get(d).ctx() == Some(record)
                && self.sema.unowned_params.remove(&d)
            {
                self.sema.ast.decls.set_param_owner(d, owner);
            }
        }
    }

    /// `friend Z<T>::Z(typename T::t);` in a class template (see
    /// `friend_decl`): the pattern's `FriendDecl` `d` of special member
    /// `kind` with declared type `ty`, matched from its row.
    fn special_friend(
        &mut self,
        d: DeclId,
        kind: crate::class::friend::SpecialFriendKind,
        ty: QualType,
        loc: Loc,
    ) -> SubstResult<Option<DeclId>> {
        let row = self.sema.ast.decls.friend_form_row(d).copied().ok_or(SubstFail)?;
        let head = self.sema.ast.lists.at::<TemplateParamListId>(row.heads, 0);
        // `friend Z<T>::Z(typename T::t);`: matched in the class the
        // substituted specifier names ([class.friend]/4, [temp.friend]/1).
        let after = self.sema.decl_count();
        let record = self.sema.current_class().map(|c| c.record).ok_or(SubstFail)?;
        let ty = self.ty(ty, loc)?;
        let class = if let Some(orig_n) = row.qualifier {
            let n = self.nns(orig_n, loc)?;
            if self.nns_still_dependent(n) {
                // Still dependent (a local class of a generic lambda in
                // the template being instantiated): matched at the
                // instantiation that makes it a class, as in the
                // pattern ([temp.dep.type]/6, [temp.friend]/1).
                let target = FriendTarget::Type { ty, owned_tag: None };
                let fd = self.sema.builder().friend(record, loc, target);
                self.sema.record_instantiated_friend_form(d, fd, Some(n));
                self.adopt_subst_friend_params(after, record, Some(fd));
                return Ok(Some(fd));
            }
            let nns_loc = self.written(crate::templ::written::WrittenKey::Nns(orig_n), loc);
            let nns_head = self.nns_component_head(orig_n, nns_loc);
            let nns_place = self
                .sema
                .pattern_qualifier_performer(
                    kiln_ast::written_refs::PatternNode::DeclType(self.sema.ast.first(d)),
                    nns_head,
                    loc,
                )
                .or_else(|| Some(self.sema.decl_type_performer(d)));
            self.nns_context_with_place(n, loc, nns_place)?
        } else {
            // A friend written with no qualifier names no special member;
            // its candidate's class is the one meant.
            let c = row.entity.and_then(|e| self.sema.declaring_class(e)).ok_or(SubstFail)?;
            if self.sema.in_dependent_class(c) { self.find_instantiated_decl(c, loc)? } else { c }
        };
        let cx = row.specs.constexpr_kind();
        let dependent_class = self.friend_class_dependent(row.qualifier, row.entity);
        let res = if let Some(h) = head {
            // Its head keeps the pattern's parameters: equivalence does
            // not look at their depth.
            Some(self.sema.befriend_special_template(record, class, (kind, cx), ty, h, loc))
        } else {
            self.sema.befriend_special_member(
                record,
                class,
                (kind, Some(cx)),
                ty,
                loc,
                dependent_class,
            )
        };
        self.adopt_subst_friend_params(after, record, res);
        Ok(res)
    }

    /// Substitutes a friend function-template specialization (`[temp.friend]/1.3`,
    /// e.g. `friend bool operator==<>(const X&, const X&);` or
    /// `friend void Q<T>::f<int>(int);`) and adopts any newly created prototype
    /// `ParmVar`s onto the instantiated `Friend` declaration.
    fn friend_spec_decl(
        &mut self,
        d: DeclId,
        row: kiln_ast::friend_form::FriendForm,
        fty: QualType,
        loc: Loc,
    ) -> SubstResult<Option<DeclId>> {
        // `friend void Q<T>::f<int>(int);`: the member templates found
        // in the dependent `Q<T>` are those of the instantiated class
        // (`Q<int>::f`), whose specialization is the friend, not one of
        // the pattern's template.
        let mut templates: Vec<DeclId> = self.sema.ast.lists.iter(row.found).collect();
        for t in &mut templates {
            if self.sema.declaring_class(*t).is_some_and(|c| self.sema.in_dependent_class(c)) {
                *t = self.find_instantiated_decl(*t, loc)?;
            }
        }
        let after = self.sema.decl_count();
        let record = self.sema.current_class().map(|c| c.record).ok_or(SubstFail)?;
        let ty = self.ty(fty, loc)?;
        let written: Vec<TemplateArg> =
            row.args.map(|a| self.sema.ast.types.args(a).to_vec()).unwrap_or_default();
        let args =
            written.iter().map(|&a| self.template_arg(a, loc)).collect::<SubstResult<Vec<_>>>()?;
        let errors = self.sema.written_spec_errors();
        let at = (row.name, row.name_loc);
        let r = self.sema.instantiate_friend_spec(record, d, at, &templates, ty, &args);
        self.adopt_subst_friend_params(after, record, r);
        // Its written name's row (spec/ast.md §18.9.4).
        if let Some(e) = errors {
            self.sema.note_written_spec_friend(d, r, e);
        }
        Ok(r)
    }

    /// What each specialization checks of the pattern's friend `d` that
    /// names special member or function template specialization `f` of a
    /// namespace or a non-dependent class: an exception specification that
    /// depends on a template parameter ([except.spec]/4) and the access,
    /// which this specialization may lack ([class.friend]/9).
    fn recheck_bound_friend(&mut self, d: DeclId, f: DeclId, loc: Loc) -> SubstResult<()> {
        use kiln_ast::types::{ExcSpec, NoexceptValue};
        if let Some(ty) = self.sema.ast.decls.written_decl_type(d)
            && self.sema.ast.types.is_function(ty)
            && matches!(
                self.sema.written_exc_spec(ty),
                ExcSpec::DependentNoexcept(_)
                    | ExcSpec::NoexceptExpr { value: NoexceptValue::Dependent(_), .. }
            )
        {
            let ty = self.ty(ty, loc)?;
            self.sema.compare_friend_exc_spec(f, ty, loc);
        }
        self.sema.check_friend_spec_access(f, loc);
        Ok(())
    }

    /// The pattern's friend `d` whose type deduced the function template
    /// specialization `f` where it was written, matched and compared for
    /// this specialization of the class.
    fn deduced_spec_friend(&mut self, d: DeclId, f: DeclId, loc: Loc) -> SubstResult<DeclId> {
        let record = self.sema.current_class().map(|c| c.record).ok_or(SubstFail)?;
        let r = self.sema.instantiate_deduced_spec_friend(record, d, f, loc);
        let r = r.ok_or(SubstFail)?;
        match self.sema.ast.decls.friend_target(r) {
            // Another function than the pattern was compared with.
            FriendTarget::Decl(target) if target != f => {
                let ty = self
                    .sema
                    .ast
                    .decls
                    .written_decl_type(d)
                    .or_else(|| self.sema.declared_fn_type(f))
                    .ok_or(SubstFail)?;
                let ty = self.ty(ty, loc)?;
                self.sema.compare_rematched_friend_exc(target, ty, loc);
            }
            _ => self.recheck_bound_friend(d, f, loc)?,
        }
        Ok(r)
    }

    /// A friend declaration of the pattern ([temp.friend]).
    pub(crate) fn friend_decl(&mut self, d: DeclId) -> SubstResult<Option<DeclId>> {
        let loc = self.sema.ast.decls.get(d).loc();
        let binding = self.sema.ast.friend_binding(d);
        let rule = binding.rule;
        // The friend's written form (spec/ast.md §23) says how it is
        // matched per specialization.
        let row = self.sema.ast.decls.friend_form_row(d).copied();
        let fn_ty = self.sema.friend_fn_ty(d);
        if let (Some(row), Some(fty)) = (row, fn_ty)
            && row.kind == kiln_ast::friend_form::FriendFormKind::Specialization
        {
            return self.friend_spec_decl(d, row, fty, loc);
        }
        if let Some(mf) = self.sema.member_friends.by_friend.get(&d).cloned()
            && let FriendTarget::Type { ty, .. } = self.sema.ast.decls.friend_target(d)
            && let Some(q) = row.and_then(|r| r.qualifier)
        {
            // `template<class T> friend class A<T>::Member;`
            // ([temp.friend]/5): its own parameters stay.
            let after = self.sema.decl_count();
            let record = self.sema.current_class().map(|c| c.record);
            let nns = self.nns(q, loc)?;
            let ty = self.ty(ty, loc)?;
            let depth = self.args.retained_depth(mf.depth());
            let valid = self.check_instantiated_member_friend_class(row, &mf, nns, ty, depth, loc);
            let at = (depth, self.args);
            let res = self.sema.instantiate_member_friend((d, &mf), nns, ty, at, valid, loc);
            if let Some(record) = record {
                self.adopt_subst_friend_params(after, record, res);
            }
            return Ok(res);
        }
        if let (Some(row), Some(fty)) = (row, fn_ty)
            && row.flags.contains(kiln_ast::friend_form::FriendFormFlags::DEPENDENT)
            && !row.flags.contains(kiln_ast::friend_form::FriendFormFlags::EVERY_SPEC)
            && let Some(kind) = crate::class::friend::SpecialFriendKind::of_form(row.kind)
        {
            return self.special_friend(d, kind, fty, loc);
        }
        match self.sema.ast.decls.friend_target(d) {
            // A friend function of a dependent class (`friend R T::f();`)
            // or a special member friend template is kept with its type
            // only; its instantiation befriends nothing yet (WP-1466
            // follow-up, spec/sema-class.md).
            FriendTarget::Type { ty, .. } if self.sema.ast.types.is_function(ty) => Ok(None),
            FriendTarget::Type { ty, owned_tag } => self.friend_type(ty, owned_tag, binding, loc),
            FriendTarget::Decl(t) if self.sema.kind_of(t) == DeclKind::ClassTemplate => {
                self.friend_class_template(t, row, binding, loc)
            }
            FriendTarget::Decl(t) if self.sema.kind_of(t) == DeclKind::FunctionTemplate => {
                self.friend_function_template(t, loc).map(Some)
            }
            FriendTarget::Decl(f)
                if matches!(
                    self.sema.kind_of(f),
                    DeclKind::CXXConstructor | DeclKind::CXXDestructor | DeclKind::CXXConversion
                ) =>
            {
                // `friend X<int>::X(int);` in a class template: matched to
                // a member of a non-dependent class in the definition, so
                // each specialization befriends the same member.
                self.recheck_bound_friend(d, f, loc)?;
                let record = self.sema.current_class().map(|c| c.record).ok_or(SubstFail)?;
                let fd = self.sema.builder().friend(record, loc, FriendTarget::Decl(f));
                self.sema.record_friend_binding(fd, rule, Some(f), false);
                let first = self.sema.ast.first(f);
                self.sema.push_friend(first);
                Ok(Some(fd))
            }
            // `friend int N::f(A &);` that deduced a specialization of a
            // function template where it was written. One with a template
            // argument list (`friend int N::f<A>(A &);`) has a
            // `Specialization` row and was handled above.
            FriendTarget::Decl(f) if self.sema.is_function_spec(f) => {
                self.deduced_spec_friend(d, f, loc).map(Some)
            }
            FriendTarget::Decl(f)
                if matches!(self.sema.kind_of(f), DeclKind::Function | DeclKind::CXXMethod) =>
            {
                let ctx = DeclaratorContext::Member;
                // [temp.friend]/9: a non-template friend with a
                // requires-clause (only a templated class has one) declares
                // a function of its own in each specialization, not one of
                // another scope (clang `FriendConstraintsDependOnEnclosing
                // Template` / `FriendsDifferByConstraints`).
                let apart = self.sema.ast.templates.trailing_requires.contains(f);
                let saved = std::mem::replace(&mut self.sema.friend_template_apart, apart);
                let r = self.function_decl(f, ctx, Some(loc));
                self.sema.friend_template_apart = saved;
                let r = r?;
                if matches!(
                    rule,
                    kiln_ast::friend_form::FriendBindingRule::EnclosingClass
                        | kiln_ast::friend_form::FriendBindingRule::Implicit
                ) {
                    let b = self.sema.ast.friend_binding(r);
                    self.sema.record_friend_binding(r, rule, b.bound, false);
                }
                // A friend redeclaring a member of another class
                // (`friend R B<T>::f(...)`) is no member of this one: the
                // member keeps its own pattern (that of `B<A>`, an
                // explicit or a partial specialization's; WP-1071).
                if let FriendTarget::Decl(x) = self.sema.ast.decls.friend_target(r)
                    && self.sema.ast.instantiated_from(x).is_none()
                    && self.sema.declaring_class(x).is_none()
                {
                    self.member_link(x, f);
                }
                self.check_member_friend_access(f, r, loc);
                // Its written name's row (spec/ast.md §18.9.4).
                self.sema.note_written_spec_deduced_friend(d, r);
                Ok(Some(r))
            }
            // [class.friend]/2, /3: a friend is a class or a function. A
            // class is a `FriendTarget::Type` or a class template, a
            // function one of the kinds above (a function template, a
            // constructor, destructor or conversion function, a function
            // or member function); a variable, typedef or alias is
            // rejected where it is declared ("friends can only be classes
            // or functions"), and so is a deduction guide
            // ([temp.deduct.guide]/3: it inhabits the class template's
            // scope). No friend of another kind exists to instantiate; a
            // stray one is reported by `guarded_member`, not dropped.
            FriendTarget::Decl(_) => Err(SubstFail),
        }
    }

    /// Instantiates a `Friend` targeting a `ClassTemplate`: an unqualified
    /// namespace-scope friend class template is instantiated as a substituted
    /// redeclaration whose lexical context is the specialization (WP-3781),
    /// while a qualified or enclosing-member friend resolves to the target
    /// template, checks its written head against the target's, invalidates the
    /// friend on mismatch, and records the instantiated `FriendFormKind::Class`
    /// row (with its substituted head and aliased written-ref range) either way
    /// (spec/ast.md §23.1, §23.4; WP-3782).
    fn friend_class_template(
        &mut self,
        t: DeclId,
        row: Option<kiln_ast::friend_form::FriendForm>,
        binding: kiln_ast::FriendBinding,
        loc: Loc,
    ) -> SubstResult<Option<DeclId>> {
        let record = self.sema.current_class().map(|c| c.record).ok_or(SubstFail)?;
        let in_class = self
            .sema
            .ast
            .decls
            .get(t)
            .ctx()
            .is_some_and(|c| self.sema.kind_of(c) == DeclKind::CXXRecord);
        if !in_class
            && row.is_none()
            && self.sema.ast.decls.get(t).misc().friend() != FriendKind::None
        {
            return self.instantiate_unqual_friend_class_template(t, record, binding, loc);
        }
        let t = if in_class { self.find_instantiated_decl(t, loc)? } else { t };
        let written_head = row
            .filter(|r| r.kind == kiln_ast::friend_form::FriendFormKind::Class)
            .and_then(|r| self.sema.ast.lists.iter::<TemplateParamListId>(r.heads).last());
        let (ok, sub_head) = self.check_friend_class_head(t, written_head);
        let fd = self.sema.builder().friend(record, loc, FriendTarget::Decl(t));
        self.sema.write_friend_binding(
            fd,
            kiln_ast::FriendBinding {
                bound: ok.then_some(t),
                introduces: false,
                deferred_to_instantiation: false,
                ..binding
            },
        );
        if ok {
            let first = self.sema.ast.first(t);
            self.sema.push_friend(first);
        } else {
            self.sema.invalidate(fd);
        }
        if let Some(mut inst_row) =
            row.filter(|r| r.kind == kiln_ast::friend_form::FriendFormKind::Class)
        {
            if let Some(q) = inst_row.qualifier
                && let Ok(sq) = self.nns(q, loc)
            {
                inst_row.qualifier = Some(sq);
            }
            if let Some(sh) = sub_head {
                if let Some(wh) = written_head {
                    self.sema.ast.written_refs.alias_friend_head_refs(wh, sh);
                }
                inst_row.heads = self.sema.friend_heads_list(&[sh]);
            }
            let _ = self.sema.ast.decls.set_friend_form(fd, inst_row);
        }
        Ok(Some(fd))
    }

    /// Looks up an existing class template named `name` in `ns` (including
    /// hidden friend templates, inline namespaces of `ns`, and using-declarators
    /// in `ns` naming a class template in any namespace — never using the
    /// point-of-instantiation scope), returning
    /// `(found_template, target_namespace, found_declaration)`. A prior template found at the
    /// pattern's definition in an enclosed unnamed namespace already set
    /// `pat_rec`'s semantic context to that namespace, so `lookup_local(ns, …)`
    /// finds it directly without consulting the current scope.
    fn find_prev_friend_class_template(
        &self,
        ns: DeclId,
        name: kiln_ast::names::DeclName,
    ) -> (Option<DeclId>, DeclId, Option<DeclId>) {
        let local_raw: Vec<DeclId> = self.sema.ast.lookup_local(ns, name).iter().collect();
        if let Some(d) = local_raw
            .iter()
            .copied()
            .rev()
            .find(|&d| self.sema.kind_of(d) == DeclKind::ClassTemplate)
        {
            let target_ns = self
                .sema
                .ast
                .decls
                .get(d)
                .ctx()
                .map(|c| self.sema.ast.redecl_context(c))
                .filter(|&c| {
                    self.sema.kind_of(c) == DeclKind::Namespace
                        && self.sema.ast.first(c) != self.sema.ast.first(ns)
                })
                .unwrap_or(ns);
            return (Some(d), target_ns, Some(d));
        }
        if let Some((d, c, s)) = local_raw
            .iter()
            .copied()
            .filter(|&d| self.sema.kind_of(d) == DeclKind::UsingShadow)
            .find_map(|s| {
                let d = self.sema.ast.strip_shadow(s);
                let c = self.sema.ast.redecl_context(self.sema.ast.decls.get(d).ctx()?);
                (self.sema.kind_of(d) == DeclKind::ClassTemplate
                    && self.sema.kind_of(c) == DeclKind::Namespace)
                    .then_some((d, c, s))
            })
        {
            return (Some(d), c, Some(s));
        }
        (None, ns, None)
    }

    /// [temp.friend]/1, [temp.over.link]/6, [namespace.memdef]/3 (WP-3781):
    /// instantiates an unqualified namespace-scope friend class template `t`
    /// into class specialization `record`. Substitutes the template parameter
    /// list, looks up any previous class template declaration in the innermost
    /// enclosing namespace (or a nested unnamed/inline namespace), checks
    /// parameter-list equivalence and default arguments, and builds a new
    /// `ClassTemplateDecl` redeclaration whose lexical context is `record` and
    /// semantic context is that namespace (clang
    /// `TemplateDeclInstantiator::VisitClassTemplateDecl`).
    fn instantiate_unqual_friend_class_template(
        &mut self,
        t: DeclId,
        record: DeclId,
        binding: kiln_ast::FriendBinding,
        loc: Loc,
    ) -> SubstResult<Option<DeclId>> {
        let info = *self.sema.ast.template_info(t).ok_or(SubstFail)?;
        let pat_rec = info.pattern.ok_or(SubstFail)?;
        let pat_node = *self.sema.ast.decls.get(pat_rec);
        let name = pat_node.name();
        let nloc = pat_node.loc();
        let tag_kind = self.sema.ast.decls.record(pat_rec).map_or(TagKind::Struct, |r| r.tag);
        let ns = pat_node.ctx().unwrap_or(self.sema.ast.tu);

        let list = self.friend_head(info.params, None)?;
        self.sema.ast.written_refs.alias_friend_head_refs(info.params, list);
        let depth = self.sema.ast.templates.param_list(list).depth;
        let (prev_tmpl, ns, raw) = if depth == 0 {
            self.find_prev_friend_class_template(ns, name)
        } else {
            (None, ns, None)
        };

        let (prev_pat, prev_t, old, heads_match) = if let Some(pt) = prev_tmpl {
            let prev_pat = self.sema.pattern_of(pt).map(|p| self.sema.ast.latest(p));
            let prev_t = prev_pat.and_then(|p| self.sema.ast.described_template(p)).unwrap_or(pt);
            let old = self
                .sema
                .head_comparable_decl(prev_t)
                .and_then(|d| self.sema.ast.template_info(d))
                .map(|i| i.params);
            let ok = old.is_none_or(|old| self.sema.check_template_heads_match(list, old));
            if ok {
                self.sema.check_template_param_list(DeclKind::ClassTemplate, list, Some(prev_t));
            }
            (prev_pat, Some(prev_t), old, ok)
        } else {
            (None, None, None, true)
        };

        let friend_kind = if !heads_match {
            // Keep mismatched recovery declarations out of `ns`'s lookup table
            // and out of `prev_t`'s redeclaration chain.
            FriendKind::Declared
        } else if let Some(p) = prev_pat {
            if self.sema.visible_to_ordinary(ns, name, p) {
                FriendKind::Declared
            } else {
                FriendKind::Undeclared
            }
        } else {
            FriendKind::Undeclared
        };

        // Declare the friend template and its `FriendDecl` inside the friend's
        // template-head depth, matching the parser (and BMI image validation).
        self.sema.ast.templates.dependent_depth += 1;
        let mut h = DeclHead::new(ns, name, nloc);
        h.lexical = Some(record);
        h.misc = h.misc.with_friend(friend_kind);
        self.sema.mark_pattern_next();
        let d_inst =
            self.sema.builder().record(h, tag_kind, if heads_match { prev_pat } else { None });
        if !heads_match {
            self.sema.invalidate(d_inst);
        }
        let t_inst = self.sema.builder().template_decl(
            DeclKind::ClassTemplate,
            d_inst,
            list,
            if heads_match { prev_t } else { None },
        );
        self.member_link(d_inst, pat_rec);
        if !heads_match {
            self.sema.invalidate(t_inst);
        } else if prev_t.is_some() {
            self.sema.merge_template_defaults(t_inst);
            if let Some(old) = old {
                self.sema.record_inherited_defaults(list, old);
            }
        }
        let fd = self.sema.builder().friend(record, loc, FriendTarget::Decl(t_inst));
        let binding = if depth == 0 {
            // Replaying a friend through its target's namespace loses the
            // original using-shadow there. Keep the pattern's using-declaration
            // when replay finds the same entity, or use the newly found shadow.
            let same = prev_tmpl.is_some_and(|t| Some(self.sema.ast.first(t)) == binding.bound);
            let via = binding
                .via
                .filter(|_| same)
                .or_else(|| raw.and_then(|d| self.sema.ast.shadow_using(d)));
            let rule = self.sema.class_template_friend_namespace_rule(record, via.or(raw));
            kiln_ast::FriendBinding {
                rule,
                bound: heads_match.then_some(t_inst),
                via: heads_match.then_some(via).flatten(),
                introduces: heads_match && prev_t.is_none(),
                deferred_to_instantiation: false,
            }
        } else {
            kiln_ast::FriendBinding { introduces: false, ..binding }
        };
        self.sema.write_friend_binding(fd, binding);
        self.sema.ast.templates.dependent_depth -= 1;

        if heads_match {
            if depth == 0 && prev_t.is_none() {
                self.sema.link_instantiated_pattern_friend_class(t_inst, t);
            }
            let first = self.sema.ast.first(t_inst);
            self.sema.push_friend(first);
        } else {
            self.sema.invalidate(fd);
        }
        Ok(Some(fd))
    }

    /// [temp.over.link]/6, [temp.friend]/1, [temp.constr.decl] for a friend
    /// class template in a class template, deferred from its definition
    /// (where its head is deeper than the target's and may name the enclosing
    /// parameters): the head substituted with this specialization's arguments
    /// must be equivalent to that of `t`'s latest declaration outside a
    /// dependent context (clang's
    /// `TemplateDeclInstantiator::VisitClassTemplateDecl`). For qualified and
    /// enclosing-member friends (where `t` is the target itself rather than a
    /// friend redeclaration), `written_head` carries the friend's own head
    /// from its `FriendForm` row. Returns `(ok, substituted_head)`; a head
    /// whose substitution fails is not compared.
    fn check_friend_class_head(
        &mut self,
        t: DeclId,
        written_head: Option<TemplateParamListId>,
    ) -> (bool, Option<TemplateParamListId>) {
        let latest = self.sema.ast.latest(t);
        let Some(prev) = self.sema.head_comparable_decl(latest) else { return (true, None) };
        let head = |s: &Self, d: DeclId| s.sema.ast.template_info(d).map(|i| i.params);
        let Some(old) = head(self, prev) else { return (true, None) };
        let new = if let Some(h) = written_head {
            h
        } else {
            if prev == t {
                return (true, None);
            }
            let Some(h) = head(self, t) else { return (true, None) };
            h
        };
        if new == old {
            return (true, None);
        }
        let l = *self.sema.ast.templates.param_list(new);
        if self.args.retained_depth(l.depth) != self.sema.ast.templates.param_list(old).depth {
            return (true, None);
        }
        let unsubst = self.friend_constraint_unsubst_range(prev, l.depth);
        let errs_before = self.sema.diags.error_count();
        let list = self.friend_head(new, unsubst).ok();
        let had_err = self.sema.diags.error_count() != errs_before;
        if let Some(list) = list {
            self.sema.note_scratch_head(list);
        }
        if let Some(list) = list.filter(|_| !had_err) {
            let ok = self.sema.check_template_heads_match_against(list, old, prev);
            if ok {
                self.sema.check_template_param_list(DeclKind::ClassTemplate, list, Some(prev));
            }
            // Do not store a failed comparison head (which may carry fake
            // `0x7fff` depths from `unsubst_range`): keep the pattern head.
            return (ok, ok.then_some(list));
        }
        (false, None)
    }

    /// For a friend class template targeting `prev` (a member class template
    /// of a concrete class `ctx`), returns the lexical-only template levels
    /// `sem_levels..head_depth` that belong to enclosing class templates
    /// outside `prev`'s semantic context. Those levels must not be substituted
    /// when checking constraint equivalence against `prev`
    /// (`[temp.over.link]/6`, matching clang's
    /// `AreConstraintExpressionsEqual`, which substitutes only each
    /// declaration's semantic-context arguments; WP-3782).
    fn friend_constraint_unsubst_range(&self, prev: DeclId, head_depth: u16) -> Option<(u16, u16)> {
        let ctx = self.sema.ast.decls.get(prev).ctx()?;
        if self.sema.kind_of(ctx) != DeclKind::CXXRecord
            || self.sema.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX)
        {
            return None;
        }
        let sem_levels = match self.sema.inst.concepts.member_constraints.get(&prev) {
            Some((_, outer))
                if outer.depth() <= self.args.depth()
                    && self.args.levels.iter().zip(&outer.levels).all(|(a, b)| {
                        a.mode == b.mode
                            && self.sema.ast.first(a.assoc) == self.sema.ast.first(b.assoc)
                    }) =>
            {
                outer.depth()
            }
            _ => 0,
        };
        let lo = u16::try_from(sem_levels).ok()?;
        (lo < head_depth).then_some((lo, head_depth))
    }

    /// [temp.friend]/5, [temp.over.link]/6, [dcl.type.elab]/5: when a class
    /// template carrying a member friend class (`template<class T>
    /// [template<...>] friend struct O<T>::In;`) is instantiated to `depth ==
    /// 0`, checks the friend's inner head (or missing/extra inner head) against
    /// the target member class template in `O`'s unique pattern (WP-3744).
    fn check_instantiated_member_friend_class(
        &mut self,
        row: Option<kiln_ast::friend_form::FriendForm>,
        mf: &crate::class::member_friend::MemberFriend,
        nns: kiln_ast::NnsId,
        ty: QualType,
        depth: u16,
        loc: Loc,
    ) -> bool {
        use crate::class::member_friend::MemberFriendClassTarget;
        if depth != 0 {
            return true;
        }
        let Some(row) = row.filter(|r| r.kind == kiln_ast::friend_form::FriendFormKind::Class)
        else {
            return true;
        };
        let inner = self.sema.ast.lists.iter::<TemplateParamListId>(row.heads).nth(1);
        match self.sema.member_friend_class_inst_target(nns, mf.params(), row.name, loc) {
            MemberFriendClassTarget::Template(t) => {
                if let Some(inner) = inner {
                    self.check_friend_class_head(t, Some(inner)).0
                } else {
                    let kw = match self.sema.ast.types.view(ty.ty()) {
                        TypeView::DependentName { keyword, .. } => keyword,
                        _ => TagKeyword::Class,
                    };
                    self.sema.diagnose_member_friend_template_without_head(
                        t,
                        row.name,
                        kw,
                        row.name_loc,
                    );
                    false
                }
            }
            MemberFriendClassTarget::NonTemplate(first) if inner.is_some() => {
                let msg = self
                    .sema
                    .diag(kiln_diag::DiagId::sema_redefinition_different_kind, row.name_loc)
                    .arg(self.sema.decl_name_str(row.name));
                let msg = self.sema.note_prev(msg, first, true);
                self.sema.emit(msg);
                false
            }
            MemberFriendClassTarget::NonTemplate(_) | MemberFriendClassTarget::None => true,
        }
    }

    /// Template parameter list `list` of a friend class template
    /// substituted with its type-constraints and requires-clause
    /// ([`Self::param_list`] keeps those unsubstituted). When
    /// `unsubst_constraints` is `Some((lo, hi))`, levels `lo..hi` are kept
    /// unsubstituted while substituting constraints so lexical-only enclosing
    /// parameters do not falsely match the target's semantic-context arguments.
    pub(crate) fn friend_head(
        &mut self,
        list: TemplateParamListId,
        unsubst_constraints: Option<(u16, u16)>,
    ) -> SubstResult<TemplateParamListId> {
        let sub = self.param_list(list)?;
        let l = *self.sema.ast.templates.param_list(sub);
        let old = self.sema.ast.templates.param_list(list).params;
        let old: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(old).collect();
        let params: Vec<DeclId> = self.sema.ast.lists.iter::<DeclId>(l.params).collect();
        let saved_unsubst = std::mem::replace(&mut self.unsubst_range, unsubst_constraints);
        let res = (|| -> SubstResult<Option<kiln_ast::ExprId>> {
            for (&p, &o) in params.iter().zip(&old) {
                // An unconstrained parameter is diagnosed at its first token.
                if let Some(&b) = self.sema.ast.decls.cold.begin_loc.get(o) {
                    let _ = self.sema.ast.decls.cold.begin_loc.insert(p, b);
                }
                if let Some(&span) = self.sema.templ.decl_type_spans.get(&o) {
                    self.sema.templ.decl_type_spans.insert(p, span);
                }
                if let Some(c) = self.sema.ast.template_parm(p).and_then(|i| i.constraint) {
                    let c = self.expr(c)?;
                    self.sema.builder().set_parm_constraint(p, c);
                }
            }
            l.requires.map(|r| self.constraint_expr(r)).transpose()
        })();
        self.unsubst_range = saved_unsubst;
        let requires = res?;
        if requires == l.requires {
            return Ok(sub);
        }
        Ok(self.sema.builder().template_param_list(
            l.template_loc,
            l.l_angle,
            l.r_angle,
            l.depth,
            &params,
            requires,
        ))
    }
}

/// A parameter of a substituted function type: the declaration `decl`
/// already made, with nothing written but its name and location.
fn subst_param_info(
    name: Option<(Symbol, Loc)>,
    ty: QualType,
    loc: Loc,
    decl: DeclId,
    explicit_object: Option<Loc>,
) -> ParamInfo {
    ParamInfo {
        name,
        ty,
        original_ty: None,
        loc,
        attrs: Vec::new(),
        invalid: false,
        default_arg: DefaultArg::None,
        default_loc: Loc::INVALID,
        range: (loc, loc),
        type_loc: loc,
        type_after: Loc::INVALID,
        ref_loc: Loc::INVALID,
        chunk_loc: Loc::INVALID,
        decl: Some(decl),
        explicit_object,
        array_static: false,
    }
}
