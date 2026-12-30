//! Class template specializations (spec/sema-templates.md §4): naming
//! one (`get_class_spec`), instantiating its definition when a complete
//! type is required (`instantiate_class`, [temp.inst]/2), alias template
//! specializations (§4.10), and the definitions of members, which are
//! instantiated when used (`instantiate_function_definition`,
//! [temp.inst]/4).

use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits, PayloadClass, SubstFailedKind, TagKind};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{ArgListId, TemplateNameId};
use kiln_ast::names::{DeclName, DeclNameView};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{ArgView, TagKeyword, TemplateArg, TemplateName, TypeFlags, TypeView};
use kiln_ast::{AnnId, DeclId, NnsId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;

use crate::Sema;
use crate::class::BaseSpecInfo;
use crate::decl::TagUse;
use crate::declspec::DeclaratorContext;
use crate::init::Initializer;
use crate::scope::{Scope, ScopeKind};
use crate::templ::args::{ConvertedArgs, LevelMode, MultiLevelArgs};
use crate::templ::stack::FrameKind;
use crate::templ::subst::{LocalLate, LocalMethod, SubstFail, SubstResult, Substituter};
use crate::templ::written;

/// What [`Sema::enter_default_init`] set aside.
#[derive(Debug)]
pub struct DefaultInitState {
    uses: super::DefaultArgMark,
    decltype_calls: crate::deduce::DecltypeCalls,
}

/// The parse state set aside while an instantiation runs in the context
/// of its template (§4.5): an instantiation can be triggered from deep
/// inside any declaration, statement or expression.
#[allow(clippy::struct_excessive_bools, reason = "independent saved parse-state flags")]
struct SavedState {
    scopes: crate::scope::ScopeStack,
    ctx: Option<DeclId>,
    func: Option<crate::stmt::FnState>,
    eval: crate::eval_ctx::EvalMark,
    decltype_calls: crate::deduce::DecltypeCalls,
    immediate: u32,
    pending_odr: Vec<kiln_ast::ExprId>,
    potential_caps: Vec<kiln_ast::ExprId>,
    defining: Vec<DeclId>,
    enums: Vec<crate::decl::EnumBuild>,
    braced_args: Vec<(kiln_ast::ExprId, crate::init::InitList)>,
    prototype_params: Vec<crate::decl::PrototypeFrame>,
    requires_param_scopes: usize,
    deferring_call_ref: bool,
    deferring_template_id_use: Option<kiln_ast::ExprId>,
    deferred_call_refs: Vec<(kiln_ast::ExprId, DeclId)>,
    pending_tid_uses: Vec<crate::class::PendingTidUse>,
    cleanup: crate::class::CleanupState,
    extend_collector: Option<Vec<kiln_ast::ExprId>>,
    /// `nsdmi_this` and `this_watch` ([`Sema::take_this_state`]).
    this_state: (Vec<(DeclId, QualType)>, crate::class::ThisWatch),
    contract_ctx: Vec<crate::contracts::ContractCtx>,
    initializing: Option<DeclId>,
    heads: Vec<super::HeadBuild>,
    cur: Option<kiln_ast::ids::TemplateParamListId>,
    entering_context: bool,
    invented: u16,
    req_ctx: Vec<DeclId>,
    dependent_depth: u32,
    friend_tag: Option<DeclId>,
    friend_tag_binding: Option<kiln_ast::friend_form::FriendBinding>,
    member_refs: kiln_source::fx::FxHashMap<kiln_ast::ExprId, crate::class::MemberRef>,
    /// The operand of a unary `&` being analysed ([`Sema::address_operand`]):
    /// a name in the instantiated declaration is not that operand (WP-1727).
    address_operand: bool,
    outer_anchor: Option<OuterAnchor>,
    outer_depth: Option<usize>,
    take_outer_scopes: bool,
    saved_fn_pushed: bool,
    imm: crate::consteval::SavedImm,
    access_ctx: Option<DeclId>,
    lambda_base: usize,
}

impl Sema<'_, '_> {
    /// Takes the classes being defined, recording them as set aside by an
    /// instantiation context (still incomplete inside it,
    /// [class.mem.general]/8) until [`Sema::resume_defining`].
    fn suspend_defining(&mut self) -> Vec<DeclId> {
        self.suspended_defining.extend_from_slice(&self.defining);
        std::mem::take(&mut self.defining)
    }

    /// Restores `defining` taken by [`Sema::suspend_defining`].
    fn resume_defining(&mut self, defining: Vec<DeclId>) {
        let n = self.suspended_defining.len().saturating_sub(defining.len());
        self.suspended_defining.truncate(n);
        self.defining = defining;
    }

    /// Runs `f` in the context of declaration context `ctx` (a namespace
    /// or a class), with the parse state of the point of instantiation
    /// set aside ([temp.point]: names are looked up from the template's
    /// definition, not from where the instantiation was required).
    pub(crate) fn in_inst_context<R>(&mut self, ctx: DeclId, f: impl FnOnce(&mut Self) -> R) -> R {
        let saved = self.enter_inst_context(ctx);
        // An instantiation makes no part of the object that the outer
        // mem-initializer initializes ([`Sema::ctor_entity`]).
        let entity = self.ctor_entity.take();
        // Likewise the outer expression's deleted functions and template-id
        // warnings waiting for their use: an instantiated body's
        // full-expressions do not report them (WP-1170).
        // Nor are the uses made here the enclosing default argument's or
        // default member initializer's: they are made now, as in clang.
        let default_uses = self.inst.default_arg_uses.take();
        let dependent_cast = std::mem::take(&mut self.inst.dependent_cast);
        let r = self.setting_aside_uses_outside(&[], f);
        self.ctor_entity = entity;
        self.inst.default_arg_uses = default_uses;
        self.inst.dependent_cast = dependent_cast;
        self.exit_inst_context(saved);
        r
    }

    #[inline(never)]
    #[allow(clippy::too_many_lines, reason = "one save per piece of parse state")]
    fn enter_inst_context(&mut self, ctx: DeclId) -> Box<SavedState> {
        let outer_anchor = self.inst_outer_anchor;
        if outer_anchor.is_none() {
            self.inst_outer_anchor = Some(OuterAnchor(self.parse_anchor()));
        }
        let tu_dirs = self.scopes.first().map(|s| s.using_dirs.clone()).unwrap_or_default();
        let outer_depth = self.range_for_outer_depth;
        if outer_depth.is_none() {
            self.range_for_outer_depth = Some(self.clang_scope_depth());
        }
        let take_outer_scopes = self.inst_outer_scopes.is_none();
        let saved_scopes = if take_outer_scopes {
            self.inst_outer_scopes = Some(std::mem::take(&mut self.scopes));
            crate::scope::ScopeStack::default()
        } else {
            std::mem::take(&mut self.scopes)
        };
        let imm = self.take_immediate_state(true);
        let classes = std::mem::take(&mut self.classes);
        self.suspended_classes.push(classes);
        let saved_fn_pushed = if let Some(func) = self.func.take() {
            self.fn_saved.push(crate::class::SavedFn {
                func: Some(func),
                pushed: 0,
                nsdmi_this: Vec::new(),
                this_watch: crate::class::ThisWatch::default(),
                contract_ctx: Vec::new(),
            });
            true
        } else {
            false
        };
        let mut tu = Scope::new(ScopeKind::TranslationUnit, Some(self.ast.tu));
        tu.using_dirs = tu_dirs;
        self.scopes.push(tu);
        let mut chain = Vec::new();
        let mut c = Some(ctx);
        while let Some(x) = c {
            if x == self.ast.tu || chain.len() > 1024 {
                break;
            }
            chain.push(x);
            c = self.ast.decls.get(x).ctx();
        }
        for x in chain.into_iter().rev() {
            let Some(s) = self.reentered_scope(x) else { continue };
            if s.kind == ScopeKind::Record {
                // A class whose scope the context enters is read
                // (trait read sets, spec/ast.md §18.14.11).
                self.note_class_read(x);
            }
            self.scopes.push(s);
        }
        let saved_ctx = self.ctx;
        self.ctx = ctx;
        let access_ctx = self.access_ctx.take();
        let lambda_base = std::mem::replace(&mut self.lambda_base, self.lambdas.len());
        Box::new(SavedState {
            scopes: saved_scopes,
            ctx: Some(saved_ctx),
            func: None,
            eval: self.push_body_context(),
            decltype_calls: std::mem::take(&mut self.decltype_calls),
            immediate: std::mem::take(&mut self.immediate),
            pending_odr: std::mem::take(&mut self.pending_odr),
            potential_caps: std::mem::take(&mut self.potential_caps),
            defining: self.suspend_defining(),
            enums: std::mem::take(&mut self.enums),
            braced_args: std::mem::take(&mut self.braced_args),
            prototype_params: std::mem::take(&mut self.prototype_params),
            requires_param_scopes: std::mem::take(&mut self.requires_param_scopes),
            deferring_call_ref: std::mem::take(&mut self.deferring_call_ref),
            deferring_template_id_use: std::mem::take(&mut self.deferring_template_id_use),
            deferred_call_refs: std::mem::take(&mut self.deferred_call_refs),
            pending_tid_uses: std::mem::take(&mut self.special.pending_tid_uses),
            cleanup: std::mem::take(&mut self.cleanup),
            extend_collector: self.extend_collector.take(),
            this_state: self.take_this_state(),
            contract_ctx: std::mem::take(&mut self.contract_ctx),
            initializing: self.initializing.take(),
            heads: std::mem::take(&mut self.templ.heads),
            cur: self.templ.cur.take(),
            entering_context: std::mem::take(&mut self.templ.entering_context),
            invented: std::mem::take(&mut self.templ.invented),
            req_ctx: std::mem::take(&mut self.templ.req_ctx),
            dependent_depth: std::mem::take(&mut self.ast.templates.dependent_depth),
            friend_tag: self.friend_tag.take(),
            friend_tag_binding: self.pending_friend_tag_binding.take(),
            member_refs: std::mem::take(&mut self.member_refs),
            address_operand: std::mem::take(&mut self.address_operand),
            outer_anchor,
            outer_depth,
            take_outer_scopes,
            saved_fn_pushed,
            imm,
            access_ctx,
            lambda_base,
        })
    }

    #[inline(never)]
    fn exit_inst_context(&mut self, saved: Box<SavedState>) {
        let saved = *saved;
        self.lambda_base = saved.lambda_base;
        self.access_ctx = saved.access_ctx;
        self.scopes = if saved.take_outer_scopes {
            self.inst_outer_scopes.take().unwrap_or_default()
        } else {
            saved.scopes
        };
        self.ctx = saved.ctx.unwrap_or(self.ast.tu);
        self.func = if saved.saved_fn_pushed {
            self.fn_saved.pop().and_then(|s| s.func)
        } else {
            saved.func
        };
        self.pop_eval_context(saved.eval);
        self.decltype_calls = saved.decltype_calls;
        self.immediate = saved.immediate;
        self.pending_odr = saved.pending_odr;
        self.potential_caps = saved.potential_caps;
        self.restore_immediate_state(saved.imm);
        self.resume_defining(saved.defining);
        self.enums = saved.enums;
        self.braced_args = saved.braced_args;
        self.prototype_params = saved.prototype_params;
        self.requires_param_scopes = saved.requires_param_scopes;
        self.deferring_call_ref = saved.deferring_call_ref;
        self.deferring_template_id_use = saved.deferring_template_id_use;
        self.deferred_call_refs = saved.deferred_call_refs;
        let inner = std::mem::replace(&mut self.special.pending_tid_uses, saved.pending_tid_uses);
        self.special.pending_tid_uses.extend(inner);
        let inner =
            std::mem::replace(&mut self.classes, self.suspended_classes.pop().unwrap_or_default());
        // A class build the context abandoned ends its declaration extent
        // (spec/ast.md §18.14.11, WP-5055 addendum A1): the extent stack
        // stays balanced.
        for b in inner.into_iter().rev() {
            self.end_class_extent(b.decl_extent, b.record);
        }
        self.cleanup = saved.cleanup;
        self.extend_collector = saved.extend_collector;
        self.range_for_outer_depth = saved.outer_depth;
        (self.nsdmi_this, self.this_watch) = saved.this_state;
        self.contract_ctx = saved.contract_ctx;
        self.initializing = saved.initializing;
        self.templ.heads = saved.heads;
        self.templ.cur = saved.cur;
        self.templ.entering_context = saved.entering_context;
        self.templ.invented = saved.invented;
        self.templ.req_ctx = saved.req_ctx;
        self.ast.templates.dependent_depth = saved.dependent_depth;
        self.friend_tag = saved.friend_tag;
        self.pending_friend_tag_binding = saved.friend_tag_binding;
        self.address_operand = saved.address_operand;
        self.inst_outer_anchor = saved.outer_anchor;
        // The outer full-expression's pending names ([`Sema::flush_member_refs`])
        // are not the instantiation's to flush; any it left pending stay so.
        let inner = std::mem::replace(&mut self.member_refs, saved.member_refs);
        self.member_refs.extend(inner);
    }

    /// The specialization of class template `tmpl` for `written`
    /// ([temp.spec.general], §4.2): the arguments are checked and
    /// converted, and the specialization found or created (undefined
    /// until a complete type is required).
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub fn get_class_spec(
        &mut self,
        tmpl: DeclId,
        written: &[TemplateArg],
        arg_locs: &[Loc],
        loc: Loc,
    ) -> Result<DeclId, ()> {
        let tmpl = self.ast.first(tmpl);
        let conv = self.check_template_args(tmpl, written, arg_locs, loc)?;
        self.class_spec_for_converted(tmpl, conv, written, loc)
    }

    pub(crate) fn class_spec_for_converted(
        &mut self,
        tmpl: DeclId,
        conv: ConvertedArgs,
        written: &[TemplateArg],
        loc: Loc,
    ) -> Result<DeclId, ()> {
        self.assert_specialization_args(tmpl, conv, loc);
        // The constraints of the declaration lookup finds (clang's notes
        // and `[with ...]` name its head), never a friend first
        // declaration's deeper head.
        if self
            .ensure_template_constraints(self.visible_template(tmpl), conv.sugared, 0, loc)
            .is_err()
        {
            self.discard_resolved_nttp_exprs(written);
            return Err(());
        }
        Ok(self.class_specialization_decl(tmpl, conv, written.len(), loc))
    }

    /// Finds or declares a specialization after concrete checking, or
    /// records a dependent member pattern whose constraints are checked
    /// when its enclosing class supplies the concrete arguments.
    pub(crate) fn class_specialization_decl(
        &mut self,
        tmpl: DeclId,
        conv: ConvertedArgs,
        written: usize,
        loc: Loc,
    ) -> DeclId {
        if let Some(s) = self.ast.templates.find_spec(tmpl, conv.canonical) {
            // Naming the specialization reads none of its contents (the
            // trait read-set audit skips it, spec/ast.md §18.14.11).
            if self.ast.definition_unaudited(s).is_some() && !self.defining.contains(&s) {
                self.note_reused_partial_selection(s);
            }
            return s;
        }
        let tag = self
            .ast
            .template_info(tmpl)
            .and_then(|i| i.pattern)
            .and_then(|p| self.ast.decls.record(p))
            .map_or(TagKind::Struct, |r| r.tag);
        let args = self.first_written_template_args(conv);
        let spec = self.builder().class_spec(tmpl, args, conv.canonical, tag);
        let (print, defaulted) = self.suppress_default_args(tmpl, conv.canonical, written, loc);
        if let Some((i, _)) = self.ast.spec_info(spec) {
            self.ast.templates.update_spec(i, |s| {
                s.print_args = print;
                s.defaulted = defaulted;
            });
        }
        // GCC counts every argument of a specialization first formed by
        // substitution (its coercion receives the defaults already filled
        // in), only the written ones otherwise.
        let n = if self.subst_template_id { u32::MAX } else { written as u32 };
        self.ast.templates.set_written_args(spec, n);
        spec
    }

    /// The canonical class template arguments, with the first converted
    /// reflection layout value and, in clang 22 mode, qualified template
    /// template spelling retained for substitution.
    fn first_written_template_args(&mut self, conv: ConvertedArgs) -> ArgListId {
        if conv.sugared == conv.canonical
            || (self.clang_compat < 22
                && !self.ast.types.args_have_reflection_alignment(conv.sugared))
        {
            return conv.canonical;
        }
        let sugared = self.ast.types.args(conv.sugared).to_vec();
        let canonical = self.ast.types.args(conv.canonical).to_vec();
        if sugared.len() != canonical.len() {
            return conv.canonical;
        }
        let out: Vec<TemplateArg> = sugared
            .iter()
            .zip(&canonical)
            .map(|(&s, &c)| {
                if self.ast.types.arg_has_reflection_alignment(s) {
                    return s;
                }
                match s.view() {
                    ArgView::Template(n)
                        if self.clang_compat >= 22
                            && matches!(
                                self.ast.types.template_name_view(n),
                                TemplateName::Qualified { .. }
                            )
                            && !self
                                .ast
                                .types
                                .template_name_flags(n)
                                .intersects(TypeFlags::DEPENDENT_INSTANTIATION) =>
                    {
                        s
                    }
                    _ => c,
                }
            })
            .collect();
        if out == canonical { conv.canonical } else { self.ast.types.arg_list(&out) }
    }

    /// `args` without the trailing arguments equal to their parameter's
    /// default (clang's `SuppressDefaultTemplateArgs`): the arguments a
    /// specialization's name prints with; and the set of every argument
    /// equal to its default, trailing or not (bit `i` for argument `i`;
    /// clang's `TemplateArgument::getIsDefaulted`, which
    /// `CheckTemplateArgumentList` sets for each argument taken from its
    /// default or equal to it, read by debug information's `defaulted:`).
    /// The first `written` came from the source; a default is recomputed
    /// for those silently (SFINAE).
    pub(crate) fn suppress_default_args(
        &mut self,
        tmpl: DeclId,
        args: ArgListId,
        written: usize,
        loc: Loc,
    ) -> (ArgListId, u64) {
        let head = self.head_template(tmpl);
        let params = self.template_params(head);
        let elems: Vec<TemplateArg> = self.ast.types.args(args).to_vec();
        if elems.len() != params.len() {
            return (args, 0);
        }
        let depth = self.template_param_depth(head);
        let mut mask = 0u64;
        let mut n = elems.len();
        let mut trailing = true;
        for i in (0..elems.len()).rev() {
            let d = self.arg_equals_default(tmpl, params[i], &elems, i, written, depth, loc);
            if d && i < 64 {
                mask |= 1 << i;
            }
            if trailing && d {
                n = i;
            } else {
                trailing = false;
            }
        }
        let print = if n == elems.len() { args } else { self.ast.types.arg_list(&elems[..n]) };
        (print, mask)
    }

    /// Whether argument `i` of `elems` (for parameter `p`) equals the
    /// parameter's default ([`Self::suppress_default_args`]); one past the
    /// `written` arguments always does.
    #[allow(clippy::too_many_arguments, reason = "the specialization's context")]
    fn arg_equals_default(
        &mut self,
        tmpl: DeclId,
        p: DeclId,
        elems: &[TemplateArg],
        i: usize,
        written: usize,
        depth: u16,
        loc: Loc,
    ) -> bool {
        if self.ast.template_parm(p).is_none_or(|x| x.pack) {
            return false;
        }
        let Some(def) = self.template_default(p) else { return false };
        if i >= written {
            return true;
        }
        if self.ast.decls.get(p).kind() == DeclKind::NonTypeTemplateParm
            && !self.integral_constant_default(def)
        {
            // clang's `isSubstitutedTemplateArgument`: a value equals a
            // non-type default only when the default is a
            // non-dependent integral constant expression (`= 2`, not
            // `= N` or `= Max<L>::value`).
            return false;
        }
        if let (ArgView::Type(pat), ArgView::Type(t)) = (def.view(), elems[i].view())
            && !self.default_shape_matches(t, pat, &elems[..i], depth)
        {
            return false;
        }
        if !self.push_inst_frame(FrameKind::DefaultArgChecking, p, tmpl, loc) {
            return false;
        }
        if let Some(f) = self.inst.stack.frames.last_mut() {
            f.sfinae = Some(true);
        }
        self.push_sfinae_state();
        let r = self.default_template_arg_from(
            kiln_ast::written_refs::SpellingRest::Specialization,
            tmpl,
            depth,
            p,
            def,
            loc,
            &elems[..i],
        );
        let failed = self.pop_sfinae_state().errors > 0;
        self.pop_inst_frame();
        let types = &self.ast.types;
        matches!(r, Ok(a) if !failed && types.canonical_arg(a) == types.canonical_arg(elems[i]))
    }

    /// Whether written type argument `t` can equal its default `pat` in
    /// clang's `isSubstitutedType` (TypePrinter.cpp), which compares
    /// structurally instead of substituting: a type equal to the
    /// pattern, a type parameter, or a specialization (left to the
    /// substitution [`Self::suppress_default_args`] then makes), reached
    /// through pointer-like declarators (`*`, `&`, `&&`, `C::*`) of the
    /// same type class under equal qualifiers. Anything else, notably an
    /// array or function declarator (clang's FIXME), never matches, so a
    /// written `X<long, long[3]>` keeps `long[3]` against `class A =
    /// T[3]`.
    fn default_shape_matches(
        &mut self,
        t: QualType,
        pat: QualType,
        prefix: &[TemplateArg],
        depth: u16,
    ) -> bool {
        let types = &self.ast.types;
        let (ct, cp) = (types.canonical(t), types.canonical(pat));
        if ct == cp {
            return true;
        }
        match types.canonical_view(pat) {
            // The parameter's argument with the pattern's qualifiers is
            // the written type (clang's `getQualifiedType`: a qualified
            // reference never equals one).
            TypeView::CanonTemplateTypeParm { depth: d, index, .. } => {
                let Some(ArgView::Type(a)) = prefix
                    .get(index as usize)
                    .filter(|_| d == u32::from(depth))
                    .map(TemplateArg::view)
                else {
                    return false;
                };
                let ca = types.canonical(a);
                if cp.quals().is_empty() {
                    return ca == ct;
                }
                if types.is_reference(ca) {
                    return false;
                }
                let q = self.ast.types.qualify(ca, cp.quals());
                return self.ast.types.canonical(q) == ct;
            }
            // A specialization recurses into its arguments (clang's
            // `isSubstitutedType` on a `TemplateSpecializationType`)
            // before the substitution is made: substituting
            // `Set<typename GT<G>::NodeRef>` for a written `Set<N*>`
            // would instantiate `GT<N*>` merely to print the name, ahead
            // of a later explicit specialization ([temp.expl.spec]/7).
            TypeView::TemplateSpecialization { args: pargs, .. } => {
                let targs =
                    types.as_record(ct).and_then(|r| self.ast.spec_info(r)).map(|(_, x)| x.args);
                let Some(targs) = targs else { return true };
                let pa: Vec<TemplateArg> = types.args(pargs).to_vec();
                let ta: Vec<TemplateArg> = types.args(targs).to_vec();
                if pa.len() != ta.len() {
                    return true;
                }
                return pa.iter().zip(&ta).all(|(p, a)| match (p.view(), a.view()) {
                    (ArgView::Type(p), ArgView::Type(a)) => {
                        self.default_shape_matches(a, p, prefix, depth)
                    }
                    _ => true,
                });
            }
            _ => {}
        }
        if ct.quals() != cp.quals() {
            return false;
        }
        let pointee = |q: QualType| match types.view(types.desugar_top(q).ty()) {
            TypeView::Pointer(p) | TypeView::LValueRef(p) | TypeView::RValueRef(p) => Some(p),
            TypeView::MemberPointer { pointee, .. } => Some(pointee),
            _ => None,
        };
        match (pointee(t), pointee(pat)) {
            (Some(a), Some(b)) if types.kind(t.ty()) == types.kind(pat.ty()) => {
                self.default_shape_matches(a, b, prefix, depth)
            }
            _ => false,
        }
    }

    /// Whether the non-type default `def` is an expression that is not
    /// value-dependent, of integral or unscoped enumeration type.
    fn integral_constant_default(&self, def: TemplateArg) -> bool {
        let ArgView::Expr { expr, .. } = def.view() else { return false };
        let n = self.ast.exprs.get(expr);
        !n.is_value_dependent() && crate::conv::rank::is_integral_or_unscoped_enum(self, n.ty())
    }

    /// The type `name<args>` naming a specialization of class template
    /// `tmpl` (§4.2): a `TemplateSpecializationType` sugaring the
    /// specialization's record type.
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub fn class_template_type(
        &mut self,
        name: TemplateNameId,
        tmpl: DeclId,
        written: &[TemplateArg],
        arg_locs: &[Loc],
        loc: Loc,
    ) -> Result<QualType, ()> {
        let tmpl = self.ast.first(tmpl);
        let conv = self.check_template_args(tmpl, written, arg_locs, loc)?;
        if conv.by_address {
            return Ok(self.by_address_class_type(name, tmpl, written, conv, loc));
        }
        let spec = self.class_spec_for_converted(tmpl, conv, written, loc)?;
        self.diagnose_template_id_use(spec, loc);
        // A template-id naming a still-undeclared specialization after
        // the template's `preferred_name` attribute gives it the
        // attribute (clang `CheckTemplateIdType` `InstantiateAttrsForDecl`);
        // a typedef written before the attribute does not.
        let first = self.ast.first(spec);
        if self.ast.spec_info(spec).is_some_and(|(_, s)| s.kind == SpecKind::Undeclared)
            && !self.ast.templates.is_preferred_named(first)
            && self.ast.has_preferred_name_attr(tmpl)
        {
            self.ast.templates.mark_preferred_named(first);
        }
        let list = self.resolved_written_arg_list(written);
        let rec = self.tag_type(spec);
        Ok(self.ast.types.template_specialization(name, list, Some(rec), false))
    }

    /// A conversion exposed a reference to a pattern entity. Preserve
    /// the dependent spelling for substitution in both simple and
    /// elaborated template-ids.
    pub(super) fn by_address_class_type(
        &mut self,
        name: TemplateNameId,
        tmpl: DeclId,
        written: &[TemplateArg],
        conv: ConvertedArgs,
        loc: Loc,
    ) -> QualType {
        self.discard_resolved_nttp_exprs(written);
        let list = self.ast.types.arg_list(written);
        let list = self.by_address_written_list(list);
        let written = self.ast.types.args(list).to_vec();
        let converted = self.flat_template_args(conv.sugared);
        self.dependent_class_spec_type(name, tmpl, &written, Some(&converted), loc)
    }

    /// The type `name<args>` naming a specialization of alias template
    /// `tmpl` ([temp.alias]/2, §4.10): the aliased type with the
    /// arguments substituted, cached per canonical argument list.
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub fn alias_template_type(
        &mut self,
        name: TemplateNameId,
        tmpl: DeclId,
        written: &[TemplateArg],
        arg_locs: &[Loc],
        loc: Loc,
    ) -> Result<QualType, ()> {
        self.alias_template_type_with_availability(name, tmpl, written, arg_locs, loc, true)
    }

    #[allow(clippy::too_many_lines, reason = "handles caching, delegation and substitution")]
    pub(crate) fn alias_template_type_with_availability(
        &mut self,
        name: TemplateNameId,
        tmpl: DeclId,
        written: &[TemplateArg],
        arg_locs: &[Loc],
        loc: Loc,
        check_availability: bool,
    ) -> Result<QualType, ()> {
        let tmpl = self.ast.first(tmpl);
        // Naming the alias reads its declaration (spec/ast.md §18.14.11,
        // WP-5062); its key reads it too, where it opens.
        self.probe_named_extent(tmpl);
        self.templ.conv_done = None;
        let conv = self.check_template_args(tmpl, written, arg_locs, loc)?;
        // The template-id's spelling (spec/ast.md §18.14.13): how many
        // converted arguments it wrote, and whether substitution formed it.
        let conv_spelling = self.templ.conv_done.filter(|c| c.template == tmpl);
        let written_count = conv_spelling.map_or(usize::MAX, |c| c.written);
        // [temp.names]/9: a non-dependent alias template-id requires the
        // alias's associated constraints satisfied (clang's
        // `CheckTemplateIdType`; a SFINAE failure in an immediate context,
        // so `requires { typename std::projected<int, F>; }` is false).
        let name_flags = self.ast.types.template_name_flags(name);
        let dependent = (self.ast.types.arg_list_flags(conv.sugared) | name_flags)
            .intersects(TypeFlags::DEPENDENT_INSTANTIATION);
        if !dependent && self.ensure_template_constraints(tmpl, conv.sugared, 3, loc).is_err() {
            self.discard_resolved_nttp_exprs(written);
            return Err(());
        }
        let dependence = TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK;
        let dependent_args = self.ast.types.arg_list_flags(conv.canonical).intersects(dependence);
        let dependent_sugar = self.ast.types.arg_list_flags(conv.sugared).intersects(dependence);
        // Below level 22 the key has the value of an argument that is only
        // instantiation-dependent (`sizeof(void_t<decltype(T::x)> *) != 0`),
        // so the value is what is substituted, as clang 19 does (spec §4.10,
        // WP-5845). A use whose value fails or is not known yet keeps its
        // arguments as written. The value in its canonical list can be the
        // placeholder of a type trait over a pack, so the list names another
        // specialization: such a use neither reads nor fills the alias cache,
        // and it has no written-reference key, also where another argument is
        // dependent (`Ct<__is_same(void_t<decltype(T::x)>, void), U>...` is not
        // `Ct<false, U>`).
        let as_written =
            self.clang_compat < 22 && self.holds_inst_dependent_value(conv.sugared, conv.canonical);
        if as_written
            && let Some(u) = self.alias_type_by_value(name, tmpl, conv, loc, check_availability)
        {
            let list = self.resolved_written_arg_list(written);
            return Ok(self.alias_spec_type(name, list, u, conv, written_count));
        }
        // A dependent qualifier can denote another template after
        // substitution. The declaration alone cannot key that use.
        let keyable =
            !as_written && !name_flags.intersects(dependence) && (!dependent || dependent_args);
        let deleg = (keyable
            && self.ast.written_refs.subst_keys_on()
            && (!dependent_args || !self.has_template_template_argument(conv.canonical)))
        .then_some(kiln_ast::written_refs::SubstDelegation {
            kind: kiln_ast::written_refs::SubstKind::Alias,
            template: tmpl,
            args: conv.canonical,
            extra: 0,
        });
        let parent_owner = deleg.and_then(|_| self.written_key_owner());
        let parent = deleg.and_then(|d| {
            if dependent_args {
                self.written_key_scope()
            } else {
                self.key_scope_delegate(d.kind, d.template, d.args, d.extra);
                None
            }
        });
        let has_alias_key =
            deleg.is_some_and(|d| self.ast.written_refs.subst_delegation_key(d).is_some());
        let need_alias_key = deleg.is_some_and(|d| !has_alias_key && !self.delegation_trivial(d));
        // Verify a repeated key with a fresh substitution instead of replaying
        // the cached result and its first run's lookup facts.
        let shadow =
            has_alias_key && dependent_args && self.key_scopes.completed_substitutions.is_some();
        let Some(pattern) = self.ast.template_info(tmpl).and_then(|i| i.pattern) else {
            return Err(());
        };
        if check_availability {
            self.warn_alias_template_availability(tmpl, pattern, loc);
        }
        let list = self.resolved_written_arg_list(written);
        // clang 22 substitutes the arguments as written (`'Ptr<I>':'I *'`,
        // `'Ptr<Ptr<T>>':'Ptr<T> *'`), so the cache is per written list.
        let sugared = self.clang_compat >= 22;
        let key = (tmpl, if sugared { conv.sugared } else { conv.canonical });
        // The alias cache is part of ordinary substitution. Re-running a cached
        // expansion just to try for a missing key can change later deduction
        // and the declarations left by substitution (WP-4658, WP-4698).
        let shadow_cached_alias = shadow && self.inst.alias_cache.contains_key(&key);
        if !shadow
            && !as_written
            && let Some(&u) = self.inst.alias_cache.get(&key)
        {
            let withheld_complete =
                self.written_memos.rhs.get(&key).cloned().is_some_and(|facts| {
                    let maker = deleg.and_then(|d| self.ast.written_refs.subst_delegation_key(d));
                    self.replay_alias_written_memo_for(&facts, tmpl, Some(conv.canonical), maker)
                });
            if (has_alias_key || need_alias_key && !withheld_complete)
                && let (Some(parent), Some(d)) = (parent, deleg)
            {
                self.key_scope_delegate_to(parent, d.kind, d.template, d.args, d.extra);
            }
            if !self.is_errored_written_substitution(deleg) {
                self.note_completed_alias_substitution(deleg, dependent_args);
            }
            if let Some(d) = deleg {
                self.note_subst_key_use(d);
            }
            return Ok(self.alias_spec_type(name, list, u, conv, written_count));
        }
        let Some(u) = self.ast.decls.typedef(pattern).map(|t| t.underlying) else { return Err(()) };
        let depth = self.template_param_depth(tmpl);
        let mut args = Self::outer_levels(tmpl, depth);
        // clang 19 substitutes an alias with the canonical arguments: the
        // aliased type of `Ptr<I>` is `int *`, not `I *`.
        let unconverted_args =
            if sugared { conv.sugared } else { self.alias_subst_args(conv.sugared) };
        let subst_args = if dependent {
            self.convert_dependent_class_nttp_args(tmpl, unconverted_args, loc)
        } else {
            unconverted_args
        };
        args.push(subst_args, tmpl, LevelMode::Substitute);
        if !self.push_inst_frame(FrameKind::AliasTemplate, pattern, tmpl, loc) {
            return Err(());
        }
        // A non-trivial alias owns its lookups even at top level
        // and in a trial. A cached result without a key is replayed above
        // by taking the substitution path.
        let alias_key = if need_alias_key || has_alias_key {
            self.key_scope_open_with_region(
                kiln_ast::written_refs::SubstKind::Alias,
                tmpl,
                tmpl,
                conv.canonical,
                0,
                None,
            )
        } else {
            None
        };
        if let Some(k) = alias_key {
            self.key_scope_defer_parent(k, parent);
            if !shadow_cached_alias {
                self.link_member_alias_class(tmpl);
            }
            if let Some(c) = conv_spelling {
                self.key_scope_set_spelling(
                    k,
                    conv.sugared,
                    c.written,
                    c.formed,
                    kiln_ast::written_refs::SpellingRest::Default,
                );
            }
        }
        // Names in the aliased type are looked up from the alias's own
        // context, not from the use ([temp.res.general]/1): `f<int>(t)`
        // in a member alias finds the class's `f` when the alias is used
        // outside the class.
        let ctx = self.ast.decls.get(tmpl).ctx().unwrap_or(self.ast.tu);
        let pairs = self.inst_context_pairs(ctx);
        // Deprecation, access, and lambda numbering in a translation-unit or
        // namespace-scope alias use the current context at the use site,
        // whereas any other alias (class member, `extern "C++" { ... }`, or
        // `export` / `export { ... }`) enters its own declaration context
        // (clang's `CheckTemplateIdType` enters the alias's context whenever
        // `!Alias->getDeclContext()->isFileContext()`, where `isFileContext()`
        // is `TranslationUnit | Namespace` only; WP-3956, WP-4861).
        let is_file_ctx =
            matches!(self.kind_of(ctx), DeclKind::TranslationUnit | DeclKind::Namespace);
        let subst_ctx = if is_file_ctx { self.ctx } else { ctx };
        let use_ctx = self.access_start();
        let access_ctx = is_file_ctx.then_some(use_ctx);
        // clang substitutes the aliased type without its source
        // locations: diagnostics on types point at the alias
        // declaration's `using` (spec/sema-templates.md §4.10).
        let at = self.templ.alias_using_loc.get(&pattern).copied().unwrap_or(loc);
        // A member alias template of a class specialization: its aliased
        // type is written after the `using` of the pattern it was
        // instantiated from (the occurrence scope only; diagnostics keep
        // the use).
        let written_at = {
            let mut t = tmpl;
            let mut found = None;
            // Bounded: one step per enclosing class specialization.
            for _ in 0..64 {
                let p = self.ast.template_info(t).and_then(|i| i.pattern);
                found = p.and_then(|p| self.templ.alias_using_loc.get(&p).copied());
                match self.ast.instantiated_from(t) {
                    Some(f) if found.is_none() && f != t => t = f,
                    _ => break,
                }
            }
            found.unwrap_or(loc)
        };
        let checks = self.access_checks;
        let errors_before = self.diags.error_count();
        let trapped = self.sfinae_errors();
        let emitted_failures_before = self.emitted_failures.get();
        let saved_first = if alias_key.is_some() && self.inst.stack.is_sfinae() {
            self.save_outer_sfinae_first(trapped)
        } else {
            None
        };
        let attempt_mark = alias_key.and_then(|_| self.written_substitution_attempt_mark());
        let lambdas = self.ast.exprs.lambdas.len();
        // Dependent arguments (`AT<T>` in a template definition): the
        // aliased type is still a pattern, so a lambda in it gets a
        // dependent closure type (clang `ComputeLambdaDependency`'s
        // LDK_AlwaysDependent; `TemplState::dependent_subst_frame`,
        // WP-3860).
        let saved_dep = self.enter_dependent_subst_frame(dependent);
        let memo = self.begin_alias_written_memo(tmpl);
        let substitute = |s: &mut Self, args: &MultiLevelArgs| {
            s.in_inst_context(subst_ctx, |s| {
                s.access_ctx = access_ctx;
                let mut sub = Substituter::new(s, args);
                sub.written_locs = false;
                sub.map_contexts(&pairs);
                // The aliased type is written after the `using`: each of its
                // dependent names is its own occurrence there (§18.9.4).
                let scope = written::WrittenScope {
                    anchor: at,
                    ..written::WrittenScope::expansion(written_at)
                };
                sub.with_written_scope(scope, |sub| sub.ty(u, at))
            })
        };
        if shadow_cached_alias {
            self.key_scopes.shadow_alias_replays += 1;
        }
        let r = substitute(self, &args);
        if shadow_cached_alias {
            self.key_scopes.shadow_alias_replays -= 1;
        }
        let sfinae_trapped = self.sfinae_errors() > trapped;
        let cacheable = self.access_checks == checks
            && !sfinae_trapped
            && self.diags.error_count() == errors_before
            && self.emitted_failures.get() == emitted_failures_before
            && self.ast.exprs.lambdas.len() == lambdas;
        if let Some(k) = alias_key {
            if self.key_scope_records(k) {
                if let Ok(u) = r
                    && !sfinae_trapped
                {
                    let root = if dependent_args {
                        // Replaying dependent arguments can substitute the same
                        // requires-expression and change its declarations or
                        // consult a different cache. Use the ordinary run's
                        // canonical result for definition-time evidence, while
                        // preserving non-type expression arguments with their
                        // profiles (WP-4824).
                        // A dependent class-value conversion can carry facts
                        // outside the canonical argument profile. Keep the
                        // bound rows marked when that conversion was needed.
                        (subst_args == unconverted_args)
                            .then(|| self.ast.types.canonical_keeping_arg_exprs(u))
                    } else if subst_args == conv.canonical {
                        Some(u)
                    } else {
                        self.replay_alias_key_root(|s| {
                            let _ = args.levels.pop();
                            args.push(conv.canonical, tmpl, LevelMode::Substitute);
                            substitute(s, &args)
                        })
                    };
                    if let Some(root) = root {
                        self.replay_member_alias_type_rows(k, &pairs, false);
                        self.key_scope_set_root(k, &[kiln_ast::written_refs::RootSlot::ty(root)]);
                        if dependent_args {
                            self.key_scope_set_spelling_root(k, u);
                        }
                    } else {
                        self.key_scope_note_missing_root(k);
                    }
                } else if (r.is_err() || sfinae_trapped) && self.inst.stack.is_sfinae() {
                    self.replay_member_alias_type_rows(k, &pairs, true);
                }
            } else if let Ok(u) = r
                && !sfinae_trapped
            {
                self.check_skip_root_type(k, u);
                self.key_scope_check_spelling_root(k, u, dependent_args);
            }
        }
        self.templ.dependent_subst_frame = saved_dep;
        let availability_checked =
            self.inst.stack.frames.last().is_some_and(|f| f.availability_checked);
        self.pop_inst_frame();
        let mut withheld_complete = false;
        if let Some(k) = alias_key {
            let failed_reason = self.finish_nested_sfinae_reason(saved_first);
            let subst_failed = r.is_err() || sfinae_trapped;
            let close = if subst_failed {
                if self.inst.stack.is_sfinae() && !self.inst.fatal {
                    crate::written_keys::CloseKind::Failed {
                        reason: failed_reason,
                        reached: &[],
                        stable: self.ast.exprs.lambdas.len() == lambdas,
                    }
                } else {
                    crate::written_keys::CloseKind::Aborted
                }
            } else {
                crate::written_keys::CloseKind::Completed(
                    kiln_ast::written_refs::SubstOutcome::Substituted,
                )
            };
            let committed;
            (committed, withheld_complete) = self.close_attempt_key_with_omission(k, close);
            let covered_key = committed.or_else(|| {
                (!subst_failed)
                    .then(|| {
                        deleg.and_then(|d| {
                            self.ast.written_refs.subst_key_of(d.kind, d.template, d.args, d.extra)
                        })
                    })
                    .flatten()
            });
            if let Some(key_id) = covered_key {
                self.cover_attempt_occurrences_with_key(attempt_mark, key_id);
                if subst_failed
                    && let Some(d) = deleg
                    && self.ast.written_refs.subst_key(key_id).outcome
                        == kiln_ast::written_refs::SubstOutcome::Failed
                {
                    self.note_failed_child_delegation(parent_owner, d);
                }
            }
        }
        let facts = self.finish_alias_written_memo(memo, withheld_complete);
        let Ok(u) = r else {
            self.enable_if_alias_failure(tmpl, written.first().copied());
            return Err(());
        };
        if !sfinae_trapped {
            if self.diags.error_count() == errors_before {
                self.note_completed_alias_substitution(deleg, dependent_args);
            } else {
                self.note_errored_written_substitution(deleg);
            }
        }
        // A substitution that checked access or availability depends on
        // the context of the use, so redo it on each use, as clang does. One whose
        // error a SFINAE context captured (a narrowing list element in a
        // `decltype`) or that produced any error or SFINAE-failure-class
        // diagnostic regardless of mapped severity (such as downgraded or
        // suppressed `-Wc++11-narrowing`; WP-4828) is redone too, so every use
        // diagnoses or fails SFINAE ([temp.deduct.general]/8, [temp.alias]/2,
        // [dcl.init.list]/7). One that created a lambda produces a fresh closure
        // type at each use ([expr.prim.lambda.closure]/1).
        // A quiet comparison also leaves no entry for a later recording
        // use to hit without lookup facts (§18.19). Nor does, below level
        // 22, a use whose type argument alone is instantiation-dependent
        // (`Q<Et<sizeof(void_t<decltype(T::x)> *) != 0, long>>`): its
        // canonical list is that of an ordinary `Q<long>`, which has a
        // written-reference key where this use has none (WP-5845).
        if cacheable
            && !as_written
            && (sugared || dependent_args || !dependent_sugar)
            && !availability_checked
            && self.key_scopes.replaying_alias_root.is_none()
            && !shadow_cached_alias
            && !self.ast.written_refs.in_quiet_window()
        {
            self.check_alias_cache_key(key, conv.sugared, loc);
            let inserted = self.inst.alias_cache.insert(key, u).is_none();
            if inserted
                && self.key_scopes.image_builds != 0
                && let Some(d) = deleg
            {
                self.key_scopes.image_alias_cache.push((key, d));
            }
            if let Some(facts) = facts {
                self.written_memos.rhs.insert(key, facts);
            } else {
                self.written_memos.rhs.remove(&key);
            }
        }
        Ok(self.alias_spec_type(name, list, u, conv, written_count))
    }

    /// Number of cached alias-template expansions in `alias_cache` (for tests).
    #[doc(hidden)]
    pub fn alias_cache_len(&self) -> usize {
        self.inst.alias_cache.len()
    }

    fn note_completed_alias_substitution(
        &mut self,
        delegation: Option<kiln_ast::written_refs::SubstDelegation>,
        dependent_args: bool,
    ) {
        // The verifier expects a key for a definition-time substitution only
        // when the run was settled enough to commit one.
        self.note_completed_written_substitution(delegation.filter(|&d| {
            !dependent_args || self.ast.written_refs.subst_delegation_key(d).is_some()
        }));
    }

    /// Builds the keyed type with canonical arguments, preserving the
    /// type-id's own sugar and expression nodes. The ordinary run supplies
    /// the written lookups and cache entries. A root-only closure keeps its
    /// nodes but does not advance numbering for the ordinary run.
    ///
    /// Note (WP-4792): every current call site (`templ/class.rs`,
    /// `templ/args.rs`) is guarded by a recording `KeyScopeId` opened via
    /// `key_scope_open_with_region`, which requires `written_refs.subst_keys_on()`
    /// (`written_refs.is_on() && subst.on`), and every `set_on(false)` in
    /// `kiln_sema` is balanced before returning. Because this function turns
    /// `written_refs.on` off before invoking `substitute`, nested alias or
    /// NTTP-type substitutions receive `None` from `key_scope_open_with_region`
    /// and cannot re-enter this function recursively. Thus `was_on == false`
    /// and an already-active replay are currently unreachable; the save/restore
    /// is kept defensively against future callers or re-entrant paths.
    pub(super) fn replay_alias_key_root(
        &mut self,
        substitute: impl FnOnce(&mut Self) -> SubstResult<QualType>,
    ) -> Option<QualType> {
        let capture = self.open_capture(true);
        let failures = self.failures.get();
        let emitted_failures = self.emitted_failures.get();
        let access_checks = self.access_checks;
        let delayed_access = self.delayed_access.len();
        let delayed_deprecations = self.delayed_deprecations.len();
        let delayed_typos = self.delayed_typos.len();
        let availability_checked = self.inst.stack.frames.last().map(|f| f.availability_checked);
        let numbering = self.lambda_mangle.begin_probe();
        self.key_scope_suspend();
        // A quiet window (spec/ast.md §18.19): the replay of a substitution
        // recorded under its own key.
        let quiet = self.ast.written_refs.enter_quiet();
        let before_replay = self.decl_count();
        let was_replaying = self.key_scopes.replaying_alias_root.replace(before_replay);
        let result = self.discarding_pending_uses(substitute);
        self.key_scopes.replaying_alias_root = was_replaying;
        self.ast.written_refs.leave_quiet(quiet);
        self.key_scope_resume();
        self.lambda_mangle.end_probe(numbering, true);
        if let (Some(avail), Some(f)) = (availability_checked, self.inst.stack.frames.last_mut()) {
            f.availability_checked = avail;
        }
        self.delayed_typos.truncate(delayed_typos);
        self.delayed_deprecations.truncate(delayed_deprecations);
        self.delayed_access.truncate(delayed_access);
        self.access_checks = access_checks;
        self.failures.set(failures);
        self.emitted_failures.set(emitted_failures);
        let held = self.close_capture(capture);
        self.refile_stash(held.serial, true);
        if held.has_error() { None } else { result.ok() }
    }
    /// The sugar type `name<written>` over aliased type `u`. It keeps the
    /// arguments as written for printing, and records its full canonical
    /// converted argument list and leading written count as its identity
    /// ([temp.alias]/2, [temp.type]/1: `A<1 + 2>` and `A<3>` are the same
    /// specialization; clang's `CheckTemplateArgumentList`), for both
    /// non-dependent sites (which `^^A<1 + 2>` reflects,
    /// spec/sema-templates.md §4.10) and dependent sites (so a tooling
    /// client can match defaulted parameters against `DefaultArg` keys,
    /// spec/ast.md §18.14.13).
    fn alias_spec_type(
        &mut self,
        name: TemplateNameId,
        written: ArgListId,
        u: QualType,
        conv: ConvertedArgs,
        written_count: usize,
    ) -> QualType {
        let t = self.ast.types.template_specialization(name, written, Some(u), true);
        self.ast.types.note_alias_converted(t.ty(), written, conv.canonical, written_count);
        t
    }

    /// clang 19's `enable_if_t` rewrite (`CheckTemplateIdType`,
    /// spec/sema-templates.md §5.7.1): when substituting an alias named
    /// `enable_if_t` or `__enable_if_t` failed in a SFINAE context with the
    /// `'enable_if' cannot be used` error, the captured error is replaced
    /// by the failed requirement of the alias's first argument, at the
    /// same location. Only the deduction-failure note's text changes.
    fn enable_if_alias_failure(&mut self, tmpl: DeclId, first: Option<TemplateArg>) {
        if !self.inst.stack.is_sfinae()
            || !matches!(self.decl_name(tmpl).as_str(), "enable_if_t" | "__enable_if_t")
        {
            return;
        }
        let Some(ArgView::Expr { expr, .. }) = first.map(|a| a.view()) else {
            return;
        };
        let mut sf = self.inst.sfinae.borrow_mut();
        let Some(st) = sf.last_mut() else { return };
        let Some(old) = st.first.as_ref() else { return };
        if old.id() != Some(DiagId::sema_typename_nested_not_found_enable_if) {
            return;
        }
        let at = old.loc();
        drop(sf);
        let failed = self.failed_condition(expr);
        let d = self
            .diag(DiagId::sema_typename_nested_not_found_requirement, at)
            .arg(self.requirement_text(failed))
            .range(self.expr_range(failed));
        if let Some(st) = self.inst.sfinae.borrow_mut().last_mut() {
            st.first = Some(d);
        }
    }

    /// [temp.arg.nontype]/2: the argument for a non-type parameter of class
    /// type is a converted constant expression of that type. A
    /// value-dependent argument is kept as written by
    /// [`Self::check_template_args`] (it is evaluated when substituted);
    /// an alias template, substituted at once, is substituted with it
    /// converted to the parameter's type (`const n`, clang's
    /// `CheckTemplateArgument` performing the initialization), so `N.i` in
    /// `template <n N> using A = decltype(N.i)` names a member of `n` for
    /// `A<X>` with `int X` (WP-1497). O(1) unless an argument is such an
    /// expression.
    fn convert_dependent_class_nttp_args(
        &mut self,
        tmpl: DeclId,
        list: ArgListId,
        loc: Loc,
    ) -> ArgListId {
        let n = self.ast.types.args(list).len();
        let mut out: Option<Vec<TemplateArg>> = None;
        let head = self.head_template(tmpl);
        for i in 0..n {
            let a = self.ast.types.args(list)[i];
            let ArgView::Expr { expr, .. } = a.view() else { continue };
            let Some(info) = self.ast.template_info(head).copied() else { break };
            let pl = self.ast.templates.param_list(info.params).params;
            let Some(p) = self.ast.lists.iter::<DeclId>(pl).nth(i) else { break };
            if self.kind_of(p) != DeclKind::NonTypeTemplateParm {
                continue;
            }
            let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
            let ety = self.ast.exprs.get(expr).ty();
            let t = &self.ast.types;
            if t.is_dependent(pty)
                || t.as_record(pty).is_none()
                || t.is_dependent(ety)
                || self.is_err_expr(expr)
            {
                continue;
            }
            // Checked by `check_template_args`: no new diagnostic.
            let Ok(c) = self.convert_dependent_class_nttp_arg(pty, expr, loc) else { continue };
            if c == expr {
                continue;
            }
            let v = TemplateArg::expr(c, Some(self.ast.profile_expr(c)));
            out.get_or_insert_with(|| self.ast.types.args(list).to_vec())[i] = v;
        }
        out.map_or(list, |v| self.ast.types.arg_list(&v))
    }

    /// Whether the converted list `canonical` has the value of an argument
    /// that `sugared` has as an instantiation-dependent expression
    /// (`sizeof(void_t<decltype(T::x)> *) != 0`): the expression is not
    /// value-dependent, but its substitution can fail. An argument of a
    /// parameter pack keeps its expression in both lists.
    fn holds_inst_dependent_value(&self, sugared: ArgListId, canonical: ArgListId) -> bool {
        let t = &self.ast.types;
        sugared != canonical
            && t.arg_list_flags(sugared).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
            && t.args(sugared)
                .iter()
                .zip(t.args(canonical))
                .any(|(&s, &c)| self.is_inst_dependent_value(s, c))
    }

    /// Whether `value` is the value of the instantiation-dependent
    /// expression `written`.
    fn is_inst_dependent_value(&self, written: TemplateArg, value: TemplateArg) -> bool {
        matches!(written.view(), ArgView::Expr { .. })
            && matches!(value.view(), ArgView::Value { .. })
            && self.ast.types.arg_flags(written).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
    }

    /// `sugared` with the value from `canonical` for every argument
    /// [`Self::is_inst_dependent_value`] names. `None` when one of them
    /// still holds an unexpanded pack and what it was converted to may be
    /// a placeholder ([`Self::pack_value_is_evaluated`]).
    fn inst_dependent_values(
        &mut self,
        sugared: ArgListId,
        canonical: ArgListId,
    ) -> Option<ArgListId> {
        let mut out = self.ast.types.args(sugared).to_vec();
        for (s, &c) in out.iter_mut().zip(self.ast.types.args(canonical)) {
            if self.is_inst_dependent_value(*s, c) {
                let pack = self.ast.types.arg_flags(*s).contains(TypeFlags::UNEXPANDED_PACK);
                if let ArgView::Expr { expr, .. } = s.view()
                    && (pack && !self.pack_value_is_evaluated(expr)
                        || self.named_args_hold_pack(expr))
                {
                    return None;
                }
                *s = c;
            }
        }
        Some(self.ast.types.arg_list(&out))
    }

    /// Whether the value of `e`, which holds an unexpanded pack and is
    /// not value-dependent, was evaluated: a type trait over a pack is not
    /// and reads `false` until the expansion
    /// (`__is_same(void_t<decltype(T::x)>, void)`). Only the forms listed
    /// here count, with everything below them, the types they write
    /// included (`sizeof(char[__is_same(..) + 1])`); any other keeps its
    /// expression.
    fn pack_value_is_evaluated(&self, e: kiln_ast::ExprId) -> bool {
        let x = &self.ast.exprs;
        let mut stack = vec![e];
        while let Some(e) = stack.pop() {
            let written = match x.get(e).kind() {
                ExprKind::IntegerLiteral
                | ExprKind::CXXBoolLiteralExpr
                | ExprKind::CharacterLiteral
                | ExprKind::ParenExpr
                | ExprKind::InitListExpr
                | ExprKind::UnaryOperator
                | ExprKind::BinaryOperator
                | ExprKind::ConditionalOperator
                | ExprKind::ImplicitCastExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::ExpressionTraitExpr => None,
                ExprKind::CStyleCastExpr
                | ExprKind::CXXFunctionalCastExpr
                | ExprKind::CXXStaticCastExpr => {
                    Some(x.cast_written_type(e).unwrap_or_else(|| x.get(e).ty()))
                }
                ExprKind::UnaryExprOrTypeTraitExpr => x.trait_type_arg(e),
                ExprKind::CallExpr if self.calls_plain_function(e) => {
                    stack.extend(self.ast.lists.iter::<kiln_ast::ExprId>(x.call_args(e)));
                    continue;
                }
                _ => return false,
            };
            x.children_into(e, &self.ast.lists, &mut stack);
            if written.is_some_and(|t| !self.pack_type_exprs_into(t, &mut stack)) {
                return false;
            }
        }
        true
    }

    /// Whether `e` names a function with written template arguments that hold
    /// an unexpanded pack (`f<__is_same(void_t<decltype(T::x)>, void)>()`),
    /// itself or in a type or argument written in it. The reference to the
    /// function, and so `e`, does not show the pack (WP-6028): its value may
    /// be the placeholder of [`Self::pack_value_is_evaluated`].
    pub(crate) fn named_args_hold_pack(&self, e: kiln_ast::ExprId) -> bool {
        let (x, types) = (&self.ast.exprs, &self.ast.types);
        let mut stack = vec![e];
        while let Some(e) = stack.pop() {
            if let Some(extra) = x.decl_ref_extra(e) {
                if let Some(args) = extra.template_args {
                    if types.arg_list_flags(args).contains(TypeFlags::UNEXPANDED_PACK) {
                        return true;
                    }
                    types.written_arg_exprs(args, &mut stack);
                }
                if let Some(nns) = extra.qualifier {
                    types.written_nns_exprs(nns, &mut stack);
                }
            }
            let written = match x.get(e).kind() {
                ExprKind::UnaryExprOrTypeTraitExpr => x.trait_type_arg(e),
                k if k.is_cast() => x.cast_written_type(e),
                _ => None,
            };
            if let Some(t) = written {
                types.written_exprs(t, &mut stack);
            }
            x.children_into(e, &self.ast.lists, &mut stack);
        }
        false
    }

    /// Adds to `out` the array bounds that the written type `t` holds over an
    /// unexpanded pack, also in a template argument. `false` for a type of
    /// any other form. A type that is itself dependent (`decltype(T::x)`)
    /// adds none: an expression whose value needs it is value-dependent.
    fn pack_type_exprs_into(&self, t: QualType, out: &mut Vec<kiln_ast::ExprId>) -> bool {
        let types = &self.ast.types;
        let mut stack = vec![TemplateArg::ty(t)];
        while let Some(a) = stack.pop() {
            let flags = types.arg_flags(a);
            if !flags.contains(TypeFlags::UNEXPANDED_PACK) || flags.contains(TypeFlags::DEPENDENT) {
                continue;
            }
            let ArgView::Type(t) = a.view() else {
                return false;
            };
            match types.view(t.ty()) {
                TypeView::Pointer(u) | TypeView::LValueRef(u) | TypeView::RValueRef(u) => {
                    stack.push(TemplateArg::ty(u));
                }
                TypeView::ConstantArray(a) => {
                    stack.push(TemplateArg::ty(a.elem));
                    out.extend(a.size_expr);
                }
                TypeView::TemplateSpecialization { args, .. } => {
                    stack.extend_from_slice(types.args(args));
                }
                TypeView::Elaborated { named, .. } => stack.push(TemplateArg::ty(named)),
                _ => return false,
            }
        }
        true
    }

    /// Whether `call` calls a function that is no template specialization,
    /// by its name: nothing below the callee can then hold an expression
    /// over a pack.
    fn calls_plain_function(&self, call: kiln_ast::ExprId) -> bool {
        self.call_callee_ref(call)
            .map(|r| self.ast.exprs.decl(r))
            .is_some_and(|f| self.ast.spec_info(self.ast.first(f)).is_none())
    }

    /// The aliased type of `tmpl` for `conv` with the values of its
    /// instantiation-dependent arguments, as a use that writes the values
    /// has it. `None` when a value is not known yet or the substitution
    /// fails: no diagnostic, because the use may be in a template that is
    /// never instantiated.
    fn alias_type_by_value(
        &mut self,
        name: TemplateNameId,
        tmpl: DeclId,
        conv: ConvertedArgs,
        loc: Loc,
        check_availability: bool,
    ) -> Option<QualType> {
        let values = self.inst_dependent_values(conv.sugared, conv.canonical)?;
        let args = self.flat_template_args(values);
        let form = |s: &mut Self| {
            s.alias_template_type_with_availability(name, tmpl, &args, &[], loc, false)
        };
        // The trial's frame owns no names and is not shown in notes.
        let mut held = Vec::new();
        let (r, failed) = self.in_constraint_trial_held(loc, &mut held, form)?;
        failed.ok()?;
        let mut u = r.ok()?;
        if check_availability
            && let Some(pattern) = self.ast.template_info(tmpl).and_then(|i| i.pattern)
        {
            self.warn_alias_template_availability(tmpl, pattern, loc);
        }
        // The trial held back warnings (a deprecated class the alias
        // names): formed again outside it, the alias reports them with the
        // context notes of the use, or with the declaration being parsed,
        // which drops them when it is deprecated itself.
        if !held.is_empty() {
            u = form(self).unwrap_or(u);
        }
        // The type under the inner use's own template-id.
        Some(self.ast.types.desugar_once(u))
    }

    /// An entry of the alias cache was made with the arguments its key
    /// names (WP-5845): an entry made with an instantiation-dependent
    /// expression would give its unresolved type to every use of the value.
    fn check_alias_cache_key(&self, key: (DeclId, ArgListId), sugared: ArgListId, loc: Loc) {
        let agrees = !self.holds_inst_dependent_value(sugared, key.1);
        debug_assert!(agrees, "alias cache key has a value the substitution did not use");
        if !agrees && self.key_scopes.completed_substitutions.is_some() {
            let msg = format!(
                "cached type of alias '{}' was substituted with an argument its key does not name",
                self.decl_name(key.0)
            );
            self.diag(DiagId::drv_verify_written_refs, loc).arg(msg).emit(self.diags);
        }
    }

    /// The arguments an alias template is substituted with: canonical,
    /// except that an injected-class-name argument stays one (clang's
    /// canonical `InjectedClassNameType` prints as `X<T>`, where kiln's
    /// canonical form is the dependent specialization).
    fn alias_subst_args(&mut self, sugared: ArgListId) -> ArgListId {
        let out: Vec<TemplateArg> = self
            .ast
            .types
            .args(sugared)
            .to_vec()
            .into_iter()
            .map(|a| match a.view() {
                // A pack expansion keeps the pack it names: canonical,
                // it would name no parameter, and `sizeof...` of the
                // alias's pack could not count it (`A<sizeof...(T)>`
                // with `T` := `{int, U...}` is `1 + sizeof...(U)`).
                ArgView::Type(_) if self.is_pack_expansion_arg(a) => a,
                ArgView::Type(q) if q.quals().is_empty() => {
                    let mut t = q;
                    loop {
                        if matches!(self.ast.types.view(t.ty()), TypeView::InjectedClassName { .. })
                        {
                            break TemplateArg::ty(t);
                        }
                        let n = self.ast.types.desugar_once(t);
                        if n == t {
                            break self.ast.types.canonical_arg(a);
                        }
                        t = n;
                    }
                }
                // A dependent expression stays one: its canonical form
                // (a profile) cannot be substituted.
                ArgView::Expr { profile: Some(_), .. } => a,
                // A pack holding a pack expansion (`index_sequence<Is...>`)
                // keeps its elements substitutable the same way.
                ArgView::Pack(l)
                    if self.ast.types.args(l).iter().any(|&e| {
                        matches!(e.view(), ArgView::Expr { profile: Some(_), .. })
                            || self.is_pack_expansion_arg(e)
                    }) =>
                {
                    TemplateArg::pack(self.alias_subst_args(l))
                }
                _ => self.ast.types.canonical_arg(a),
            })
            .collect();
        self.ast.types.arg_list(&out)
    }

    /// The class template specialization, or member class of one, that
    /// `q` names (through sugar and arrays), if any and not yet defined.
    pub(crate) fn undefined_spec(&self, q: QualType) -> Option<DeclId> {
        let mut t = q;
        while let Some(e) = self.ast.types.element(t) {
            if !self.ast.types.is_array(t) {
                break;
            }
            t = e;
        }
        let r = self.ast.types.as_record(t)?;
        if self.ast.spec_info(r).is_none() && self.ast.instantiated_from(r).is_none() {
            return None;
        }
        self.ast.definition(r).is_none().then_some(r)
    }

    /// [`Sema::undefined_spec`] for a request that instantiates the class
    /// when it is undefined: in an evaluation session's run, a class found
    /// defined reaches its kept instantiation (spec/eval-session.md §5.1
    /// `Class`).
    pub(crate) fn undefined_spec_at(&mut self, q: QualType, loc: Loc) -> Option<DeclId> {
        let r = self.undefined_spec(q);
        if r.is_none() && self.eval_replay.is_some() {
            self.sess_reach_class(q, loc);
        }
        r
    }

    /// In a session's run: the class or enumeration `q` names (through
    /// arrays), if it was instantiated in a run, is reached at `loc`.
    pub(crate) fn sess_reach_class(&mut self, q: QualType, loc: Loc) {
        let mut t = q;
        while self.ast.types.is_array(t)
            && let Some(e) = self.ast.types.element(t)
        {
            t = e;
        }
        if let Some(r) = self.ast.types.as_record(t).or_else(|| self.ast.types.as_enum(t)) {
            self.sess_reach_class_decl(r, loc);
        }
    }

    /// [`Sema::undefined_spec`] for a reflection query that completes `t`
    /// when it is undefined (`oven` the evaluation's; `gate`: the query's
    /// context when it instantiates only outside a trial evaluation): in a
    /// session's run, a class found defined where the query would have
    /// instantiated it reaches its kept instantiation, as
    /// [`Sema::undefined_spec_at`].
    pub(crate) fn meta_undefined_spec(
        &mut self,
        t: QualType,
        gate: Option<&kiln_oven::MetaCtx>,
        loc: Loc,
        oven: &mut kiln_oven::Oven,
    ) -> bool {
        if self.undefined_spec(t).is_some() {
            return true;
        }
        if self.eval_replay.is_some()
            && gate.is_none_or(|c| !c.trial && self.inst.eval_loc.is_some())
        {
            self.lend_oven(oven, |s| s.sess_reach_class(t, loc));
        }
        false
    }

    /// In a session's run: class or enumeration `r`, when defined by an
    /// instantiation recorded in a run, is reached at `loc`.
    pub(crate) fn sess_reach_class_decl(&mut self, r: DeclId, loc: Loc) {
        let key = crate::session::Key::Class(self.ast.first(r));
        self.sess_reach_at(&key, loc);
    }

    /// The member enumeration of a class template specialization that `q`
    /// names, if not yet defined: a scoped one is defined only when
    /// required ([temp.inst]/3, `Substituter::enum_decl`).
    pub(crate) fn undefined_member_enum(&self, q: QualType) -> Option<DeclId> {
        let e = self.ast.types.as_enum(q)?;
        (self.ast.definition(e).is_none() && self.ast.instantiated_from(e).is_some()).then_some(e)
    }

    /// Defines member enumeration `e` of a class template specialization
    /// if it is one and not yet defined (`using enum`, a qualified
    /// enumerator named from a template's pattern).
    pub(crate) fn require_member_enum(&mut self, e: DeclId, loc: Loc) {
        if self.kind_of(e) == DeclKind::Enum
            && self.ast.definition(e).is_none()
            && self.ast.instantiated_from(e).is_some()
        {
            let _ = self.instantiate_class(e, loc, false);
        } else if self.eval_replay.is_some() {
            self.sess_reach_class_decl(e, loc);
        }
    }

    /// Whether `q` is complete at `loc`, first instantiating the class
    /// template specialization it names ([temp.inst]/2: a complete type
    /// is required). Errors in the instantiation are diagnosed.
    pub fn require_complete(&mut self, q: QualType, loc: Loc) -> bool {
        let complete = self.require_complete_unnoted(q, loc);
        self.note_complete_required(q);
        complete
    }

    /// [`Sema::require_complete`] for a lookup-only completion (rule B,
    /// spec/ast.md §18.14.11; [`Sema::link_completion_no_base_read`]): a
    /// base-specifier (the base's base-specifier choice is read by the
    /// derived class's readers) and a class member access (its lookup
    /// reads the choices of the bases it enters).
    pub(crate) fn require_complete_no_base_read(&mut self, q: QualType, loc: Loc) -> bool {
        if let Some(r) = self.undefined_spec_at(q, loc) {
            let _ = self.instantiate_class(r, loc, true);
        }
        if let Some(r) = self.ast.types.as_record(self.base_element(q)) {
            self.link_completion_no_base_read(r);
        }
        let complete = self.is_complete(q);
        self.note_complete_required(q);
        complete
    }

    /// As [`Sema::require_complete`], but the class is not noted as
    /// required: clang's `isCompleteType` followed, only for an
    /// incomplete type, by `RequireCompleteType` for its diagnostic
    /// (`lookupStdTypeTraitMember`, the `std::tuple_size` and
    /// `std::tuple_element` of a structured binding).
    pub(crate) fn require_complete_unnoted(&mut self, q: QualType, loc: Loc) -> bool {
        if let Some(r) = self.undefined_spec_at(q, loc) {
            let _ = self.instantiate_class(r, loc, true);
        }
        if let Some(r) = self.ast.types.as_record(self.base_element(q)) {
            self.link_completion(r, None);
        }
        self.is_complete(q)
    }

    /// Records that the unit required the class `q` names (through sugar,
    /// not through arrays) to be complete: clang's `RequireCompleteType`
    /// sets `setCompleteDefinitionRequired` on the type's declaration,
    /// which `-g` reads (limited debug information describes a class
    /// never required complete as a declaration; spec/codegen.md §5.1).
    /// Called by kiln's forms of `RequireCompleteType` only:
    /// [`Sema::require_complete`], [`Sema::require_complete_reported`],
    /// [`Sema::instantiation_fails`], the
    /// nested-name-specifier checks ([`Sema::require_complete_nns`],
    /// [`Sema::require_complete_nns_ctx`]), `use_ctor` (every constructor
    /// initialization), a call of a class object, an anonymous union or
    /// struct member and a closure type (always);
    /// `require_complete_silent` is clang's `isCompleteType`, which does
    /// not set it. A class that is not complete here (being defined,
    /// never defined) is left alone, as clang's `RequireCompleteType`
    /// fails for it.
    pub(crate) fn note_complete_required(&mut self, q: QualType) {
        if let Some(r) = self.ast.types.as_record(q)
            && let Some(def) = self.ast.definition(r)
            && self.is_complete(q)
        {
            self.ast.decls.set_complete_definition_required(def);
        }
    }

    /// Whether this use of `q` instantiates a class template
    /// specialization whose instantiation fails ([temp.inst]/2, diagnosed
    /// then). clang's `RequireCompleteType` returns the instantiation's
    /// invalidity, so the use that instantiated it fails quietly (`A<int>
    /// a;` is an invalid variable, `p->g()` builds no call and so does not
    /// instantiate `g`); later uses find the class complete.
    ///
    /// Every caller is one of clang's `RequireCompleteType` sites (a
    /// member access, a base, a field, a variable or parameter
    /// definition, a construction), so a class found complete is noted
    /// as required ([`Sema::note_complete_required`]).
    pub(crate) fn instantiation_fails(&mut self, q: QualType, loc: Loc) -> bool {
        self.instantiation_fails_as(q, loc, true)
    }

    /// [`Sema::instantiation_fails`] for a member access, whose completion
    /// is requested only to look the member up, and for a base-specifier
    /// ([`Sema::link_completion_no_base_read`]).
    pub(crate) fn instantiation_fails_no_base_read(&mut self, q: QualType, loc: Loc) -> bool {
        self.instantiation_fails_as(q, loc, false)
    }

    fn instantiation_fails_as(&mut self, q: QualType, loc: Loc, reads_bases: bool) -> bool {
        let mut failed = false;
        if let Some(r) = self.undefined_spec_at(q, loc)
            && !self.instantiate_class(r, loc, true)
            && self.ast.decls.get(r).has(DeclFlags::INVALID)
            && self.ast.definition(r).is_some()
        {
            self.inst.undefined_diagnosed.set(None);
            failed = true;
        }
        if let Some(r) = self.ast.types.as_record(self.base_element(q)) {
            if reads_bases {
                self.link_completion(r, None);
            } else {
                self.link_completion_no_base_read(r);
            }
        }
        if failed {
            return true;
        }
        self.note_complete_required(q);
        false
    }

    /// As [`Sema::require_complete`], but an undefined template is not
    /// diagnosed (the caller reports the incomplete type).
    pub fn require_complete_silent(&mut self, q: QualType, loc: Loc) -> bool {
        self.require_complete_silent_as(q, loc, true)
    }

    /// As [`Sema::require_complete_silent`] for an implicit conversion
    /// sequence, which gives the class no point of instantiation: the
    /// notes of an error in it name the operand's place, `at`.
    pub(crate) fn require_complete_operand(
        &mut self,
        q: QualType,
        at: impl FnOnce(&Self) -> Loc,
    ) -> bool {
        let Some(r) = self.undefined_spec(q) else {
            return self.require_complete_silent(q, Loc::INVALID);
        };
        let at = at(self);
        let outer = self.cand_scratch.completing.replace((r, at));
        let complete = self.require_complete_silent(q, Loc::INVALID);
        self.cand_scratch.completing = outer;
        complete
    }

    fn require_complete_silent_as(&mut self, q: QualType, loc: Loc, reads_bases: bool) -> bool {
        if let Some(r) = self.undefined_spec_at(q, loc) {
            let _ = self.instantiate_class(r, loc, false);
        }
        if let Some(r) = self.ast.types.as_record(self.base_element(q)) {
            if reads_bases {
                self.link_completion(r, None);
            } else {
                self.link_completion_no_base_read(r);
            }
        }
        self.is_complete(q)
    }

    /// As [`Sema::require_complete_silent`] for a caller that is clang's
    /// `RequireCompleteType` with its own diagnostic (the coroutine
    /// library types): a complete class is noted as required
    /// ([`Sema::note_complete_required`]).
    pub(crate) fn require_complete_reported(&mut self, q: QualType, loc: Loc) -> bool {
        let complete = self.require_complete_silent(q, loc);
        self.note_complete_required(q);
        complete
    }

    /// As [`Sema::require_complete_reported`] for the class whose own
    /// member an instantiation maps a pattern member to: that lookup
    /// never enters the bases, so it does not read their choices (rule B,
    /// spec/ast.md §18.14.11; [`Sema::link_completion_no_base_read`]).
    pub(crate) fn require_complete_own_member(&mut self, q: QualType, loc: Loc) -> bool {
        let complete = self.require_complete_silent_as(q, loc, false);
        self.note_complete_required(q);
        complete
    }

    /// Instantiates class `d` at `loc` if it is an undefined class
    /// template specialization or member class of one ([temp.inst]/2;
    /// clang's `RequireCompleteType` in `TryConstructorInitialization`,
    /// `isCompleteType` in `TryUserDefinedConversion`), before an
    /// initialization looks at its constructors. An undefined template is
    /// not diagnosed: the caller reports the incomplete class.
    pub(crate) fn instantiate_for_init(&mut self, d: DeclId, loc: Loc) {
        if (self.ast.spec_info(d).is_some() || self.ast.instantiated_from(d).is_some())
            && self.ast.definition(d).is_none()
        {
            let _ = self.instantiate_class(d, loc, false);
        } else if self.eval_replay.is_some() {
            self.sess_reach_class_decl(d, loc);
        }
        self.link_completion(d, None);
    }

    /// The point of instantiation of a class or enumeration completed as
    /// a nested-name-specifier component written at `loc`: clang 22 uses
    /// the begin of the whole specifier (`SS.getBeginLoc()`; spec/sema.md
    /// §1.1), clang 19 the component. Consumes [`Sema::nns_start`].
    pub(crate) fn nns_poi(&mut self, loc: Loc) -> Loc {
        let start = self.nns_start.take();
        if self.clang_compat >= 22 { start.unwrap_or(loc) } else { loc }
    }

    /// [`Sema::nns_poi`] without consuming [`Sema::nns_start`].
    pub(crate) fn nns_poi_peek(&self, loc: Loc) -> Loc {
        if self.clang_compat >= 22 { self.nns_start.unwrap_or(loc) } else { loc }
    }

    /// A class named in a nested-name-specifier must be complete
    /// ([expr.prim.id.qual]/1); false after a diagnostic.
    pub fn require_complete_nns(&mut self, q: QualType, loc: Loc) -> bool {
        if self.eval_replay.is_some() && self.undefined_spec(q).is_none() {
            self.sess_reach_class(q, self.nns_poi_peek(loc));
        }
        if let Some(r) = self.undefined_spec(q) {
            let poi = self.nns_poi(loc);
            if self.instantiate_class(r, poi, true) {
                self.link_completion_no_base_read(r);
                self.note_complete_required(q);
                return true;
            }
            self.link_completion_no_base_read(r);
            // A declared, never defined explicit specialization
            // ([temp.expl.spec]/1) is reported here as incomplete.
            if self
                .ast
                .spec_info(r)
                .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization)
            {
                let d =
                    self.diag(DiagId::sema_incomplete_nested_name_spec, poi).arg(self.ty_arg(q));
                let d = self.incomplete_note(d, q);
                self.emit(d);
            }
            return false;
        }
        if let Some(e) = self.undefined_member_enum(q) {
            // A scoped member enumeration is defined when named in a
            // nested-name-specifier (clang `RequireCompleteDeclContext`);
            // one without a definition is opaque, so its scope is empty.
            let poi = self.nns_poi(loc);
            let _ = self.instantiate_class(e, poi, false);
            return true;
        }
        if let Some(r) = self.ast.types.as_record(q)
            && !self.is_complete(q)
            // The class being defined may be named: lookup finds the
            // members declared so far ([class.mem.general]/8; clang's
            // `RequireCompleteDeclContext`), e.g. `C::duration` in a
            // default template argument substituted inside `C`.
            && !self
                .defining
                .iter()
                .chain(&self.suspended_defining)
                .any(|&x| self.ast.first(x) == self.ast.first(r))
        {
            let d = self.diag(DiagId::sema_incomplete_nested_name_spec, loc).arg(self.ty_arg(q));
            let d = self.incomplete_note(d, q);
            self.emit(d);
            return false;
        }
        if let Some(r) = self.ast.types.as_record(q) {
            self.link_completion_no_base_read(r);
        }
        self.note_complete_required(q);
        true
    }

    /// The class or enumeration `ctx` that a nested-name-specifier
    /// component `name::` at `loc` named, before the next name is looked
    /// up in it: it must be complete ([expr.prim.id.qual]/1, clang's
    /// `RequireCompleteDeclContext` at the last qualifier's name). A
    /// dependent context is checked at instantiation, a class being
    /// defined is complete enough, a namespace is accepted. The type
    /// prints fully qualified (clang prints the context's own type, not
    /// the typedef that named it); the location is [`Sema::nns_poi`].
    /// False after a diagnostic.
    pub fn require_complete_nns_ctx(&mut self, ctx: DeclId, loc: Loc) -> bool {
        if !self.nns_ctx_incomplete(ctx) {
            self.nns_start = None;
            if self.kind_of(ctx) == DeclKind::CXXRecord {
                self.link_completion_no_base_read(ctx);
                if let Some(q) = self.ast.decls.get(ctx).ty() {
                    self.note_complete_required(q);
                }
            }
            return true;
        }
        let kind = self.kind_of(ctx);
        let ty = self.tag_type(ctx);
        let at = self.nns_poi(loc);
        let d = self
            .diag(DiagId::sema_incomplete_nested_name_spec, at)
            .arg(format!("'{}'", self.decl_ty_str(ty)));
        // An opaque enumeration gets no note (clang).
        let d = if kind == DeclKind::CXXRecord { self.incomplete_note(d, ty) } else { d };
        self.emit(d);
        false
    }

    /// Whether [`Sema::require_complete_nns_ctx`] rejects `ctx`: a class
    /// or enumeration declared but never defined, neither dependent, nor
    /// declared in a template, nor a template specialization (those are instantiated on demand).
    pub fn nns_ctx_incomplete(&self, ctx: DeclId) -> bool {
        matches!(self.kind_of(ctx), DeclKind::CXXRecord | DeclKind::Enum)
            && self.ast.definition(ctx).is_none()
            && !self.is_dependent_ctx(ctx)
            // A member of a template (clang `isDependentContext`).
            && !self.ast.decls.get(ctx).has(DeclFlags::DEPENDENT_CTX)
            && self.ast.spec_info(ctx).is_none()
            && self.ast.instantiated_from(ctx).is_none()
    }

    /// The arguments of specialization `spec` by depth (§5.1).
    pub(crate) fn spec_args(&self, spec: DeclId) -> Option<(DeclId, MultiLevelArgs)> {
        let (_, info) = self.ast.spec_info(spec)?;
        let tmpl = info.template;
        // Instantiated from a partial specialization: its deduced
        // arguments ([temp.spec.partial.match]/2, [temp.inst]/2).
        let args = if let (Some(a), Some((_, p))) =
            (info.from_args, self.ast.partial_spec_info(info.from))
        {
            self.partial_levels(tmpl, p.partial, a)
        } else {
            let mut args = self.base_levels(tmpl);
            if self.kind_of(tmpl) == DeclKind::VarTemplate
                && let Some(t) = self.ast.described_template(info.from)
                && self.ast.first(t) == tmpl
            {
                // An out-of-line member variable template definition in
                // an instantiated class-scope specialization takes only
                // the argument levels of its own template head.
                let depth = self.template_param_depth(self.head_template(t));
                args.levels.truncate(usize::from(depth));
            }
            // The template-id of a class-scope explicit specialization
            // selects the class. Its definition introduces no template
            // parameters, so its own members follow the enclosing levels.
            if info.kind != SpecKind::ExplicitSpecialization
                || self.ast.class_scope_specialization_pattern(spec).is_none()
            {
                args.push(info.args, tmpl, LevelMode::Substitute);
            }
            args
        };
        Some((tmpl, args))
    }

    /// The argument levels of a specialization of `tmpl` instantiated
    /// from its partial specialization `partial` with deduced arguments
    /// `deduced`: the levels enclosing `tmpl`, then `deduced`. A partial
    /// specialization declared for a member template of an implicit
    /// specialization (`template<> template<int n> struct
    /// O<int>::A<char, n>`, [temp.expl.spec]/16) has no enclosing
    /// template levels, so only those above its own depth are kept.
    pub(crate) fn partial_levels(
        &self,
        tmpl: DeclId,
        partial: DeclId,
        deduced: ArgListId,
    ) -> MultiLevelArgs {
        let mut args = self.base_levels(tmpl);
        // The depth of the definition substituted: a partial
        // specialization redeclared with its member template is defined
        // by the original ([`Substituter::member_partial_spec`]).
        let pattern = self.ast.templates.instantiated_from_map(partial).unwrap_or(partial);
        if let Some((_, info)) = self.ast.partial_spec_info(pattern) {
            let depth = usize::from(self.ast.templates.param_list(info.params).depth);
            args.levels.truncate(depth);
        }
        args.push(deduced, partial, LevelMode::Substitute);
        args
    }

    /// If `tmpl` is a namespace-scope template whose definition comes from
    /// an instantiated friend template in a class template specialization
    /// ([temp.friend]/1, [temp.inst]/4; WP-3897), returns
    /// `(friend_redecl, pattern_template)`. A bodyless friend redeclaring a
    /// namespace-scope template returns `None`, leaving instantiation to
    /// the namespace-scope definition.
    fn friend_def_inst_redecl(&self, tmpl: DeclId) -> Option<(DeclId, DeclId)> {
        self.ast.redecls_of(tmpl).find_map(|y| {
            let t = self.ast.templates.instantiated_from_map(y)?;
            if !kiln_ast::templates::is_template_kind(self.kind_of(t)) {
                return None;
            }
            let pat = self.pattern_of(t)?;
            let has_body = self.ast.decls.function(pat).is_some_and(|f| f.body.is_some())
                || self.delayed_bodies.contains(&pat);
            has_body.then_some((y, t))
        })
    }

    /// The template whose pattern instantiates the specializations of
    /// `tmpl`: the member template of a class template `tmpl` was
    /// instantiated from ([temp.mem]; its pattern is never substituted
    /// on its own, as clang's `getTemplateInstantiationPattern`), or for a
    /// friend function template defined in a class template specialization
    /// the pattern template of that defining friend redeclaration
    /// ([temp.friend]/1), else `tmpl`.
    pub(crate) fn inst_template(&self, tmpl: DeclId) -> DeclId {
        let is_member =
            self.ast.decls.get(tmpl).ctx().is_some_and(|c| self.kind_of(c) == DeclKind::CXXRecord);
        if is_member {
            return self
                .ast
                .templates
                .instantiated_from_map(tmpl)
                .filter(|&t| kiln_ast::templates::is_template_kind(self.kind_of(t)))
                .unwrap_or(tmpl);
        }
        self.friend_def_inst_redecl(tmpl).map_or(tmpl, |(_, t)| t)
    }

    /// The argument levels enclosing `tmpl`'s own parameters: those of
    /// the specialization `tmpl` is a member of when it is an
    /// instantiated member template ([temp.mem]), else retained.
    pub(crate) fn base_levels(&self, tmpl: DeclId) -> MultiLevelArgs {
        if self.inst_template(tmpl) != tmpl
            && let Some(args) = self.enclosing_specialization_levels(tmpl)
        {
            return args;
        }
        Self::outer_levels(tmpl, self.template_param_depth(self.head_template(tmpl)))
    }

    /// The argument levels of the nearest enclosing class specialization.
    fn enclosing_specialization_levels(&self, tmpl: DeclId) -> Option<MultiLevelArgs> {
        let mut c = Some(self.inst_lexical_class(tmpl));
        while let Some(x) = c.filter(|&x| self.kind_of(x) == DeclKind::CXXRecord) {
            if let Some((_, args)) = self.spec_args(x) {
                return Some(args);
            }
            c = self.ast.decls.get(x).ctx();
        }
        None
    }

    /// A deferred exception specification or inherited default uses the
    /// in-class declaration's original expression. Its template parameters
    /// are still at the corresponding depths, even when the specialized
    /// member template's own definition uses just its own arguments.
    pub(crate) fn deferred_signature_levels(
        &self,
        tmpl: DeclId,
        pattern: DeclId,
        args: &mut MultiLevelArgs,
    ) {
        let Some(generated) = self.templated_function(self.ast.first(tmpl)) else { return };
        if generated == pattern || self.signature_source(generated) != pattern {
            return;
        }
        let Some(written) = self.ast.described_template(pattern) else { return };
        let depth = usize::from(self.template_param_depth(written));
        if let Some(mut enclosing) = self.enclosing_specialization_levels(tmpl)
            && args.depth() + enclosing.depth() == depth + 1
        {
            enclosing.levels.append(&mut args.levels);
            *args = enclosing;
        }
    }

    /// The context of instantiated member template `tmpl` whose
    /// specialization arguments enclose its own: its class, or for a
    /// friend template defined in a class template, the class that
    /// declared it (its lexical context; [temp.friend]/1).
    pub(crate) fn inst_lexical_class(&self, tmpl: DeclId) -> DeclId {
        let ctx = self.ast.decls.get(tmpl).ctx().unwrap_or(self.ast.tu);
        if self.kind_of(ctx) == DeclKind::CXXRecord {
            return ctx;
        }
        // A friend template declared first elsewhere and defined in a
        // later class template specialization: prefer the defining friend
        // redeclaration's lexical class.
        if let Some((y, _)) = self.friend_def_inst_redecl(tmpl)
            && let Some(l) = self.ast.decls.lexical_ctx(y)
            && self.kind_of(l) == DeclKind::CXXRecord
        {
            return l;
        }
        if let Some(l) = self.ast.decls.lexical_ctx(tmpl)
            && self.kind_of(l) == DeclKind::CXXRecord
        {
            return l;
        }
        if let Some(l) = self.ast.redecls_of(tmpl).find_map(|y| {
            self.ast.templates.instantiated_from_map(y)?;
            let l = self.ast.decls.lexical_ctx(y)?;
            (self.kind_of(l) == DeclKind::CXXRecord).then_some(l)
        }) {
            return l;
        }
        ctx
    }

    /// The context whose instantiated classes map the pattern's classes
    /// for function template specialization `spec` of `tmpl`
    /// ([`Self::inst_context_pairs`]): its own, or the class that
    /// declared it for a friend template defined in a class template.
    pub(crate) fn spec_pairs_ctx(&self, spec: DeclId, tmpl: DeclId) -> DeclId {
        if self.inst_template(tmpl) != tmpl {
            return self.inst_lexical_class(tmpl);
        }
        self.ast.decls.get(spec).ctx().unwrap_or(self.ast.tu)
    }

    /// The instantiated classes from `x` outwards (stopping at the first
    /// context that is not a class), each paired with the pattern class
    /// it was instantiated from: member lookups into the patterns go to
    /// the instantiations (§5.6).
    pub(crate) fn inst_context_pairs(&self, x: DeclId) -> Vec<(DeclId, DeclId)> {
        let mut out = Vec::new();
        let mut c = Some(x);
        while let Some(r) = c.filter(|&r| self.kind_of(r) == DeclKind::CXXRecord) {
            let p = match self.ast.spec_info(r) {
                Some((_, s)) => self.spec_pattern_class(r, s.template),
                None => self.ast.instantiated_from(r),
            };
            if let Some(p) = p {
                out.push((p, r));
            }
            if out.len() > 1024 {
                break;
            }
            c = self.ast.decls.get(r).ctx();
        }
        out
    }

    /// Whether the definition of class `def` is being parsed, here or in
    /// a context an enclosing instantiation set aside (clang
    /// `TagDecl::isBeingDefined`).
    pub(crate) fn class_being_defined(&self, def: DeclId) -> bool {
        self.defining.contains(&def)
            || self.classes.iter().any(|b| b.record == def)
            || self.suspended_classes.iter().flatten().any(|b| b.record == def)
    }

    /// Whether specialization `spec` needs instantiating while its
    /// pattern `def` is being defined, diagnosed as in
    /// [`Sema::instantiate_class_as`].
    fn instantiation_within_definition(
        &mut self,
        spec: DeclId,
        def: DeclId,
        poi: Loc,
        diagnose: bool,
        implicit: bool,
    ) -> bool {
        if !self.class_being_defined(def) {
            return false;
        }
        let quiet =
            self.invalid_defining.contains(&def) || self.ast.decls.get(def).has(DeclFlags::INVALID);
        if diagnose && !quiet {
            let t = self.tag_type(spec);
            let d = self
                .diag(DiagId::sema_template_instantiate_within_definition, poi)
                .arg(u8::from(!implicit))
                .arg(self.decl_ty_str(t));
            self.emit(d);
            // clang `DiagnoseUninstantiableTemplate` never invalidates an
            // implicit instantiation: when the error was trapped the
            // failure is the use's, and the specialization instantiates on
            // its next use once its pattern is complete (WP-3281). A
            // printed error keeps it invalid, as before.
            if self.trap_now().is_none() {
                self.invalidate(spec);
            }
            self.inst.undefined_diagnosed.set(Some(spec));
        } else {
            self.inst.undefined_diagnosed.set(None);
        }
        true
    }

    /// Instantiates the definition of class template specialization
    /// `spec` ([temp.inst]/2-3, §4.3): the member declarations are
    /// substituted, the member definitions are not (§4.4). `poi` is the
    /// point of instantiation. False when the specialization cannot be
    /// defined (diagnosed if `diagnose`).
    pub fn instantiate_class(&mut self, spec: DeclId, poi: Loc, diagnose: bool) -> bool {
        self.instantiate_class_as(spec, poi, diagnose, true)
    }

    /// [`Sema::match_partial_specs`] for `spec`'s instantiation. A request
    /// for `spec` while its partial specializations are matched
    /// (`X<T, enable_if_t<is_convertible_v<T, S>>>` with a constructor
    /// template of `S` defaulting an argument to `X<T>::type`) finds it
    /// incomplete, as clang's `getPatternForClassTemplateSpecialization`
    /// does (WP-787, Boost.StaticString `enable_if_viewable`).
    fn select_partial_spec(
        &mut self,
        tmpl: DeclId,
        spec: DeclId,
        poi: Loc,
    ) -> Result<Option<super::order::PartialMatch>, ()> {
        self.inst.selecting.push(spec);
        self.enter_choice();
        let matched = self.match_partial_specs(tmpl, spec, poi);
        self.leave_choice(spec);
        self.inst.selecting.pop();
        matched
    }

    /// [`Sema::instantiate_class_as`] whose pattern has no definition: the
    /// [temp.inst]/2 diagnostic (when `diagnose`), else the caller's
    /// incomplete-type report.
    fn pattern_undefined(
        &mut self,
        spec: DeclId,
        matched: Option<super::order::PartialMatch>,
        pattern: DeclId,
        poi: Loc,
        diagnose: bool,
    ) {
        if let Some(m) = matched
            && let Some((i, _)) = self.ast.spec_info(spec)
        {
            // Remembered for the explicit-instantiation diagnostic.
            self.ast.templates.update_spec(i, |s| {
                s.from = m.partial;
                s.from_args = Some(m.args);
            });
        }
        if diagnose {
            let t = self.tag_type(spec);
            // clang notes the latest declaration (one after
            // `template<> template<...>` is a new decl,
            // [temp.expl.spec]/16; kiln adds none for a plain
            // redeclaration).
            let at = if matched.is_some() { pattern } else { self.ast.latest(pattern) };
            let note = self.diag(DiagId::note_template_decl_here, self.ast.decls.get(at).loc());
            let d = self
                .diag(DiagId::sema_template_implicit_instantiate_undefined, poi)
                .arg(self.decl_ty_str(t))
                .with_note(note);
            self.emit(d);
            self.inst.undefined_diagnosed.set(Some(spec));
        } else {
            self.inst.undefined_diagnosed.set(None);
        }
    }

    /// Clears a stale `ClassPartialAmbiguity` failure (and its `INVALID`
    /// flag) on class template specialization `spec` once an explicit or
    /// later partial specialization resolves it (WP-3697).
    pub(crate) fn clear_class_partial_ambiguity(&mut self, spec: DeclId) {
        let _ = self.templ.class_partial_ambig_gen.remove(&spec);
        self.clear_silent_failure(spec, SubstFailedKind::ClassPartialAmbiguity);
    }

    /// Selects the partial specialization (or `None` for the primary
    /// template) of class template specialization `spec` for
    /// [`Self::instantiate_class_as`]. Handles `INVALID` specializations
    /// (retrying a silent `ClassPartialAmbiguity` once `decl_gen` advances,
    /// WP-3697, or reporting it once on a hard use, WP-3283) and undeclared
    /// explicit specializations.
    #[allow(clippy::result_unit_err, reason = "`Err` means cannot instantiate")]
    fn select_class_spec_partial(
        &mut self,
        tmpl: DeclId,
        spec: DeclId,
        kind: Option<SpecKind>,
        poi: Loc,
    ) -> Result<Option<super::order::PartialMatch>, ()> {
        if self.ast.decls.get(spec).has(DeclFlags::INVALID) {
            if self.key_scopes.replaying_alias_root.is_some() {
                self.inst.undefined_diagnosed.set(Some(spec));
                return Err(());
            }
            if self.silent_kind(spec, &[SubstFailedKind::ClassPartialAmbiguity])
                && self
                    .templ
                    .class_partial_ambig_gen
                    .get(&spec)
                    .is_none_or(|&g| g != self.decl_gen())
            {
                if self.trap_now().is_some() {
                    if let Ok(m) = self.select_partial_spec(tmpl, spec, poi) {
                        self.clear_class_partial_ambiguity(spec);
                        return Ok(m);
                    }
                } else {
                    let (res, stash) = self.capturing(|s| s.select_partial_spec(tmpl, spec, poi));
                    if let Ok(m) = res {
                        self.clear_class_partial_ambiguity(spec);
                        return Ok(m);
                    }
                    if self.take_silent_failure(spec, &[SubstFailedKind::ClassPartialAmbiguity]) {
                        self.release(stash, Vec::new());
                    }
                }
                let _ = self.templ.class_partial_ambig_gen.insert(spec, self.decl_gen());
            } else if self.take_silent_failure(spec, &[SubstFailedKind::ClassPartialAmbiguity]) {
                let _ = self.select_partial_spec(tmpl, spec, poi);
            }
            self.inst.undefined_diagnosed.set(Some(spec));
            return Err(());
        }
        if kind == Some(SpecKind::ExplicitSpecialization) {
            // Declared, never defined ([temp.expl.spec]/1): the caller
            // reports the incomplete type.
            self.inst.undefined_diagnosed.set(None);
            return Err(());
        }
        // [temp.spec.partial.match]: the most specialized matching
        // partial specialization, else the primary template.
        let Ok(matched) = self.select_partial_spec(tmpl, spec, poi) else {
            // Ambiguous: never instantiated, it stays a nameable incomplete
            // type (spec/ast.md §4.1 kind 4 when the error was trapped).
            if self.inst.fatal {
                self.invalidate(spec);
            } else {
                self.invalidate_as(spec, SubstFailedKind::ClassPartialAmbiguity);
                let _ = self.templ.class_partial_ambig_gen.insert(spec, self.decl_gen());
            }
            self.inst.undefined_diagnosed.set(Some(spec));
            return Err(());
        };
        Ok(matched)
    }

    /// [`Sema::instantiate_class`]; `implicit` relocates an implicit
    /// instantiation at its pattern's definition (false for an explicit
    /// instantiation, already located at its template-name).
    pub(crate) fn instantiate_class_as(
        &mut self,
        spec: DeclId,
        poi: Loc,
        diagnose: bool,
        implicit: bool,
    ) -> bool {
        if self.ast.definition(spec).is_some() {
            // Instantiated by an earlier unit of an evaluation session's
            // run: this request reaches it (spec/eval-session.md §5.1).
            if self.eval_replay.is_some() {
                self.sess_reach_class_decl(spec, poi);
            }
            self.link_completion(spec, None);
            return true;
        }
        if self.defining.contains(&spec) || self.inst.selecting.contains(&spec) || self.inst.fatal {
            return false;
        }
        if self.ast.spec_info(spec).is_none() {
            return self.instantiate_member_class(spec, poi);
        }
        let Some((tmpl, args)) = self.spec_args(spec) else { return false };
        let dm = self.dm_class_begin(spec);
        let extent = self.begin_extent(spec);
        let ok = self.instantiate_class_spec_extent(spec, tmpl, args, poi, diagnose, implicit);
        self.end_extent(extent, Some(spec));
        self.dm_bracket_end(dm);
        self.link_spec_base_clause_key(spec, None);
        ok
    }

    fn instantiate_class_spec_extent(
        &mut self,
        spec: DeclId,
        tmpl: DeclId,
        mut args: MultiLevelArgs,
        poi: Loc,
        diagnose: bool,
        implicit: bool,
    ) -> bool {
        let kind = self.ast.spec_info(spec).map(|(_, s)| s.kind);
        let selected = self.select_class_spec_partial(tmpl, spec, kind, poi);
        // Choosing the pattern matched `spec` against every partial
        // specialization of its template, whatever came of it (accepted,
        // rejected, ambiguous, or a chosen pattern with no definition):
        // read here, where selection runs, not where a body is
        // instantiated (spec/ast.md §18.14.11). A declared explicit
        // specialization is matched against none.
        if kind != Some(SpecKind::ExplicitSpecialization) {
            self.note_partial_head_bits(spec);
        }
        let Ok(matched) = selected else {
            self.link_completion(spec, None);
            return false;
        };
        self.link_completion_with_selected(spec, None, matched.map(|m| m.partial));
        let pattern = match matched {
            Some(m) => {
                args = self.partial_levels(tmpl, m.partial, m.args);
                // A partial specialization redeclared with its member
                // template ([`Substituter::member_partial_spec`]) is
                // defined by the original.
                Some(self.ast.templates.instantiated_from_map(m.partial).unwrap_or(m.partial))
            }
            None => self.pattern_of(self.inst_template(tmpl)),
        };
        let Some(pattern) = pattern else {
            return false;
        };
        let Some(def) = self.ast.definition(pattern) else {
            self.pattern_undefined(spec, matched, pattern, poi, diagnose);
            return false;
        };
        // The pattern is still being defined (`basic<long>::m` inside
        // `template<class S> struct basic`, [temp.inst]/2 needs the class
        // complete, [class.mem.general]/8): clang
        // `DiagnoseUninstantiableTemplate`, no note (we are lexically
        // inside the template), the specialization made invalid; quiet
        // once a member of incomplete type made the pattern invalid.
        if self.instantiation_within_definition(spec, def, poi, diagnose, implicit)
            || !self.push_inst_frame(FrameKind::ClassInstantiation, spec, tmpl, poi)
        {
            return false;
        }
        let was_undeclared =
            self.ast.spec_info(spec).is_some_and(|(_, s)| s.kind == SpecKind::Undeclared);
        let had_plain_avail = self.clang_compat >= 22
            && implicit
            && was_undeclared
            && (self.own_avail(spec, kiln_ast::attr::AttrKind::DEPRECATED).is_some()
                || self.own_avail(spec, kiln_ast::attr::AttrKind::UNAVAILABLE).is_some());
        if let Some((i, _)) = self.ast.spec_info(spec) {
            let from_args = matched.map(|m| m.args);
            self.ast.templates.update_spec(i, |s| {
                if s.kind == SpecKind::Undeclared {
                    s.kind = SpecKind::ImplicitInstantiation;
                }
                s.from = def;
                s.from_args = from_args;
                if s.point_of_instantiation == Loc::INVALID {
                    s.point_of_instantiation = poi;
                }
            });
            // clang `InstantiateClass` locates an implicit instantiation at
            // its pattern's definition (the primary's or the partial
            // specialization's name), so the implicit special members
            // declared in it point there too; an explicit instantiation
            // stays at its own template-name.
            if implicit
                && self
                    .ast
                    .templates
                    .spec(i)
                    .is_some_and(|s| s.kind == SpecKind::ImplicitInstantiation)
            {
                let at = self.ast.decls.get(def).loc();
                self.builder().relocate_spec(spec, at);
            }
        }
        if matched.is_none() {
            self.inherit_primary_avail_attrs(spec, tmpl);
        }
        // The primary's attributes are instantiated onto the
        // specialization (clang `InstantiateClass` `InstantiateAttrs`):
        // from here it prints by its `preferred_name` typedef.
        if matched.is_none() && self.ast.has_preferred_name_attr(tmpl) {
            self.ast.templates.mark_preferred_named(self.ast.first(spec));
        }
        // In an evaluation session's run: a unit of its own, as more than
        // one unit may need the class (spec/eval-session.md §5.1).
        let unit = self.sess_unit_begin();
        let parent = self.ast.decls.get(spec).ctx().unwrap_or(self.ast.tu);
        let outer = self.inst_context_pairs(parent);
        self.in_inst_context(parent, |s| s.instantiate_class_body(spec, def, &args, &outer));
        self.replay_dependent_access(def, spec);
        self.note_used_attr_members(spec, poi);
        if unit.is_some() {
            self.sess_window_end(crate::session::Key::Class(self.ast.first(spec)), unit);
        }
        self.pop_inst_frame();
        // clang `InstantiateClass` returns the specialization's
        // invalidity: the use that instantiated it fails quietly (`A<int>
        // a;` is an invalid variable); later uses find it complete.
        if self.ast.decls.get(spec).has(DeclFlags::INVALID) {
            self.inst.undefined_diagnosed.set(Some(spec));
            return false;
        }
        let defined = self.ast.definition(spec).is_some();
        if defined && implicit && was_undeclared && !had_plain_avail {
            self.diagnose_instantiated_availability(spec, poi);
        }
        defined
    }

    /// Preserves `deprecated`/`unavailable` from `tmpl`'s primary template
    /// redeclaration chain onto `spec` (clang `CheckTemplateIdType`
    /// `InstantiateAttrsForDecl` for an undeclared specialization, and
    /// `InstantiateClass` when instantiating from the primary template), so a
    /// forward-declared deprecated primary keeps its attribute on `spec`.
    pub(crate) fn inherit_primary_avail_attrs(&mut self, spec: DeclId, tmpl: DeclId) {
        let Some(primary_pat) = self.pattern_of(tmpl) else { return };
        let latest_pat = self.ast.latest(primary_pat);
        let mut inherited = Vec::new();
        for kind in [kiln_ast::attr::AttrKind::DEPRECATED, kiln_ast::attr::AttrKind::UNAVAILABLE] {
            if self.find_attr(self.ast.latest(spec), kind).is_none()
                && let Some(a) = self.find_attr(latest_pat, kind)
            {
                let node = *self.ast.attrs.get(a);
                inherited.push(self.ast.attrs.push(node));
            }
        }
        if !inherited.is_empty() {
            self.builder().append_attrs(spec, &inherited);
        }
    }

    /// Drops `deprecated`/`unavailable` attributes inherited onto `spec` while
    /// it was `SpecKind::Undeclared`, before turning it into an explicit
    /// specialization (which carries only its own class-head attributes).
    pub(crate) fn drop_inherited_avail_attrs(&mut self, spec: DeclId) {
        let inherited: Vec<kiln_ast::AttrId> = self
            .ast
            .lists
            .iter::<kiln_ast::AttrId>(self.ast.attrs.of_decl(spec))
            .filter(|&a| {
                matches!(
                    self.ast.attrs.get(a).kind,
                    kiln_ast::attr::AttrKind::DEPRECATED | kiln_ast::attr::AttrKind::UNAVAILABLE
                )
            })
            .collect();
        for a in inherited {
            self.builder().remove_attr(spec, a);
        }
    }

    /// The member function templates of class template specialization
    /// `spec` (just instantiated at `poi`) whose pattern carries GNU
    /// `used` and has no definition are noted as used there, so an
    /// inline one is `-Wundefined-inline` at the end of the unit, with
    /// the class's point of instantiation as its use (clang; WP-1448).
    /// Non-template `used` members are referenced, and instantiated, by
    /// [`Sema::reference_used_members`]. A non-template class's `used`
    /// member template is not a use (clang).
    fn note_used_attr_members(&mut self, spec: DeclId, poi: Loc) {
        let Some(def) = self.ast.definition(spec) else { return };
        let members: Vec<DeclId> = self.ast.members(def).collect();
        for m in members {
            if self.kind_of(m) != DeclKind::FunctionTemplate {
                continue;
            }
            let Some(f) = self.ast.template_info(m).and_then(|i| i.pattern) else { continue };
            // A pattern with a body is defined once it is instantiated.
            let pattern_defined = self
                .ast
                .instantiated_from(f)
                .is_some_and(|p| self.ast.definition(self.ast.first(p)).is_some());
            if !pattern_defined && self.find_attr(f, kiln_ast::attr::AttrKind::USED).is_some() {
                self.note_undefined_use(f, poi);
            }
        }
    }

    /// Instantiates the definition of `r`, a member class of a class
    /// template specialization, from its pattern ([temp.inst]/3: a member
    /// class is declared with its enclosing class and defined when a
    /// complete type is required). False when the pattern has no
    /// definition (the caller reports the incomplete type).
    fn instantiate_member_class(&mut self, r: DeclId, poi: Loc) -> bool {
        let Some(pattern) = self.ast.instantiated_from(r) else { return false };
        let first = self.ast.first(r);
        if let Some((i, info)) = self.ast.member_spec_info(first).map(|(i, x)| (i, *x)) {
            // [temp.expl.spec]/7: an explicitly specialized member is
            // never instantiated from the pattern; one only declared is
            // incomplete (the caller reports it).
            if info.kind == SpecKind::ExplicitSpecialization {
                return false;
            }
            if info.point_of_instantiation == Loc::INVALID && poi != Loc::INVALID {
                self.ast.templates.update_member_spec(i, |m| m.point_of_instantiation = poi);
            }
        }
        let Some(def) = self.member_pattern_definition(r, pattern) else { return false };
        // The enclosing instantiated classes, innermost first, up to the
        // specialization whose arguments the member is substituted with.
        let mut outer = Vec::new();
        let mut args = None;
        let mut c = self.ast.decls.get(r).ctx();
        while let Some(x) = c.filter(|&x| self.kind_of(x) == DeclKind::CXXRecord) {
            if let Some(p) = self.ast.instantiated_from(x) {
                outer.push((p, x));
            }
            if let Some((_, a)) = self.spec_args(x) {
                args = Some(a);
                // The specialization and the classes enclosing it map
                // too: a member class of a member template's
                // specialization names a sibling member template of the
                // outermost class (`view<V>::inner<C>` in
                // `view<int>::outer<true>::value_type`).
                outer.extend(self.inst_context_pairs(x));
                break;
            }
            c = self.ast.decls.get(x).ctx();
        }
        let Some(args) = args else { return false };
        if self.kind_of(r) == DeclKind::Enum {
            return self.instantiate_member_enum(r, def, (&args, &outer), poi);
        }
        if !self.push_inst_frame(FrameKind::MemberClass, r, pattern, poi) {
            return false;
        }
        let extent = self.begin_extent(r);
        let unit = self.sess_unit_begin();
        let parent = self.ast.decls.get(r).ctx().unwrap_or(self.ast.tu);
        self.in_inst_context(parent, |s| s.instantiate_class_body(r, def, &args, &outer));
        self.replay_dependent_access(def, r);
        self.sess_window_end(crate::session::Key::Class(first), unit);
        self.pop_inst_frame();
        self.end_extent(extent, Some(r));
        // As for a specialization: an instantiation that failed leaves
        // the class complete but invalid ([`Sema::instantiation_fails`]).
        self.ast.definition(r).is_some() && !self.ast.decls.get(r).has(DeclFlags::INVALID)
    }

    /// The definition of member `r`'s pattern `pattern`: for an
    /// enumeration, one in the pattern's class or out of line before the
    /// class was instantiated ([temp.mem.enum]; `Substituter::enum_decl`).
    fn member_pattern_definition(&self, r: DeclId, pattern: DeclId) -> Option<DeclId> {
        let def = self.ast.definition(pattern)?;
        if self.kind_of(r) != DeclKind::Enum {
            return Some(def);
        }
        let ctx = |d: DeclId| self.ast.decls.get(d).ctx();
        (def == pattern || ctx(def) == ctx(pattern)).then_some(def)
    }

    /// Defines scoped member enumeration `e` of a class template
    /// specialization from pattern definition `def` when it is first
    /// required ([temp.inst]/3; clang `InstantiateEnum`).
    fn instantiate_member_enum(
        &mut self,
        e: DeclId,
        def: DeclId,
        (args, outer): (&MultiLevelArgs, &[(DeclId, DeclId)]),
        poi: Loc,
    ) -> bool {
        if !self.push_inst_frame(FrameKind::Enum, e, def, poi) {
            return false;
        }
        let unit = self.sess_unit_begin();
        let parent = self.ast.decls.get(e).ctx().unwrap_or(self.ast.tu);
        self.in_inst_context(parent, |s| {
            let mut sub = Substituter::new(s, args);
            sub.entity = Some(parent);
            sub.map_contexts(outer);
            // Its rows are held by the enumeration (WP-5991).
            let _ = sub.enum_definition(e, def, false);
        });
        if unit.is_some() {
            self.sess_window_end(crate::session::Key::Class(self.ast.first(e)), unit);
        }
        self.pop_inst_frame();
        self.ast.definition(e).is_some()
    }

    /// Defines `spec` from pattern definition `def`. `outer` maps the
    /// patterns of the enclosing classes of a member class to their
    /// instantiations.
    fn instantiate_class_body(
        &mut self,
        spec: DeclId,
        def: DeclId,
        args: &MultiLevelArgs,
        outer: &[(DeclId, DeclId)],
    ) {
        // The reads the pattern's definition made non-dependently
        // (spec/ast.md §18.14.11).
        self.note_pattern_extent_miss(def);
        let mut sub = Substituter::new(self, args);
        sub.entity = Some(spec);
        sub.map_contexts(outer);
        sub.class_body(spec, def, None);
        self.mark_class_template_arg_uses(def);
    }

    /// The member functions of class `spec`, a just-instantiated class
    /// template specialization or member class, that carry GNU `used`
    /// are referenced at the class's point of instantiation, so their
    /// definitions are instantiated (and emitted, spec/codegen.md §2a)
    /// whether called or not: clang `VisitCXXMethodDecl` calls
    /// `MarkFunctionReferenced` for a `UsedAttr` method of an
    /// instantiated class. Only non-template member functions
    /// (constructors, destructors and conversions included): a member
    /// function template, a friend and a static data member are not
    /// referenced. Done once the class is complete (clang does it while
    /// declaring each member, where a `used` destructor fails with
    /// "exception specification needed for member of incomplete class").
    fn reference_used_members(&mut self, spec: DeclId) {
        if !self.ast.attrs.has_kind(kiln_ast::attr::AttrKind::USED)
            || self.decl_in_local_scope(spec)
        {
            return;
        }
        let first = self.ast.first(spec);
        let poi = self
            .ast
            .spec_info(first)
            .map(|(_, s)| s.point_of_instantiation)
            .or_else(|| self.ast.member_spec_info(first).map(|(_, m)| m.point_of_instantiation))
            .unwrap_or(Loc::INVALID);
        let members: Vec<DeclId> = self.ast.decls.members(spec).collect();
        for m in members {
            let n = self.ast.decls.get(m);
            if n.has(DeclFlags::INVALID)
                || n.has(DeclFlags::IMPLICIT)
                || n.misc().friend() != kiln_ast::decl::FriendKind::None
                || !matches!(
                    n.kind(),
                    DeclKind::CXXMethod
                        | DeclKind::CXXConstructor
                        | DeclKind::CXXDestructor
                        | DeclKind::CXXConversion
                )
                || !self
                    .ast
                    .lists
                    .iter::<kiln_ast::ids::AttrId>(self.ast.attrs.of_decl(m))
                    .any(|a| self.ast.attrs.get(a).kind == kiln_ast::attr::AttrKind::USED)
            {
                continue;
            }
            self.mark_function_referenced(m, poi);
        }
    }

    /// Instantiates the definition of `f`, a member function of a class
    /// template specialization (or a friend defined in one), from its
    /// pattern ([temp.inst]/4-5, §4.4). Nothing happens if `f` is already
    /// defined or its pattern has no definition (a link-time reference).
    pub fn instantiate_function_definition(&mut self, f: DeclId, poi: Loc) {
        let f = self.member_redecl_instance(f);
        if self.inst.anon_window.tracking && self.ast.instantiated_from(f).is_some() {
            self.note_anon_inst_entry(f);
        }
        if self.ast.definition(f).is_some() || self.instantiation_stopped() {
            // Instantiated by an earlier run of an evaluation session: this
            // use reaches it (spec/eval-session.md §5.1).
            if self.eval_replay.is_some() {
                self.sess_reach_at(&crate::session::Key::Inst(f), poi);
            }
            // Already instantiated: reached again (§18.14.12, WP-4987).
            if self.ast.definition(f).is_some() {
                self.replay_inst_caller_events(f, kiln_ast::written_refs::InstReach::Body);
            }
            return;
        }
        // [temp.expl.spec]/7: an explicit specialization is never
        // instantiated from the pattern (its definition, if any, is the
        // user's, possibly in another translation unit).
        let explicit = self
            .ast
            .spec_info(f)
            .map(|(_, i)| i.kind)
            .or_else(|| self.ast.member_spec_info(f).map(|(_, m)| m.kind));
        // A class-scope explicit specialization redeclared in an
        // instantiated class ([temp.expl.spec]/2, CWG 727) is the
        // exception: its definition is the pattern class's, instantiated
        // with the class's arguments (clang `VisitCXXMethodDecl`).
        // So is one matched only there (`TemplState::dependent_member_specs`).
        let class_scope = self.ast.instantiated_from(f).is_some_and(|p| {
            self.ast.spec_info(p).is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
                || self.templ.dependent_member_specs.contains_key(&p)
        });
        if explicit == Some(SpecKind::ExplicitSpecialization) && !class_scope {
            return;
        }
        // A use inside a ctor-initializer (`B<int>(3)` calling a
        // constructor instantiated here) must not clobber the enclosing
        // constructor's mem-initializer state.
        let outer = std::mem::take(&mut self.mem_inits);
        let (body_errors, errors) = (self.inst.body_errors, self.diags.error_count());
        let checked = self.inst.checked_decl_errors;
        self.instantiate_function_definition_inner(f, poi);
        self.inst.body_errors = body_errors + self.diags.error_count().saturating_sub(errors);
        // Counted once, in `body_errors`.
        self.inst.checked_decl_errors = checked;
        self.mem_inits = outer;
        // clang `InstantiateFunctionDefinition` ends with
        // `HandleTopLevelDecl` (coverage's zero record for an
        // instantiation never emitted, WP-1083).
        if let Some(def) = self.ast.definition(f)
            && self.ast.decls.function(def).is_some_and(|x| x.body.is_some())
        {
            self.ast.decls.note_fn_def_inst(def);
        }
    }

    fn instantiate_function_definition_inner(&mut self, f: DeclId, poi: Loc) {
        // Already being instantiated further up (constexpr members that
        // use each other, each instantiated at its use: a move
        // constructor calling a `swap` that moves `*this`): the
        // definition is in progress (clang's `isDefined` is true once
        // `InstantiateFunctionDefinition` has started).
        if self.inst.stack.contains(FrameKind::MemberFunction, f) {
            return;
        }
        let Some(mut pattern) = self.ast.instantiated_from(f) else { return };
        // A specialization of a friend template named before a later
        // class template specialization defined it ([temp.inject]/1,
        // [temp.inst]/4): instantiated from that definition now.
        if self.ast.definition(pattern).is_none()
            && let Some((i, info)) = self.ast.spec_info(f)
            && let Some(p) = self.pattern_of(self.inst_template(info.template))
            && p != pattern
            && self.ast.definition(p).is_some()
        {
            self.ast.templates.update_spec(i, |s| s.from = p);
            pattern = p;
        }
        let Some(pdef) = self.ast.definition(pattern) else {
            self.instantiate_out_of_line_defaulted(f, pattern, poi);
            self.instantiate_declared_contracts(f, pattern, poi);
            return;
        };
        let Some(body) = self.ast.decls.function(pdef).and_then(|x| x.body) else { return };
        if self.suppressed_by_explicit_inst_declaration(f, pattern) {
            self.instantiate_declared_contracts(f, pdef, poi);
            return;
        }
        // The body is instantiated: the pattern witnesses of its unit are
        // held (D3, spec/sema.md §5.2 "Pattern witnesses").
        if self.ast.odr_uses.is_on() {
            self.note_odr_instantiated(f);
        }
        // clang `InstantiateFunctionDefinition`: the function is located
        // at the definition it is instantiated from from now on.
        self.builder().relocate_to_pattern_definition(f, pdef);
        // A `weak` attribute written on the pattern's out-of-line
        // definition only (`template<class T> __attribute__((weak))
        // C<T>::C(T) {}`) makes the instantiation weak too, as in clang,
        // which gives it `weak` linkage; the in-class declaration's
        // attributes came with the member's declaration.
        if pdef != pattern && !self.ast.is_weak_decl(f) {
            let ast = &self.ast;
            let weak = ast
                .lists
                .iter::<kiln_ast::ids::AttrId>(ast.attrs.of_decl(pdef))
                .map(|a| *ast.attrs.get(a))
                .find(|n| n.kind == kiln_ast::attr::AttrKind::WEAK);
            if let Some(n) = weak {
                let a = self.ast.attrs.push(n);
                self.builder().append_attrs(f, &[a]);
            }
        }
        if self.is_function_spec(f) {
            // A function template specialization (WP-071, §4.4).
            self.instantiate_function_spec_definition(f, pdef, body, poi);
            return;
        }
        // The specialization whose member `f` is: its semantic context
        // (a friend: the class that declared it).
        let Some(spec) = self.inst_owner(f) else { return };
        let Some((tmpl, args)) = self.spec_args(spec) else { return };
        let Some(pclass) = self.spec_pattern_class(spec, tmpl) else { return };
        let mut pairs = self.inst_context_pairs(spec);
        if pairs.first().is_none_or(|&(_, x)| x != spec) {
            pairs.insert(0, (pclass, spec));
        }
        if !self.push_inst_frame(FrameKind::MemberFunction, f, pattern, poi) {
            return;
        }
        // In an evaluation session's run: a unit of its own, as more than
        // one run may need it (spec/eval-session.md §5.1).
        let unit = self.sess_unit_begin();
        if let Some((i, _)) = self.ast.member_spec_info(f) {
            self.ast.templates.update_member_spec(i, |m| {
                if m.point_of_instantiation == Loc::INVALID {
                    m.point_of_instantiation = poi;
                }
            });
        }
        let ctx = self.ast.decls.get(f).ctx().unwrap_or(self.ast.tu);
        self.in_inst_context(ctx, |s| {
            let mut sub = Substituter::new(s, &args);
            sub.entity = Some(spec);
            sub.map_contexts(&pairs);
            sub.seed_enclosing_from(pdef, f);
            sub.function_def(f, pdef, body);
        });
        self.replay_dependent_access(pdef, f);
        self.sess_window_end(crate::session::Key::Inst(f), unit);
        self.pop_inst_frame();
    }

    /// [temp.explicit]/12: under an explicit instantiation declaration
    /// (of `f` itself or of an enclosing class), only an inline function
    /// or one with a deduced return type is implicitly instantiated
    /// (clang `InstantiateFunctionDefinition` returns early for
    /// `TSK_ExplicitInstantiationDeclaration` unless the pattern
    /// `isInlined()` or its return type contains `auto`). A constexpr or
    /// consteval function is inline ([dcl.constexpr]/1).
    fn suppressed_by_explicit_inst_declaration(&self, f: DeclId, pattern: DeclId) -> bool {
        if self.ast.governing_explicit_inst_kind_compat(f, self.clang_compat)
            != Some(SpecKind::ExplicitInstantiationDeclaration)
        {
            return false;
        }
        let spec_any = |d: DeclId, p: &dyn Fn(kiln_ast::decl::FnSpec) -> bool| {
            self.ast.redecls_of(d).any(|r| self.ast.decls.function(r).is_some_and(|x| p(x.spec)))
        };
        let inline = self.instantiated_pattern_inline(f).unwrap_or(false)
            || spec_any(pattern, &|s| s.constexpr_kind() != kiln_ast::decl::ConstexprKind::None);
        let deduced = spec_any(pattern, &kiln_ast::decl::FnSpec::return_deduced)
            || spec_any(f, &kiln_ast::decl::FnSpec::return_deduced)
            || self.ast.redecls_of(pattern).any(|r| {
                let ty = self.ast.decls.get(r).ty().unwrap_or(QualType::ERROR);
                self.sugared_proto(ty).is_some_and(|p| self.contains_placeholder(p.ret()))
            });
        !inline && !deduced
    }

    /// A special member or comparison operator whose pattern is defaulted out
    /// of line (`template<class T> C<T>::C() = default;`, `operator==`): the
    /// instantiation is defaulted and defined there (clang
    /// `InstantiateFunctionDefinition` → `DefineDefaultedFunction` /
    /// `DefineDefaultedComparison`, without `SetDeclDefaulted`'s checks;
    /// WP-3972).
    fn instantiate_out_of_line_defaulted(&mut self, f: DeclId, pattern: DeclId, poi: Loc) {
        let Some(def) = self.ast.redecls_of(pattern).find(|&d| {
            self.ast.prev(d).is_some()
                && self
                    .ast
                    .decls
                    .function(d)
                    .is_some_and(|x| x.spec.defaulted() == kiln_ast::decl::Defaulted::Explicit)
        }) else {
            return;
        };
        if let Some(kind) = self.special_kind_of(f) {
            if !self.push_inst_frame(FrameKind::MemberFunction, f, pattern, poi) {
                return;
            }
            // The function, the diagnostics of its definition and the
            // definition's context note are at the pattern's out-of-line
            // `= default` definition (clang `InstantiateFunctionDefinition`
            // relocates it there first).
            self.builder().relocate_to_pattern_definition(f, def);
            let at = self.ast.decls.get(def).loc();
            self.define_implicit_special(f, kind, at);
            self.pop_inst_frame();
        } else if let Some(ck) = self.cmp_kind(f) {
            if !self.push_inst_frame(FrameKind::MemberFunction, f, pattern, poi) {
                return;
            }
            self.builder().relocate_to_pattern_definition(f, def);
            let pfirst = self.ast.first(pattern);
            let first = self.ast.first(f);
            let dl = self
                .special
                .cmp
                .default_loc
                .get(&pfirst)
                .map_or_else(|| self.ast.decls.get(def).loc(), |&(_, l)| l);
            let _ = self.special.cmp.default_loc.insert(first, (f, dl));
            let from = self.ast.decls.get(def).ctx().unwrap_or(self.ctx);
            // Its deletedness is a lazy member fact (spec/ast.md §18.14.11,
            // WP-5033 M3): a miss charges its readers (`add_candidate`).
            let me = self.begin_member_extent(f, true);
            let invalid = self.check_defaulted_comparison(f, ck, from);
            self.end_member_extent(me, Some(f), crate::written_keys::MemberFact::Declaration);
            if invalid {
                let _ = self.special.cmp.invalid.insert(first);
            } else {
                self.define_defaulted_comparison(f, dl);
            }
            self.pop_inst_frame();
        }
    }

    /// A reference to variable `v` at `loc`: a static data member of a
    /// specialization whose initializer was deferred gets it now
    /// ([temp.inst]/4; clang instantiates at the reference, before the
    /// value is needed). An unevaluated reference instantiates only a
    /// variable usable in constant expressions. The out-of-line
    /// definition of a non-inline one is instantiated here when the
    /// variable may be usable in constant expressions, else at the end
    /// of the translation unit ([temp.point]/7, as clang). A definition
    /// instantiated here is handed to codegen at the namespace-scope
    /// declaration containing the reference ([temp.point]/1,
    /// [`Self::record_ref_var_inst`]).
    ///
    /// A variable that may be usable in constant expressions and is
    /// odr-used before its template's definition is defined from the
    /// definition seen since: at its next reference, or at the end of the
    /// TU, which is also its point of instantiation ([temp.point]/7).
    /// clang instantiates it only at a later reference and otherwise
    /// leaves it undefined (spec/sema-templates.md §4.6 "Points of
    /// instantiation", WP-490).
    pub(crate) fn note_var_referenced(&mut self, v: DeclId, loc: Loc) {
        self.use_var_named_before(v, loc);
        self.note_part_key_use(v, kiln_ast::written_refs::SubstKind::VarInit);
    }

    /// [`Self::note_var_referenced`] for a reference that was recorded or
    /// shared: the expression that names `v` was formed before, and is not
    /// formed again here. Its formation gave the substitution key of `v`'s
    /// initializer its place (spec/ast.md §18.14.12), and this use gives it
    /// no other (WP-5674).
    pub(crate) fn use_var_named_before(&mut self, v: DeclId, loc: Loc) {
        // Neither an unevaluated operand nor a discarded statement
        // ([stmt.if]/2) odr-uses `v`: only a variable usable in constant
        // expressions is instantiated there (clang `DoMarkVarDeclReferenced`).
        // Nor does the definition of a templated function or class
        // ([temp.inst]/12), whose instantiation makes the reference again,
        // nor a default argument or default member initializer, whose uses
        // are made where it is used ([`Self::queue_default_arg_uses`]): the
        // rule for functions ([`Self::mark_function_referenced_as`],
        // WP-5674).
        // A discarded default initializer holds the use back, and so does
        // a template written in a discarded statement.
        let odr = !self.in_unevaluated()
            && !self.var_use_waits()
            && !self.in_discarded_statement()
            && !self.in_dependent_definition()
            && !self.in_default_arg_uses()
            && !self.in_discarded_default()
            && !self.in_discarded_template();
        if odr {
            self.make_template_arg_uses_before(loc);
        }
        // [expr.const]/21: `v` is needed for constant evaluation only
        // where the reference is potentially constant evaluated, which an
        // unevaluated operand is not whatever encloses it (clang
        // `isPotentiallyConstantEvaluatedContext`); such a reference needs
        // only the declaration ([temp.inst]/4, /8).
        let decl_only = !self.in_potentially_constant_evaluated();
        self.note_var_reference_inner(v, loc, odr, decl_only);
    }

    /// A reference to variable `v` that a declaration image's importer
    /// makes again for one its unit's bodies made (spec/modules.md
    /// "Templates as patterns"): `odr` when the unit odr-used `v`, else
    /// a potentially-evaluated reference that is not an odr-use (`B<2>::v`
    /// read as a constant, [basic.def.odr]/4), which instantiates a
    /// variable usable in constant expressions as the replay's reference
    /// does (WP-1817: WP-1497's unevaluated-operand rule skipped it when
    /// the importer marked the reference unevaluated).
    pub(crate) fn note_var_rereferenced(&mut self, v: DeclId, loc: Loc, odr: bool) {
        self.note_var_reference(v, loc, odr, false);
    }

    /// [`Self::use_var_named_before`] for a use known to be an odr-use.
    pub(crate) fn odr_use_var_named_before(&mut self, v: DeclId, loc: Loc) {
        self.note_var_reference_inner(v, loc, true, false);
    }

    /// [`Self::note_var_referenced`] with its context decided: `odr`
    /// whether the reference odr-uses `v`, `decl_only` whether it needs
    /// only the declaration (an unevaluated operand written in the
    /// source).
    fn note_var_reference(&mut self, v: DeclId, loc: Loc, odr: bool, decl_only: bool) {
        self.note_var_reference_inner(v, loc, odr, decl_only);
        self.note_part_key_use(v, kiln_ast::written_refs::SubstKind::VarInit);
    }

    fn note_var_need(&mut self, v: DeclId, loc: Loc, decl_only: bool) {
        // The late mark also follows uses of a type in an unevaluated
        // operand inside a constant evaluation or instantiation (e.g.
        // sizeof(v<S>) while S is incomplete). Recording that need does
        // not instantiate the initializer of v.
        if !decl_only || self.in_constant_evaluated() || !self.inst.stack.is_empty() {
            self.note_need(v, loc);
        }
    }

    fn note_var_reference_inner(&mut self, v: DeclId, loc: Loc, odr: bool, decl_only: bool) {
        self.note_var_need(v, loc, decl_only);
        if self.reach_part_active() && self.var_pattern_deduces_type(v) {
            self.reach_part(crate::written_keys::OnDemandPart::VarTypeDeduction, v);
        }
        if self.inst.anon_window.tracking
            && !decl_only
            && (odr || self.might_be_constant_var(v))
            && self.is_anon_trackable_var(v)
        {
            self.note_anon_request(v);
        }
        let deferred = self.inst.deferred_inits.contains(&v);
        // A reference that would instantiate the initializer an earlier
        // run of an evaluation session instantiated reaches its record
        // (spec/eval-session.md §5.1).
        if self.eval_replay.is_some()
            && !decl_only
            && !deferred
            && !self.inst.member_defs.contains(&v)
            && self.might_be_constant_var(v)
        {
            self.sess_reach_at(&crate::session::Key::Init(self.ast.first(v)), loc);
        }
        if !deferred && !self.inst.member_defs.contains(&v) {
            // A reference that would instantiate the initializer reuses it
            // (§18.14.12, WP-4987).
            if !decl_only
                && self.ast.written_refs.has_inst_caller_events()
                && self.might_be_constant_var(v)
            {
                self.replay_inst_caller_events(v, kiln_ast::written_refs::InstReach::Initializer);
            }
            if self.is_var_spec(v) && self.var_pattern_def(v).is_none() {
                let used = odr;
                let poi = self.inst.undefined_var_uses.entry(v).or_insert((loc, used));
                poi.1 |= used;
                let poi = poi.0;
                // clang `DoMarkVarDeclReferenced`: every odr-use of a
                // specialization that cannot be constant queues it at its
                // first reference (clang's FIXME: it cannot tell whether
                // the definition was requested already), so a definition
                // still missing at the end of the TU is reported once
                // per use (-Wundefined-var-template, §4.5).
                // One that may be constant is queued once, quietly (the
                // end of the TU is a point of instantiation; a deviation).
                if used
                    && self.is_implicit_var_spec(v)
                    && (!self.might_be_constant_var(v) || self.inst.quiet_pending.insert(v))
                {
                    let origin = self.inst.stack.origin_here();
                    self.inst.pending.push_back(super::pending::PendingInst {
                        decl: v,
                        poi,
                        origin,
                    });
                }
            } else if self.is_implicit_var_spec(v)
                && (odr || self.might_be_constant_var(v))
                && self.ast.decls.var(v).is_some_and(|x| x.init.is_none())
                && self
                    .var_pattern_def(v)
                    .is_some_and(|d| self.ast.spec_info(v).is_some_and(|(_, i)| i.from != d))
            {
                // Named before its template's definition, which is seen
                // now. One that may be constant is instantiated here, as
                // the reference may need its value (clang
                // `InstantiateVariableDefinition` finds the definition);
                // any other waits for the end of the translation unit
                // (WP-5674).
                if !self.might_be_constant_var(v) {
                    self.queue_var_use(v, loc);
                } else if self.instantiate_late_var_spec(v, loc) {
                    self.record_ref_var_inst(v);
                }
            }
            return;
        }
        let constant = self.might_be_constant_var(v);
        if !odr && !constant || decl_only {
            return;
        }
        if deferred && constant {
            self.instantiate_static_member_init(v, loc);
            if !self.inst.deferred_inits.contains(&v) {
                self.record_ref_var_inst(v);
            }
            // A `constexpr` member before C++17 is not inline: an
            // odr-use needs its out-of-line definition too (WP-1517).
            if odr && self.inst.member_defs.contains(&v) {
                self.instantiate_static_member_def(v, loc);
                if self.inst.member_defs.contains(&v)
                    && !self.is_var_spec(v)
                    && self.inst.quiet_pending.insert(v)
                {
                    self.queue_instantiation(v, loc);
                }
            }
        } else if deferred {
            // clang `DoMarkVarDeclReferenced`: an inline static data
            // member that cannot be constant is queued like any other
            // definition (its initializer is instantiated by the
            // end-of-TU drain, in queue order; WP-186).
            self.queue_var_use(v, loc);
        } else if constant {
            let first = self.ast.first(v);
            if self.ast.decls.var(first).is_some_and(|x| x.init.is_some())
                && let Some((i, _)) = self.ast.member_spec_info(first)
            {
                self.ast.templates.update_member_spec(i, |m| {
                    if m.kind == SpecKind::ImplicitInstantiation
                        && m.point_of_instantiation == Loc::INVALID
                    {
                        m.point_of_instantiation = loc;
                    }
                });
            }
            self.instantiate_static_member_def(v, loc);
            if !self.inst.member_defs.contains(&v) {
                self.record_ref_var_inst(v);
            } else if odr && !self.is_var_spec(v) && self.inst.quiet_pending.insert(v) {
                // No out-of-line definition yet: the end of the TU is a
                // point of instantiation too ([temp.point]/7).
                self.queue_instantiation(v, loc);
            }
        } else {
            self.queue_var_use(v, loc);
        }
    }

    /// Queues the definition of `v`, which cannot be constant, for an
    /// odr-use. One that an instantiation at the end of the translation unit
    /// makes is served there, before the rest of the queue, although `v`
    /// waits in it already: the initializer that reads `v` runs after `v`'s
    /// (clang and GCC; WP-5674).
    fn queue_var_use(&mut self, v: DeclId, loc: Loc) {
        if self.inst.stack.drain_phase && self.inst.queued.contains(&v) {
            let origin = self.inst.stack.origin_here();
            self.inst.pending.push_back(super::pending::PendingInst { decl: v, poi: loc, origin });
        } else {
            self.queue_instantiation(v, loc);
        }
    }

    /// Whether variable `v`, which the full-expression that ends here
    /// odr-uses, was named only where its definition is not needed. Naming a
    /// variable in an evaluated operand requests its definition at once
    /// ([`Self::note_var_referenced`]), so this is the operand of a `typeid`:
    /// it is named as an unevaluated operand, before its type shows that it
    /// is evaluated ([`Sema::mark_operand_evaluated`]).
    pub(crate) fn var_definition_not_requested(&self, v: DeclId) -> bool {
        if self.inst.undefined_var_uses.get(&v).is_some_and(|&(_, used)| !used) {
            return true;
        }
        (self.inst.member_defs.contains(&v) || self.inst.deferred_inits.contains(&v))
            && !self.inst.queued.contains(&v)
            && !self.might_be_constant_var(v)
    }

    /// clang `InstantiateVariableDefinition`'s `PassToConsumerRAII`: the
    /// definition of variable `v`, just instantiated at a reference, is
    /// handed to codegen at once. While the TU is parsed that is before
    /// the namespace-scope declaration containing the reference (its
    /// point of instantiation, [temp.point]/1), or after the last one when
    /// the reference is in a declaration that is not a member (a
    /// `static_assert`). A reference inside another instantiation, or
    /// during the end-of-TU drain, is left to codegen's first use (not
    /// recorded).
    fn record_ref_var_inst(&mut self, v: DeclId) {
        if let Some((d, after)) = self.ref_anchor() {
            self.ast.templates.add_ref_var_inst(d, after, v);
        }
    }

    /// Where [`Self::record_ref_var_inst`] hands a definition named at
    /// the current point to codegen: `(anchor, after)` as in
    /// `TemplateTables::ref_var_insts`, or `None` inside an instantiation
    /// or during the end-of-TU drain.
    pub(crate) fn ref_anchor(&self) -> Option<(DeclId, bool)> {
        if self.inst.at_end_of_tu || !self.inst.stack.is_empty() {
            return None;
        }
        self.parse_anchor()
    }

    /// [`Self::ref_anchor`] of the current context, inside an
    /// instantiation too (the anchor of the context it switched from is
    /// [`Sema::inst_outer_anchor`]).
    pub(crate) fn parse_anchor(&self) -> Option<(DeclId, bool)> {
        // The innermost enclosing namespace, and its member containing
        // the current context (a function body's context may be the
        // namespace itself: then the function's).
        let (mut ns, mut below) = self.enclosing_ns_member(self.ctx);
        if below.is_none()
            && let Some(f) = self.func.as_ref().map(|f| f.decl)
        {
            (ns, below) = self.enclosing_ns_member(f);
        }
        let ns = ns?;
        // A namespace-scope variable whose initializer is parsed.
        let below = below.or_else(|| {
            self.depr_init
                .or(self.initializing)
                .filter(|&d| self.ast.decls.lexical_ctx(d) == Some(ns))
        });
        Some(match below {
            Some(d) => (d, false),
            None => (self.ast.decls.member_list(ns).and_then(|l| l.last).unwrap_or(ns), true),
        })
    }

    /// The innermost namespace (or linkage specification) enclosing `d`
    /// lexically, with its member containing `d` (`None` when `d` is
    /// the namespace).
    fn enclosing_ns_member(&self, d: DeclId) -> (Option<DeclId>, Option<DeclId>) {
        let mut ns = d;
        let mut below = None;
        for _ in 0..1024 {
            if matches!(
                self.kind_of(ns),
                DeclKind::Namespace
                    | DeclKind::TranslationUnit
                    | DeclKind::LinkageSpec
                    | DeclKind::Export
            ) {
                return (Some(ns), below);
            }
            below = Some(ns);
            let Some(up) = self.ast.decls.lexical_ctx(ns) else { break };
            ns = up;
        }
        (None, None)
    }

    /// Whether variable template specialization `v` is implicitly
    /// instantiated (not explicitly specialized or instantiated).
    pub(crate) fn is_implicit_var_spec(&self, v: DeclId) -> bool {
        self.ast.spec_info(v).is_some_and(|(_, s)| s.kind == SpecKind::ImplicitInstantiation)
    }

    /// clang's `mightBeUsableInConstantExpressions`: `constexpr`, or a
    /// `const` non-volatile integral, enumeration or reference variable
    /// ([expr.const]/4, before its initializer is known).
    pub(crate) fn might_be_constant_var(&self, v: DeclId) -> bool {
        if self.ast.decls.var(v).is_some_and(|x| x.spec.is_constexpr()) {
            return true;
        }
        let ty = self.ast.decls.get(v).ty().unwrap_or(QualType::ERROR);
        if self.ast.types.is_reference(ty) {
            return true;
        }
        let q = self.ast.types.effective_quals(ty);
        q.is_const() && !q.is_volatile() && self.is_integral_or_enum(ty)
    }

    /// The type of the instantiated definition of static data member `v`
    /// (see `instantiate_static_member_def`): the member's own, or for a
    /// member declared as an array of unknown bound, the out-of-line
    /// definition `pdef`'s instantiated type.
    fn static_member_def_type(
        &mut self,
        v: DeclId,
        pdef: DeclId,
        spec: DeclId,
        args: &MultiLevelArgs,
        pairs: &[(DeclId, DeclId)],
    ) -> QualType {
        let pn = *self.ast.decls.get(pdef);
        let ty = self.ast.decls.get(v).ty().unwrap_or(QualType::ERROR);
        // A member declared as an array of unknown bound gets its bound
        // from the out-of-line definition ([dcl.array]/3), whose type is
        // the one instantiated (clang `InstantiateVariableDefinition`):
        // `static T s[];` ... `template<class U> T C<U>::s[N];`, as in
        // libstdc++'s copy-on-write `basic_string::_Rep::_S_empty_rep_storage`.
        let incomplete = |s: &Self, t: QualType| {
            matches!(s.ast.types.canonical_view(t), TypeView::IncompleteArray(_))
        };
        if incomplete(self, ty)
            && let Some(pty) = pn.ty()
            && !incomplete(self, pty)
        {
            let sty = self.in_inst_context(spec, |s| {
                let mut sub = Substituter::new(s, args);
                sub.entity = Some(spec);
                sub.map_contexts(pairs);
                let scope = sub.decl_written_scope(pdef, pn.loc());
                sub.with_written_scope(scope, |sub| sub.ty(pty, pn.loc())).ok()
            });
            if let Some(t) = sty.filter(|&t| !self.is_error_type(t)) {
                return t;
            }
        }
        ty
    }

    /// Instantiates the definition of non-inline static data member `v`
    /// of a specialization from its pattern's out-of-line definition
    /// ([temp.inst]/4, [class.static.data]/3): a redeclaration of `v`
    /// in the namespace of that definition, initialized as it is. Nothing
    /// happens while the pattern has no out-of-line definition (a later
    /// one is found at the next reference or at the end of the TU).
    #[allow(
        clippy::too_many_lines,
        reason = "instantiates out-of-line static data member definition with attributes and initializer"
    )]
    pub fn instantiate_static_member_def(&mut self, v: DeclId, poi: Loc) {
        if self.inst.anon_window.tracking && self.is_anon_trackable_var(v) {
            self.note_anon_inst_entry(v);
        }
        if self.member_def_not_pending(v) {
            self.note_part_key_use(v, kiln_ast::written_refs::SubstKind::VarInit);
            return;
        }
        if self.is_var_spec(v) {
            self.instantiate_var_spec_init(v, poi);
            return;
        }
        let Some(pattern) = self.ast.instantiated_from(v) else { return };
        let Some(pdef) = self.ast.redecls_of(pattern).find(|&x| {
            self.kind_of(x) == DeclKind::Var
                && !self.ast.is_in_class_static(x)
                && !self.ast.decls.get(x).has(DeclFlags::INVALID)
        }) else {
            return;
        };
        // [temp.explicit]/12: an explicit instantiation declaration
        // suppresses the definition unless the member may be usable in
        // constant expressions (clang `InstantiateVariableDefinition`).
        // The member stays pending so a later explicit instantiation
        // definition still instantiates it.
        if self.ast.governing_explicit_inst_kind(v)
            == Some(SpecKind::ExplicitInstantiationDeclaration)
            && !self.might_be_constant_var(v)
        {
            return;
        }
        self.inst.member_defs.remove(&v);
        let Some(spec) = self.inst_owner(v) else { return };
        let Some((tmpl, args)) = self.spec_args(spec) else { return };
        let Some(pclass) = self.spec_pattern_class(spec, tmpl) else { return };
        let mut pairs = self.inst_context_pairs(spec);
        if pairs.first().is_none_or(|&(_, x)| x != spec) {
            pairs.insert(0, (pclass, spec));
        }
        if !self.push_inst_frame(FrameKind::StaticDataMember, v, pdef, poi) {
            return;
        }
        let first = self.ast.first(v);
        if let Some((i, _)) = self.ast.member_spec_info(first) {
            self.ast.templates.update_member_spec(i, |m| {
                if m.point_of_instantiation == Loc::INVALID {
                    m.point_of_instantiation = poi;
                }
            });
        }
        // In an evaluation session's run or on-demand read: a unit of its
        // own, as the in-class initializer's is (spec/eval-session.md
        // §5.1; WP-2451), so a later run that reaches it replays its
        // diagnostics.
        let unit = self.sess_unit_begin();
        // The out-of-line definition's own written type.
        if self.ast.written_refs.has_pattern_nodes() {
            self.in_inst_context(spec, |s| {
                let mut sub = Substituter::new(s, &args);
                sub.entity = Some(spec);
                sub.map_contexts(&pairs);
                sub.redecl_written_types(v, pdef);
            });
        }
        let pn = *self.ast.decls.get(pdef);
        let lexical = self.ast.decls.lexical_ctx(pdef).unwrap_or(self.ast.tu);
        let ty = self.static_member_def_type(v, pdef, spec, &args, &pairs);
        let vspec = self.ast.decls.var(v).map(|x| x.spec).unwrap_or_default();
        let pspec = self.ast.decls.var(pdef).map(|x| x.spec).unwrap_or_default();
        // Carry `inline` (written vs implied) and `constexpr` from both the
        // in-class declaration and the out-of-class pattern definition
        // ([dcl.inline]/2, [dcl.constexpr]/1; WP-5190).
        let inline = vspec.is_inline() || pspec.is_inline();
        let inline_written = pspec.is_inline() && !pspec.is_inline_implied();
        let spec_bits = pspec
            .with_storage(kiln_ast::decl::VarStorage::None)
            .with_inline(inline)
            .with_inline_implied(inline && !inline_written)
            .with_constexpr(vspec.is_constexpr() || pspec.is_constexpr());
        // A member of a member class of the specialization
        // (`template<class T> int Out<T>::In::c = …;`) belongs to that
        // class, as its in-class declaration does: a closure in its
        // initializer mangles as `N3OutIiE2In1cMUlvE_E` (WP-3942).
        let owner = self.ast.decls.get(v).ctx().unwrap_or(spec);
        let mut h = kiln_ast::DeclHead::new(owner, pn.name(), pn.loc());
        h.lexical = Some(lexical);
        // The definition belongs to the specialization, which is not a
        // dependent context ([temp.dep.type]/1; clang's
        // `InstantiateVariableDefinition` gives it the specialization as
        // its `DeclContext`), even when the reference instantiating it
        // sits in a template definition (`alignment_of<char>::value` in
        // boost's `type_with_alignment<Align>`). Built at that
        // reference's template depth it got `DEPENDENT_CTX`, and as the
        // member's latest redeclaration it made every later reference to
        // the member instantiation-dependent: a template-id taking one as
        // an argument (boost.mpl's `lcm<S::value, alignment_of<T>::value>`)
        // stayed dependent after substitution.
        let depth = std::mem::take(&mut self.ast.templates.dependent_depth);
        let d = self.builder().var(h, ty, spec_bits, Some(v));
        self.ast.templates.dependent_depth = depth;
        // Not written: flagged and linked as the member's other
        // redeclarations are (spec/ast.md §4.3, WP-5090).
        self.builder().share_templ_link(d, first);
        self.ast.templates.set_instantiated_from(d, pdef);
        // clang `InstantiateAttrs`: a `#pragma clang section` of the
        // pattern's definition (WP-1744).
        self.clone_clang_sections(d, pdef);
        // A `weak` attribute written on the pattern's out-of-line
        // definition (`template<class T> __attribute__((weak)) int
        // C<T>::s = 9;`) makes the instantiated definition weak too, as
        // clang's `InstantiateVariableDefinition` gives it `weak` linkage
        // (WP-3952).
        if !self.ast.is_weak_decl(d) {
            let ast = &self.ast;
            let weak = ast
                .lists
                .iter::<kiln_ast::ids::AttrId>(ast.attrs.of_decl(pdef))
                .map(|a| *ast.attrs.get(a))
                .find(|n| n.kind == kiln_ast::attr::AttrKind::WEAK);
            if let Some(n) = weak {
                let a = self.ast.attrs.push(n);
                self.builder().append_attrs(d, &[a]);
            }
        }
        // A redeclaration of a member keeps its access ([class.access]/1,
        // as an out-of-line definition does, `set_member_access`): as the
        // member's latest declaration it is what a later qualified lookup
        // of `C<int>::m` finds, and without an access every later use
        // was accessible.
        let access = self.ast.decls.get(v).misc().access();
        self.ast.decls.set_access(d, access);
        // A `constinit` definition stays the initializing declaration
        // that has `constinit` ([dcl.constinit]/1).
        if let Some(&at) = self.constinit_locs.get(&pdef) {
            self.constinit_locs.insert(d, at);
        }
        self.in_inst_context(owner, |s| {
            let mut sub = Substituter::new(s, &args);
            sub.entity = Some(spec);
            sub.map_contexts(&pairs);
            sub.static_member_def_alignment(d, pdef);
            // [class.static.data]/3: the initializer is in the scope of
            // the class (the member class, for a member of one).
            sub.sema.initializing = Some(d);
            // A failure was diagnosed; the variable is left uninitialized.
            let _ = sub.var_init(pdef, d);
        });
        self.sess_window_end(crate::session::Key::Init(self.ast.first(v)), unit);
        self.pop_inst_frame();
        self.note_part_key_use(v, kiln_ast::written_refs::SubstKind::VarInit);
    }

    /// Instantiates the deferred initializer of static data member `v`.
    pub fn instantiate_static_member_init(&mut self, v: DeclId, poi: Loc) {
        if self.inst.anon_window.tracking && self.is_anon_trackable_var(v) {
            self.note_anon_inst_entry(v);
        }
        if self.inst.fatal {
            return;
        }
        if !self.inst.deferred_inits.contains(&v) {
            self.note_part_key_use(v, kiln_ast::written_refs::SubstKind::VarInit);
            return;
        }
        // [temp.explicit]/12: an explicit instantiation declaration
        // suppresses the definition unless the member may be usable in
        // constant expressions (clang `InstantiateVariableDefinition`).
        // The member stays deferred so a later explicit instantiation
        // definition still instantiates it.
        if self.ast.governing_explicit_inst_kind(v)
            == Some(SpecKind::ExplicitInstantiationDeclaration)
            && !self.might_be_constant_var(v)
        {
            return;
        }
        self.inst.deferred_inits.remove(&v);
        self.subst_static_member_init(v, poi, true);
    }

    /// Instantiates the in-class initializer of static data member `v`
    /// of a specialization that was declared without it although its
    /// initializer is not deferred: the specialization was instantiated
    /// from a declaration image before the pattern's initializer was set
    /// (spec/modules.md §11.11 "Templates as patterns", WP-1300). The
    /// member stays as declared (not made `inline`).
    pub(crate) fn instantiate_missing_static_member_init(&mut self, v: DeclId, poi: Loc) {
        if self.inst.fatal || self.inst.deferred_inits.contains(&v) {
            return;
        }
        self.subst_static_member_init(v, poi, false);
    }

    /// [`Self::instantiate_static_member_init`]'s substitution; `inline`:
    /// the member becomes `inline` (a deferred one was declared without).
    fn subst_static_member_init(&mut self, v: DeclId, poi: Loc, inline: bool) {
        let Some(pattern) = self.ast.instantiated_from(v) else { return };
        let Some(spec) = self.inst_owner(v) else { return };
        let Some((tmpl, args)) = self.spec_args(spec) else { return };
        let Some(pclass) = self.spec_pattern_class(spec, tmpl) else { return };
        let ctx = self.ast.decls.get(v).ctx().unwrap_or(self.ast.tu);
        let mut pairs = self.inst_context_pairs(ctx);
        if pairs.iter().all(|&(_, x)| x != spec) {
            pairs.insert(0, (pclass, spec));
        }
        if !self.push_inst_frame(FrameKind::StaticDataMember, v, pattern, poi) {
            return;
        }
        let first = self.ast.first(v);
        if let Some((i, _)) = self.ast.member_spec_info(first) {
            self.ast.templates.update_member_spec(i, |m| {
                if m.point_of_instantiation == Loc::INVALID {
                    m.point_of_instantiation = poi;
                }
            });
        }
        // In an evaluation session's run: a unit of its own, as more than
        // one run may need it (spec/eval-session.md §5.1).
        let unit = self.sess_unit_begin();
        // Inline as the pattern is: an explicitly `inline` one, or a
        // `constexpr` one from C++17 only ([dcl.constexpr]/1, WP-1517).
        let pspec = self.ast.decls.var(pattern).map(|x| x.spec).unwrap_or_default();
        if inline && pspec.is_inline() {
            let bits = kiln_ast::decl::VarSpec::new()
                .with_inline(true)
                .with_inline_implied(pspec.is_inline_implied());
            self.ast.decls.mark_var(v, bits);
        }
        // The member was declared without its initializer: it takes the
        // pattern's form now (`static constexpr E e{X::v};` is direct-list-
        // initialization, [dcl.init.list]/3.8).
        let style = self.ast.decls.var(pattern).map(|x| x.spec.init_style());
        let cur = self.ast.decls.var(v).map(|x| x.spec.init_style());
        if let Some(style) = style
            && cur == Some(kiln_ast::decl::InitStyle::C)
            && style != kiln_ast::decl::InitStyle::C
        {
            self.ast.decls.mark_var(v, kiln_ast::decl::VarSpec::new().with_init_style(style));
        }
        self.in_inst_context(ctx, |s| {
            let mut sub = Substituter::new(s, &args);
            sub.entity = Some(spec);
            sub.map_contexts(&pairs);
            // A failure was diagnosed; the variable is left uninitialized.
            let _ = sub.var_init(pattern, v);
        });
        self.sess_window_end(crate::session::Key::Init(self.ast.first(v)), unit);
        self.pop_inst_frame();
        self.note_part_key_use(v, kiln_ast::written_refs::SubstKind::VarInit);
    }

    /// Instantiates the deferred default member initializer of field
    /// `f` of a class template specialization, at its first use from
    /// `poi` ([temp.inst]/3; clang `InstantiateInClassInitializer`).
    /// Nothing happens for a field without one.
    pub(crate) fn instantiate_nsdmi(&mut self, f: DeclId, poi: Loc) {
        let Some(&(spec, init)) = self.inst.deferred_nsdmis.get(&f) else {
            // Instantiated by an earlier unit of an evaluation session's
            // run: this use reaches it (spec/eval-session.md §5.1).
            if self.eval_replay.is_some() {
                self.sess_reach_at(&crate::session::Key::Nsdmi(f), poi);
            }
            return;
        };
        let pattern = self.ast.instantiated_from(f).unwrap_or(f);
        let Some(init) = init.or_else(|| self.ast.decls.field(pattern).and_then(|x| x.init)) else {
            if self.ast.decls.get(pattern).has(DeclFlags::INVALID) {
                // Parsing the pattern's initializer already diagnosed the
                // failure. No initializer remains to instantiate.
                let _ = self.inst.deferred_nsdmis.remove(&f);
                self.invalidate(f);
            }
            // Otherwise the initializer is still pending. The caller
            // diagnoses the use, and a SFINAE use leaves the entry intact.
            return;
        };
        if self.trait_computation_void() {
            return;
        }
        let _ = self.inst.deferred_nsdmis.remove(&f);
        if self.inst.fatal {
            self.invalidate(f);
            return;
        }
        let Some((args, pairs)) = self.inst.nsdmi_ctx.get(&spec).cloned() else { return };
        if !self.push_inst_frame(FrameKind::Nsdmi, f, pattern, poi) {
            self.invalidate(f);
            return;
        }
        // In an evaluation session's run: a unit of its own, as more than
        // one constructor may use it (spec/eval-session.md §5.1).
        let unit = self.sess_unit_begin();
        let parent = self.ast.decls.get(spec).ctx().unwrap_or(self.ast.tu);
        let discarded = self.default_use_discarded();
        let step = self.begin_trait_step();
        let defer = self.inst.dependent_cast;
        self.in_inst_context(parent, |s| {
            let prev = s.act_on_start_delayed_class(spec);
            s.in_default_context(f, discarded, |s| {
                s.instantiating_default(f, defer, |s| {
                    let mut sub = Substituter::new(s, &args);
                    sub.entity = Some(spec);
                    sub.pairs = pairs;
                    sub.seed_enclosing_from(pattern, f);
                    let outer_uses = sub.sema.begin_template_arg_uses(pattern);
                    sub.nsdmi(f, init);
                    sub.sema.end_template_arg_uses(outer_uses);
                });
            });
            s.act_on_finish_delayed_class(spec, prev);
        });
        if self.end_trait_step(step, self.ast.decls.get(f).ctx()) {
            // Failed, or valid with a value that rests on the failure.
            self.clear_silent_failure(f, SubstFailedKind::OtherTrapped);
            self.ast.decls.clear_field_init(f);
            let _ = self.inst.deferred_nsdmis.insert(f, (spec, Some(init)));
        }
        self.sess_window_end(crate::session::Key::Nsdmi(f), unit);
        self.pop_inst_frame();
    }

    /// The definition supplying the members of `spec`: the written
    /// class-scope explicit specialization (CWG 727), the matched partial
    /// specialization ([temp.spec.partial.match]), or the primary template.
    pub(crate) fn spec_pattern_class(&self, spec: DeclId, tmpl: DeclId) -> Option<DeclId> {
        if let Some((_, info)) = self.ast.spec_info(spec)
            && (self.ast.partial_spec_info(info.from).is_some()
                || (info.kind == SpecKind::ExplicitSpecialization
                    && self.ast.class_scope_specialization_pattern(spec).is_some()))
        {
            return self.ast.definition(info.from);
        }
        self.ast.definition(self.pattern_of(self.inst_template(tmpl)).unwrap_or(spec))
    }

    /// The declaration of `f` instantiated from a pattern:
    /// - for a member of a class template specialization (`CXXMethod`,
    ///   `CXXConstructor`, `CXXDestructor`, `CXXConversion`), `f` itself or
    ///   its first declaration (a friend `friend R B<T>::f(W<T>&);` in an
    ///   instantiated `W<A>` redeclaring the member of `B<A>`,
    ///   [class.friend]/10; WP-1071);
    /// - for a namespace-scope function (`DeclKind::Function`, including
    ///   friend functions of class template specializations, [temp.inst]/4),
    ///   a redeclaration in `f`'s chain whose pattern has a body, if any
    ///   (WP-3686: `f` or `first` may itself be an instantiated bodyless
    ///   friend declaration), falling back to `f` or `first` when
    ///   instantiated (e.g., a function template specialization whose
    ///   pattern's definition is out-of-line or later).
    pub(crate) fn member_redecl_instance(&self, f: DeclId) -> DeclId {
        if self.kind_of(f) != DeclKind::Function {
            if self.ast.instantiated_from(f).is_some() {
                return f;
            }
            let first = self.ast.first(f);
            return if first != f && self.ast.instantiated_from(first).is_some() {
                first
            } else {
                f
            };
        }
        let has_inst_body = |d: DeclId| {
            !self.ast.decls.get(d).misc().expl_inst_directive()
                && self
                    .ast
                    .instantiated_from(d)
                    .and_then(|p| self.ast.decls.function(p))
                    .is_some_and(|x| x.body.is_some())
        };
        if has_inst_body(f) {
            return f;
        }
        if let Some(y) = self.ast.redecls_of(f).find(|&y| y != f && has_inst_body(y)) {
            return y;
        }
        if self.ast.instantiated_from(f).is_some() {
            return f;
        }
        let first = self.ast.first(f);
        if first != f && self.ast.instantiated_from(first).is_some() { first } else { f }
    }

    /// Whether static data member or variable template specialization `v`
    /// has no definition left to instantiate here: instantiation stopped,
    /// or it is instantiated already, a reuse that gives the current caller
    /// key the attempt events its instantiation gave (§18.14.12, WP-4987).
    pub(crate) fn member_def_not_pending(&mut self, v: DeclId) -> bool {
        if self.inst.fatal {
            return true;
        }
        if self.inst.member_defs.contains(&v) {
            return false;
        }
        self.replay_inst_caller_events(v, kiln_ast::written_refs::InstReach::Initializer);
        true
    }

    /// Whether an odr-use of `f` normally instantiates its definition
    /// immediately, subject to the holds in `note_used_for_instantiation_inner`.
    fn instantiated_at_use(&self, f: DeclId) -> bool {
        self.ast.decls.function(f).is_some_and(|x| {
            x.spec.constexpr_kind() != kiln_ast::decl::ConstexprKind::None
                || self.undeduced_function_result(f)
        })
    }

    fn undeduced_function_result(&self, f: DeclId) -> bool {
        self.is_undeduced_auto(
            self.ast
                .types
                .proto(self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR))
                .map_or(QualType::ERROR, kiln_ast::types::FuncProto::ret),
        )
    }

    /// One trigger for uses in defaults and ordinary references. In
    /// particular, a complete argument keeps eager template-head checks,
    /// and a missing pattern keeps the written point of instantiation.
    fn constexpr_can_wait(&self, f: DeclId) -> bool {
        self.ast.decls.function(f).is_some_and(|x| {
            x.spec.constexpr_kind() == kiln_ast::decl::ConstexprKind::Constexpr
                && !self.undeduced_function_result(f)
        }) && self.incomplete_function_arg(f)
            && self.ast.instantiated_from(f).is_some_and(|p| self.defined_body(p).is_some())
    }

    /// A discarded initializer or cast trial can throw away its uses.
    /// A trait can put back a computation of an exception specification.
    /// Keep the eager check in all three, including its diagnostic frames.
    fn can_hold_constexpr_here(&self) -> bool {
        !self.in_immediate_or_const_eval()
            && !self.in_unevaluated_constant()
            && self.inst.eval_loc.is_none()
            && !self.inst.dependent_cast
            && !self.default_use_discarded()
            && self.subst_ledger.borrow().trait_hold.is_none()
    }

    /// A fold may need a body even without a manifestly constant evaluation
    /// location. This includes narrowing checks while building a default.
    pub(crate) fn held_constexpr_request(&self, f: DeclId) -> Option<Loc> {
        if let Some(&loc) = self.inst.held_constexpr.get(&f) {
            return Some(loc);
        }
        let (_, uses) = self.inst.default_arg_uses.as_ref()?;
        if !self.constexpr_can_wait(f) {
            return None;
        }
        uses.iter().find_map(|&(d, at)| (d == f).then_some(at))
    }

    /// Is the definition unavailable, rather than merely uninstantiated?
    /// Asking for completion or matching partial specializations here could
    /// itself instantiate a body. Consult only the primary for a template-id.
    fn unavailable_class_definition(&self, q: QualType) -> bool {
        let Some(r) = self.ast.types.as_record(q) else { return false };
        if self.is_complete(q) {
            return false;
        }
        let first = self.ast.first(r);
        if let Some((_, info)) = self.ast.spec_info(first) {
            return info.kind == SpecKind::ExplicitSpecialization
                || self
                    .pattern_of(self.inst_template(info.template))
                    .and_then(|pattern| self.ast.definition(pattern))
                    .is_none();
        }
        if let Some((_, info)) = self.ast.member_spec_info(first) {
            return info.kind == SpecKind::ExplicitSpecialization
                || self.ast.definition(info.instantiated_from).is_none();
        }
        true
    }

    /// A type argument itself (possibly an array), including one element
    /// of an argument pack. Do not descend into a pointer or another
    /// specialization's arguments.
    fn incomplete_class_arg(&self, args: ArgListId) -> bool {
        self.ast.types.args(args).iter().any(|a| match a.view() {
            ArgView::Type(q) => self.unavailable_class_definition(self.base_element(q)),
            ArgView::Pack(pack) => self.incomplete_class_arg(pack),
            _ => false,
        })
    }

    fn incomplete_function_arg(&self, f: DeclId) -> bool {
        let mut decl = Some(f);
        while let Some(d) = decl {
            if (d == f || self.kind_of(d).payload() == PayloadClass::Record)
                && let Some((_, info)) = self.ast.spec_info(d)
                && self.incomplete_class_arg(info.args)
            {
                return true;
            }
            decl = self.ast.decls.get(d).ctx();
        }
        false
    }

    pub(crate) fn inst_owner(&self, f: DeclId) -> Option<DeclId> {
        let mut c = self.ast.decls.lexical_ctx(f).or_else(|| self.ast.decls.get(f).ctx());
        while let Some(x) = c {
            if self.ast.spec_info(x).is_some() {
                return Some(x);
            }
            c = self.ast.decls.get(x).ctx();
        }
        None
    }

    /// `f` was odr-used at `loc` ([temp.inst]/5). A fixed-result constexpr
    /// body can wait with a default or, for an incomplete class argument,
    /// until needed for evaluation or the end of the unit ([temp.point]/7).
    pub(crate) fn note_used_for_instantiation(&mut self, f: DeclId, loc: Loc) {
        let f = self.member_redecl_instance(f);
        self.note_used_for_instantiation_inner(f, loc);
        self.note_part_key_use(f, kiln_ast::written_refs::SubstKind::ConstexprBody);
    }

    fn note_used_for_instantiation_inner(&mut self, f: DeclId, loc: Loc) {
        if self.inst.anon_window.tracking && self.ast.instantiated_from(f).is_some() {
            self.note_anon_request(f);
        }
        if self.ast.definition(f).is_some() || self.ast.instantiated_from(f).is_none() {
            // Instantiated already: a session's run reaches the kept work
            // (spec/eval-session.md §7).
            if self.eval_replay.is_some() && self.ast.instantiated_from(f).is_some() {
                self.sess_reach_at(&crate::session::Key::Inst(f), loc);
            }
            // Keep default-argument replay order-independent when `f` was
            // already defined earlier in the TU (WP-4263 hook 5).
            if self.inst.anon_window.tracking && self.ast.instantiated_from(f).is_some() {
                self.defer_default_use(f, loc);
            }
            // A use that would instantiate the definition now reuses it
            // (§18.14.12, WP-4987).
            if self.ast.written_refs.has_inst_caller_events()
                && self.ast.definition(f).is_some()
                && self.ast.instantiated_from(f).is_some_and(|p| {
                    // A deduced return type is deduced by now: the
                    // pattern's tells.
                    self.instantiated_at_use(f) || self.instantiated_at_use(p)
                })
            {
                self.replay_inst_caller_events(f, kiln_ast::written_refs::InstReach::Body);
            }
            return;
        }
        if !matches!(
            self.kind_of(f),
            DeclKind::Function
                | DeclKind::CXXMethod
                | DeclKind::CXXConstructor
                | DeclKind::CXXDestructor
                | DeclKind::CXXConversion
        ) {
            return;
        }
        if self.instantiated_at_use(f) {
            // Checking the conversion of a default argument can reference
            // a temporary's destructor. Hold its body with the use, unless
            // the expression itself needs it now ([temp.inst]/11).
            if self.can_hold_constexpr_here() {
                // An ordinary reference does not force an earlier request,
                // even after the argument's definition has appeared.
                if self.inst.held_constexpr.contains_key(&f) {
                    return;
                }
                if self.constexpr_can_wait(f)
                    && !self.inst.stack.contains(FrameKind::MemberFunction, f)
                    && !self.inst.stack.contains(FrameKind::FunctionSpec, f)
                {
                    if self.defer_default_use(f, loc) {
                        return;
                    }
                    if !self.inst.at_end_of_tu {
                        self.inst.held_constexpr.insert(f, loc);
                        #[cfg(debug_assertions)]
                        self.trace_held_constexpr(f, "queued");
                        self.queue_instantiation(f, loc);
                        return;
                    }
                }
            }
            // A pattern not yet defined is retried at the end of the TU
            // (spec/sema-templates.md §4.11).
            let loc = self.inst.held_constexpr.get(&f).copied().unwrap_or(loc);
            self.key_scopes.constexpr_eval_instantiations += 1;
            self.instantiate_function_definition(f, loc);
            self.key_scopes.constexpr_eval_instantiations -= 1;
            if self.ast.definition(f).is_none() {
                self.queue_or_defer_instantiation(f, loc);
            }
        } else {
            self.queue_or_defer_instantiation(f, loc);
        }
    }

    /// [`Sema::queue_instantiation`], unless a default argument is being
    /// parsed or converted outside any other function body: then `f` is recorded
    /// for the default argument and queued where a call uses it.
    fn queue_or_defer_instantiation(&mut self, f: DeclId, loc: Loc) {
        if !self.defer_default_use(f, loc) {
            self.queue_instantiation(f, loc);
        }
    }

    /// Whether a use made now belongs to the enclosing default argument
    /// or default member initializer ([`Self::defer_default_use`]).
    pub(crate) fn in_default_arg_uses(&self) -> bool {
        let cur = self.func.as_ref().map(|s| s.decl);
        self.inst.default_arg_uses.as_ref().is_some_and(|(at, _)| *at == cur)
    }

    /// Records a use for the enclosing default argument. A function
    /// body reached while building the argument has its own use context.
    pub(crate) fn defer_default_use(&mut self, d: DeclId, loc: Loc) -> bool {
        let cur = self.func.as_ref().map(|s| s.decl);
        if let Some((at, uses)) = self.inst.default_arg_uses.as_mut()
            && *at == cur
        {
            if uses.last() != Some(&(d, loc)) {
                if uses.len() == uses.capacity() {
                    // Before the list grows: at least half of what it may
                    // hold is then free, so this costs a constant per use.
                    keep_first_uses(uses);
                    uses.reserve(uses.len().max(4));
                }
                uses.push((d, loc));
            }
            return true;
        }
        false
    }

    /// Before a default argument or default member initializer written in the
    /// source: a context of its own (clang's `PotentiallyEvaluatedIfUsed`),
    /// potentially evaluated also in the parameter of a lambda in an
    /// unevaluated operand (`decltype([](auto, int i = v<4>) {})`): a call of
    /// the closure uses the functions it names. Nor is it a part of the
    /// `decltype` operand around the lambda. Returns the state for
    /// [`Self::exit_default_init`] (WP-6464).
    pub fn enter_default_init(&mut self) -> DefaultInitState {
        let unevaluated = self.in_unevaluated();
        let decltype_calls = std::mem::take(&mut self.decltype_calls);
        self.decltype_calls.in_default_arg = decltype_calls.in_default_arg || unevaluated;
        DefaultInitState { uses: self.begin_default_arg_uses(), decltype_calls }
    }

    /// After it: `arg` is the converted expression, if there is one.
    pub fn exit_default_init(&mut self, state: DefaultInitState, arg: Option<kiln_ast::ExprId>) {
        self.decltype_calls = state.decltype_calls;
        self.end_default_arg_uses(state.uses, arg);
    }

    /// Whether a run-time behavior diagnostic is dropped in the default
    /// argument of a lambda that stands in an unevaluated operand. clang
    /// gives such a diagnostic to the function or lambda around it, which
    /// drops it for a generic lambda and in a template; before clang 22 it
    /// keeps the one outside a function (WP-6464).
    pub(crate) fn operand_default_arg_quiet(&self) -> bool {
        // Not for a member of a local class in a statement expression.
        self.decltype_calls.in_default_arg
            && self.in_template()
            && self
                .lambdas
                .get(self.lambda_base..)
                .and_then(|l| l.last())
                .is_some_and(|l| !l.post_params && !l.body_open)
            && (self.clang_compat >= 22
                || self.func.is_some()
                || self.kind_of(self.ctx).is_function())
    }

    /// Begins a potentially evaluated default argument. References in
    /// the argument itself are replayed only when a call uses it.
    ///
    /// It is evaluated only where it is used
    /// ([`Sema::enter_default_arg`]).
    pub(crate) fn begin_default_arg_uses(&mut self) -> super::DefaultArgMark {
        let cur = self.func.as_ref().map(|s| s.decl);
        let uses = self.inst.default_arg_uses.replace((cur, Vec::new()));
        super::DefaultArgMark { uses, eval: self.enter_default_arg() }
    }

    /// Ends a default argument, storing the uses with its converted
    /// expression if parsing and conversion succeeded: each once. An
    /// initializer that uses another one twice in a discarded statement
    /// is given that one's list twice ([`Sema::queue_default_arg_uses`]),
    /// so lists that kept it would double with every level of nesting.
    pub(crate) fn end_default_arg_uses(
        &mut self,
        saved: super::DefaultArgMark,
        arg: Option<kiln_ast::ExprId>,
    ) {
        self.exit_declaration_initializer(saved.eval);
        let uses = std::mem::replace(&mut self.inst.default_arg_uses, saved.uses);
        if let (Some(e), Some((_, uses))) = (arg, uses)
            && !uses.is_empty()
        {
            let stored = self.inst.deferred_default_uses.entry(e).or_default();
            stored.extend(uses);
            keep_first_uses(stored);
        }
    }

    /// Runs `conv`, the conversion of a default argument to its
    /// parameter's type, giving the stored argument. Function
    /// definitions it names are not instantiated yet: a default argument
    /// is potentially evaluated only where a call uses it (clang's
    /// `PotentiallyEvaluatedIfUsed` context, re-marked by
    /// `CheckCXXDefaultArgExpr`), so `P<Incomplete> p = nullptr` does not
    /// instantiate `~P<Incomplete>` until then ([temp.inst]/5,
    /// [basic.def.odr]/8).
    pub(crate) fn defer_default_arg_uses(
        &mut self,
        conv: impl FnOnce(&mut Self) -> kiln_ast::ExprId,
    ) -> kiln_ast::ExprId {
        let cur = self.func.as_ref().map(|s| s.decl);
        if self.inst.default_arg_uses.as_ref().is_some_and(|(at, _)| *at == cur) {
            return conv(self);
        }
        let saved = self.begin_default_arg_uses();
        let e = conv(self);
        self.end_default_arg_uses(saved, Some(e));
        e
    }

    /// Runs `instantiate`, the instantiation of `p`'s default argument or
    /// default member initializer, inside the instantiation's context. It
    /// is potentially evaluated on its own (clang's `SubstDefaultArgument`
    /// and `InstantiateInClassInitializer` push `PotentiallyEvaluated`):
    /// what it names is used now, also when the use of `p` is written in
    /// another default argument or default member initializer, whose
    /// held-back uses are not the instantiation's ([temp.inst]/11).
    ///
    /// An instantiation for a use in a discarded statement
    /// (`discarded`, [`Sema::default_use_discarded`]) marks nothing: its
    /// uses are held back for the uses of `p` elsewhere.
    ///
    /// [`Self::instantiating_default`] goes inside: it decides when the uses
    /// are made, and its record starts with `p`.
    pub(crate) fn in_default_context(
        &mut self,
        p: DeclId,
        discarded: bool,
        instantiate: impl FnOnce(&mut Self),
    ) {
        let outer = self.set_default_instantiation(Some(discarded));
        if discarded {
            let saved = self.begin_default_arg_uses();
            instantiate(self);
            let init = self.default_init_of(p);
            self.end_default_arg_uses(saved, init);
        } else {
            let saved = self.inst.default_arg_uses.take();
            instantiate(self);
            self.inst.default_arg_uses = saved;
        }
        let _ = self.set_default_instantiation(outer);
    }

    /// Whether a use here of a default argument or default member
    /// initializer belongs to a discarded statement ([stmt.if]/2), so that
    /// what the initializer names is not used. In clang 22 it does, also
    /// through the initializers instantiated for it; an unevaluated
    /// operand in the statement does not, and a function defined for the
    /// use has its own context, but not one written in the statement (a
    /// local class's member function; a lambda has). Before clang 22 each
    /// initializer is a context of its own that no statement discards.
    pub(crate) fn default_use_discarded(&self) -> bool {
        if self.in_discarded_trial() {
            return true;
        }
        self.clang_compat >= 22
            && !self.in_unevaluated()
            && (self.func.as_ref().is_some_and(|f| f.discarded > 0 || f.in_discarded_class)
                || self.in_discarded_default())
    }

    /// Runs `check`, the check of a C-style or functional cast whose operand
    /// is value-dependent. clang keeps such a cast as a dependent one and
    /// checks it at the instantiation (`CheckCXXCStyleCast`), so it uses
    /// nothing here, and a default argument or default member initializer
    /// that the check is the first to instantiate keeps its uses
    /// ([`Self::instantiating_default`]) for [`Self::queue_default_arg_uses`]
    /// (WP-5674).
    pub(crate) fn checking_dependent_cast<R>(&mut self, check: impl FnOnce(&mut Self) -> R) -> R {
        let outer = std::mem::replace(&mut self.inst.dependent_cast, true);
        let saved = self.begin_default_arg_uses();
        let r = check(self);
        self.end_default_arg_uses(saved, None);
        self.inst.dependent_cast = outer;
        r
    }

    /// Runs `inst`, which instantiates the default argument of parameter `p`
    /// or the default member initializer of field `p` in its own context. The
    /// uses are made now, as in clang, unless `defer`: the instantiation is
    /// one that clang does not make yet ([`Self::checking_dependent_cast`]).
    /// The record then starts with `p` itself, until the uses are made.
    pub(crate) fn instantiating_default(
        &mut self,
        p: DeclId,
        defer: bool,
        inst: impl FnOnce(&mut Self),
    ) {
        if !defer {
            inst(self);
            return;
        }
        self.inst.dependent_cast = true;
        let saved = self.begin_default_arg_uses();
        let _ = self.defer_default_use(p, Loc::INVALID);
        inst(self);
        self.end_default_arg_uses(saved, self.default_arg_or_init(p));
        self.inst.dependent_cast = false;
    }

    /// Whether the current declaration context is dependent: the definition
    /// of a templated function or class, whose instantiation makes the uses
    /// written in it. A template head alone leaves its enclosing declaration
    /// context nondependent. This includes the parameters of a namespace
    /// function template, a namespace template alias, the initializer of a
    /// variable template and a default template argument: a non-dependent use
    /// there is made where it is written, as in clang (spec/sema-templates.md
    /// §4.6). A requires-clause makes none: its uses wait for the check of the
    /// constraint.
    pub(crate) fn in_dependent_definition(&self) -> bool {
        if !self.in_template() {
            return false;
        }
        self.in_requires_clause() || self.in_dependent_context()
    }

    /// [`Sema::in_dependent_definition`] without the requires-clause: a
    /// variable or function that a template argument names there is used where
    /// it is written, also when the constraint is never checked.
    pub(crate) fn in_dependent_context(&self) -> bool {
        if self.behind_generic_lambda_params() {
            return true;
        }
        let mut ctx = self.ast.redecl_context(self.context());
        while self.kind_of(ctx) == DeclKind::RequiresExprBody {
            let Some(parent) = self.ast.decls.get(ctx).ctx() else { break };
            ctx = self.ast.redecl_context(parent);
        }
        self.is_dependent_decl_context(self.outside_default_arg_lambdas(ctx))
    }

    /// Whether an open generic lambda is past its parameters and before its
    /// body: in its `noexcept`, return type or requires-clause. Its call
    /// operator, a template, is the context there, as in clang, which enters it
    /// at the end of the parameter list. Nothing written there is used before
    /// the operator is instantiated (WP-6464, WP-6492).
    pub(crate) fn behind_generic_lambda_params(&self) -> bool {
        let mut inner = self.templ.heads.len();
        for l in self.lambdas.get(self.lambda_base..).unwrap_or_default().iter().rev() {
            // A head between this introducer and the next one is this lambda's.
            // Once the body is open, the call operator is the declaration
            // context and `is_dependent_decl_context` finds its template.
            if l.post_params && !l.body_open && inner > l.heads {
                return true;
            }
            inner = l.heads;
        }
        false
    }

    /// The template, or the namespace or function, around `ctx` when every open
    /// template head is invented: a lambda that is not generic is then in the
    /// declarator, `g(auto, int i = [] { return v<4>; }())`. clang 22 does not
    /// take it for a part of the template, and its body, with the local
    /// classes there, makes its uses where it is written; before, it is one,
    /// as with a written head. A member function's default argument and
    /// `noexcept` are parsed again under a written head
    /// ([`Sema::act_on_reenter_template_scopes`]), as in clang (WP-6492).
    fn outside_default_arg_lambdas(&self, ctx: DeclId) -> DeclId {
        let heads = &self.templ.heads;
        // With no open head the walk would pass only ordinary functions and
        // classes, whose dependence is that of the context around them.
        if self.clang_compat < 22 || heads.is_empty() || !heads.iter().all(|h| h.invented) {
            return ctx;
        }
        let mut outer = ctx;
        // A partial specialization is not reached: its own head is written.
        while (self.kind_of(outer).is_function()
            || self.kind_of(outer).payload() == PayloadClass::Record)
            && self.ast.described_template(outer).is_none()
            && self.ast.partial_spec_info(outer).is_none()
            && let Some(parent) = self.ast.decls.get(outer).ctx()
        {
            outer = self.ast.redecl_context(parent);
        }
        outer
    }

    /// A call uses parameter `p`'s default argument. Outside a dependent
    /// declaration context, queue the instantiations deferred while building it.
    pub(crate) fn queue_default_arg_uses(&mut self, p: DeclId) {
        self.queue_default_arg_uses_at(p, Loc::INVALID);
    }

    pub(crate) fn queue_default_arg_uses_at(&mut self, p: DeclId, loc: Loc) {
        if !self.default_use_discarded() {
            self.define_default_constant_vars(p);
        }
        let Some(uses) = self.deferred_default_arg_uses(p).map(<[_]>::to_vec) else { return };
        // Left by a dependent cast: the first other use makes them, also in
        // a template definition, as clang's instantiates the argument.
        let left = uses.first().is_some_and(|&(d, _)| d == p);
        let uses = uses[usize::from(left)..].to_vec();
        if self.default_use_discarded() || self.inst.dependent_cast {
            // Written in another initializer, which a use outside the
            // discarded statement, or a later one, may still evaluate: held
            // back with that one's.
            for (d, at) in uses {
                self.defer_default_use(d, at);
            }
            return;
        }
        if self.in_dependent_definition() && !left {
            return;
        }
        // Clang marks these references at the call even when the call
        // is written in another default argument. Replay them without
        // transferring the inner argument's uses to the outer one.
        let saved = self.inst.default_arg_uses.take();
        let kind = if self.kind_of(p) == DeclKind::Field {
            kiln_ast::odr_uses::OdrUseKind::DefaultMemberInit
        } else {
            kiln_ast::odr_uses::OdrUseKind::DefaultArg
        };
        for (f, at) in uses {
            self.mark_used_as(f, Some(at), kind);
            if self.kind_of(f) == DeclKind::Var {
                self.note_var_reference(f, at, true, false);
            }
            // The argument keeps its written use, but the call that
            // first needs a held constexpr body is the request for it.
            let request = if loc != Loc::INVALID && self.constexpr_can_wait(f) { loc } else { at };
            self.note_used_for_instantiation(f, request);
            self.note_undefined_use(f, at);
        }
        self.inst.default_arg_uses = saved;
    }

    /// References recorded while parsing the default argument of parameter `p`
    /// or the default member initializer of field `p`.
    pub(crate) fn deferred_default_arg_uses(&self, p: DeclId) -> Option<&[(DeclId, Loc)]> {
        let arg = self.default_arg_or_init(p)?;
        self.inst.deferred_default_uses.get(&arg).map(Vec::as_slice)
    }

    /// The default argument of parameter `p` or the default member
    /// initializer of field `p`.
    pub(crate) fn default_arg_or_init(&self, p: DeclId) -> Option<kiln_ast::ExprId> {
        let arg = self.ast.decls.param(p).and_then(|x| x.default_arg);
        arg.or_else(|| self.ast.decls.field(p).and_then(|x| x.init))
    }
}

/// Drops the repeated uses of a default initializer. Marking one a second
/// time does nothing, so the order in which definitions become pending is
/// that of the first mentions.
fn keep_first_uses(uses: &mut Vec<(DeclId, Loc)>) {
    if uses.len() > 1 {
        let mut seen = kiln_source::fx::FxHashSet::default();
        uses.retain(|&u| seen.insert(u));
    }
}

impl Substituter<'_, '_, '_> {
    /// Defines member function `f` from its pattern definition `pdef`
    /// with body `body` ([temp.inst]/4-5): the parameters are mapped, a
    /// constructor's ctor-initializer is substituted, then the body.
    pub(crate) fn function_def(&mut self, f: DeclId, pdef: DeclId, body: kiln_ast::StmtId) {
        let sub = self;
        // clang `InstantiateAttrs` from the definition (WP-1744).
        sub.sema.clone_clang_sections(f, pdef);
        let pp: Vec<DeclId> = sub
            .sema
            .ast
            .decls
            .function(pdef)
            .map(|x| sub.sema.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        let fp: Vec<DeclId> = sub
            .sema
            .ast
            .decls
            .function(f)
            .map(|x| sub.sema.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        let lbrace = sub.sema.ast.stmts.get(body).loc();
        let rbrace =
            if sub.sema.ast.stmts.get(body).kind() == kiln_ast::stmt::StmtKind::CompoundStmt {
                sub.sema.ast.stmts.rbrace(body)
            } else {
                lbrace
            };
        sub.map_params(&pp, &fp);
        // An out-of-line definition's own written types.
        sub.redecl_written_types(f, pdef);
        // The member was declared from the in-class declaration, whose
        // parameters may be named differently from the out-of-class
        // definition's: the body sees the definition's names (clang
        // `addInstantiatedParametersToScope`), so a local `__p` beside
        // a definition parameter `__f` is no redefinition of the
        // declaration's `__p` ([basic.scope.block]/2, [temp.inst]/4).
        sub.rename_params_from_pattern(&pp);
        if !sub.sema.ast.types.options().noexcept_in_type
            && pdef != sub.sema.ast.first(pdef)
            && !sub
                .sema
                .ast
                .types
                .is_dependent(sub.sema.ast.types.without_exc_sugar(sub.decl_ty(pdef)))
        {
            sub.retype_params_from_pattern(&pp);
        }
        sub.sema.act_on_start_function_def(f);
        // What the instantiated body of a `constexpr` function reads
        // (spec/ast.md §18.14.11).
        sub.sema.act_on_start_body_extent(f);
        let outer_uses = sub.sema.begin_template_arg_uses(pdef);
        let mut inits_failed = false;
        if sub.sema.kind_of(f) == DeclKind::CXXConstructor {
            // The pattern's ctor-initializer, substituted and checked
            // as the parser's would be (spec/sema-class.md §4.9).
            inits_failed = sub.ctor_initializer(f, pdef);
        }
        let constexpr_body_key_scope = if sub.sema.key_scopes.constexpr_eval_instantiations != 0
            && sub.sema.ast.written_refs.subst_keys_on()
            && sub.sema.inst.stack.frames.last().is_some_and(|fr| {
                fr.key_scope == 0 && fr.entity == f && fr.kind == FrameKind::MemberFunction
            })
            && sub
                .sema
                .ast
                .written_refs
                .has_subst_region_for(pdef, kiln_ast::written_refs::SubstKind::ConstexprBody)
            && sub.sema.body_may_need_dependent_lookup(body)
            && let Some((template, args)) = sub.sema.constexpr_body_key_identity(f)
        {
            sub.sema.key_scope_open_with_region(
                kiln_ast::written_refs::SubstKind::ConstexprBody,
                template,
                pdef,
                args,
                0,
                None,
            )
        } else {
            None
        };
        let b = sub.body(body);
        sub.sema.act_on_finish_body_extent(f);
        if let Some(ks) = constexpr_body_key_scope {
            sub.sema.close_constexpr_body_scope(ks, pdef, body, b);
            sub.sema.key_scope_close_as(
                ks,
                true,
                kiln_ast::written_refs::SubstOutcome::Substituted,
            );
        }
        let discarded = std::mem::take(&mut sub.discarded);
        sub.sema.end_template_arg_uses(outer_uses);
        // After the body: a deduced return type is known
        // ([dcl.contract.res]/2).
        sub.function_contracts(f, pdef);
        if sub.stmt_failed || inits_failed {
            // [temp.inst]: a body or a mem-initializer that failed to
            // instantiate makes the member specialization invalid (clang
            // `setInvalidDecl`, also in `InstantiateMemInitializers`), as
            // for a function template specialization (funcs.rs).
            sub.sema.invalidate(f);
        } else {
            sub.sema.ast.written_refs.note_instantiation_discards(
                pdef,
                &discarded,
                sub.sema.diags.sm(),
            );
        }
        sub.sema.act_on_finish_function_def(f, b, rbrace);
    }

    /// The base-specifiers of pattern definition `def`, substituted
    /// ([temp.inst]/3: the base-clause is instantiated with the class;
    /// [temp.variadic]/5: a pack expansion gives one base per element).
    /// The flag is set when a base failed to substitute (clang
    /// `InstantiateClass`: the specialization is then invalid). With each
    /// specifier, its annotations substituted for `spec`
    /// ([dcl.attr.annotation]/3: new annotations; each element of a pack
    /// expansion gets its own copies).
    #[allow(clippy::type_complexity, clippy::too_many_lines)]
    fn class_bases(
        &mut self,
        spec: DeclId,
        def: DeclId,
    ) -> (Vec<BaseSpecInfo>, Vec<Vec<AnnId>>, Vec<Option<crate::performer::Performer>>, bool) {
        // Base classes ([temp.inst]/3: the base-clause is instantiated
        // with the class).
        let bases: Vec<kiln_ast::decl::BaseSpec> =
            self.sema.ast.decls.bases(def, &self.sema.ast.lists).copied().collect();
        let base_key_scope = if !bases.is_empty()
            && self.sema.ast.written_refs.subst_keys_on()
            && self.sema.inst.stack.frames.last().is_some_and(|f| {
                f.key_scope == 0
                    && f.entity == spec
                    && matches!(f.kind, FrameKind::ClassInstantiation | FrameKind::MemberClass)
            })
            && self
                .sema
                .ast
                .written_refs
                .has_subst_region_for(def, kiln_ast::written_refs::SubstKind::BaseClause)
            && self.sema.def_has_non_pure_dependent_base(def)
            && let Some((template, args)) = self.sema.base_clause_key_identity(spec)
        {
            self.sema.key_scope_open_with_region(
                kiln_ast::written_refs::SubstKind::BaseClause,
                template,
                def,
                args,
                0,
                None,
            )
        } else {
            None
        };
        let mut specs = Vec::with_capacity(bases.len());
        let mut anns: Vec<Vec<AnnId>> = Vec::new();
        let mut base_places: Vec<Option<crate::performer::Performer>> = Vec::new();
        let mut failed = false;
        let pat_bases = self
            .sema
            .ast
            .clause_extents
            .is_on()
            .then(|| self.sema.ast.clause_extents.bases(&self.sema.ast, def).cloned())
            .flatten();
        let mut expanded_bases = Vec::new();
        let mut differs = false;
        let def_first = self.sema.ast.first(def);
        for (bi, b) in bases.into_iter().enumerate() {
            let pat: Vec<AnnId> = {
                let ast = &self.sema.ast;
                ast.lists.iter::<AnnId>(ast.annots.of_base(def_first, bi as u32)).collect()
            };
            let ast = &self.sema.ast;
            // [temp.variadic]/5.4: the pattern of `B...` is the whole
            // base-specifier, so an annotation operand naming the pack is
            // substituted per element (WP-867); the others once, copied.
            let in_pattern = |a: AnnId| {
                let n = ast.annots.get(a);
                n.value.is_none()
                    && ast
                        .exprs
                        .get(n.expr)
                        .deps()
                        .contains(kiln_ast::expr::ExprDeps::UNEXPANDED_PACK)
            };
            let per_elem: Vec<AnnId> = if b.pack_expansion {
                pat.iter().copied().filter(|&a| in_pattern(a)).collect()
            } else {
                Vec::new()
            };
            let once: Vec<AnnId> = if per_elem.is_empty() {
                pat.clone()
            } else {
                pat.iter().copied().filter(|a| !per_elem.contains(a)).collect()
            };
            let mine =
                if once.is_empty() { Vec::new() } else { self.subst_annotations(spec, &once) };
            if b.pack_expansion {
                // [temp.variadic]/5: one base per element.
                let exprs: Vec<kiln_ast::ExprId> =
                    per_elem.iter().map(|&a| self.sema.ast.annots.get(a).expr).collect();
                let mut pats = Vec::with_capacity(1 + exprs.len());
                let scope = written::WrittenScope::expansion(b.loc);
                pats.push(crate::templ::pack_empty::PackPattern::ScopedType(b.ty, b.loc, scope));
                pats.extend(exprs.iter().copied().map(crate::templ::pack_empty::PackPattern::Expr));
                let elems = self.expand_patterns(&pats, None, false, |s| {
                    let ty = s.with_written_scope(scope, |s| s.element_ty(b.ty, b.loc))?;
                    let es = exprs.iter().map(|&e| s.expr(e)).collect::<SubstResult<Vec<_>>>()?;
                    Ok((ty, es))
                });
                // Its packs belong to a level not substituted yet (a
                // local class of a generic lambda, `struct L :
                // decltype(xs)... {}`): the class keeps one dependent
                // pack-expansion base, expanded when that level is.
                let (elems, kept) = match elems {
                    Ok(crate::templ::pack::Expansion::Elements(v)) => (v, false),
                    Ok(crate::templ::pack::Expansion::Unexpanded(x)) => (vec![x], true),
                    Err(_) => {
                        failed = true;
                        differs = true;
                        continue;
                    }
                };
                if elems.len() != 1 {
                    differs = true;
                }
                for (k, (ty, es)) in elems.into_iter().enumerate() {
                    let bplace = self.sema.base_performer(def, b.loc);
                    if let Some(pat) = &pat_bases
                        && let Some(&item) = pat.items.get(bi)
                    {
                        expanded_bases.push(item);
                    }
                    specs.push(BaseSpecInfo {
                        ty,
                        loc: b.loc,
                        is_virtual: b.is_virtual,
                        access: b.access,
                        pack_expansion: kept,
                        attrs: Vec::new(),
                        type_head: None,
                    });
                    base_places.push(bplace);
                    let copies = if k == 0 { mine.clone() } else { self.sema.copy_annots(&mine) };
                    if es.is_empty() {
                        anns.push(copies);
                        continue;
                    }
                    // Source order: the pattern's list, each operand
                    // naming the pack taken from this element.
                    let (mut copies, mut es) = (copies.into_iter(), es.into_iter());
                    let mut list = Vec::with_capacity(pat.len());
                    for &a in &pat {
                        if per_elem.contains(&a) {
                            let loc = self.sema.ast.annots.get(a).loc;
                            if let Some(e) = es.next()
                                && let Some(id) = self.sema.annotate(spec, e, loc)
                            {
                                list.push(id);
                            }
                        } else if let Some(id) = copies.next() {
                            list.push(id);
                        }
                    }
                    anns.push(list);
                }
                continue;
            }
            // The base's type is written after its start (§5.8).
            let scope = written::WrittenScope::expansion(b.loc);
            let cwg1558 = self.sema.is_instantiation_dependent_type(b.ty)
                && !self.sema.ast.types.is_dependent(b.ty);
            let base_res = self.with_cwg1558_clang_note("base-specifier", b.loc, cwg1558, |s| {
                s.with_written_scope(scope, |s| s.ty(b.ty, b.loc))
            });
            if let Ok(ty) = base_res {
                let bplace = self.sema.base_performer(def, b.loc);
                if let Some(pat) = &pat_bases
                    && let Some(&item) = pat.items.get(bi)
                {
                    expanded_bases.push(item);
                }
                specs.push(BaseSpecInfo {
                    ty,
                    loc: b.loc,
                    is_virtual: b.is_virtual,
                    access: b.access,
                    pack_expansion: false,
                    attrs: Vec::new(),
                    type_head: None,
                });
                base_places.push(bplace);
                anns.push(mine);
            } else {
                failed = true;
                differs = true;
            }
        }
        if differs && let Some(pat) = pat_bases {
            self.sema.ast.clause_extents.record_bases(spec, pat.colon, expanded_bases);
        }
        if let Some(ks) = base_key_scope {
            let ok = !failed && !specs.iter().any(|b| self.sema.is_error_type(b.ty));
            if ok && self.sema.key_scope_records(ks) {
                let root: Vec<kiln_ast::written_refs::RootSlot> =
                    specs.iter().map(|b| kiln_ast::written_refs::RootSlot::ty(b.ty)).collect();
                self.sema.key_scope_set_root(ks, &root);
            }
            self.sema.key_scope_close_as(ks, ok, kiln_ast::written_refs::SubstOutcome::Substituted);
        }
        (specs, anns, base_places, failed)
    }

    /// Defines `spec` from pattern definition `def` (bases, members,
    /// default member initializers). `local` is set for a local class
    /// ([class.local], [temp.inst]/3: instantiated with its enclosing
    /// function): its member classes are defined with it, and the member
    /// functions it defines are collected there, to be defined after the
    /// outermost local class is complete (as the parser replays them);
    /// otherwise the class contexts are finished here.
    pub(crate) fn class_body(
        &mut self,
        spec: DeclId,
        def: DeclId,
        local: Option<&mut Vec<LocalMethod>>,
    ) {
        self.class_body_with(spec, def, local, false);
    }

    /// The pattern's class-virt-specifier `final` ([class.pre]/1:
    /// `__is_final` of a specialization of a `final` class template is
    /// true; libc++'s compressed-pair padding of a final allocator), then
    /// its attributes ([`Substituter::class_attrs`]).
    fn class_final_and_attrs(&mut self, spec: DeclId, def: DeclId) {
        if self.sema.ast.decls.record(def).is_some_and(|r| r.defn.contains(DefinitionBits::FINAL)) {
            let loc = self.sema.ast.decls.get(def).loc();
            self.sema.act_on_class_final(spec, loc);
        }
        self.class_body_attrs(spec, def);
    }

    /// Instantiates member `m` of a class template (`templ`; not a local
    /// class) if it is a `static_assert` or a consteval block (`kind`):
    /// whether it failed; `None` for any other member.
    fn assert_like_failed(&mut self, m: DeclId, kind: DeclKind, templ: bool) -> Option<bool> {
        let r = match kind {
            DeclKind::StaticAssert if templ => self.static_assert_decl(m),
            DeclKind::ConstevalBlock if templ => self.consteval_block_decl(m),
            _ => return None,
        };
        Some(matches!(r, Ok((_, true))))
    }

    /// Starts `spec`'s definition with the class-key of the definition
    /// instantiated, not of the declaration the specialization was named
    /// through: it sets the default member and base access
    /// ([class.access]/2).
    fn start_instantiated_definition(&mut self, spec: DeclId, def: DeclId) {
        if let (Some(t), Some(s)) =
            (self.sema.ast.decls.record(def).map(|r| r.tag), self.sema.ast.decls.record(spec))
            && s.tag != t
            && (s.tag == TagKind::Union) == (t == TagKind::Union)
        {
            self.sema.ast.decls.set_definition_tag(spec, t);
        }
        // clang's `InstantiateClass` copies the pattern's
        // `MaxFieldAlignmentAttr`: the `#pragma pack` in effect where the
        // pattern was defined applies, not the one where it is
        // instantiated (WP-782).
        let pat = self.sema.ast.decls.cold.record_pack.get(def).copied().unwrap_or(0);
        let saved = std::mem::replace(
            &mut self.sema.ambient_mut().pack.current,
            crate::pragma_pack::PackValue::with_max_field_align(pat),
        );
        // Nor does `#pragma ms_struct` (the pattern's `ms_struct`, implied
        // or written, is copied with its attributes).
        let saved_ms = std::mem::replace(&mut self.sema.ambient_mut().ms_struct_pragma, false);
        self.sema.act_on_start_record_definition(spec);
        self.sema.ambient_mut().pack.current = saved;
        self.sema.ambient_mut().ms_struct_pragma = saved_ms;
    }

    /// [`Substituter::class_body`]; `anonymous` for an anonymous struct
    /// or union (its `}` is followed by `;`).
    pub(crate) fn class_body_with(
        &mut self,
        spec: DeclId,
        def: DeclId,
        mut local: Option<&mut Vec<LocalMethod>>,
        anonymous: bool,
    ) {
        let saved_entity = self.entity.replace(spec);
        self.start_instantiated_definition(spec, def);
        self.class_final_and_attrs(spec, def);
        self.map_contexts(&[(def, spec)]);
        let sub = self;
        let (specs, anns, base_places, mut invalid) = sub.class_bases(spec, def);
        invalid |= !sub.sema.attach_bases_annotated(spec, &specs, &anns, &base_places);
        // clang `CheckBaseSpecifier`: "if the base class is invalid the
        // derived class is as well" (`underlying_type<E>` deriving from an
        // `__underlying_type_impl<E>` whose `type` failed: a later
        // `underlying_type<E>::type` is quiet).
        invalid |= specs.iter().any(|b| {
            sub.sema.ast.types.as_record(b.ty).is_some_and(|r| {
                let d = sub.sema.ast.definition(r).unwrap_or(r);
                sub.sema.ast.decls.get(d).has(DeclFlags::INVALID)
            })
        });
        let members: Vec<DeclId> = sub.sema.ast.decls.members(def).collect();
        let mut nsdmis = Vec::new();
        // clang `InstantiateClass`: a base that fails to substitute, an
        // invalid member of the pattern (not instantiated; a member
        // function with a parameter naming no type too, WP-318), or one
        // that instantiates invalid makes the specialization invalid (its
        // default member initializers are not instantiated).
        for m in members {
            let n = *sub.sema.ast.decls.get(m);
            if n.flags().contains(DeclFlags::IMPLICIT) || sub.sema.is_implicit_friend(m) {
                continue;
            }
            // An unnamed class template (`template<class U> struct { };`,
            // diagnosed by `act_on_tag`, [temp.pre]/5) is no member at
            // all: clang's `CheckClassTemplate` declares nothing, so the
            // specialization stays valid.
            if n.kind() == DeclKind::ClassTemplate && n.name().is_empty() {
                continue;
            }
            if n.has(DeclFlags::INVALID)
                || n.kind() == DeclKind::FunctionTemplate
                    && sub.sema.pattern_of(m).is_some_and(|p| sub.sema.is_invalid_decl(p))
            {
                invalid = true;
                continue;
            }
            // A friend function defined in the class is a member of the
            // list as well as its `FriendDecl`'s target; the
            // `FriendDecl` redeclares it. So is a local class's friend
            // redeclaring a member of an enclosing local class
            // ([class.friend]/11).
            if matches!(n.kind(), DeclKind::Function | DeclKind::CXXMethod)
                && n.misc().friend() != kiln_ast::decl::FriendKind::None
            {
                continue;
            }
            if n.kind() == DeclKind::IndirectField {
                // Injected by its anonymous struct or union.
                continue;
            }
            // clang `InstantiateClass`: a failed static_assert (or consteval
            // block) makes the specialization invalid and stops its
            // instantiation (the later members are not declared).
            if let Some(failed) = sub.assert_like_failed(m, n.kind(), local.is_none()) {
                if failed {
                    invalid = true;
                    break;
                }
                continue;
            }
            // An anonymous struct or union of a local class has no
            // member functions of its own: it is instantiated as in a
            // class template, declaring its member object.
            if sub.is_unnamed_member_class(m) && (local.is_none() || sub.is_anonymous_record(m)) {
                let _ = sub.guarded_member(m, spec, |s| s.unnamed_member_class(m));
                continue;
            }
            let r = if local.is_some()
                && n.kind() == DeclKind::CXXRecord
                && n.misc().friend() == kiln_ast::decl::FriendKind::None
            {
                Ok(Some(sub.local_class(m, local.as_deref_mut())))
            } else {
                let salt = std::mem::replace(&mut sub.sema.inst.stack.member_salt, m.index());
                let after = sub.sema.decl_count();
                // Each member's declaration is an extent of its own inside
                // the class's (spec/ast.md §18.14.11): a member alias
                // template's keys read its bit, not the class's.
                let me = sub.sema.begin_inst_member_extent(m, spec);
                let r = sub.guarded_member(m, spec, |s| s.member(m));
                sub.sema.end_inst_member_extent(me, r.as_ref().ok().copied().flatten());
                sub.sema.inst.stack.member_salt = salt;
                // The member claims the closures of its substituted
                // declaration (spec/sema-lambda.md §3.6).
                if let Ok(Some(x)) = r {
                    sub.sema.claim_substituted_closures(after, x, m);
                }
                r
            };
            let data = matches!(n.kind(), DeclKind::Field | DeclKind::Var);
            invalid |= data && r.is_err();
            if let Ok(Some(x)) = r {
                // clang `InstantiateClass`: any member instantiated
                // invalid (a field, typedef or enumeration whose type
                // fails) makes the specialization invalid.
                invalid |= sub.sema.ast.decls.get(x).has(DeclFlags::INVALID);
                // `enum_decl` recorded an enumeration, ahead of its enumerators.
                if n.kind() != DeclKind::Enum {
                    sub.member_link(x, m);
                }
                if let Some(l) = local.as_deref_mut() {
                    sub.collect_local_method(spec, x, m, l);
                }
                // A nested class template specialized while its outermost
                // enclosing class is incomplete has no pattern
                // initializer yet ([class.mem.general]/8).
                if n.kind() == DeclKind::Field && sub.sema.field_has_nsdmi(m) {
                    nsdmis.push((x, sub.sema.ast.decls.field(m).and_then(|f| f.init)));
                }
            }
        }
        sub.sema.act_on_finish_record_definition(spec, anonymous);
        if invalid {
            sub.sema.invalidate(spec);
        }
        if !nsdmis.is_empty() && !invalid {
            sub.class_nsdmis(spec, local.is_some(), nsdmis);
        }
        if local.is_none() {
            sub.sema.act_on_finish_class_contexts(spec);
            if !invalid {
                sub.sema.reference_used_members(spec);
            }
        }
        sub.entity = saved_entity;
    }

    /// The default member initializers `nsdmis` (instantiated field,
    /// pattern initializer) of class `spec` ([temp.inst]/3): instantiated
    /// when a constructor or an aggregate initialization uses one
    /// ([`Sema::instantiate_nsdmi`], clang `InstantiateInClassInitializer`),
    /// an anonymous member's included. Those of a local class (`local`,
    /// and of its anonymous members) are instantiated with the outermost
    /// local class's complete-class contexts, after the declaration parts
    /// (the parser replays them so; `LocalLate::Nsdmi`, WP-905).
    fn class_nsdmis(
        &mut self,
        spec: DeclId,
        local: bool,
        nsdmis: Vec<(DeclId, Option<kiln_ast::ExprId>)>,
    ) {
        let fields: Vec<_> =
            nsdmis.into_iter().filter(|&(f, _)| self.sema.kind_of(f) == DeclKind::Field).collect();
        if self.local_late.is_some() && (local || self.sema.decl_in_local_scope(spec)) {
            for (field, init) in fields {
                if let Some(init) = init {
                    self.push_local_late(LocalLate::Nsdmi { field, init });
                }
            }
        } else if !local {
            let ctx = (self.args.clone(), self.pairs.clone());
            let _ = self.sema.inst.nsdmi_ctx.insert(spec, ctx);
            for (field, init) in fields {
                self.sema.special.nsdmi.insert(field);
                let _ = self.sema.inst.deferred_nsdmis.insert(field, (spec, init));
            }
        } else {
            let prev = self.sema.act_on_start_delayed_class(spec);
            for (field, init) in fields {
                if let Some(init) = init {
                    self.nsdmi(field, init);
                }
            }
            self.sema.act_on_finish_delayed_class(spec, prev);
        }
    }

    /// Instantiates pattern initializer `init` as `field`'s default
    /// member initializer, in the class scope. On failure the field is
    /// invalid, so a constructor using it is quiet ([class.base.init]/9.1,
    /// clang `InstantiateInClassInitializer`).
    pub(crate) fn nsdmi(&mut self, field: DeclId, init: kiln_ast::ExprId) {
        // The pattern's full-expression is rebuilt without its
        // `ExprWithCleanups` (clang `TransformInitializer`), so the
        // initializer's conversion to the field's type is inside the
        // instantiated one, as for a non-template class: a non-dependent
        // operand reused whole kept its own, inside the conversion, and a
        // use in a lifetime-extending context could not rebuild its
        // temporaries (spec/sema.md §7.6a, WP-1177).
        let ex = &self.sema.ast.exprs;
        let init =
            if ex.get(init).kind() == ExprKind::ExprWithCleanups { ex.operand(init) } else { init };
        self.sema.act_on_start_field_init(field);
        // That of a local class is instantiated with the class, wherever the
        // class is, and evaluated there (clang
        // `InstantiateInClassInitializer`).
        let eval = self.sema.enter_declaration_initializer();
        let style = self
            .sema
            .ast
            .decls
            .field(field)
            .map_or(kiln_ast::decl::InitStyle::C, kiln_ast::decl::FieldData::init_style);
        let i = if self.sema.ast.exprs.get(init).kind() == ExprKind::InitListExpr {
            self.init_list(init).map(Initializer::List)
        } else if style == kiln_ast::decl::InitStyle::List {
            // `T m{x}` built in the pattern (a construction, `x` only
            // value-dependent) goes back to its braced list and stays
            // direct-list-initialization ([dcl.init.general]/15), as for
            // a variable (clang `TransformInitializer`).
            match self.initializer(init, style) {
                Ok(Some(i)) => Ok(i),
                Ok(None) => self.expr(init).map(Initializer::Expr),
                Err(e) => Err(e),
            }
        } else {
            self.expr(init).map(Initializer::Expr)
        };
        if let Ok(i) = i {
            self.sema.act_on_field_init(field, i);
        } else {
            self.sema.act_on_failed_field_init(field);
        }
        self.sema.exit_declaration_initializer(eval);
    }

    /// A member class is declared with its class; its definition is
    /// instantiated when it is required to be complete ([temp.inst]/3).
    pub(crate) fn member_class_decl(&mut self, m: DeclId) -> Result<DeclId, SubstFail> {
        let n = *self.sema.ast.decls.get(m);
        let loc = n.loc();
        let Some(name) = n.name().as_ident().filter(|_| !n.name().is_empty()) else {
            // An unnamed member class is instantiated with its object
            // (`unnamed_member_class`, [class.union.anon], [class.pre]/1),
            // and an unnamed member class template is ill-formed
            // ([temp.pre]/5: `act_on_tag` diagnoses it and the class body
            // skips it), so neither reaches here; a stray one is reported
            // by `guarded_member` rather than dropped.
            return Err(SubstFail);
        };
        let kw = match self.sema.ast.decls.record(m).map(|r| r.tag) {
            Some(TagKind::Class) => TagKeyword::Class,
            Some(TagKind::Union) => TagKeyword::Union,
            _ => TagKeyword::Struct,
        };
        let r =
            self.sema.act_on_tag(kw, Some((name, loc)), None, TagUse::Declaration, 0, None, loc);
        self.member_class_decl_attrs(r, m);
        Ok(r)
    }

    /// A class-scope using-declaration of the pattern (`using B<T>::f;`,
    /// `using __base::__base;`), redone in the instantiation with its
    /// qualifier substituted (WP-114).
    #[allow(
        clippy::too_many_lines,
        reason = "substitutes class-member using-declarations with written-ref replay"
    )]
    fn member_using(&mut self, m: DeclId, loc: Loc) -> Result<Option<DeclId>, SubstFail> {
        let pnns = self.sema.ast.using_qualifier(m).ok_or(SubstFail)?;
        let dn = self.sema.ast.decls.get(m).name();
        // A constructor name (or the base's own name) inherits
        // constructors; it is named by the qualifier's last component.
        let (inheriting, ctor_name) = match self.sema.ast.names.view(dn) {
            DeclNameView::Identifier(n) => (self.sema.nns_last_name(pnns) == Some(n), false),
            DeclNameView::Operator(_)
            | DeclNameView::LiteralOperator(_)
            | DeclNameView::Conversion(_) => (false, false),
            _ => (true, true),
        };
        // Qualifier errors and the qualifier's notes are located where
        // the nested-name-specifier begins, not at the name.
        let decl_begin = self.sema.ast.decls.cold.begin_loc.get(m).copied();
        let qloc = self.qualifier_begin_from(pnns, decl_begin, loc);
        let nns_scope = self.qualifier_written_scope(decl_begin, qloc, loc);
        let conv = match self.sema.ast.names.view(dn) {
            DeclNameView::Conversion(t) => Some(t),
            _ => None,
        };
        let conv_scope = written::WrittenScope::after(loc);
        let packed = self.sema.ast.types.nns_flags(pnns).contains(TypeFlags::UNEXPANDED_PACK)
            || conv.is_some_and(|t| self.sema.has_unexpanded_pack(t));
        // One using-declarator: the qualifier substituted, and an
        // operator- or conversion-function-id (`using B<T>::operator=;`)
        // kept, a conversion's target type substituted; a constructor
        // name (or the base's own name) inherits constructors.
        let one = |s: &mut Self| -> Result<(NnsId, DeclName), SubstFail> {
            let nns = s.with_nns_entry(kiln_ast::written_refs::PatternNode::Decl(m), |s| {
                s.with_opt_written_scope(nns_scope, |s| s.nns(pnns, qloc))
            })?;
            let name = match conv {
                Some(t) => {
                    let t = s.with_written_scope(conv_scope, |s| s.ty(t, loc))?;
                    let t = s.sema.ast.types.canonical(t);
                    s.sema.ast.names.conversion(t)
                }
                None if ctor_name => DeclName::ident(s.sema.nns_last_name(pnns).ok_or(SubstFail)?),
                None => dn,
            };
            Ok((nns, name))
        };
        let declarators = if packed {
            // `using Bases::operator()...;`, `using As<T>::operator T...;`
            // ([temp.variadic]/5, [namespace.udecl]/1): one
            // using-declarator per element; the qualifier and the name
            // are substituted together, so a pack named only by the
            // conversion's type, or by both under different names, is
            // expanded once.
            let mut pats = vec![
                nns_scope.map_or(crate::templ::pack_empty::PackPattern::Nns(pnns, qloc), |scope| {
                    crate::templ::pack_empty::PackPattern::ScopedNns(pnns, qloc, scope)
                }),
                crate::templ::pack_empty::PackPattern::Decl(m),
            ];
            if let Some(t) = conv {
                pats.push(crate::templ::pack_empty::PackPattern::ScopedType(t, loc, conv_scope));
            }
            match self.expand_patterns(&pats, None, false, one)? {
                crate::templ::pack::Expansion::Elements(v) => v,
                // Its packs belong to a level not substituted yet: the
                // declarator stays dependent, its qualifier or name still
                // naming them, and is expanded when they are.
                crate::templ::pack::Expansion::Unexpanded(x) => vec![x],
            }
        } else {
            vec![one(self)?]
        };
        let multi = declarators.len() > 1;
        let mut last = None;
        for (nns, name) in declarators {
            // What the declarator names in this specialization (stage 4,
            // spec/ast.md §18.9.4; one branch while nothing is recorded).
            let errors = self
                .sema
                .ast
                .written_refs
                .has_pattern_nodes()
                .then(|| self.sema.diags.error_count());
            if self.nns_still_dependent(nns) {
                let r = self.sema.still_dependent_class_using(
                    nns,
                    name,
                    loc,
                    decl_begin.unwrap_or(qloc),
                    inheriting,
                );
                if multi && let Some(u) = r {
                    self.sema.ast.templates.set_instantiated_from(u, m);
                }
                if let Some(e) = errors {
                    self.sema.note_written_spec_using(m, r, None, e);
                }
                last = r.or(last);
                continue;
            }
            let nns_loc = self.written(written::WrittenKey::Nns(pnns), qloc);
            let nns_head = self.nns_component_head(pnns, nns_loc);
            let nns_place = self.sema.pattern_qualifier_performer(
                kiln_ast::written_refs::PatternNode::Decl(m),
                nns_head,
                loc,
            );
            let ctx = self.nns_context_with_place(nns, qloc, nns_place)?;
            let q = crate::using::Qualifier { ctx, nns, loc: qloc };
            let resolved = self.sema.kind_of(m) == DeclKind::Using;
            // [namespace.udecl]/19: a dependent qualifier's members are
            // access-checked once it is known (a resolved pattern was
            // checked when it was parsed).
            if !resolved && !inheriting {
                self.sema.check_using_declarator_access(Some(q), name, loc);
            }
            let reverse = std::mem::replace(&mut self.sema.reverse_using_shadows, resolved);
            let r = self.sema.instantiate_class_using(q, name, loc, inheriting, !resolved);
            self.sema.reverse_using_shadows = reverse;
            if multi && let Some(u) = r {
                self.sema.ast.templates.set_instantiated_from(u, m);
            }
            if let Some(e) = errors {
                self.sema.note_written_spec_using(m, r, Some((nns, ctx, name)), e);
            }
            last = r.or(last);
        }
        Ok(last)
    }

    /// Redoes the dependent `using typename B<T>::name;` (or pack expansion
    /// `using typename Ts::name...;`, `[namespace.udecl]/1`, `[temp.variadic]/5`)
    /// that pattern alias `m` stands for, with its substituted qualifier
    /// (clang's `UnresolvedUsingTypenameDecl` instantiation): a
    /// using-declaration and its shadows per element, or "'typename' keyword
    /// used on a non-type".
    fn member_using_typename(&mut self, m: DeclId, loc: Loc) -> Result<Option<DeclId>, SubstFail> {
        let Some(pnns) = self.sema.ast.using_qualifier(m) else { return Ok(None) };
        let Some(name) = self.sema.ast.decls.get(m).name().as_ident() else { return Ok(None) };
        let decl_begin = self.sema.ast.decls.cold.begin_loc.get(m).copied();
        let qloc = self.qualifier_begin_from(pnns, decl_begin, loc);
        let nns_scope = self.qualifier_written_scope(decl_begin, qloc, loc);
        let packed = self.sema.ast.types.nns_flags(pnns).contains(TypeFlags::UNEXPANDED_PACK);
        let one = |s: &mut Self| -> Result<NnsId, SubstFail> {
            s.with_nns_entry(kiln_ast::written_refs::PatternNode::Decl(m), |s| {
                s.with_opt_written_scope(nns_scope, |s| s.nns(pnns, qloc))
            })
        };
        let qualifiers = if packed {
            let pats = [
                nns_scope.map_or(crate::templ::pack_empty::PackPattern::Nns(pnns, qloc), |scope| {
                    crate::templ::pack_empty::PackPattern::ScopedNns(pnns, qloc, scope)
                }),
                crate::templ::pack_empty::PackPattern::Decl(m),
            ];
            match self.expand_patterns(&pats, None, false, one)? {
                crate::templ::pack::Expansion::Elements(v) => v,
                crate::templ::pack::Expansion::Unexpanded(x) => vec![x],
            }
        } else {
            vec![one(self)?]
        };
        let multi = qualifiers.len() > 1;
        let mut last = None;
        for nns in qualifiers {
            // What the declarator names in this specialization (stage 4,
            // spec/ast.md §18.9.4; one branch while nothing is recorded).
            let errors = self
                .sema
                .ast
                .written_refs
                .has_pattern_nodes()
                .then(|| self.sema.diags.error_count());
            if self.nns_still_dependent(nns) {
                let r = self.sema.still_dependent_using_typename(
                    nns,
                    DeclName::ident(name),
                    loc,
                    decl_begin.unwrap_or(qloc),
                );
                if multi {
                    self.sema.ast.templates.set_instantiated_from(r, m);
                }
                if let Some(e) = errors {
                    self.sema.note_written_spec_using(m, Some(r), None, e);
                }
                last = Some(r);
                continue;
            }
            let nns_loc = self.written(written::WrittenKey::Nns(pnns), qloc);
            let nns_head = self.nns_component_head(pnns, nns_loc);
            let nns_place = self.sema.pattern_qualifier_performer(
                kiln_ast::written_refs::PatternNode::Decl(m),
                nns_head,
                loc,
            );
            let ctx = self.nns_context_with_place(nns, qloc, nns_place)?;
            let q = crate::using::Qualifier { ctx, nns, loc: qloc };
            self.sema.check_using_declarator_access(Some(q), DeclName::ident(name), loc);
            let r = self.sema.act_on_using_typename_declarator(
                loc,
                Some(q),
                DeclName::ident(name),
                loc,
                false,
                None,
            );
            if multi && let Some(u) = r {
                self.sema.ast.templates.set_instantiated_from(u, m);
            }
            if let Some(e) = errors {
                self.sema.note_written_spec_using(m, r, Some((nns, ctx, DeclName::ident(name))), e);
            }
            last = r.or(last);
        }
        Ok(last)
    }

    /// Instantiates pattern member `m` of `spec` with `f`. A member whose
    /// declaration fails is diagnosed where it fails; one dropped with no
    /// error is a kiln bug, made an error here rather than a class
    /// silently missing a member (§4.6 "No silent drop", WP-1054).
    fn guarded_member<R>(
        &mut self,
        m: DeclId,
        spec: DeclId,
        f: impl FnOnce(&mut Self) -> Result<R, SubstFail>,
    ) -> Result<R, SubstFail> {
        let mark = self.sema.failure_mark();
        let r = f(self);
        if r.is_err() && self.sema.failed_silently_since(mark) {
            self.member_dropped(m, spec);
        }
        r
    }

    /// The internal error for pattern member `m` of `spec` that failed to
    /// instantiate with nothing diagnosed (§4.6).
    fn member_dropped(&mut self, m: DeclId, spec: DeclId) {
        let n = *self.sema.ast.decls.get(m);
        let name = self.sema.decl_name_str(n.name());
        let d = self
            .sema
            .diag(DiagId::sema_inst_member_dropped, n.loc())
            .arg(name)
            .arg(self.ctx_arg(spec));
        self.sema.emit(d);
    }

    /// Replays member `m` of the pattern class (§4.6).
    #[allow(clippy::too_many_lines, reason = "one arm per member kind, listed exhaustively")]
    fn member(&mut self, m: DeclId) -> Result<Option<DeclId>, SubstFail> {
        let n = *self.sema.ast.decls.get(m);
        let loc = n.loc();
        // A typedef member diagnosed as a redefinition in the pattern is
        // not instantiated (clang skips invalid members), so it is not
        // diagnosed again.
        if matches!(n.kind(), DeclKind::Typedef | DeclKind::TypeAlias) && n.has(DeclFlags::INVALID)
        {
            return Ok(None);
        }
        Ok(Some(match n.kind() {
            DeclKind::Field => self.field_decl(m)?,
            // An in-class partial specialization of a member variable
            // template, redeclared for the member template's
            // redeclaration ([temp.spec.partial.member]).
            DeclKind::Var if self.sema.ast.partial_spec_info(m).is_some() => {
                self.member_partial_spec(m)?;
                return Ok(None);
            }
            DeclKind::Var
                if self
                    .sema
                    .ast
                    .spec_info(m)
                    .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization) =>
            {
                self.member_explicit_var_spec(m)?
            }
            DeclKind::Var if self.sema.is_var_spec(m) => return Ok(None),
            DeclKind::Var if self.defers_init(m) => self.deferred_static_member(m)?,
            DeclKind::Var => {
                let v = self.var_decl(m, DeclaratorContext::Member)?;
                let spec = self.sema.ast.decls.var(v).map(|x| x.spec);
                if self.sema.kind_of(v) == DeclKind::Var
                    && spec.is_some_and(|x| {
                        x.storage() == kiln_ast::decl::VarStorage::Static && !x.is_inline()
                    })
                {
                    self.sema.inst.member_defs.insert(v);
                }
                v
            }
            // A deduction guide of a member class template
            // ([temp.deduct.guide]/3: declared in the scope of its
            // template) is redeclared with its types substituted (clang
            // `VisitCXXDeductionGuideDecl`).
            DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
            | DeclKind::CXXDeductionGuide => {
                // An out-of-line redeclaration is not a member of the
                // class's member list; only the first declaration is.
                self.function_decl(m, DeclaratorContext::Member, None)?
            }
            DeclKind::UnresolvedUsingTypename => return self.member_using_typename(m, loc),
            DeclKind::Typedef | DeclKind::TypeAlias => {
                let mark = self.sema.begin_member_alias();
                let alias = self.typedef_decl(m);
                self.sema.end_member_alias(mark);
                alias?
            }
            DeclKind::StaticAssert => {
                self.static_assert_decl(m)?;
                return Ok(None);
            }
            DeclKind::ConstevalBlock => {
                self.consteval_block_decl(m)?;
                return Ok(None);
            }
            DeclKind::Enum => self.enum_decl(m)?,
            // A member using-enum-declaration ([enum.udecl]/1, clang
            // `VisitUsingEnumDecl`): the enumeration it names is not
            // dependent, but may be a member of the pattern (instantiated
            // with the class); its enumerators are redeclared in the
            // specialization ([enum.udecl]/3).
            DeclKind::UsingEnum => {
                let e = self.sema.ast.using_target(m).ok_or(SubstFail)?;
                let e = self.find_instantiated_decl(e, loc)?;
                let written = self.sema.decl_name(e);
                let ud = self.sema.using_enum_of(e, &written, loc);
                if let Some(pnns) = self.sema.ast.decls.decl_qualifier(m) {
                    let decl_begin = self.sema.ast.decls.cold.begin_loc.get(m).copied();
                    let qloc = self.qualifier_begin_from(pnns, decl_begin, loc);
                    let nns_scope = self.qualifier_written_scope(decl_begin, qloc, loc);
                    if let Ok(nns) = self.with_opt_written_scope(nns_scope, |s| s.nns(pnns, qloc)) {
                        self.sema.builder().set_decl_qualifier(ud, nns);
                    }
                }
                ud
            }
            DeclKind::AccessSpec => {
                let a = n.misc().access();
                let _ = self.sema.act_on_access_spec(a, loc);
                return Ok(None);
            }
            DeclKind::Friend => {
                let r = self.friend_decl(m)?;
                return Ok(r.filter(|&x| self.sema.kind_of(x) != DeclKind::Friend));
            }
            // A class-scope using-declaration is redone with its
            // substituted qualifier; its shadows come with it.
            DeclKind::Using | DeclKind::UnresolvedUsingValue => return self.member_using(m, loc),
            DeclKind::Empty | DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow => {
                return Ok(None);
            }
            // A friend function is in its class's member list as well as
            // in its FriendDecl, which instantiates it.
            // So is a friend template ([temp.friend]/1) or a class a
            // friend declaration introduced (`template<class> friend
            // class X;`).
            DeclKind::Function
            | DeclKind::FunctionTemplate
            | DeclKind::ClassTemplate
            | DeclKind::CXXRecord
                if n.misc().friend() != kiln_ast::decl::FriendKind::None =>
            {
                return Ok(None);
            }
            DeclKind::CXXRecord if self.sema.ast.partial_spec_info(m).is_some() => {
                self.member_partial_spec(m)?;
                return Ok(None);
            }
            DeclKind::CXXRecord
                if self
                    .sema
                    .ast
                    .spec_info(m)
                    .is_some_and(|(_, s)| s.kind == SpecKind::ExplicitSpecialization) =>
            {
                self.member_explicit_class_spec(m)?
            }
            DeclKind::CXXRecord => self.member_class_decl(m)?,
            DeclKind::ClassTemplate | DeclKind::FunctionTemplate | DeclKind::VarTemplate => {
                self.member_template(m)?
            }
            DeclKind::TypeAliasTemplate => {
                let mark = self.sema.begin_member_alias();
                let alias = self.member_template(m);
                self.sema.end_member_alias(mark);
                alias?
            }
            // No other kind is in a class's member list
            // ([class.mem.general]/1): namespace-scope declarations
            // (`TranslationUnit`, `Namespace`, `NamespaceAlias`,
            // `LinkageSpec`, `Export`, `FileScopeAsm`, `UsingDirective`,
            // `Concept`) are not member-declarations; a `UsingPack` or an
            // `UnresolvedUsingIfExists` exists only in an instantiation (the
            // pattern has the dependent using-declaration), an
            // `EnumConstant` is a member of its enumeration, an
            // `IndirectField` is injected by its anonymous member (skipped
            // by the caller), a non-member `Function` here is a friend
            // (skipped above), and kiln declares member class and variable
            // template specializations as `CXXRecord` and `Var` (the
            // `*Specialization` kinds and `FriendTemplate` are never
            // built). The rest are parameters, statement-level or
            // expression-level entities. A pattern member of one of these
            // kinds is a kiln bug: the failure is reported as an internal
            // error by `guarded_member` (§4.6 "No silent drop").
            DeclKind::TranslationUnit
            | DeclKind::Namespace
            | DeclKind::NamespaceAlias
            | DeclKind::LinkageSpec
            | DeclKind::Export
            | DeclKind::FileScopeAsm
            | DeclKind::UsingDirective
            | DeclKind::UsingPack
            | DeclKind::UnresolvedUsingIfExists
            | DeclKind::EnumConstant
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::IndirectField
            | DeclKind::FriendTemplate
            | DeclKind::Function
            | DeclKind::ParmVar
            | DeclKind::ImplicitParam
            | DeclKind::Binding
            | DeclKind::VarTemplateSpecialization
            | DeclKind::VarTemplatePartialSpecialization
            | DeclKind::Concept
            | DeclKind::BuiltinTemplate
            | DeclKind::TemplateTypeParm
            | DeclKind::NonTypeTemplateParm
            | DeclKind::TemplateTemplateParm
            | DeclKind::ImplicitConceptSpecialization
            | DeclKind::RequiresExprBody
            | DeclKind::LifetimeExtendedTemporary
            | DeclKind::TemplateParamObject
            | DeclKind::Label
            | DeclKind::ContractResultName => return Err(SubstFail),
        }))
    }
}

/// [`Sema::inst_outer_anchor`]: the [`Sema::parse_anchor`] of the context
/// the outermost [`Sema::in_inst_context`] switched from.
#[derive(Clone, Copy, Debug)]
pub(crate) struct OuterAnchor(pub(crate) Option<(DeclId, bool)>);
