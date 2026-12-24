//! Class template argument deduction ([over.match.class.deduct]) and
//! deduction-guide declarations ([temp.deduct.guide]); spec/sema.md
//! "Class template argument deduction".

use kiln_ast::decl::{Access, DeclFlags, DeclKind, DefinitionBits, FnSpec, ParamData, TagKind};
use kiln_ast::expr::BinaryOp;
use kiln_ast::ids::{ArgListId, TemplateNameId, TemplateParamListId};
use kiln_ast::names::DeclName;
use kiln_ast::types::{
    ArgView, AutoKeyword, ExcSpec, FuncInfo, FuncProto, Nns, Quals, TagKeyword, TemplateArg,
    TemplateName, TypeKind, TypeView,
};
use kiln_ast::{DeclHead, DeclId, ExprId, NnsId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;

use crate::Sema;
use crate::conv;
use crate::declspec::{Chunk, DeclSpec, Declarator};
use crate::init::{Designator, InitItem, InitList, InitValue, Initializer};
use crate::overload::{
    CandidateFailure, CandidateKind, IcsOptions, OverloadCandidateSet, OvlOutcome, SetKind,
};
use crate::templ::args::{LevelMode, MultiLevelArgs};
use crate::templ::deduce::{DeducedArgs, Tdk};
use crate::templ::pack::Expansion;
use crate::templ::stack::FrameKind;
use crate::templ::subst::{DeclOrPack, SubstFail, SubstResult, Substituter};

mod inherit;

/// How the object whose type is a deduced class template specialization
/// is initialized ([over.match.class.deduct]/1, /3).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) enum CtadInit {
    /// `T x(a...)`, `T(a...)`, `new T(a...)`, `T x;`.
    Direct,
    /// `T x{a...}`, `T{a...}`.
    DirectList,
    /// `T x = a;`: explicit guides are not candidates.
    Copy,
    /// `T x = {a...};`: selecting an explicit guide is ill-formed.
    CopyList,
}

/// What an implicit deduction guide was formed from
/// ([over.match.class.deduct]/1, [over.match.best.general]/2.10-2.13).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) enum GuideOrigin {
    /// A non-template constructor, or the hypothetical `C()`.
    Ctor,
    /// A constructor template.
    CtorTemplate,
    /// The copy deduction candidate `C(C<P...>) -> C<P...>`.
    Copy,
    /// The aggregate deduction candidate (P1816).
    Aggregate,
}

/// A guide formed from a guide of a base class template whose
/// constructors a class template inherits ([over.match.class.deduct]/1,
/// P2582; spec/sema-templates.md §6.6.1).
#[derive(Clone, Copy, Debug, kiln_snap::Snap)]
pub(crate) struct InheritedGuide {
    /// The inheriting class template.
    pub(crate) class: DeclId,
    /// The base as written in its base-specifier (`B`).
    pub(crate) base: QualType,
    /// `Some(R)`: the guide's return type is already `CC<R>::type`, and
    /// `R` (the source guide's return type, transformed) is what its
    /// deducibility constraint names. `None`: the return type is `R`,
    /// mapped to `CC<R>::type` when the guide is selected.
    pub(crate) source_ret: Option<QualType>,
}

/// Where an alias guide's deduced template-id failed to form.
enum AliasGuideFailure {
    Arguments,
    DefiningType,
}

/// The signature of an implicit guide being formed.
struct GuideShape<'p> {
    ret: QualType,
    cparams: &'p [DeclId],
    ptys: &'p [QualType],
    variadic: bool,
    explicit: bool,
    /// The dependent depth of the guide's declaration.
    depth: u16,
    /// Not written by the user: false only for an alias template's guide
    /// formed from a user-declared one, which keeps that guide's
    /// precedence over implicit ones ([over.match.best.general]/2.11;
    /// clang `buildDeductionGuide(..., F->isImplicit())`).
    implicit: bool,
}

/// The new template parameters of the guide of a constructor template
/// whose template parameter list is `fl` ([`Sema::ctor_template_guide`]),
/// indices from `offset`.
fn ctad_guide_head(
    s: &mut Substituter<'_, '_, '_>,
    ctx: DeclId,
    fl: kiln_ast::templates::TemplateParamList,
    offset: u16,
) -> SubstResult<Vec<DeclId>> {
    let old: Vec<DeclId> = s.sema.ast.lists.iter::<DeclId>(fl.params).collect();
    let mut new = Vec::with_capacity(old.len());
    for p in old {
        new.push(ctad_redepth_param(s, ctx, p, offset)?);
    }
    Ok(new)
}

/// The type of a guide parameter: constructor parameter type `t`
/// substituted. A function parameter pack stays one (its pack is the
/// re-depthed template parameter pack, or for a member template's
/// constructor, the member's own pack mapped to a one-element expansion
/// of its new pack).
fn ctad_guide_param_ty(
    s: &mut Substituter<'_, '_, '_>,
    t: QualType,
    loc: Loc,
) -> SubstResult<QualType> {
    if let TypeView::PackExpansion { pattern, .. } = s.sema.ast.types.view(t.ty()) {
        match s.expand_type_pattern(pattern, loc, None, false, |s| s.ty(pattern, loc))? {
            Expansion::Unexpanded(x) => Ok(s.sema.ast.types.pack_expansion(x, None)),
            Expansion::Elements(es) if es.len() == 1 => Ok(s.sema.strip_expansion_ty(es[0])),
            Expansion::Elements(_) => Err(SubstFail),
        }
    } else {
        s.ty(t, loc)
    }
}

/// The guide `[explicit] C(params) -> g.ret` of a constructor or
/// constructor template whose parameters are `g.cparams`, `g.ptys` their
/// types as the constructor declares them ([over.match.class.deduct]/1.1).
/// Each type is substituted by `s` only after the constructor's earlier
/// parameters are mapped to the guide's (as instantiated locals), so a
/// type that names an earlier parameter (`C(T t, Arr<sizeof(t.g(1))>*)`,
/// `decltype(t.g(1))`) names the guide's parameter rather than the
/// constructor's, which deduction would look up as a member of the
/// deduced specialization (clang's `ConvertConstructorToDeductionGuideTransform`,
/// `transformFunctionTypeParam`). The mapping stays in `s.locals` for the
/// trailing requires-clause.
fn ctad_ctor_guide_function(
    s: &mut Substituter<'_, '_, '_>,
    ctx: DeclId,
    name: DeclName,
    loc: Loc,
    g: &GuideShape<'_>,
) -> SubstResult<DeclId> {
    // The guide's declared type is the substituted one, set below; until
    // then it is the constructor's.
    let f = s.sema.guide_decl(ctx, name, loc, g);
    let saved = s.sema.ast.templates.dependent_depth;
    s.sema.ast.templates.dependent_depth = u32::from(g.depth);
    let params = (|| {
        let mut ids = Vec::with_capacity(g.ptys.len());
        let mut ptys = Vec::with_capacity(g.ptys.len());
        for (i, (&p, &t)) in g.cparams.iter().zip(g.ptys).enumerate() {
            let ty = ctad_guide_param_ty(s, t, loc)?;
            let np = s.sema.guide_param(f, i, ty, Some(p), loc);
            s.locals.insert(p, DeclOrPack::Decl(np));
            ids.push(np);
            ptys.push(ty);
        }
        Ok::<_, SubstFail>((ids, ptys))
    })();
    s.sema.ast.templates.dependent_depth = saved;
    let (ids, ptys) = params?;
    let fty = s.sema.guide_fn_type(g.ret, &ptys, g.variadic);
    s.sema.ast.decls.set_ty(f, fty);
    let _ = s.sema.builder().set_params(f, &ids);
    Ok(f)
}

/// The explicit-specifier `(explicit, expr)` of a synthesized guide
/// ([over.match.class.deduct]/1, /3): substitutes a dependent `explicit(expr)`
/// into the guide's template parameters and resolves it when it is no longer
/// dependent (`explicit(false)` makes the guide non-explicit; a failing
/// non-dependent condition drops the guide).
fn ctad_guide_explicit(
    s: &mut Substituter<'_, '_, '_>,
    explicit: bool,
    expr: Option<ExprId>,
) -> SubstResult<(bool, Option<ExprId>)> {
    if !explicit {
        return Ok((false, None));
    }
    let Some(e) = expr else {
        return Ok((true, None));
    };
    let x = s.sema.ast.exprs.get(e);
    if !x.is_value_dependent() && !x.is_type_dependent() {
        return Ok((true, Some(e)));
    }
    let e = if s.args.levels.is_empty() && s.locals.is_empty() { e } else { s.expr(e)? };
    match s.sema.resolve_explicit(e) {
        Ok(Some((c, true))) => Ok((true, Some(c))),
        Ok(Some((_, false))) => Ok((false, None)),
        Ok(None) => Ok((true, Some(e))),
        Err(()) => Err(SubstFail),
    }
}

/// The constraints `requires` (the constructor template's head and
/// trailing requires-clauses) substituted, as a conjunction.
fn ctad_guide_requires(
    s: &mut Substituter<'_, '_, '_>,
    requires: [Option<ExprId>; 2],
    loc: Loc,
) -> SubstResult<Option<ExprId>> {
    let mut conj: Option<ExprId> = None;
    for r in requires.into_iter().flatten() {
        let e = s.constraint_expr(r)?;
        conj = Some(match conj {
            Some(l) => s.sema.act_on_constraint_binary(BinaryOp::LAnd, l, e, loc),
            None => e,
        });
    }
    Ok(conj)
}

/// Template parameter `p` of a constructor template, redeclared one
/// level shallower at index `offset + its index` (a template template
/// parameter's own list re-depthed with it), its default argument and
/// type-constraint substituted.
fn ctad_redepth_param(
    s: &mut Substituter<'_, '_, '_>,
    ctx: DeclId,
    p: DeclId,
    offset: u16,
) -> SubstResult<DeclId> {
    let n = *s.sema.ast.decls.get(p);
    let Some(pi) = s.sema.ast.template_parm(p).copied() else { return Err(SubstFail) };
    let depth = s.args.retained_depth(pi.depth);
    let index = pi.index.saturating_add(offset);
    let h = DeclHead::new(ctx, n.name(), n.loc());
    let np = match n.kind() {
        DeclKind::TemplateTypeParm => {
            s.sema.builder().template_type_parm(h, depth, index, pi.pack, pi.typename_kw)
        }
        DeclKind::NonTypeTemplateParm => {
            let t = s.decl_ty(p);
            let ty = s.ty(t, n.loc())?;
            s.sema.builder().non_type_template_parm(h, ty, depth, index, pi.pack)
        }
        DeclKind::TemplateTemplateParm => {
            let Some(inner) = pi.params else { return Err(SubstFail) };
            let il = *s.sema.ast.templates.param_list(inner);
            let olds: Vec<DeclId> = s.sema.ast.lists.iter::<DeclId>(il.params).collect();
            let mut news = Vec::with_capacity(olds.len());
            for q in olds {
                news.push(ctad_redepth_param(s, ctx, q, 0)?);
            }
            let idepth = s.args.retained_depth(il.depth);
            let inner = s.sema.builder().template_param_list(
                il.template_loc,
                il.l_angle,
                il.r_angle,
                idepth,
                &news,
                il.requires,
            );
            let np = s.sema.builder().template_template_parm(
                h,
                inner,
                depth,
                index,
                pi.pack,
                pi.typename_kw,
            );
            s.sema.builder().set_ttp_kind(np, pi.ttp_kind);
            np
        }
        _ => return Err(SubstFail),
    };
    s.locals.insert(p, DeclOrPack::Decl(np));
    if let Some(c) = pi.constraint {
        let c = s.expr(c)?;
        s.sema.builder().set_parm_constraint(np, c);
    }
    if let Some(a) = s.sema.template_default(p) {
        let a = s.template_arg(a, n.loc())?;
        // clang 22 clones an inherited default as inherited, so the
        // guide's printed head omits it (`class _Allocator`).
        if s.sema.clang_compat >= 22 && s.sema.ast.templates.defaults.get(p).is_none() {
            s.sema.inherited_defaults.insert(np, a);
        } else {
            let _ = s.sema.builder().set_template_default(np, a);
        }
    }
    Ok(np)
}

impl Sema<'_, '_> {
    /// The undeduced placeholder `auto`: the declared return type of a
    /// deduction guide before its trailing return type replaces it.
    pub fn plain_auto_type(&mut self) -> QualType {
        self.ast.types.auto_type(AutoKeyword::Auto, None, None, None, false)
    }

    /// True if `d`, named without template arguments outside its own
    /// definition, is a placeholder for a deduced class type
    /// ([dcl.type.class.deduct]/1): a class template, (P1814) an alias
    /// template, or a template template parameter (deduced once its
    /// argument is known; clang's `ClassifyName` makes the same
    /// dependent `DeducedTemplateSpecializationType`).
    pub fn is_ctad_template(&self, d: DeclId) -> bool {
        match self.kind_of(d) {
            DeclKind::ClassTemplate => !self.names_injected_class(d),
            DeclKind::TypeAliasTemplate | DeclKind::TemplateTemplateParm => true,
            _ => false,
        }
    }

    /// True if a class or alias template name (or template template
    /// parameter) `d` alone is a type: its injected-class-name or a CTAD
    /// placeholder.
    pub fn names_class_type(&self, d: DeclId) -> bool {
        matches!(
            self.kind_of(d),
            DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate | DeclKind::TemplateTemplateParm
        )
    }

    /// The undeduced placeholder `X` / `nns::X` for class template `d`
    /// ([dcl.type.class.deduct]), its type-specifier at `locs.0` and the
    /// template name at `locs.1`.
    pub fn ctad_placeholder(
        &mut self,
        d: DeclId,
        nns: Option<NnsId>,
        locs: (Loc, Loc),
    ) -> QualType {
        if locs.0.is_valid() && locs.1.is_valid() {
            let _ = self.templ.ctad_name_locs.insert(locs.0, locs.1);
        }
        let mut name = self.template_name_for(d);
        if let Some(nns) = nns {
            name = self.ast.types.template_name(TemplateName::Qualified {
                nns,
                template_kw: false,
                underlying: name,
            });
        }
        let ty = self.ast.types.deduced_template_specialization(name, None);
        // Before C++17 there is no deduced class type: the template name
        // needs its arguments (clang's parser forms no placeholder,
        // `err_template_missing_args`; WP-1630).
        if self.std < kiln_lex::Std::Cxx17 && locs.0.is_valid() {
            let at = if locs.1.is_valid() { locs.1 } else { locs.0 };
            return self.ctad_misplaced(ty, at, super::ctad_site::Misplaced::MissingArgs);
        }
        ty
    }

    /// A deduction-guide declaration for class template `template`
    /// ([temp.deduct.guide]): a `CXXDeductionGuide` named
    /// `<deduction guide for X>` in the current context, wrapped in a
    /// function template by its template head.
    pub(crate) fn act_on_deduction_guide(
        &mut self,
        ds: &DeclSpec,
        base: QualType,
        d: &Declarator,
        template: DeclId,
    ) -> Option<DeclId> {
        // clang forms the placeholder `X` for the guide's declarator name
        // while parsing it, which fixes the spelling every later deduced
        // `X` type prints with (`TypeContext::deduced_template_specialization`).
        // [dcl.attr.annotation]/1: a deduction guide declares no entity.
        self.reject_annotations_in(&ds.attrs, Some("a deduction guide"));
        self.reject_annotations_in(&d.attrs, Some("a deduction guide"));
        let placeholder_name = self.template_name_for(template);
        let _ = self.ast.types.deduced_template_specialization(placeholder_name, None);
        let sloc = d.special.map_or(d.loc, |(_, l)| l);
        let ty = self.type_for_declarator_at(base, ds.type_loc.unwrap_or(ds.loc), d);
        let mut invalid = ds.invalid || d.invalid || self.is_error_type(ty);
        let Some(Chunk::Function { params, variadic, .. }) = d.chunks.first() else {
            self.templ.cur = None;
            return None;
        };
        if !self.ast.types.is_function(ty) {
            self.templ.cur = None;
            return None;
        }
        let (params, variadic) = (params.clone(), *variadic);
        let mut spec = FnSpec::new().with_variadic(variadic);
        let explicit = ds.explicit.is_some();
        let explicit_value = match (explicit, ds.explicit_expr) {
            (true, Some(e)) => self.explicit_value(e),
            (e, _) => Some(e),
        };
        if explicit && explicit_value != Some(false) {
            spec = spec.with_explicit(true);
        }
        let (ctx, lexical) = self.decl_contexts(d);
        let ctx = self.ast.definition(ctx).unwrap_or(ctx);
        // Checked on the declaration as written; an instantiated guide
        // is not checked again (clang's instantiator does not).
        let written = self.inst.stack.is_empty();
        if !invalid && written && !self.check_guide_scope(ctx, template, sloc) {
            invalid = true;
        }
        let first = self.ast.first(template);
        let name = self.ast.names.deduction_guide(first);
        let (defaults, _) = self.merge_default_args(None, false, &params, true);
        let mut h = DeclHead::new(ctx, name, sloc);
        h.lexical = Some(lexical);
        self.mark_pattern_next();
        let f = self.builder().deduction_guide(h, ty, spec);
        if invalid {
            self.invalidate(f);
        }
        if explicit && let Some(e) = ds.explicit_expr {
            let _ = self.ast.decls.cold.explicit_expr.insert(f, e);
        }
        self.create_params(f, &params, &defaults);
        // clang `ActOnFunctionDeclarator` -> `ProcessDeclAttributes`: a
        // guide is a function a pushed `#pragma clang attribute` selects.
        let mut pushed = Vec::new();
        self.add_pragma_attrs(f, &mut pushed);
        if !pushed.is_empty() {
            self.check_decl_attrs(f, &mut pushed);
        }
        if !pushed.is_empty() {
            let _ = self.builder().attach_attrs(f, &pushed);
        }
        if let Some(r) = d.trailing_requires {
            self.act_on_trailing_requires(f, r);
        }
        self.set_member_access(f);
        let t = self.finish_template_pattern(f);
        if let Some(t) = t {
            if written {
                self.note_function_template_region(t, Some(ds), d);
            }
            self.set_member_access(t);
            if !invalid {
                self.check_guide_deducible(t, f, sloc);
            }
        }
        if !invalid && written {
            let begin = ds.explicit.unwrap_or(sloc);
            self.check_guide_access(f, template, begin);
        }
        if !invalid {
            self.check_guide_redeclaration(ctx, name, t.unwrap_or(f), sloc);
        }
        Some(f)
    }

    /// The scope `c` declares into for [temp.deduct.guide]/3 (clang
    /// `getRedeclContext`): transparent contexts (a linkage
    /// specification, an export declaration) are skipped, an inline
    /// namespace is a scope of its own; reopenings are one scope.
    fn guide_redecl_scope(&self, mut c: DeclId) -> DeclId {
        while matches!(self.kind_of(c), DeclKind::LinkageSpec | DeclKind::Export) {
            c = self.ast.decls.get(c).ctx().unwrap_or(self.ast.tu);
        }
        self.ast.first(c)
    }

    /// [temp.deduct.guide]/3: a deduction guide inhabits the scope its
    /// class template belongs to (clang `err_deduction_guide_wrong_scope`
    /// at the guide's name, the template noted). A guide found through a
    /// using-directive, a using-declaration, the enclosing namespace of
    /// an inline namespace or a derived class is in the wrong scope.
    /// False after the diagnostic (the guide is invalid).
    fn check_guide_scope(&mut self, ctx: DeclId, template: DeclId, loc: Loc) -> bool {
        let Some(tctx) = self.ast.decls.get(template).ctx() else { return true };
        if self.guide_redecl_scope(ctx) == self.guide_redecl_scope(tctx) {
            return true;
        }
        let note = self.diag(DiagId::note_template_decl_here, self.ast.decls.get(template).loc());
        let m = self
            .diag(DiagId::sema_deduction_guide_wrong_scope, loc)
            .arg(self.qualified_decl_name(template))
            .with_note(note);
        self.emit(m);
        false
    }

    /// [temp.deduct.guide]/3: a deduction guide for a member class
    /// template has the template's access (clang
    /// `err_deduction_guide_wrong_access` at the guide's begin `begin`,
    /// noting the template's `template` keyword and the last
    /// access-specifier of the class so far). Only a guide in the
    /// template's own class is checked; one in another scope was
    /// diagnosed by [`Self::check_guide_scope`].
    fn check_guide_access(&mut self, f: DeclId, template: DeclId, begin: Loc) {
        let Some(ctx) = self.ast.decls.get(f).ctx() else { return };
        if self.kind_of(ctx) != DeclKind::CXXRecord {
            return;
        }
        let Some(tctx) = self.ast.decls.get(template).ctx() else { return };
        if self.guide_redecl_scope(ctx) != self.guide_redecl_scope(tctx) {
            return;
        }
        let (ga, ta) =
            (self.ast.decls.get(f).misc().access(), self.ast.decls.get(template).misc().access());
        if ga == ta || ga == Access::None || ta == Access::None {
            return;
        }
        let lexical = self.ast.decls.lexical_ctx(f).unwrap_or(ctx);
        let spec = self
            .ast
            .decls
            .members(lexical)
            .filter(|&m| self.kind_of(m) == DeclKind::AccessSpec)
            .last()
            .map(|m| self.ast.decls.get(m).loc());
        let sel = |a: Access| (a as u8).saturating_sub(1).to_string();
        let tloc =
            self.ast.template_info(template).map_or(self.ast.decls.get(template).loc(), |i| {
                self.ast.templates.param_list(i.params).template_loc
            });
        let mut m = self
            .diag(DiagId::sema_deduction_guide_wrong_access, begin)
            .with_note(self.diag(DiagId::note_deduction_guide_template_access, tloc).arg(sel(ta)));
        if let Some(l) = spec {
            m = m.with_note(self.diag(DiagId::note_deduction_guide_access, l).arg(sel(ga)));
        }
        self.emit(m);
    }

    /// [temp.deduct.guide]/3: two deduction guides of a class template
    /// in one scope shall not have equivalent parameter-declaration-
    /// clauses (clang `CheckDeductionGuideDeclarator` via
    /// `MergeFunctionDecl`): a non-template guide differing only in its
    /// return type cannot be overloaded either (WP-1471).
    fn check_guide_redeclaration(&mut self, ctx: DeclId, name: DeclName, g: DeclId, loc: Loc) {
        let template = self.kind_of(g) == DeclKind::FunctionTemplate;
        let prior: Vec<DeclId> = self.ast.lookup_local(ctx, name).iter().collect();
        for &p in prior.iter().rev() {
            if p == g
                || (self.kind_of(p) == DeclKind::FunctionTemplate) != template
                || !self.equivalent_signatures(p, g)
            {
                continue;
            }
            let ret = |s: &Self, d: DeclId| s.ast.types.canonical(s.fn_ret(d));
            let id = if !template && ret(self, p) != ret(self, g) {
                DiagId::sema_ovl_diff_return_type
            } else {
                DiagId::sema_deduction_guide_redeclared
            };
            // The latest one is noted, a redeclaration diagnosed before
            // included (clang keeps it in the redeclaration chain).
            let m = self.diag(id, loc);
            let m = self.note_prev(m, p, false);
            self.emit(m);
            self.invalidate(g);
            return;
        }
    }

    /// [temp.deduct.guide]/3 (clang `CheckDeductionGuideTemplate`): every
    /// template parameter of deduction-guide template `t` is deducible from
    /// the parameter types of its guide `f`, is a pack, or has a default
    /// argument; otherwise `S(X<T>::m*) -> S<T>` is ill-formed.
    fn check_guide_deducible(&mut self, t: DeclId, f: DeclId, loc: Loc) {
        let params = self.template_params(t);
        let depth = self.template_param_depth(t);
        let ptys: Vec<TemplateArg> = self
            .ast
            .decls
            .function(f)
            .map(|fd| self.ast.lists.iter::<DeclId>(fd.params).collect::<Vec<_>>())
            .unwrap_or_default()
            .into_iter()
            .map(|p| TemplateArg::ty(self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR)))
            .collect();
        let mut d = DeducedArgs::new(depth, params.len());
        // Each parameter type against itself: a parameter in a deduced
        // context binds (to itself), one only in non-deduced contexts
        // ([temp.deduct.type]/5) stays null.
        for &p in &ptys {
            if self.deduce_args(&[p], &[p], true, &mut d, loc) != Tdk::Success {
                return;
            }
        }
        let missing: Vec<DeclId> = params
            .iter()
            .zip(&d.args)
            .filter(|&(&p, a)| {
                matches!(a.view(), ArgView::Null)
                    && !self.is_pack_decl(p)
                    && self.template_default(p).is_none()
            })
            .map(|(&p, _)| p)
            .collect();
        if missing.is_empty() {
            return;
        }
        let mut msg = self
            .diag(DiagId::sema_deduction_guide_not_deducible, loc)
            .arg(u32::from(missing.len() > 1));
        for &m in &missing {
            let note = self
                .diag(DiagId::note_non_deducible_parameter, self.ast.decls.get(m).loc())
                .arg(self.decl_name(m));
            msg = msg.with_note(note);
        }
        self.emit(msg);
        self.invalidate(t);
        self.invalidate(f);
    }

    /// The class template `ty` is an undeduced placeholder for
    /// ([dcl.type.class.deduct]), with its template name as written.
    pub(crate) fn undeduced_ctad(&self, ty: QualType) -> Option<(TemplateNameId, DeclId)> {
        let Some(TypeView::DeducedTemplateSpecialization { name, deduced: None }) =
            self.ast.types.view_if(ty.ty(), TypeKind::DeducedTemplateSpecialization)
        else {
            return None;
        };
        let t = self.ast.types.template_decl(name)?;
        matches!(self.kind_of(t), DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate)
            .then_some((name, t))
    }

    /// The implicit deduction guides of class template `tmpl`
    /// ([over.match.class.deduct]/1.1-1.3): one per constructor of its
    /// definition (or one from a hypothetical `C()`), and the copy
    /// deduction candidate. Formed once per defined template; they are
    /// template decls that join no member list or lookup table. A
    /// diagnostic while forming them notes `name_loc`, the template name
    /// that first needed them (clang `BuildingDeductionGuides`).
    fn implicit_guides(&mut self, tmpl: DeclId, name_loc: Loc) -> Vec<DeclId> {
        let first = self.ast.first(tmpl);
        if let Some(v) = self.templ.ctad_guides.get(&first) {
            return v.clone();
        }
        if !self.push_inst_frame(FrameKind::BuildingDeductionGuides, tmpl, tmpl, name_loc) {
            return Vec::new();
        }
        let out = self.form_implicit_guides(tmpl, first);
        self.pop_inst_frame();
        out
    }

    /// The injected-class-name type `C<P...>` an implicit guide of class
    /// template `owner` returns (and its copy guide takes): clang builds
    /// it once from the first declaration's template parameters, so their
    /// names print (`vector<_Tp, _Alloc>` from `<__fwd/vector.h>`, and
    /// `map<type-parameter-0-0, ...>` from an unnamed `template <class,
    /// class, class, class> class map;`); see
    /// [`Sema::first_injected_params_template`] (clang 22 too).
    fn guide_injected_type(&mut self, owner: DeclId) -> Option<QualType> {
        let own = self
            .pattern_of(owner)
            .and_then(|p| self.first_injected_params_template(p))
            .unwrap_or(owner);
        self.injected_type_of(own)
    }

    /// The type an implicit guide of `owner` names its class with: clang 22
    /// names the injected specialization by its scope (`N::S<T>`,
    /// `Outer<int>::Q<U>`; inline namespaces elided), clang 19 bare.
    fn guide_class_type(&mut self, owner: DeclId, injected: QualType) -> QualType {
        if self.clang_compat < 22 {
            return injected;
        }
        let ctx = self.ast.decls.get(owner).ctx();
        match ctx.and_then(|c| self.scope_nns(c)) {
            Some(nns) => self.ast.types.elaborated(TagKeyword::None, Some(nns), injected),
            None => injected,
        }
    }

    /// The nested-name-specifier that names scope `ctx` from the global
    /// scope as clang's fully-qualified printing does: inline and
    /// anonymous namespaces are elided; a function scope ends it.
    fn scope_nns(&mut self, ctx: DeclId) -> Option<NnsId> {
        let parent = self.ast.decls.get(ctx).ctx();
        match self.kind_of(ctx) {
            DeclKind::Namespace => {
                let prefix = parent.and_then(|p| self.scope_nns(p));
                let first = self.ast.first(ctx);
                let elided = self
                    .ast
                    .decls
                    .namespace(first)
                    .is_some_and(kiln_ast::decl::NamespaceData::is_inline)
                    || self.decl_name_str(self.ast.decls.get(first).name()).is_empty();
                if elided {
                    return prefix;
                }
                Some(self.ast.types.nns(Nns::Namespace { prefix, ns: first }))
            }
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization => {
                let prefix = parent.and_then(|p| self.scope_nns(p));
                let ty = match self.ast.described_template(ctx) {
                    Some(t) => self.injected_type_of(t)?,
                    None => self.class_type(ctx),
                };
                Some(self.ast.types.nns(Nns::Type { prefix, ty, template_kw: false }))
            }
            _ => None,
        }
    }

    /// [`Sema::implicit_guides`] once the frame is pushed.
    fn form_implicit_guides(&mut self, tmpl: DeclId, first: DeclId) -> Vec<DeclId> {
        let Some(pat) = self.pattern_of(tmpl) else { return Vec::new() };
        let def = self.ast.definition(pat);
        // The template decl whose parameters the definition uses.
        let owner = def.and_then(|d| self.ast.described_template(d)).unwrap_or(tmpl);
        let Some(info) = self.ast.template_info(owner).copied() else { return Vec::new() };
        let Some(TypeView::InjectedClassName { injected, .. }) =
            self.guide_injected_type(owner).map(|q| self.ast.types.view(q.ty()))
        else {
            return Vec::new();
        };
        let injected = self.guide_class_type(owner, injected);
        let ctx = self.ast.decls.get(first).ctx().unwrap_or(self.ast.tu);
        let name = self.ast.names.deduction_guide(first);
        let saved = self.ast.templates.dependent_depth;
        let mut out = Vec::new();
        let mut any_ctor = false;
        if let Some(def) = def {
            let members: Vec<DeclId> = self.ast.members(def).collect();
            for m in members {
                let n = self.ast.decls.get(m);
                if n.has(DeclFlags::IMPLICIT) || n.has(DeclFlags::INVALID) {
                    continue;
                }
                match n.kind() {
                    DeclKind::CXXConstructor => {
                        any_ctor = true;
                        let g =
                            self.implicit_guide(ctx, name, injected, info.params, Some(m), n.loc());
                        out.extend(g);
                    }
                    DeclKind::FunctionTemplate
                        if self
                            .pattern_of(m)
                            .is_some_and(|p| self.kind_of(p) == DeclKind::CXXConstructor) =>
                    {
                        any_ctor = true;
                        let g = self.ctor_template_guide(ctx, name, injected, info.params, m, None);
                        out.extend(g);
                    }
                    _ => {}
                }
            }
        }
        // A member template of an instantiated class template ([temp.mem])
        // has no definition of its own until a specialization of it is
        // instantiated; its constructors are those of the original
        // member template's definition, the enclosing arguments
        // substituted.
        let mut member_def = None;
        if def.is_none() && self.inst_template(tmpl) != tmpl {
            let orig = self.inst_template(tmpl);
            member_def = self.pattern_of(orig).and_then(|p| self.ast.definition(p));
            if let Some(od) = member_def {
                let (gs, any) = self.member_ctor_guides(ctx, name, injected, info.params, tmpl, od);
                any_ctor = any;
                out.extend(gs);
            }
        }
        if !any_ctor {
            // clang's `buildSimpleDeductionGuide` sits at the template
            // whose definition this is, like the copy guide.
            let loc = self.ast.decls.get(owner).loc();
            let g = self.implicit_guide(ctx, name, injected, info.params, None, loc);
            if let Some(g) = g
                && (def.is_some() || self.member_guide_constraints(g, tmpl, None))
            {
                out.push(g);
            }
        }
        // [over.match.class.deduct]/1.3: `C(C<T...>) -> C<T...>`.
        let loc = self.ast.decls.get(owner).loc();
        let g = self.copy_guide(ctx, name, injected, info.params, loc);
        let _ = self.templ.ctad_origin.insert(g, GuideOrigin::Copy);
        self.note_class_params(g, None);
        if def.is_some() || self.member_guide_constraints(g, tmpl, None) {
            out.push(g);
        }
        self.ast.templates.dependent_depth = saved;
        if def.is_some() || member_def.is_some() {
            let _ = self.templ.ctad_guides.insert(first, out.clone());
        }
        out
    }

    /// The substitution from the original member template's definition
    /// to `tmpl`, a member template of a class template specialization
    /// with parameters `params`: the enclosing specialization's arguments,
    /// then `tmpl`'s own parameters for the member template's.
    fn member_template_levels(
        &mut self,
        tmpl: DeclId,
        params: TemplateParamListId,
    ) -> MultiLevelArgs {
        let pl = *self.ast.templates.param_list(params);
        let own: Vec<DeclId> = self.ast.lists.iter::<DeclId>(pl.params).collect();
        let mut args = Vec::with_capacity(own.len());
        for &p in &own {
            let a = self.template_param_arg(p);
            let pack = self.ast.template_parm(p).is_some_and(|i| i.pack);
            args.push(if pack { TemplateArg::pack(self.ast.types.arg_list(&[a])) } else { a });
        }
        let args = self.ast.types.arg_list(&args);
        let mut levels = self.base_levels(tmpl);
        levels.push(args, tmpl, LevelMode::Substitute);
        levels
    }

    /// The guides of the non-template constructors of `od`, the
    /// definition of the member template that `tmpl` (a member template
    /// of a class template specialization) was instantiated from: their
    /// parameter types with the enclosing specialization's arguments and
    /// `tmpl`'s own parameters substituted; and the guides of its
    /// constructor templates ([`Sema::ctor_template_guide`]). Also
    /// whether `od` declares a constructor.
    fn member_ctor_guides(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        ret: QualType,
        params: TemplateParamListId,
        tmpl: DeclId,
        od: DeclId,
    ) -> (Vec<DeclId>, bool) {
        let pl = *self.ast.templates.param_list(params);
        let levels = self.member_template_levels(tmpl, params);
        let members: Vec<DeclId> = self.ast.members(od).collect();
        let mut out = Vec::new();
        let mut any_ctor = false;
        let saved = self.ast.templates.dependent_depth;
        self.ast.templates.dependent_depth = u32::from(pl.depth) + 1;
        for m in members {
            let n = *self.ast.decls.get(m);
            if n.has(DeclFlags::IMPLICIT) || n.has(DeclFlags::INVALID) {
                continue;
            }
            match n.kind() {
                DeclKind::CXXConstructor => {}
                DeclKind::FunctionTemplate
                    if self
                        .pattern_of(m)
                        .is_some_and(|p| self.kind_of(p) == DeclKind::CXXConstructor) =>
                {
                    any_ctor = true;
                    let g = self.ctor_template_guide(ctx, name, ret, params, m, Some(&levels));
                    out.extend(g.filter(|&g| self.member_guide_constraints(g, tmpl, Some(m))));
                    continue;
                }
                _ => continue,
            }
            any_ctor = true;
            let g = self.ctor_guide(ctx, name, ret, params, Some(m), &levels, n.loc());
            out.extend(g.filter(|&g| self.member_guide_constraints(g, tmpl, Some(m))));
        }
        self.ast.templates.dependent_depth = saved;
        (out, any_ctor)
    }

    /// Gives implicit guide `g` of `tmpl`, a member template of a class
    /// template specialization, its associated constraints
    /// ([over.match.class.deduct]/1: the class template's and those of
    /// `ctor`, the constructor or constructor template of the original
    /// member template it was formed from). As a written guide's they stay
    /// the original's, checked with the enclosing specialization's levels
    /// outside the guide's own (`ConceptState::member_constraints`,
    /// [temp.constr.decl]/3): the head of `tmpl` keeps the original's
    /// expressions, whose parameters are one level deeper than `g`'s, and
    /// an atom the enclosing arguments make invalid is only unsatisfied
    /// ([temp.constr.atomic]/3). Their pattern is the original member
    /// template or, for a constrained `ctor`, its guide there. False when
    /// that guide cannot be formed.
    fn member_guide_constraints(&mut self, g: DeclId, tmpl: DeclId, ctor: Option<DeclId>) -> bool {
        let orig = self.inst_template(tmpl);
        if orig == tmpl {
            return true;
        }
        let constrained = ctor.filter(|&m| match self.kind_of(m) {
            DeclKind::FunctionTemplate => !self.associated_constraints(m).is_empty(),
            _ => self.ast.templates.trailing_requires.contains(m),
        });
        let pattern = match constrained {
            Some(m) => {
                // Not expected to fail: `m` was found in the definition
                // `pattern_ctor_guide` looks up, whose template has a
                // parameter list, and nothing is substituted. Without the
                // guide its clause is unknown, so `g` is dropped rather than
                // left unconstrained.
                let Some(pg) = self.pattern_ctor_guide(orig, m) else { return false };
                let clause = self
                    .pattern_of(pg)
                    .and_then(|f| self.ast.templates.trailing_requires.get(f).copied());
                if let (Some(f), Some(r)) = (self.pattern_of(g), clause) {
                    let _ = self.ast.templates.trailing_requires.insert(f, r);
                }
                pg
            }
            None => orig,
        };
        if !self.associated_constraints(pattern).is_empty() {
            let levels = self.base_levels(tmpl);
            self.inst.concepts.member_constraints.insert(g, (pattern, levels));
        }
        true
    }

    /// Level 19: clang 19 forms an implicit guide without the
    /// constructor's trailing requires-clause. kiln keeps the clause, but
    /// for the implicit guide `g` of a member template of a class template
    /// specialization takes it away when the enclosing specialization's
    /// arguments make it invalid: the guide is then viable, and the
    /// constructor is not. clang 22 drops the guide. A clause that is valid
    /// and `false` stays, as does one in a constructor template's head,
    /// which clang 19 has too. True when a clause was taken away.
    ///
    /// Nothing is instantiated to find that out: an atomic constraint that
    /// needs a definition not instantiated yet counts as valid, since the
    /// definition may be an error of its own.
    pub(crate) fn drop_ill_formed_ctor_clause(&mut self, g: DeclId) -> bool {
        if self.clang_compat >= 22
            || !matches!(
                self.templ.ctad_origin.get(&g),
                Some(GuideOrigin::Ctor | GuideOrigin::CtorTemplate)
            )
        {
            return false;
        }
        let Some((pat, mut levels)) = self.inst.concepts.member_constraints.get(&g).cloned() else {
            return false;
        };
        let Some(pf) = self.pattern_of(pat).filter(|_| pat != g) else { return false };
        // The constructor itself: the guide's clause also has the one in a
        // constructor template's head, as the left operand
        // ([`Sema::ctor_template_guide`]).
        let Some(ctor) = self.ast.instantiated_from(pf) else { return false };
        if !self.ast.templates.trailing_requires.contains(ctor) {
            return false;
        }
        let Some(mut clause) = self.ast.templates.trailing_requires.get(pf).copied() else {
            return false;
        };
        let head = self
            .ast
            .described_template(ctor)
            .and_then(|t| self.ast.template_info(t))
            .and_then(|i| self.ast.templates.param_list(i.params).requires);
        let mut kept = None;
        if head.is_some() {
            if self.ast.exprs.get(clause).kind() != kiln_ast::expr::ExprKind::BinaryOperator {
                return false;
            }
            let [l, r] = self.ast.exprs.operands(clause);
            (kept, clause) = (Some(l), r);
        }
        levels.push(ArgListId::EMPTY, g, LevelMode::Retain);
        let saved = self.ast.templates.dependent_depth;
        self.ast.templates.dependent_depth = u32::from(self.template_param_depth(pat)) + 1;
        let invalid = self.has_invalid_atom(g, clause, &levels);
        self.ast.templates.dependent_depth = saved;
        if invalid {
            let gf = self.pattern_of(g);
            for f in gf.into_iter().chain([pf]) {
                let clauses = &mut self.ast.templates.trailing_requires;
                let _ = clauses.remove(f);
                if let Some(l) = kept {
                    let _ = clauses.insert(f, l);
                }
            }
        }
        invalid
    }

    /// While a clause is only looked at (`SfinaeState::clause_probe`):
    /// notes that an instantiation was asked for. True then.
    pub(crate) fn clause_probe_stops(&self) -> bool {
        let mut frames = self.inst.sfinae.borrow_mut();
        let probe = frames.iter_mut().find_map(|f| f.clause_probe.as_mut());
        probe.map(|stopped| *stopped = true).is_some()
    }

    /// Whether an answer found now may depend on an instantiation that
    /// [`Sema::clause_probe_stops`] refused: it is not for a cache.
    pub(crate) fn clause_probe_stopped(&self) -> bool {
        self.inst.sfinae.borrow().iter().any(|f| f.clause_probe == Some(true))
    }

    /// The implicit guide of `ctor`, a constructor or constructor template
    /// of member template `orig` of a class template, in that class
    /// template: over the parameters of `orig`, nothing substituted.
    fn pattern_ctor_guide(&mut self, orig: DeclId, ctor: DeclId) -> Option<DeclId> {
        let def = self.pattern_of(orig).and_then(|p| self.ast.definition(p))?;
        let owner = self.ast.described_template(def).unwrap_or(orig);
        let params = self.ast.template_info(owner)?.params;
        let ty = self.guide_injected_type(owner)?;
        let TypeView::InjectedClassName { injected, .. } = self.ast.types.view(ty.ty()) else {
            return None;
        };
        let first = self.ast.first(orig);
        let ctx = self.ast.decls.get(first).ctx().unwrap_or(self.ast.tu);
        let name = self.ast.names.deduction_guide(first);
        // In the class, not at the use: a lambda-expression of the clause
        // stays dependent when the use is an unevaluated operand
        // ([`Sema::substituted_lambda_never_dependent`]).
        self.in_inst_context(def, |s| {
            if s.kind_of(ctor) == DeclKind::FunctionTemplate {
                return s.ctor_template_guide(ctx, name, injected, params, ctor, None);
            }
            let loc = s.ast.decls.get(ctor).loc();
            s.implicit_guide(ctx, name, injected, params, Some(ctor), loc)
        })
    }

    /// The guide `template<P...> [explicit] C(params of ctor) -> C<P...>`
    /// (`ctor` `None`: the hypothetical `C()`), with the constructor's
    /// trailing requires-clause ([over.match.class.deduct]/1.1).
    fn implicit_guide(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        ret: QualType,
        params: TemplateParamListId,
        ctor: Option<DeclId>,
        loc: Loc,
    ) -> Option<DeclId> {
        // Every level is kept: only the constructor's parameters are
        // mapped to the guide's.
        self.ctor_guide(ctx, name, ret, params, ctor, &MultiLevelArgs::new(), loc)
    }

    /// [`Sema::implicit_guide`] with `levels` substituted into the
    /// constructor's parameter types (for a constructor of the original
    /// member template a member template of a class template specialization
    /// is instantiated from, [`Sema::member_ctor_guides`]; its
    /// requires-clause is [`Sema::member_guide_constraints`]'s, as an empty
    /// `levels` substitutes it here). A parameter type or the
    /// requires-clause may name an earlier parameter: it names the guide's
    /// ([`ctad_ctor_guide_function`]).
    #[allow(clippy::too_many_arguments, reason = "the guide's head, as implicit_guide's")]
    fn ctor_guide(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        ret: QualType,
        params: TemplateParamListId,
        ctor: Option<DeclId>,
        levels: &MultiLevelArgs,
        loc: Loc,
    ) -> Option<DeclId> {
        let (cparams, variadic, explicit) = match ctor {
            Some(c) => {
                let fd = self.ast.decls.function(c)?;
                let ps: Vec<DeclId> = self.ast.lists.iter::<DeclId>(fd.params).collect();
                let ty = self.ast.decls.get(c).ty().unwrap_or(QualType::ERROR);
                let variadic = self.ast.types.proto(ty).is_some_and(FuncProto::variadic);
                (ps, variadic, fd.spec.is_explicit())
            }
            None => (Vec::new(), false, false),
        };
        let ptys: Vec<QualType> = cparams
            .iter()
            .map(|&p| self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR))
            .collect();
        let trailing = ctor
            .filter(|_| levels.levels.is_empty())
            .and_then(|c| self.ast.templates.trailing_requires.get(c).copied());
        let explicit_expr = ctor.and_then(|c| self.ast.decls.cold.explicit_expr.get(c).copied());
        let depth = self.ast.templates.param_list(params).depth + 1;
        let saved = self.ast.templates.dependent_depth;
        self.ast.templates.dependent_depth = u32::from(depth);
        let built = (|| {
            let mut s = Substituter::for_guide(self, levels);
            let (explicit, explicit_expr) = ctad_guide_explicit(&mut s, explicit, explicit_expr)?;
            let shape = GuideShape {
                ret,
                cparams: &cparams,
                ptys: &ptys,
                variadic,
                explicit,
                depth,
                implicit: true,
            };
            let f = ctad_ctor_guide_function(&mut s, ctx, name, loc, &shape)?;
            let req = ctad_guide_requires(&mut s, [None, trailing], loc)?;
            Ok::<_, SubstFail>((f, req, explicit, explicit_expr))
        })();
        self.ast.templates.dependent_depth = saved;
        let (f, requires, explicit, explicit_expr) = built.ok()?;
        if explicit && let Some(e) = explicit_expr {
            let _ = self.ast.decls.cold.explicit_expr.insert(f, e);
        }
        if let Some(c) = ctor {
            self.ast.templates.set_instantiated_from(f, c);
        }
        if let Some(r) = requires {
            let _ = self.ast.templates.trailing_requires.insert(f, r);
        }
        let g = self.builder().detached_template_decl(DeclKind::FunctionTemplate, f, params);
        let _ = self.templ.ctad_origin.insert(g, GuideOrigin::Ctor);
        self.note_class_params(g, None);
        Some(g)
    }

    /// Records the leading parameters of implicit guide `g` that represent
    /// the class template's: `n`, or all of them
    /// ([`TemplState::ctad_class_params`](super::TemplState)).
    fn note_class_params(&mut self, g: DeclId, n: Option<u32>) {
        let n = n.or_else(|| {
            let info = self.ast.template_info(g)?;
            let len = self
                .ast
                .lists
                .iter::<DeclId>(self.ast.templates.param_list(info.params).params)
                .count();
            u32::try_from(len).ok()
        });
        if let Some(n) = n.filter(|&n| n > 0) {
            let _ = self.templ.ctad_class_params.insert(g, n);
        }
    }

    /// The implicit guide of constructor template `ft`
    /// ([over.match.class.deduct]/1.1): its template parameters are the
    /// class template's (`class_params`) followed by the constructor
    /// template's, re-depthed to the class template's level and
    /// renumbered after it; its associated constraints are the class
    /// template's and the constructor template's.
    ///
    /// `member`: for a member template of a class template
    /// specialization ([`Sema::member_ctor_guides`]), the levels that
    /// substitute the enclosing arguments and map the original member's
    /// parameters to `class_params`; `ft` is then the original member's
    /// constructor template, and the requires-clauses are
    /// [`Sema::member_guide_constraints`]'s.
    fn ctor_template_guide(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        ret: QualType,
        class_params: TemplateParamListId,
        ft: DeclId,
        member: Option<&MultiLevelArgs>,
    ) -> Option<DeclId> {
        let ctor = self.pattern_of(ft)?;
        let finfo = self.ast.template_info(ft).copied()?;
        let cl = *self.ast.templates.param_list(class_params);
        let fl = *self.ast.templates.param_list(finfo.params);
        let class_ps: Vec<DeclId> = self.ast.lists.iter::<DeclId>(cl.params).collect();
        let n = u16::try_from(class_ps.len()).ok()?;
        let levels = if let Some(member) = member {
            // The constructor template's level stays, renumbered to the
            // depth of `class_params` (every level outside it is
            // substituted or retained by `member`).
            if usize::from(fl.depth) != member.depth() {
                return None;
            }
            let mut levels = member.clone();
            levels.push(ArgListId::EMPTY, ft, LevelMode::Retain);
            levels
        } else {
            if fl.depth != cl.depth + 1 {
                return None;
            }
            // The outer levels and the constructor template's stay; the
            // class template's level is "substituted" by undeduced (null)
            // arguments, which keep its parameters, so the constructor
            // template's level becomes the class template's
            // ([`MultiLevelArgs::retained_depth`]).
            let mut levels = MultiLevelArgs::new();
            for _ in 0..cl.depth {
                levels.push(ArgListId::EMPTY, ft, LevelMode::Retain);
            }
            let nulls = vec![TemplateArg::NULL; class_ps.len()];
            let nulls = self.ast.types.arg_list(&nulls);
            levels.push(nulls, ft, LevelMode::Substitute);
            levels.push(ArgListId::EMPTY, ft, LevelMode::Retain);
            levels
        };
        let fd = self.ast.decls.function(ctor)?;
        let cparams: Vec<DeclId> = self.ast.lists.iter::<DeclId>(fd.params).collect();
        let cty = self.ast.decls.get(ctor).ty().unwrap_or(QualType::ERROR);
        let variadic = self.ast.types.proto(cty).is_some_and(FuncProto::variadic);
        let explicit = fd.spec.is_explicit();
        let loc = self.ast.decls.get(ft).loc();
        let ptys: Vec<QualType> = cparams
            .iter()
            .map(|&p| self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR))
            .collect();
        let trailing = self.ast.templates.trailing_requires.get(ctor).copied();
        let explicit_expr = self.ast.decls.cold.explicit_expr.get(ctor).copied();
        let saved = self.ast.templates.dependent_depth;
        self.ast.templates.dependent_depth = u32::from(cl.depth) + 1;
        let built = (|| {
            let mut s = Substituter::for_guide(self, &levels);
            let new_ps = ctad_guide_head(&mut s, ctx, fl, n)?;
            let mut all = class_ps;
            all.extend(new_ps);
            let list = s.sema.builder().template_param_list(
                fl.template_loc,
                fl.l_angle,
                fl.r_angle,
                cl.depth,
                &all,
                cl.requires,
            );
            let (explicit, explicit_expr) = ctad_guide_explicit(&mut s, explicit, explicit_expr)?;
            let shape = GuideShape {
                ret,
                cparams: &cparams,
                ptys: &ptys,
                variadic,
                explicit,
                depth: cl.depth + 1,
                implicit: true,
            };
            // The constructor's parameters map to the guide's, for the
            // later parameter types and the trailing requires-clause.
            let f = ctad_ctor_guide_function(&mut s, ctx, name, loc, &shape)?;
            let clauses = if member.is_some() { [None, None] } else { [fl.requires, trailing] };
            let req = ctad_guide_requires(&mut s, clauses, loc)?;
            Ok::<_, SubstFail>((list, f, req, explicit, explicit_expr))
        })();
        self.ast.templates.dependent_depth = saved;
        let (list, f, requires, explicit, explicit_expr) = built.ok()?;
        if explicit && let Some(e) = explicit_expr {
            let _ = self.ast.decls.cold.explicit_expr.insert(f, e);
        }
        self.ast.templates.set_instantiated_from(f, ctor);
        if let Some(r) = requires {
            let _ = self.ast.templates.trailing_requires.insert(f, r);
        }
        let g = self.builder().detached_template_decl(DeclKind::FunctionTemplate, f, list);
        let _ = self.templ.ctad_origin.insert(g, GuideOrigin::CtorTemplate);
        self.note_class_params(g, Some(u32::from(n)));
        Some(g)
    }

    /// The implicit `CXXDeductionGuide` `[explicit] C(ptys...) -> ret`,
    /// its parameters copied from the constructor's `cparams` (names and
    /// default arguments; [over.match.class.deduct]/1.1).
    fn guide_function(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        loc: Loc,
        g: &GuideShape<'_>,
    ) -> DeclId {
        let f = self.guide_decl(ctx, name, loc, g);
        let saved = self.ast.templates.dependent_depth;
        self.ast.templates.dependent_depth = u32::from(g.depth);
        let ids: Vec<DeclId> = g
            .ptys
            .iter()
            .enumerate()
            .map(|(i, &ty)| self.guide_param(f, i, ty, g.cparams.get(i).copied(), loc))
            .collect();
        let _ = self.builder().set_params(f, &ids);
        self.ast.templates.dependent_depth = saved;
        f
    }

    /// The function type `ret(ptys...)` of an implicit guide.
    fn guide_fn_type(&mut self, ret: QualType, ptys: &[QualType], variadic: bool) -> QualType {
        let info = FuncInfo::new().with_trailing_return(true).with_variadic(variadic);
        self.ast.types.function(ret, ptys, info, ExcSpec::None)
    }

    /// The implicit `CXXDeductionGuide` of shape `g`, without parameters.
    fn guide_decl(&mut self, ctx: DeclId, name: DeclName, loc: Loc, g: &GuideShape<'_>) -> DeclId {
        let fty = self.guide_fn_type(g.ret, g.ptys, g.variadic);
        let mut h = DeclHead::new(ctx, name, loc);
        if g.implicit {
            h.flags = DeclFlags::IMPLICIT;
        }
        let spec = FnSpec::new().with_variadic(g.variadic).with_explicit(g.explicit);
        let saved = self.ast.templates.dependent_depth;
        self.ast.templates.dependent_depth = u32::from(g.depth);
        self.ast.templates.pattern_next = true;
        let f = self.builder().deduction_guide(h, fty, spec);
        self.ast.templates.dependent_depth = saved;
        f
    }

    /// Parameter `i` of guide `f`, of type `ty`, copied from constructor
    /// parameter `cparam` (its name and whether it has a default
    /// argument), or unnamed.
    fn guide_param(
        &mut self,
        f: DeclId,
        i: usize,
        ty: QualType,
        cparam: Option<DeclId>,
        loc: Loc,
    ) -> DeclId {
        // The aggregate deduction candidate has no constructor
        // parameters to copy: its parameters are unnamed.
        let (pname, ploc, data) = match cparam {
            Some(p) => {
                let pn = *self.ast.decls.get(p);
                (pn.name(), pn.loc(), self.ast.decls.param(p).copied())
            }
            None => (DeclName::EMPTY, loc, None),
        };
        let flags = match data {
            Some(d) => d.flags & !ParamData::DEFAULT_ARG_PENDING,
            None if matches!(self.ast.types.view(ty.ty()), TypeView::PackExpansion { .. }) => {
                ParamData::PACK
            }
            None => 0,
        };
        let idx = u16::try_from(i).unwrap_or(u16::MAX);
        let np = self.builder().param(f, pname, ploc, ty, idx, flags);
        // A constructor parameter's default argument makes the guide's
        // parameter have one too, but its value is never used by
        // deduction: the guide gets a placeholder of the parameter's
        // type, not the constructor's expression (which names the
        // constructor's, not the guide's, template parameters; clang's
        // `transformFunctionTypeParam` builds the same `OpaqueValueExpr`).
        if let Some(d) = data
            && (d.default_arg.is_some() || d.flags & ParamData::DEFAULT_ARG_PENDING != 0)
        {
            let ph = self.guide_default_placeholder(ty, ploc);
            let _ = self.ast.decls.set_default_arg(np, ph);
        }
        np
    }

    /// The default argument of a guide parameter of type `ty`: a
    /// source-less `OpaqueValueExpr` (printed `<null expr>`).
    pub(crate) fn guide_default_placeholder(&mut self, ty: QualType, loc: Loc) -> ExprId {
        let vc = if self.ast.types.is_reference(ty) {
            kiln_ast::expr::ValueCategory::LValue
        } else {
            kiln_ast::expr::ValueCategory::PRValue
        };
        self.builder().opaque_value_of(ty, vc, loc)
    }

    /// The copy deduction candidate `template<P...> C(C<P...>) -> C<P...>`.
    fn copy_guide(
        &mut self,
        ctx: DeclId,
        name: DeclName,
        ret: QualType,
        params: TemplateParamListId,
        loc: Loc,
    ) -> DeclId {
        let info = FuncInfo::new().with_trailing_return(true);
        let fty = self.ast.types.function(ret, &[ret], info, ExcSpec::None);
        let mut h = DeclHead::new(ctx, name, loc);
        h.flags = DeclFlags::IMPLICIT;
        self.ast.templates.dependent_depth = 1;
        self.ast.templates.pattern_next = true;
        let f = self.builder().deduction_guide(h, fty, FnSpec::new());
        let p = self.builder().param(f, DeclName::EMPTY, loc, ret, 0, 0);
        let _ = self.builder().set_params(f, &[p]);
        self.ast.templates.dependent_depth = 0;
        self.builder().detached_template_decl(DeclKind::FunctionTemplate, f, params)
    }

    /// The aggregate deduction candidate of class template `tmpl` for
    /// initializer `init` ([over.match.class.deduct]/1.5-1.8, P1816):
    /// `template<P...> C(T1, ..., Tn) -> C<P...>`, where `Ti` is the
    /// declared type of the element `xi` initializes. `None` when C is
    /// not a defined aggregate, the initializer is not a non-empty
    /// braced-init-list or parenthesized expression-list, or some `xi`
    /// initializes no element.
    fn aggregate_guide(&mut self, tmpl: DeclId, init: &Initializer) -> Option<DeclId> {
        let pat = self.pattern_of(tmpl)?;
        // A member template of a class template specialization
        // (`A<int>::B`, [temp.mem]) has no definition of its own until one
        // of its specializations is instantiated: its elements are those
        // of the original member template's definition, the enclosing
        // arguments substituted (as its constructors' guides,
        // [`Sema::member_ctor_guides`]).
        let (def, member) = match self.ast.definition(pat) {
            Some(d) => (d, false),
            None if self.inst_template(tmpl) != tmpl => {
                let orig = self.inst_template(tmpl);
                (self.pattern_of(orig).and_then(|p| self.ast.definition(p))?, true)
            }
            None => return None,
        };
        let bits = self.ast.decls.record(def).map(|x| x.defn).unwrap_or_default();
        if !bits.contains(DefinitionBits::AGGREGATE) {
            return None;
        }
        let mut ptys = Vec::new();
        match init {
            Initializer::List(l) if !l.items.is_empty() => {
                let mut pos = 0;
                self.agg_elements(def, &l.items, &mut pos, true, &mut ptys)?;
                if pos != l.items.len() {
                    return None;
                }
            }
            Initializer::Paren(es, ..) if !es.is_empty() => {
                // No brace elision and no designators in a parenthesized
                // list ([over.match.class.deduct]/1.6).
                let items: Vec<InitItem> = es
                    .iter()
                    .map(|&e| InitItem {
                        designator: Vec::new(),
                        value: match self.braced_args.iter().find(|(x, _)| *x == e) {
                            Some((_, l)) => InitValue::List(l.clone()),
                            None => InitValue::Expr(e),
                        },
                    })
                    .collect();
                let mut pos = 0;
                self.agg_elements(def, &items, &mut pos, true, &mut ptys)?;
                if pos != items.len() {
                    return None;
                }
            }
            _ => return None,
        }
        let first = self.ast.first(tmpl);
        let owner = if member { tmpl } else { self.ast.described_template(def).unwrap_or(tmpl) };
        let info = self.ast.template_info(owner).copied()?;
        if member {
            let levels = self.member_template_levels(tmpl, info.params);
            let saved = self.ast.templates.dependent_depth;
            let depth = self.ast.templates.param_list(info.params).depth;
            self.ast.templates.dependent_depth = u32::from(depth) + 1;
            let loc = self.ast.decls.get(tmpl).loc();
            let r = (|| {
                let mut s = Substituter::for_guide(self, &levels);
                let mut out = Vec::with_capacity(ptys.len());
                for &t in &ptys {
                    // A trailing pack expansion element stays one, as a
                    // constructor's pack parameter does.
                    out.push(ctad_guide_param_ty(&mut s, t, loc)?);
                }
                Ok::<_, SubstFail>(out)
            })();
            self.ast.templates.dependent_depth = saved;
            ptys = r.ok()?;
        }
        let Some(TypeView::InjectedClassName { injected, .. }) =
            self.guide_injected_type(owner).map(|q| self.ast.types.view(q.ty()))
        else {
            return None;
        };
        let injected = self.guide_class_type(owner, injected);
        let ctx = self.ast.decls.get(first).ctx().unwrap_or(self.ast.tu);
        let name = self.ast.names.deduction_guide(first);
        let loc = self.ast.decls.get(owner).loc();
        let depth = self.ast.templates.param_list(info.params).depth + 1;
        let shape = GuideShape {
            ret: injected,
            cparams: &[],
            ptys: &ptys,
            variadic: false,
            explicit: false,
            depth,
            implicit: true,
        };
        let saved = self.ast.templates.dependent_depth;
        let f = self.guide_function(ctx, name, loc, &shape);
        self.ast.templates.dependent_depth = saved;
        let g = self.builder().detached_template_decl(DeclKind::FunctionTemplate, f, info.params);
        let _ = self.templ.ctad_origin.insert(g, GuideOrigin::Aggregate);
        self.note_class_params(g, None);
        if member && !self.member_guide_constraints(g, tmpl, None) {
            return None;
        }
        Some(g)
    }

    /// The parameter types of the aggregate deduction candidate for the
    /// elements of class `def` that `items[*pos..]` initialize
    /// ([over.match.class.deduct]/1.5): bases then fields, brace elision
    /// assumed only for a non-dependent sub-aggregate or an array whose
    /// bound is not value-dependent. `braced` is false inside an elided
    /// sub-aggregate, where a designator or an excess clause ends it.
    /// `None` when some clause initializes no element.
    fn agg_elements(
        &mut self,
        def: DeclId,
        items: &[InitItem],
        pos: &mut usize,
        braced: bool,
        out: &mut Vec<QualType>,
    ) -> Option<()> {
        let bases: Vec<(QualType, bool)> =
            self.ast.decls.bases(def, &self.ast.lists).map(|b| (b.ty, b.pack_expansion)).collect();
        let fields = self.init_fields(def);
        let union = self.ast.decls.record(def).is_some_and(|x| x.tag == TagKind::Union);
        let nb = bases.len();
        let total = nb + fields.len();
        let mut cur = 0usize;
        let mut done_union = false;
        while *pos < items.len() {
            let item = &items[*pos];
            if let Some(d) = item.designator.first() {
                if !braced {
                    break;
                }
                let Designator::Field(name, ..) = *d else { return None };
                if item.designator.len() > 1 {
                    return None;
                }
                let idx = fields
                    .iter()
                    .position(|&f| self.ast.decls.get(f).name().as_ident() == Some(name))?;
                cur = nb + idx;
            } else if union && done_union {
                cur = total;
            }
            if cur >= total {
                return if braced { None } else { Some(()) };
            }
            if cur < nb && bases[cur].1 {
                // A pack expansion element: when trailing, its parameter
                // pack takes every remaining clause ([over.match.class.
                // deduct]/1.7). One that is not trailing corresponds to
                // no clause (/1.8: its pack is deduced empty).
                if cur + 1 != total {
                    cur += 1;
                    continue;
                }
                if !braced || items[*pos..].iter().any(|i| !i.designator.is_empty()) {
                    return None;
                }
                let pack = self.ast.types.pack_expansion(bases[cur].0, None);
                out.push(pack);
                *pos = items.len();
                return Some(());
            }
            let ety = if cur < nb {
                bases[cur].0
            } else {
                self.ast.decls.get(fields[cur - nb]).ty().unwrap_or(QualType::ERROR)
            };
            self.agg_element(ety, items, pos, out)?;
            cur += 1;
            done_union = union;
        }
        Some(())
    }

    /// The parameter type(s) for element type `ety` initialized by
    /// `items[*pos]` (and, under brace elision, the clauses after it).
    fn agg_element(
        &mut self,
        ety: QualType,
        items: &[InitItem],
        pos: &mut usize,
        out: &mut Vec<QualType>,
    ) -> Option<()> {
        let is_array = self.ast.types.is_array(ety);
        match items[*pos].value {
            // [over.match.class.deduct]/1.6.1: an array element initialized
            // by a braced-init-list is an rvalue reference to its type.
            InitValue::List(_) => {
                *pos += 1;
                out.push(if is_array { self.ast.types.rvalue_ref_to(ety) } else { ety });
            }
            InitValue::Expr(e) => {
                let elem = self.ast.types.element(ety);
                let string = is_array
                    && self.string_lit_of(e).is_some()
                    && elem.is_some_and(|t| self.ast.types.is_dependent(t) || self.is_char_type(t));
                if string {
                    // /1.6.2: by a string literal, an lvalue reference to
                    // its const-qualified type.
                    *pos += 1;
                    let c = self.ast.types.qualify(ety, Quals::CONST);
                    out.push(self.ast.types.lvalue_ref_to(c));
                } else if self.agg_elides(ety, e) {
                    if is_array {
                        let elem = elem.unwrap_or(QualType::ERROR);
                        let bound = self.ast.types.array_size(ety).unwrap_or(0);
                        let mut k = 0u64;
                        while k < bound && *pos < items.len() && items[*pos].designator.is_empty() {
                            self.agg_element(elem, items, pos, out)?;
                            k += 1;
                        }
                    } else {
                        let r = self.ast.types.as_record(ety)?;
                        let d = self.ast.definition(r)?;
                        self.agg_elements(d, items, pos, false, out)?;
                    }
                } else {
                    *pos += 1;
                    out.push(ety);
                }
            }
        }
        Some(())
    }

    /// Whether clause `e` initializing an element of type `ety` takes
    /// brace elision for deduction: never for a dependent non-array type
    /// or an array with a value-dependent bound; otherwise as
    /// [dcl.init.aggr]/16 (`Sema::init_element`).
    fn agg_elides(&mut self, ety: QualType, e: ExprId) -> bool {
        if self.ast.types.is_array(ety) {
            return self.ast.types.array_size(ety).is_some();
        }
        if self.ast.types.is_dependent(ety) {
            return false;
        }
        let Some(r) = self.ast.types.as_record(ety) else { return false };
        let ety_e = self.ast.exprs.get(e).ty();
        self.is_aggregate(ety)
            && !self.is_error_type(ety_e)
            && self.ast.types.as_record(ety_e).is_none_or(|x| {
                self.ast.first(x) != self.ast.first(r) && !conv::is_derived_from(self, x, r)
            })
    }

    /// The user-declared deduction guides of class template `tmpl`
    /// ([temp.deduct.guide]/3: declared in its scope).
    /// The guides of class or alias template `tmpl` for initializer
    /// `init`: a class template's implicit guides, its aggregate
    /// deduction candidate when it has no deduction-guides
    /// ([over.match.class.deduct]/1.5), and its deduction-guides; an
    /// alias template's are those of the template its defining-type-id
    /// names, transformed ([over.match.class.deduct]/3). `None` for an
    /// alias template whose defining-type-id names no class or alias
    /// template specialization.
    fn ctad_guides(
        &mut self,
        tmpl: DeclId,
        init: Option<&Initializer>,
        level: u32,
        name_loc: Loc,
    ) -> Option<Vec<DeclId>> {
        if self.kind_of(tmpl) == DeclKind::TypeAliasTemplate {
            let (target, rhs) = self.alias_ctad_target(tmpl)?;
            if level > 64 {
                return Some(Vec::new());
            }
            let mut inner = self.ctad_guides(target, init, level + 1, name_loc)?;
            // An inherited constructor's guide whose return type is still
            // the base's specialization (§6.6.1) cannot be transformed.
            inner.retain(|&g| !self.is_late_inherited_guide(g));
            let mut out = Vec::with_capacity(inner.len());
            for g in inner {
                let Some(ng) = self.alias_guide(tmpl, rhs, g, name_loc) else { continue };
                // P2582: a guide formed from an inherited constructor's
                // stays one ([over.match.best.general]/2.10).
                if ng != g
                    && let Some(&ig) = self.templ.ctad_inherited.get(&g)
                {
                    let _ = self.templ.ctad_inherited.insert(ng, ig);
                }
                out.push(ng);
            }
            return Some(out);
        }
        let mut guides = self.implicit_guides(tmpl, name_loc);
        let user = self.user_guides(tmpl);
        // [over.match.class.deduct]/1.5: only when C has no
        // deduction-guides.
        if user.is_empty()
            && let Some(init) = init
            && let Some(g) = self.aggregate_guide(tmpl, init)
        {
            guides.push(g);
        }
        guides.extend(user);
        // P2582: the guides of the constructors `tmpl` inherits.
        let inherited = self.inherited_guides(tmpl, level, name_loc);
        guides.extend(inherited);
        Some(guides)
    }

    /// The class or alias template named by the defining-type-id of
    /// alias template `alias` and that type, when it is a
    /// simple-template-id ([over.match.class.deduct]/3).
    fn alias_ctad_target(&self, alias: DeclId) -> Option<(DeclId, QualType)> {
        let pat = self.ast.template_info(alias)?.pattern?;
        let mut rhs = self.ast.decls.typedef(pat)?.underlying;
        while let TypeView::Elaborated { named, .. } = self.ast.types.view(rhs.ty()) {
            rhs = named;
        }
        if !rhs.quals().is_empty() {
            return None;
        }
        let TypeView::TemplateSpecialization { name, .. } = self.ast.types.view(rhs.ty()) else {
            return None;
        };
        let t = self.ast.types.template_decl(name)?;
        matches!(self.kind_of(t), DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate)
            .then_some((t, rhs))
    }

    /// Deduces the parameters of `alias` (or a class template with
    /// inherited constructors) by matching its written type against `ty`.
    fn alias_guide_arguments(
        &mut self,
        alias: DeclId,
        rhs: QualType,
        ty: QualType,
    ) -> Option<(Vec<DeclId>, DeducedArgs)> {
        use crate::templ::deduce::TdfFlags;
        let head = self.head_template(alias);
        let params = self.template_params(head);
        let mut deduced = DeducedArgs::new(self.template_param_depth(head), params.len());
        deduced.loc = self.ast.decls.get(alias).loc();
        (self.deduce(rhs, ty, TdfFlags::NONE, &mut deduced) == Tdk::Success)
            .then_some((params, deduced))
    }

    /// The shape check for a class template's inherited constructor guides.
    /// This can run on a dependent base before a candidate exists.
    pub(crate) fn alias_deducible(&mut self, alias: DeclId, rhs: QualType, ty: QualType) -> bool {
        self.alias_guide_arguments(alias, rhs, ty).is_some_and(|(params, deduced)| {
            deduced.args.iter().zip(params).all(|(a, p)| {
                !matches!(a.view(), ArgView::Null)
                    || self.is_pack_decl(p)
                    || self.template_default(p).is_some()
            })
        })
    }

    /// Checks [over.match.class.deduct]/3's deducibility constraint once the
    /// candidate returns a concrete type. Matching the alias's defining
    /// type is only the deduction step. The deduced template-id must also
    /// accept omitted arguments, satisfy constraints, and instantiate its
    /// written defining type (including any alias it names).
    pub(super) fn check_alias_guide_deducibility(
        &mut self,
        alias: DeclId,
        rhs: QualType,
        ty: QualType,
        guide: Option<DeclId>,
        loc: Loc,
    ) -> Result<(), Option<Box<Diag>>> {
        if self.kind_of(alias) != DeclKind::TypeAliasTemplate {
            return self.alias_deducible(alias, rhs, ty).then_some(()).ok_or(None);
        }
        let template = guide
            .and_then(|g| self.ast.spec_info(g).map(|(_, info)| info.template))
            .unwrap_or(alias);
        let result = self.in_sfinae(FrameKind::DeducedArgSubstitution, template, None, loc, |s| {
            s.with_written_alias_guide(alias, guide, |s| {
                s.instantiate_deduced_alias(alias, rhs, ty, loc)
            })
        });
        match result {
            Some((Ok(()), Ok(()))) => Ok(()),
            Some((Err(AliasGuideFailure::DefiningType), Err(Some(diag))))
                if diag.id() != Some(DiagId::sema_template_constraints_not_satisfied) =>
            {
                Err(Some(Box::new(diag)))
            }
            _ => Err(None),
        }
    }

    /// Fills undeduced arguments in declaration order, then forms the
    /// explicit alias template-id with the normal argument and RHS checks.
    fn instantiate_deduced_alias(
        &mut self,
        alias: DeclId,
        rhs: QualType,
        ty: QualType,
        loc: Loc,
    ) -> Result<(), AliasGuideFailure> {
        let (params, mut deduced) =
            self.alias_guide_arguments(alias, rhs, ty).ok_or(AliasGuideFailure::Arguments)?;
        for (i, p) in params.into_iter().enumerate() {
            if !matches!(deduced.args[i].view(), ArgView::Null) {
                continue;
            }
            deduced.args[i] = if self.is_pack_decl(p) {
                TemplateArg::pack(ArgListId::EMPTY)
            } else {
                let default = self.template_default(p).ok_or(AliasGuideFailure::Arguments)?;
                self.default_template_arg_from(
                    kiln_ast::written_refs::SpellingRest::Deduced,
                    alias,
                    deduced.depth,
                    p,
                    default,
                    loc,
                    &deduced.args[..i],
                )
                .map_err(|()| AliasGuideFailure::Arguments)?
            };
        }
        // The deduction list has one slot per parameter. The ordinary
        // template-id helper expects the arguments of a pack separately.
        let mut written = Vec::new();
        for arg in deduced.args {
            match arg.view() {
                ArgView::Pack(args) => written.extend_from_slice(self.ast.types.args(args)),
                _ => written.push(arg),
            }
        }
        let name = self.ast.types.template_name_of(alias);
        self.alias_template_type(name, alias, &written, &[], loc)
            .map(|_| ())
            .map_err(|()| AliasGuideFailure::DefiningType)
    }

    /// Alias deducibility constraints inherited by guide `g`, then its
    /// own constraint: [over.match.class.deduct]/3 puts them in that order.
    pub(super) fn alias_guide_constraints(&self, mut g: DeclId) -> Vec<(DeclId, QualType)> {
        let mut constraints = Vec::new();
        while let Some(&(alias, rhs)) = self.templ.ctad_alias.get(&g) {
            constraints.push((alias, rhs));
            let Some(source) = self.pattern_of(g).and_then(|p| self.ast.instantiated_from(p))
            else {
                break;
            };
            if self.kind_of(source) != DeclKind::CXXDeductionGuide {
                break;
            }
            let Some(template) = self.ast.described_template(source) else { break };
            g = template;
        }
        constraints.reverse();
        constraints
    }

    /// The guide of alias template `alias` (defining-type-id `rhs`)
    /// formed from guide `g` of the template `rhs` names
    /// ([over.match.class.deduct]/3, P1814), cached; `None` when `g`'s
    /// return type does not match `rhs`.
    fn alias_guide(
        &mut self,
        alias: DeclId,
        rhs: QualType,
        g: DeclId,
        name_loc: Loc,
    ) -> Option<DeclId> {
        if let Some(&r) = self.templ.ctad_alias_cache.get(&(alias, g)) {
            return r;
        }
        let r = if self.kind_of(g) == DeclKind::FunctionTemplate {
            // Clang enters one context for the alias's guide set and one
            // for transforming the source guide, both at the alias's
            // declaration. Ordinary and inherited guides use the CTAD site.
            let at = self.alias_guide_loc(alias);
            if !self.push_inst_frame(FrameKind::BuildingDeductionGuides, alias, alias, at) {
                return None;
            }
            let result = self.build_alias_guide(alias, rhs, g, false, at).map(|r| r.0);
            self.pop_inst_frame();
            result
        } else {
            // A non-template guide: its return type is not dependent, so
            // its deducibility constraint is decided here.
            let ty = self.ast.decls.get(g).ty().unwrap_or(QualType::ERROR);
            let ret = self.ast.types.proto(ty).map(FuncProto::ret);
            ret.is_some_and(|r| {
                self.check_alias_guide_deducibility(alias, rhs, r, None, name_loc).is_ok()
            })
            .then_some(g)
        };
        let _ = self.templ.ctad_alias_cache.insert((alias, g), r);
        r
    }

    /// [over.match.class.deduct]/3 for guide template `g`: its return
    /// type's template arguments are deduced from `rhs`; the new guide's
    /// template parameters are the alias template's followed by `g`'s
    /// undeduced ones (renumbered after them), and its signature and
    /// constraints are `g`'s with the deductions substituted. Its
    /// deducibility constraint is checked by
    /// [`Sema::deduce_call`](crate::Sema) through `templ.ctad_alias`.
    ///
    /// Runs under a [`FrameKind::BuildingDeductionGuides`] frame (matching
    /// [`Sema::implicit_guides`]) so template-to-template guide synthesis
    /// has no enclosing `written_spec_key` even when first triggered from
    /// inside a template instantiation.
    ///
    /// `inherited`: `alias` is a class template inheriting constructors
    /// from base `rhs` (P2582, §6.6.1). The new guide's return type `R`
    /// is then replaced by `CC<R>::type` when the class template's
    /// arguments deduce from `R` here: that implies the deducibility
    /// constraint, which is not recorded, and `R` is returned beside the
    /// guide for its notes. Otherwise the return type stays `R`.
    pub(super) fn build_alias_guide(
        &mut self,
        alias: DeclId,
        rhs: QualType,
        g: DeclId,
        inherited: bool,
        name_loc: Loc,
    ) -> Option<(DeclId, Option<QualType>)> {
        if !self.push_inst_frame(FrameKind::BuildingDeductionGuides, alias, alias, name_loc) {
            return None;
        }
        let out = self.build_alias_guide_inner(alias, rhs, g, inherited);
        self.pop_inst_frame();
        out
    }

    /// [`Sema::build_alias_guide`] once the [`FrameKind::BuildingDeductionGuides`]
    /// frame is pushed.
    #[allow(clippy::too_many_lines, reason = "the [over.match.class.deduct]/3 steps in order")]
    fn build_alias_guide_inner(
        &mut self,
        alias: DeclId,
        rhs: QualType,
        g: DeclId,
        inherited: bool,
    ) -> Option<(DeclId, Option<QualType>)> {
        use crate::templ::deduce::{DeducedArgs, TdfFlags};
        let f = self.pattern_of(g)?;
        let gl = *self.ast.templates.param_list(self.ast.template_info(g)?.params);
        let al = *self.ast.templates.param_list(self.ast.template_info(alias)?.params);
        if gl.depth != al.depth {
            return None;
        }
        let fty = self.ast.decls.get(f).ty()?;
        // As written: the new guide's parameters print with `g`'s sugar.
        let proto = self.ast.types.proto_of(fty.ty())?;
        let ret = proto.ret();
        let ptys: Vec<QualType> = self.ast.types.params(proto).to_vec();
        let variadic = proto.variadic();
        let gps: Vec<DeclId> = self.ast.lists.iter::<DeclId>(gl.params).collect();
        let mut d = DeducedArgs::new(gl.depth, gps.len());
        d.expansions = true;
        d.loc = self.alias_guide_loc(alias);
        // clang 19 ignores the result: deduction stops at the first
        // argument it cannot deduce (`pair<A, B>`'s `B` against the `T...`
        // of `tuple<int, T...>`), and the guide is formed with what was
        // deduced, its deducibility constraint deciding later.
        let _ = self.deduce(ret, rhs, TdfFlags::NONE, &mut d);
        let first = self.ast.first(alias);
        let ctx = self.ast.decls.get(first).ctx().unwrap_or(self.ast.tu);
        // The alias template's parameters the deductions name (clang
        // `MarkUsedTemplateParameters`).
        let aps: Vec<DeclId> = self.ast.lists.iter::<DeclId>(al.params).collect();
        let used = self.params_named(&d.args, al.depth, aps.len(), d.loc);
        let all_used = used.iter().all(|&u| u);
        // The deductions are canonical: name the (used, renumbered) alias
        // template parameters in them again.
        let mut resugar = MultiLevelArgs::new();
        for _ in 0..al.depth {
            resugar.push(ArgListId::EMPTY, alias, LevelMode::Retain);
        }
        let mut new_ps: Vec<DeclId> = Vec::with_capacity(aps.len());
        let mut named: Vec<TemplateArg> = vec![TemplateArg::NULL; aps.len()];
        for (j, &p) in aps.iter().enumerate() {
            if !used[j] {
                continue;
            }
            let pi = self.ast.template_parm(p).copied()?;
            let np = if all_used {
                p
            } else {
                let n = *self.ast.decls.get(p);
                let index = u16::try_from(new_ps.len()).ok()?;
                let h = DeclHead::new(ctx, n.name(), n.loc());
                match n.kind() {
                    DeclKind::TemplateTypeParm => self.builder().template_type_parm(
                        h,
                        al.depth,
                        index,
                        pi.pack,
                        pi.typename_kw,
                    ),
                    DeclKind::NonTypeTemplateParm => {
                        let mut lv = resugar.clone();
                        lv.push(self.ast.types.arg_list(&named), alias, LevelMode::Substitute);
                        let t = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
                        let ty = Substituter::for_guide(self, &lv).ty(t, n.loc()).ok()?;
                        self.builder().non_type_template_parm(h, ty, al.depth, index, pi.pack)
                    }
                    _ => return None,
                }
            };
            new_ps.push(np);
            let a = self.template_param_arg(np);
            named[j] = if pi.pack { TemplateArg::pack(self.ast.types.arg_list(&[a])) } else { a };
        }
        let named = self.ast.types.arg_list(&named);
        resugar.push(named, alias, LevelMode::Substitute);
        for a in &mut d.args {
            let mut s = Substituter::for_guide(self, &resugar);
            *a = match a.view() {
                ArgView::Null => continue,
                // A deduced pack (its elements may be expansions).
                ArgView::Pack(l) => {
                    let l = s.args(l, Loc::INVALID).ok()?;
                    let v: Vec<TemplateArg> = self
                        .ast
                        .types
                        .args(l)
                        .iter()
                        .map(|&e| self.strip_expansion_sugar(e))
                        .collect();
                    TemplateArg::pack(self.ast.types.arg_list(&v))
                }
                // A canonical (profiled) value-dependent expression.
                ArgView::Profile(p) => {
                    let e = s.sema.ast.types.profile_expr(p)?;
                    let e = s.expr(e).ok()?;
                    s.sema.ast.builder().template_arg_expr(e)
                }
                _ => s.template_arg(*a, Loc::INVALID).ok()?,
            };
        }
        let name = self.ast.names.deduction_guide(first);
        let loc = self.alias_guide_loc(alias);
        let mut levels = MultiLevelArgs::new();
        for _ in 0..gl.depth {
            levels.push(ArgListId::EMPTY, g, LevelMode::Retain);
        }
        // A guide template of a class template specialization keeps the
        // pattern's constraints, with the enclosing specialization's levels
        // (`member_constraints`, [temp.constr.decl]/3; `requires C<Z>`
        // naming the outer class's parameter).
        let member = self.inst.concepts.member_constraints.get(&g).cloned();
        let member = member.filter(|&(pat, _)| pat != g);
        let saved = self.ast.templates.dependent_depth;
        self.ast.templates.dependent_depth = u32::from(gl.depth) + 1;
        let built = (|| {
            // The undeduced parameters, redeclared after the alias
            // template's.
            let mut sargs = d.args.clone();
            let mut moved: Vec<(DeclId, DeclId)> = Vec::new();
            for (i, &p) in gps.iter().enumerate() {
                if !matches!(sargs[i].view(), ArgView::Null) {
                    continue;
                }
                let n = *self.ast.decls.get(p);
                let pi = self.ast.template_parm(p).copied().ok_or(SubstFail)?;
                let index = u16::try_from(new_ps.len()).map_err(|_| SubstFail)?;
                let h = DeclHead::new(ctx, n.name(), n.loc());
                let np = match n.kind() {
                    DeclKind::TemplateTypeParm => self.builder().template_type_parm(
                        h,
                        gl.depth,
                        index,
                        pi.pack,
                        pi.typename_kw,
                    ),
                    DeclKind::NonTypeTemplateParm => {
                        let mut lv = levels.clone();
                        lv.push(self.ast.types.arg_list(&sargs), g, LevelMode::Substitute);
                        let t = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
                        let ty = Substituter::for_guide(self, &lv).ty(t, n.loc())?;
                        self.builder().non_type_template_parm(h, ty, gl.depth, index, pi.pack)
                    }
                    _ => return Err(SubstFail),
                };
                new_ps.push(np);
                moved.push((p, np));
                let a = self.template_param_arg(np);
                sargs[i] =
                    if pi.pack { TemplateArg::pack(self.ast.types.arg_list(&[a])) } else { a };
            }
            let sl = self.ast.types.arg_list(&sargs);
            levels.push(sl, g, LevelMode::Substitute);
            let mut s = Substituter::for_guide(self, &levels);
            for &(p, np) in &moved {
                s.locals.insert(p, DeclOrPack::Decl(np));
                if member.is_none()
                    && let Some(c) = s.sema.ast.template_parm(p).and_then(|i| i.constraint)
                {
                    let c = s.expr(c)?;
                    s.sema.builder().set_parm_constraint(np, c);
                }
                if let Some(a) = s.sema.template_default(p) {
                    let a = s.template_arg(a, loc)?;
                    let _ = s.sema.builder().set_template_default(np, a);
                }
            }
            // The parameter types; a function parameter pack whose
            // template parameter pack was deduced as a list expands.
            let mut nptys = Vec::with_capacity(ptys.len());
            let mut aligned = true;
            for &t in &ptys {
                if let TypeView::PackExpansion { pattern, .. } = s.sema.ast.types.view(t.ty()) {
                    match s.expand_type_pattern(pattern, loc, None, true, |s| s.ty(pattern, loc))? {
                        Expansion::Unexpanded(x) => {
                            nptys.push(s.sema.ast.types.pack_expansion(x, None));
                        }
                        Expansion::Elements(es) => {
                            aligned &= es.len() == 1;
                            // An element that is an expansion (an alias
                            // template's pack `T...`) is substituted as its
                            // pattern and stays a function parameter pack:
                            // `const U&...` with `U = <int, T...>` is
                            // `const int&, const T&...` (clang
                            // `TransformFunctionTypeParams`).
                            let rw = s.take_rewrap();
                            for (k, e) in es.into_iter().enumerate() {
                                nptys.push(if rw.get(k) == Some(&true) {
                                    s.sema.ast.types.pack_expansion(e, None)
                                } else {
                                    s.sema.strip_expansion_ty(e)
                                });
                            }
                        }
                    }
                } else {
                    nptys.push(s.ty(t, loc)?);
                }
            }
            let nret = s.ty(ret, loc)?;
            let cc = if inherited {
                s.sema.inherited_guide_result(alias, rhs, nret, gl.depth, &new_ps)
            } else {
                None
            };
            // A non-dependent `R` whose `CC<R>` does not match (a default
            // argument of the inheriting template that does not
            // substitute) gives no guide.
            if inherited && cc.is_none() && !s.sema.is_dependent_type(nret) {
                return Err(SubstFail);
            }
            let cparams: Vec<DeclId> = match s.sema.ast.decls.function(f) {
                Some(fd) if aligned => s.sema.ast.lists.iter::<DeclId>(fd.params).collect(),
                _ => Vec::new(),
            };
            let src_explicit = s.sema.fn_spec(f).is_explicit();
            let src_explicit_expr = s.sema.ast.decls.cold.explicit_expr.get(f).copied();
            let (explicit, explicit_expr) =
                ctad_guide_explicit(&mut s, src_explicit, src_explicit_expr)?;
            let shape = GuideShape {
                ret: cc.unwrap_or(nret),
                cparams: &cparams,
                ptys: &nptys,
                variadic,
                explicit,
                depth: gl.depth + 1,
                implicit: s.sema.ast.decls.get(f).has(DeclFlags::IMPLICIT),
            };
            let nf = s.sema.guide_function(ctx, name, loc, &shape);
            let gps2: Vec<DeclId> = s
                .sema
                .ast
                .decls
                .function(nf)
                .map(|x| s.sema.ast.lists.iter::<DeclId>(x.params).collect())
                .unwrap_or_default();
            for (&o, nw) in cparams.iter().zip(gps2) {
                s.locals.insert(o, DeclOrPack::Decl(nw));
            }
            // Every constraint of a member's guide, the type-constraints
            // included, is a clause of the new one: the enclosing levels,
            // then the new arguments.
            let req = if let Some((pat, outer)) = member {
                let mut lv = outer;
                lv.push(sl, g, LevelMode::Substitute);
                let locals = s.locals.clone();
                let mut s2 = Substituter::for_guide(s.sema, &lv);
                s2.locals = locals;
                // A written guide with such an atom still gives no guide
                // (WP-5730).
                s2.constraint_of = s2.sema.templ.ctad_origin.contains_key(&g).then_some(g);
                loop {
                    let mut conj: Option<ExprId> = None;
                    for c in s2.sema.associated_constraints(pat) {
                        let e = s2.constraint_expr(c)?;
                        conj = Some(match conj {
                            Some(l) => s2.sema.act_on_constraint_binary(BinaryOp::LAnd, l, e, loc),
                            None => e,
                        });
                    }
                    // Taken away once at most.
                    if !s2.sema.drop_ill_formed_ctor_clause(g) {
                        break conj;
                    }
                }
            } else {
                let trailing = s.sema.ast.templates.trailing_requires.get(f).copied();
                ctad_guide_requires(&mut s, [gl.requires, trailing], loc)?
            };
            Ok::<_, SubstFail>((nf, req, cc.map(|_| nret), explicit, explicit_expr))
        })();
        self.ast.templates.dependent_depth = saved;
        let (nf, requires, source_ret, explicit, explicit_expr) = built.ok()?;
        if explicit && let Some(e) = explicit_expr {
            let _ = self.ast.decls.cold.explicit_expr.insert(nf, e);
        }
        // Link the synthesized alias/inherited guide pattern back to the
        // source guide pattern it was built from (without setting
        // `instantiated_from` on `ng`, which `inst_template` reserves for
        // instantiated member templates).
        self.ast.templates.set_instantiated_from(nf, f);
        if let Some(r) = requires {
            let _ = self.ast.templates.trailing_requires.insert(nf, r);
        }
        let list = self.builder().template_param_list(
            al.template_loc,
            al.l_angle,
            al.r_angle,
            gl.depth,
            &new_ps,
            None,
        );
        let ng = self.builder().detached_template_decl(DeclKind::FunctionTemplate, nf, list);
        if let Some(&o) = self.templ.ctad_origin.get(&g) {
            let _ = self.templ.ctad_origin.insert(ng, o);
        }
        if source_ret.is_none() {
            let _ = self.templ.ctad_alias.insert(ng, (alias, rhs));
        }
        Some((ng, source_ret))
    }

    /// Which of the `n` template parameters of depth `depth` the deduced
    /// arguments `args` name (clang `MarkUsedTemplateParameters` without
    /// `OnlyDeduced`): each element of a deduced pack, or the pattern of
    /// an element that is an expansion (`T...` of `tuple<T..., U>`, whose
    /// list is otherwise a non-deduced context), probed by deducing it
    /// from itself.
    fn params_named(&mut self, args: &[TemplateArg], depth: u16, n: usize, loc: Loc) -> Vec<bool> {
        use crate::templ::deduce::{DeducedArgs, Tdk};
        let mut elems = Vec::new();
        for &a in args {
            match a.view() {
                ArgView::Null => {}
                ArgView::Pack(l) => elems.extend_from_slice(self.ast.types.args(l)),
                _ => elems.push(a),
            }
        }
        let mut used = vec![false; n];
        for e in elems {
            let mut probe = DeducedArgs::new(depth, n);
            probe.expansions = true;
            let e = match self.arg_expansion_pattern(e) {
                Some(p) => {
                    probe.pack_cur = Some(Vec::new());
                    p
                }
                None => e,
            };
            if self.deduce_args(&[e], &[e], true, &mut probe, loc) != Tdk::Success {
                return vec![true; n];
            }
            for (u, a) in used.iter_mut().zip(&probe.args) {
                *u |= !matches!(a.view(), ArgView::Null);
            }
            for (i, _) in probe.pack_cur.unwrap_or_default() {
                if let Some(u) = used.get_mut(usize::from(i)) {
                    *u = true;
                }
            }
        }
        used
    }

    /// `t` without the top-level sugar over a pack expansion (an alias
    /// template's pack substituted for a guide's): the expansion must be
    /// visible as one to expand it later.
    fn strip_expansion_ty(&self, t: QualType) -> QualType {
        let top = self.ast.types.desugar_top(t);
        match self.ast.types.view(top.ty()) {
            TypeView::PackExpansion { .. } => top,
            _ => t,
        }
    }

    /// [`Self::strip_expansion_ty`] for a type argument.
    fn strip_expansion_sugar(&self, a: TemplateArg) -> TemplateArg {
        match a.view() {
            ArgView::Type(t) => TemplateArg::ty(self.strip_expansion_ty(t)),
            _ => a,
        }
    }

    /// Where the guides of alias template `alias` are declared: clang
    /// puts them at the alias declaration (`using`).
    pub(crate) fn alias_guide_loc(&self, alias: DeclId) -> Loc {
        let pat = self.ast.template_info(alias).and_then(|i| i.pattern).unwrap_or(alias);
        self.templ.alias_using_loc.get(&pat).copied().unwrap_or(self.ast.decls.get(pat).loc())
    }

    /// Records the `using` keyword `loc` of alias declaration `d` when it
    /// is an alias template's pattern ([`Sema::alias_guide_loc`]).
    pub fn note_alias_decl_loc(&mut self, d: DeclId, loc: Loc) {
        let pat = match self.kind_of(d) {
            DeclKind::TypeAliasTemplate => self.ast.template_info(d).and_then(|i| i.pattern),
            DeclKind::TypeAlias if self.ast.described_template(d).is_some() => Some(d),
            _ => None,
        };
        if let Some(p) = pat {
            let _ = self.templ.alias_using_loc.insert(p, loc);
        }
    }

    fn user_guides(&mut self, tmpl: DeclId) -> Vec<DeclId> {
        let first = self.ast.first(tmpl);
        let ctx = self.ast.decls.get(first).ctx().unwrap_or(self.ast.tu);
        let name = self.ast.names.deduction_guide(first);
        self.ast.lookup_local(ctx, name).to_vec()
    }

    /// Class template argument deduction ([over.match.class.deduct]) for
    /// the placeholder `declared` initialized by `args` (`braced`: the
    /// braced-init-list ones) as `how`. The deduced type (keeping the
    /// placeholder as sugar), or `None` after a diagnostic at `loc`.
    pub(crate) fn deduce_ctad(
        &mut self,
        declared: QualType,
        args: &[ExprId],
        braced: &[Option<InitList>],
        how: CtadInit,
        loc: Loc,
    ) -> Option<QualType> {
        self.deduce_ctad_from(declared, args, braced, how, None, loc)
    }

    /// [`Sema::deduce_ctad`] with the initializer `init` the arguments
    /// come from, for the aggregate deduction candidate.
    fn deduce_ctad_from(
        &mut self,
        declared: QualType,
        args: &[ExprId],
        braced: &[Option<InitList>],
        how: CtadInit,
        init: Option<&Initializer>,
        loc: Loc,
    ) -> Option<QualType> {
        // The template name of the placeholder, for the note of an error
        // building the implicit guides: the type-specifier is the
        // variable's (`ctad_site`) or at `loc`.
        let site = self.templ.ctad_site.take().unwrap_or(loc);
        let name_loc = self.templ.ctad_name_locs.get(&site).copied().unwrap_or(loc);
        let (name, tmpl) = self.undeduced_ctad(declared)?;
        // P1814 is C++20; earlier modes accept it as an extension, as
        // clang (`ext_cxx20_alias_template_ctad`) does.
        if self.std < kiln_lex::Std::Cxx20 && self.kind_of(tmpl) == DeclKind::TypeAliasTemplate {
            let w = self.diag(DiagId::sema_ext_alias_template_ctad, loc);
            self.emit(w);
        }
        let with_quals = |s: &mut Self, t: QualType| {
            let d = s.ast.types.deduced_template_specialization(name, Some(t));
            QualType::new(d.ty(), d.quals_bits() | declared.quals_bits())
        };
        if self.ast.types.is_dependent(declared)
            || args.iter().zip(0..).any(|(&a, i)| {
                braced.get(i).and_then(Option::as_ref).is_none() && self.expr_is_type_dependent(a)
            })
            || braced.iter().flatten().any(|l| self.init_list_type_dependent(l))
        {
            return Some(with_quals(self, QualType::DEPENDENT));
        }
        // An argument already diagnosed (clang: an initializer that
        // contains errors deduces nothing, silently).
        if args
            .iter()
            .zip(0..)
            .any(|(&a, i)| braced.get(i).and_then(Option::as_ref).is_none() && self.is_err_expr(a))
        {
            return None;
        }
        let Some(guides) = self.ctad_guides(tmpl, init, 0, name_loc) else {
            // [dcl.type.class.deduct]/2: an alias template whose
            // defining-type-id is not a simple-template-id.
            let at = self.alias_guide_loc(tmpl);
            let note = self.diag(DiagId::note_template_decl_here, at);
            let n = self.decl_name_str(self.ast.decls.get(tmpl).name());
            let msg = self
                .diag(DiagId::sema_ctad_non_deducible_template, loc)
                .arg("alias template")
                .arg(format!("'{n}'"))
                .with_note(note);
            self.emit(msg);
            return None;
        };
        let collecting = self.push_attempt_collector();
        let out = self.deduce_ctad_guides(
            declared, args, braced, how, init, loc, name_loc, name, tmpl, &guides,
        );
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        self.propagate_selection_attempts(attempts);
        out
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "split out from deduce_ctad_from for attempt collection"
    )]
    fn deduce_ctad_guides(
        &mut self,
        declared: QualType,
        args: &[ExprId],
        braced: &[Option<InitList>],
        how: CtadInit,
        init: Option<&Initializer>,
        loc: Loc,
        _name_loc: Loc,
        name: TemplateNameId,
        tmpl: DeclId,
        guides: &[DeclId],
    ) -> Option<QualType> {
        // [over.match.list]/1.1 (phase 1) with the guides as constructors:
        // the initializer-list guides with the list as their one argument,
        // except for a single element of a specialization of the template
        // (or a class derived from one).
        if let Some(Initializer::List(l)) = init
            && !self.ctad_list_of_spec(tmpl, l)
        {
            let list_guides: Vec<DeclId> = guides
                .iter()
                .copied()
                .filter(|&g| {
                    let p = match self.kind_of(g) {
                        DeclKind::FunctionTemplate => self.pattern_of(g),
                        _ => Some(g),
                    };
                    p.is_some_and(|p| self.is_init_list_guide(p))
                })
                .collect();
            if !list_guides.is_empty() {
                let mut set = self.begin_set(SetKind::Normal, loc);
                let base = self.ovl.lists.len();
                let idx = u32::try_from(base).unwrap_or(u32::MAX);
                self.ovl.lists.push(l.clone());
                set.args.push(crate::overload::ArgInfo {
                    list: Some(idx),
                    ..crate::overload::ArgInfo::of_type(
                        QualType::VOID,
                        kiln_ast::expr::ValueCategory::PRValue,
                    )
                });
                let out = self.ctad_resolve(&mut set, &list_guides, how, loc);
                let result = if matches!(out, OvlOutcome::NoViable) {
                    None
                } else {
                    Some(self.ctad_outcome(&set, out, declared, name, how, loc))
                };
                self.ovl.lists.truncate(base);
                self.end_set(set);
                if let Some(r) = result {
                    return r;
                }
            }
        }
        let mut set = self.begin_set(SetKind::Normal, loc);
        let base = self.push_call_args(&mut set, args, braced);
        let out = self.ctad_resolve(&mut set, guides, how, loc);
        let result = self.ctad_outcome(&set, out, declared, name, how, loc);
        self.ovl.lists.truncate(base);
        self.end_set(set);
        result
    }

    /// Overload resolution over the guides `guides` for initialization
    /// `how` with the arguments already in `set`. At clang 21 and later
    /// the template guides are deferred candidates (`overload/defer.rs`):
    /// a non-template guide that is a perfect match is the result without
    /// deducing any template guide, which so names no specialization.
    fn ctad_resolve(
        &mut self,
        set: &mut OverloadCandidateSet,
        guides: &[DeclId],
        how: CtadInit,
        loc: Loc,
    ) -> OvlOutcome {
        self.defer_templates(set);
        self.add_ctad_candidates(set, guides, how, loc);
        self.resolve_set(set)
    }

    /// The guides `guides` as candidates of `set` for initialization
    /// `how` (an explicit guide is not one of copy-initialization); the
    /// template guides deferred in a two-phase set.
    fn add_ctad_candidates(
        &mut self,
        set: &mut OverloadCandidateSet,
        guides: &[DeclId],
        how: CtadInit,
        loc: Loc,
    ) {
        for &g in guides {
            if set.two_phase && self.kind_of(g) == DeclKind::FunctionTemplate {
                set.deferred.push(crate::overload::defer::Deferred::Guide { g, how, loc });
                continue;
            }
            self.add_ctad_candidate(set, g, how, loc);
        }
    }

    /// Guide `g` as a candidate of `set` for initialization `how`.
    pub(crate) fn add_ctad_candidate(
        &mut self,
        set: &mut OverloadCandidateSet,
        g: DeclId,
        how: CtadInit,
        loc: Loc,
    ) {
        let (pattern, template) = match self.kind_of(g) {
            DeclKind::FunctionTemplate => match self.pattern_of(g) {
                Some(p) => (p, Some(g)),
                None => return,
            },
            DeclKind::CXXDeductionGuide => (g, None),
            _ => return,
        };
        if self.ast.decls.get(pattern).has(DeclFlags::INVALID) {
            return;
        }
        // [over.match.copy]: copy-initialization from one expression takes
        // the converting guides only; one that cannot be called with one
        // argument is neither checked nor noted (clang
        // `DeduceTemplateSpecializationFromInitializer`).
        if how == CtadInit::Copy {
            let n = self.param_decls(pattern).len();
            let ty = self.ast.decls.get(pattern).ty().unwrap_or(QualType::ERROR);
            let variadic = self.ast.types.proto(ty).is_some_and(FuncProto::variadic);
            if self.fn_min_args(pattern) > 1 || (n == 0 && !variadic) {
                return;
            }
        }
        // A value-dependent `explicit(b)` of a guide template is resolved
        // with the deduced arguments: the specialization, not the pattern,
        // says whether copy-initialization may use it (clang
        // `ExplicitSpecifier::isExplicit` is false while unresolved).
        let pending = template.is_some()
            && self.ast.decls.cold.explicit_expr.get(pattern).is_some_and(|&e| {
                let x = self.ast.exprs.get(e);
                x.is_value_dependent() || x.is_type_dependent()
            });
        if how == CtadInit::Copy && self.fn_spec(pattern).is_explicit() && !pending {
            self.add_explicit_guide(set, pattern, g, template);
            return;
        }
        match template {
            Some(ft) => {
                let n = set.cands.len();
                self.add_template_candidate(
                    set,
                    ft,
                    g,
                    None,
                    CandidateKind::Function,
                    IcsOptions::NONE,
                    loc,
                );
                if how == CtadInit::Copy && pending {
                    for c in &mut set.cands[n..] {
                        if c.viable && self.fn_spec(c.func()).is_explicit() {
                            c.viable = false;
                            c.failure = CandidateFailure::Explicit;
                        }
                    }
                }
            }
            None => {
                self.add_candidate(set, pattern, g, CandidateKind::Function, IcsOptions::NONE);
            }
        }
    }

    /// The deduced type of overload resolution `out` over the guides in
    /// `set` for the placeholder `declared` (template name `name`), or
    /// `None` after a diagnostic at `loc`.
    fn ctad_outcome(
        &mut self,
        set: &OverloadCandidateSet,
        out: OvlOutcome,
        declared: QualType,
        name: TemplateNameId,
        how: CtadInit,
        loc: Loc,
    ) -> Option<QualType> {
        let with_quals = |s: &mut Self, t: QualType| {
            let d = s.ast.types.deduced_template_specialization(name, Some(t));
            QualType::new(d.ty(), d.quals_bits() | declared.quals_bits())
        };
        let shown = self.ty_str(declared.without_quals());
        match out {
            OvlOutcome::Success(b) | OvlOutcome::Deleted(b) => {
                let f = set.cand(b).func();
                let pattern = set.cand(b).template.and_then(|t| self.pattern_of(t)).unwrap_or(f);
                if how == CtadInit::CopyList && self.fn_spec(f).is_explicit() {
                    let implicit = self.ast.decls.get(pattern).has(DeclFlags::IMPLICIT);
                    let which = u8::from(!implicit);
                    let at = self.ast.decls.get(pattern).loc();
                    let note = self.diag(DiagId::note_ctad_explicit_here, at).arg(which);
                    let msg = self
                        .diag(DiagId::sema_ctad_explicit_copy_list, loc)
                        .arg(shown)
                        .arg(which)
                        .with_note(note);
                    self.emit(msg);
                    None
                } else {
                    // clang `MarkFunctionReferenced` on the selected guide.
                    self.mark_used_as(f, None, kiln_ast::odr_uses::OdrUseKind::DefinitionOnly);
                    let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
                    let ret = self.ast.types.proto_of(ty.ty()).or_else(|| self.ast.types.proto(ty));
                    let ret = ret.map_or(QualType::ERROR, FuncProto::ret);
                    // A guide from an inherited constructor returns the
                    // base's specialization; map it to the derived class.
                    let g = set.cand(b).template.unwrap_or(f);
                    let mut ret = self.ctad_result_type(g, ret);
                    // An implicit guide returns the injected-class-name
                    // specialization, which substitutes to the class
                    // itself (clang's `RecordType`), not a template-id.
                    if self.ast.decls.get(pattern).has(DeclFlags::IMPLICIT)
                        && !self.ast.types.is_dependent(ret)
                    {
                        ret = self.ast.types.canonical(ret);
                    }
                    Some(with_quals(self, ret))
                }
            }
            OvlOutcome::NoViable => {
                let msg = self.diag(DiagId::sema_ctad_no_viable, loc).arg(shown);
                let msg = self.with_ovl_notes(msg, set, false);
                self.emit(msg);
                None
            }
            OvlOutcome::Ambiguous => {
                let msg = self.diag(DiagId::sema_ctad_ambiguous, loc).arg(shown);
                let msg = self.with_ovl_notes(msg, set, true);
                self.emit(msg);
                None
            }
        }
    }

    /// Whether guide `f` is an initializer-list "constructor"
    /// ([dcl.init.list]/2): its first parameter is (a reference to cv)
    /// `std::initializer_list<E>`, dependent or not, and any others have
    /// default arguments.
    fn is_init_list_guide(&mut self, f: DeclId) -> bool {
        let params = self.param_decls(f);
        let Some(&p) = params.first() else { return false };
        if params[1..].iter().any(|&q| !self.param_has_default(q)) {
            return false;
        }
        let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
        let t = self.non_reference(pty);
        self.initializer_list_param(t).is_some()
    }

    /// Whether braced list `l` is a single expression whose type is a
    /// specialization of class template `tmpl` or a class derived from
    /// one ([over.match.class.deduct]/4: initializer-list guides are then
    /// not considered first).
    fn ctad_list_of_spec(&mut self, tmpl: DeclId, l: &InitList) -> bool {
        let [item] = l.items.as_slice() else { return false };
        let InitValue::Expr(e) = item.value else { return false };
        let ty = self.ast.exprs.get(e).ty();
        let Some(rd) = self.ast.types.as_record(ty) else { return false };
        let first = self.ast.first(self.inst_template(tmpl));
        let mut work = vec![rd];
        let mut seen = Vec::new();
        while let Some(c) = work.pop() {
            let c = self.ast.first(c);
            if seen.contains(&c) {
                continue;
            }
            seen.push(c);
            if let Some((_, info)) = self.ast.spec_info(c)
                && self.ast.first(self.inst_template(info.template)) == first
            {
                return true;
            }
            let Some(def) = self.ast.definition(c) else { continue };
            let bases: Vec<QualType> =
                self.ast.decls.bases(def, &self.ast.lists).map(|b| b.ty).collect();
            for b in bases {
                if let Some(r) = self.ast.types.as_record(b) {
                    work.push(r);
                }
            }
        }
        false
    }

    /// Explicit guide `g` (pattern `pattern`) as a non-viable candidate
    /// of copy-initialization ([over.match.class.deduct]/3.1).
    fn add_explicit_guide(
        &mut self,
        set: &mut OverloadCandidateSet,
        pattern: DeclId,
        g: DeclId,
        template: Option<DeclId>,
    ) {
        self.ovl.stats.candidates += 1;
        let mut c = self.new_candidate(pattern, g, CandidateKind::Function);
        let start = u32::try_from(set.ics.len()).unwrap_or(u32::MAX);
        c.ics = start..start;
        c.template = template;
        c.viable = false;
        c.failure = CandidateFailure::Explicit;
        set.cands.push(c);
    }

    /// For a candidate function (or template) `f` that is a deduction
    /// guide, what it was formed from: `Some(None)` for a user-declared
    /// guide, `Some(Some(origin))` for an implicit one
    /// ([over.match.best.general]/2.11-2.13).
    #[allow(clippy::option_option, reason = "not a guide / user-declared / implicit origin")]
    pub(crate) fn ctad_guide_kind(
        &self,
        f: DeclId,
        template: Option<DeclId>,
    ) -> Option<Option<GuideOrigin>> {
        let g = template.unwrap_or(f);
        let pattern = template.and_then(|t| self.pattern_of(t)).unwrap_or(f);
        if self.kind_of(pattern) != DeclKind::CXXDeductionGuide
            && self.kind_of(f) != DeclKind::CXXDeductionGuide
        {
            return None;
        }
        if !self.ast.decls.get(pattern).has(DeclFlags::IMPLICIT) {
            return Some(None);
        }
        Some(Some(self.templ.ctad_origin.get(&g).copied().unwrap_or(GuideOrigin::Ctor)))
    }

    /// The equivalent written return type of an alias guide, for
    /// diagnostics when canonical deduction erased an argument that still
    /// needs instantiation (such as `void_t<typename T::X>`).
    pub(super) fn alias_guide_written_type(&self, guide: DeclId, ty: QualType) -> QualType {
        let Some(&(_, rhs)) = self.templ.ctad_alias.get(&guide) else { return ty };
        let types = &self.ast.types;
        if !types.same_type(ty, rhs) {
            return ty;
        }
        let TypeView::TemplateSpecialization { args, .. } = types.view(rhs.ty()) else {
            return ty;
        };
        let erased = types.args(args).iter().any(|&a| {
            types.arg_flags(a).is_instantiation_dependent()
                && !types.arg_flags(types.canonical_arg(a)).is_instantiation_dependent()
        });
        if erased { rhs } else { ty }
    }

    /// The return type named by an alias guide's failed deducibility
    /// constraint. Clang 19 prints the class template unqualified and
    /// its canonical arguments with their scopes. Clang 22 scopes both.
    pub(super) fn alias_guide_failed_type(&self, alias: DeclId, ty: QualType) -> String {
        if self.kind_of(alias) != DeclKind::TypeAliasTemplate {
            return self.ty_arg(ty);
        }
        if self.clang_compat >= 22 {
            return format!("'{}'", self.ty_canonical_str(ty));
        }
        let types = &self.ast.types;
        let TypeView::Record(record) = types.canonical_view(ty) else { return self.ty_arg(ty) };
        let Some((_, info)) = self.ast.spec_info(record) else { return self.ty_arg(ty) };
        let name = self.decl_name_str(self.ast.decls.get(info.template).name());
        let mut out = format!("'{name}");
        let names = crate::names::sema_names(self);
        kiln_ast::types::write_arg_list_scoped_of(
            types,
            &names,
            info.template,
            types.canonical_args(info.args),
            &mut out,
        );
        out.push('\'');
        out
    }

    /// clang's `implicit deduction guide declared as '...'` text for the
    /// implicit guide template `g`.
    #[allow(clippy::too_many_lines, reason = "clang DeclPrinter order")]
    pub(crate) fn implicit_guide_signature(&self, g: DeclId) -> Option<String> {
        let pattern = self.pattern_of(g)?;
        let info = self.ast.template_info(g)?;
        let list = *self.ast.templates.param_list(info.params);
        let mut out = String::from("template <");
        for (i, p) in self.ast.lists.iter::<DeclId>(list.params).enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            let pi = self.ast.template_parm(p);
            let pack = pi.is_some_and(|x| x.pack);
            let pname = self.decl_name_str(self.ast.decls.get(p).name());
            match self.kind_of(p) {
                DeclKind::TemplateTypeParm => {
                    // clang prints a re-depthed type-constraint with its
                    // written arguments substituted, `<>` when there are
                    // none (`One<> R`, `Compat<T> R`). The concept's
                    // written qualifier is not kept on the expression.
                    let concept = pi.and_then(|x| x.constraint).and_then(|c| {
                        let mut n = self.ast.exprs.get(c);
                        // A constrained pack's constraint is the fold
                        // `(C<Q> && ...)`.
                        if n.kind() == kiln_ast::expr::ExprKind::CXXFoldExpr {
                            n = self
                                .ast
                                .exprs
                                .get(<ExprId as kiln_ast::ids::RawId>::from_raw(n.a())?);
                        }
                        (n.kind() == kiln_ast::expr::ExprKind::ConceptSpecializationExpr)
                            .then(|| {
                                let d = <DeclId as kiln_ast::ids::RawId>::from_raw(n.a())?;
                                Some((d, <ArgListId as kiln_ast::ids::RawId>::from_raw(n.b())))
                            })
                            .flatten()
                    });
                    if let Some((c, args)) = concept {
                        out.push_str(&self.decl_name_str(self.ast.decls.get(c).name()));
                        out.push('<');
                        let mut written = Vec::new();
                        for &a in args.map_or(&[][..], |l| self.ast.types.args(l)).iter().skip(1) {
                            match a.view() {
                                ArgView::Pack(l) => {
                                    written.extend(self.ast.types.args(l).iter().copied());
                                }
                                _ => written.push(a),
                            }
                        }
                        for (k, &a) in written.iter().enumerate() {
                            if k > 0 {
                                out.push_str(", ");
                            }
                            out.push_str(&self.arg_str(a));
                        }
                        out.push('>');
                    } else {
                        out.push_str(if pi.is_some_and(|x| x.typename_kw) {
                            "typename"
                        } else {
                            "class"
                        });
                    }
                }
                DeclKind::NonTypeTemplateParm => {
                    let mut t = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
                    if let TypeView::PackExpansion { pattern, .. } = self.ast.types.view(t.ty()) {
                        t = pattern;
                    }
                    out.push_str(&self.ty_str(t));
                }
                _ => out.push_str("template <...> class"),
            }
            // clang spells a pack `class ...Ts`.
            if pack {
                out.push_str(" ...");
                out.push_str(&pname);
            } else if !pname.is_empty() {
                out.push(' ');
                out.push_str(&pname);
            }
            let shown = if self.clang_compat >= 22 {
                self.ast.templates.defaults.get(p).copied()
            } else {
                self.template_default(p)
            };
            if let Some(a) = shown {
                out.push_str(" = ");
                out.push_str(&self.arg_str(a));
            }
        }
        out.push_str("> ");
        let ty = self.ast.decls.get(pattern).ty().unwrap_or(QualType::ERROR);
        let ret = self.ast.types.proto_of(ty.ty()).map_or(QualType::ERROR, FuncProto::ret);
        let written_ret = self.alias_guide_written_type(g, ret);
        let mut deducible: Vec<_> = self
            .alias_guide_constraints(g)
            .into_iter()
            .map(|(alias, _)| (alias, written_ret))
            .collect();
        // A guide from an inherited constructor returns `CC<R>::type`
        // (§6.6.1); its constraint names `R`.
        if deducible.is_empty()
            && let Some(i) = self.templ.ctad_inherited.get(&g)
            && let Some(ret) = i.source_ret
        {
            deducible.push((i.class, ret));
        }
        if !deducible.is_empty() {
            out.push_str("requires ");
            // The source guide's own constraints precede the deducibility
            // constraints (clang `buildAssociatedConstraints`).
            if let Some(&c) = self.ast.templates.trailing_requires.get(pattern) {
                out.push_str(&self.expr_text_as_written(c));
                out.push_str(" && ");
            }
            for (index, (alias, ret)) in deducible.into_iter().enumerate() {
                if index != 0 {
                    out.push_str(" && ");
                }
                let n = self.decl_name_str(self.ast.decls.get(alias).name());
                let r = self.ty_str(ret);
                let _ =
                    std::fmt::Write::write_fmt(&mut out, format_args!("__is_deducible({n}, {r})"));
            }
            out.push(' ');
        }
        if self.fn_spec(pattern).is_explicit() {
            if let Some(&e) = self.ast.decls.cold.explicit_expr.get(pattern) {
                let _ = std::fmt::Write::write_fmt(
                    &mut out,
                    format_args!("explicit({}) ", self.expr_text_as_written(e)),
                );
            } else {
                out.push_str("explicit ");
            }
        }
        let class = self.ast.decls.get(g).name();
        let class = match self.ast.names.view(class) {
            kiln_ast::names::DeclNameView::DeductionGuide(t) => self.ast.decls.get(t).name(),
            _ => class,
        };
        out.push_str(&self.decl_name_str(class));
        out.push('(');
        let fd = self.ast.decls.function(pattern)?;
        let params: Vec<DeclId> = self.ast.lists.iter::<DeclId>(fd.params).collect();
        let alias = self.templ.ctad_alias.contains_key(&g);
        let copy = self.templ.ctad_origin.get(&g) == Some(&GuideOrigin::Copy);
        for (i, p) in params.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            // clang's `DeclPrinter`: the name (after `...` for a pack) is
            // the declarator's placeholder, `Ts ...xs`, `const Ts &...`.
            let mut t = self.ast.decls.get(*p).ty().unwrap_or(QualType::ERROR);
            if copy && t == ret {
                t = written_ret;
            }
            let mut ph = String::new();
            if let TypeView::PackExpansion { pattern, .. } = self.ast.types.view(t.ty()) {
                t = pattern;
                ph.push_str("...");
            }
            ph.push_str(&self.decl_name_str(self.ast.decls.get(*p).name()));
            let names = crate::names::sema_names(self);
            kiln_ast::types::write_declarator(
                &self.ast.types,
                &names,
                t,
                kiln_ast::types::PrintOptions::SUGARED,
                &ph,
                &mut out,
            );
            // clang's placeholder for an inherited default argument; an
            // alias template's guide prints none (its parameters are
            // substituted without them).
            if !alias
                && self.ast.decls.param(*p).is_some_and(|d| {
                    d.default_arg.is_some() || d.flags & ParamData::DEFAULT_ARG_PENDING != 0
                })
            {
                out.push_str(" = <null expr>");
            }
        }
        if self.ast.types.proto(ty).is_some_and(FuncProto::variadic) {
            out.push_str(if params.is_empty() { "..." } else { ", ..." });
        }
        out.push_str(") -> ");
        out.push_str(&self.ty_str(written_ret));
        Some(out)
    }

    /// The arguments of `init` for class template argument deduction:
    /// the expressions, and the braced-init-list ones (a nested list is
    /// a `void` placeholder).
    fn ctad_args(&mut self, init: &Initializer) -> (Vec<ExprId>, Vec<Option<InitList>>) {
        let peek = |s: &Self, e: ExprId| {
            s.braced_args.iter().find(|(x, _)| *x == e).map(|(_, l)| l.clone())
        };
        match init {
            Initializer::Expr(e) => (vec![*e], vec![None]),
            Initializer::Paren(es, ..) => {
                let braced = es.iter().map(|&e| peek(self, e)).collect();
                (es.clone(), braced)
            }
            Initializer::List(l) => {
                let mut args = Vec::with_capacity(l.items.len());
                let mut braced = Vec::with_capacity(l.items.len());
                for it in &l.items {
                    match &it.value {
                        InitValue::Expr(e) => {
                            braced.push(peek(self, *e));
                            args.push(*e);
                        }
                        InitValue::List(n) => {
                            let flat = Self::list_exprs(n);
                            let e = self.builder().init_list(
                                QualType::VOID,
                                &flat,
                                None,
                                None,
                                n.lbrace,
                                n.rbrace,
                            );
                            args.push(e);
                            braced.push(Some(n.clone()));
                        }
                    }
                }
                (args, braced)
            }
        }
    }

    /// [dcl.type.class.deduct]/1: the type of variable (or new-expression
    /// object) `declared` with initializer `init` (`direct`: a
    /// direct-initialization list), or `None` after a diagnostic at `loc`.
    pub(crate) fn ctad_for_initializer(
        &mut self,
        declared: QualType,
        init: &Initializer,
        direct: bool,
        loc: Loc,
    ) -> Option<QualType> {
        let how = match init {
            Initializer::Expr(_) => CtadInit::Copy,
            Initializer::Paren(..) => CtadInit::Direct,
            Initializer::List(_) if direct => CtadInit::DirectList,
            Initializer::List(_) => CtadInit::CopyList,
        };
        let (args, braced) = self.ctad_args(init);
        self.deduce_ctad_from(declared, &args, &braced, how, Some(init), loc)
    }

    /// `C x;` ([over.match.class.deduct], no arguments): the type of
    /// variable `v` declared as `ty`, deduced if a placeholder; `None`
    /// after a diagnostic, with `v` invalid.
    pub(crate) fn ctad_uninit(&mut self, v: DeclId, ty: QualType, loc: Loc) -> Option<QualType> {
        if let Some(t) = self.dependent_ttp_placeholder(ty) {
            // `TT x;` for a template template parameter `TT` (WP-3912).
            self.ast.decls.set_ty(v, t);
            return Some(t);
        }
        if self.undeduced_ctad(ty).is_none() {
            return Some(ty);
        }
        // Only an initializing declaration deduces without an initializer:
        // not an `extern` variable or a static data member (clang's
        // `err_auto_var_requires_init` from `deduceVarTypeFromInitializer`).
        let ext = self
            .ast
            .decls
            .var(v)
            .is_some_and(|x| x.spec.storage() == kiln_ast::decl::VarStorage::Extern);
        let member = matches!(
            self.ast.decls.get(v).ctx().map(|c| self.kind_of(c)),
            Some(DeclKind::CXXRecord)
        );
        if ext || member {
            let name = self.decl_name(v);
            let msg =
                self.diag(DiagId::sema_auto_var_requires_init, loc).arg(name).arg(self.ty_arg(ty));
            self.emit(msg);
            self.ast.decls.set_ty(v, QualType::ERROR);
            self.invalidate(v);
            return None;
        }
        self.templ.ctad_site = self.templ.ctad_var_type_locs.get(&v).copied();
        let t = self.deduce_ctad(ty, &[], &[], CtadInit::Direct, loc).unwrap_or(QualType::ERROR);
        self.ast.decls.set_ty(v, t);
        if self.is_error_type(t) {
            self.invalidate(v);
            return None;
        }
        Some(t)
    }

    /// Deduces variable `v`'s placeholder type `ty` from `init`, the
    /// diagnostics citing the placeholder as `v`'s declaration wrote it
    /// (`ctad_var_type_locs`); the error type after a diagnostic.
    pub(crate) fn ctad_for_var(
        &mut self,
        v: DeclId,
        ty: QualType,
        init: &Initializer,
        direct: bool,
        loc: Loc,
    ) -> QualType {
        self.templ.ctad_site = self.templ.ctad_var_type_locs.get(&v).copied();
        self.ctad_for_initializer(ty, init, direct, loc).unwrap_or(QualType::ERROR)
    }

    /// A placeholder for a deduced class type (`C` or template template
    /// parameter `TT`) marked as the dependent placeholder
    /// (`deduced: Some(DEPENDENT)`) with `ty`'s qualifiers, for a context
    /// whose initializer is dependent without running CTAD (a range-based
    /// `for` over a dependent range, WP-3916; or a template template
    /// parameter placeholder, WP-3880).
    pub(crate) fn dependent_ctad_placeholder(&mut self, ty: QualType) -> Option<QualType> {
        let Some(TypeView::DeducedTemplateSpecialization { name, deduced: None }) =
            self.ast.types.view_if(ty.ty(), TypeKind::DeducedTemplateSpecialization)
        else {
            return None;
        };
        let d = self.ast.types.deduced_template_specialization(name, Some(QualType::DEPENDENT));
        Some(QualType::new(d.ty(), d.quals_bits() | ty.quals_bits()))
    }

    /// A placeholder for a deduced class type naming a template template
    /// parameter (`TT(i)`, `TT{i}`, `new TT(i)`, `TT x(i)`): it is a
    /// dependent type ([temp.dep.type]/7, so the expression is
    /// type-dependent, [temp.dep.expr]/3) and deduces only once the
    /// argument for the parameter is known: the dependent placeholder
    /// (`deduced: Some(DEPENDENT)`, as [`Sema::deduce_ctad`] gives for a
    /// type-dependent initializer) with `ty`'s qualifiers, never the
    /// undeduced one (WP-3880; clang `DeduceTemplateSpecializationFromInitializer`
    /// returns the dependent type for a dependent template name).
    pub(crate) fn dependent_ttp_placeholder(&mut self, ty: QualType) -> Option<QualType> {
        self.template_param_placeholder(ty)?;
        self.dependent_ctad_placeholder(ty)
    }

    /// Whether `ty` is a class template placeholder to deduce.
    pub fn is_ctad_placeholder(&self, ty: QualType) -> bool {
        self.undeduced_ctad(ty).is_some()
    }

    /// `C(args)` ([expr.type.conv]/1): the deduced type, or the error
    /// type after a diagnostic at `loc`; any other `ty` unchanged.
    pub(crate) fn ctad_cast_type(&mut self, ty: QualType, args: &[ExprId], loc: Loc) -> QualType {
        if let Some(t) = self.dependent_ttp_placeholder(ty) {
            return t;
        }
        if !self.is_ctad_placeholder(ty) {
            return ty;
        }
        let init = Initializer::Paren(args.to_vec(), loc, loc);
        self.ctad_for_initializer(ty, &init, false, loc).unwrap_or(QualType::ERROR)
    }

    /// `C{args}` ([expr.type.conv]/1).
    pub(crate) fn act_on_ctad_list_cast_type(
        &mut self,
        ty: QualType,
        l: &InitList,
        loc: Loc,
    ) -> QualType {
        if let Some(t) = self.dependent_ttp_placeholder(ty) {
            return t;
        }
        let init = Initializer::List(l.clone());
        self.ctad_for_initializer(ty, &init, true, loc).unwrap_or(QualType::ERROR)
    }
}
