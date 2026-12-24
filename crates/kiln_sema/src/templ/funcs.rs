//! Function template specializations ([temp.fct.spec], [temp.inst]/5;
//! spec/sema-templates.md §6.1 step 4, §6.5): `get_function_spec` forms
//! (and memoizes by canonical arguments) the declaration of `f<args>`
//! with its substituted signature; its body is instantiated when it is
//! odr-used (`note_used_for_instantiation`), immediately for constexpr
//! and deduced-return specializations, else at the end of the
//! translation unit.

use kiln_ast::QualType;
use kiln_ast::decl::{ConstexprKind, DeclFlags, DeclKind, SubstFailedKind};
use kiln_ast::ids::{ArgListId, ListId, RawId};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::{ExcSpec, NoexceptValue, TypeView};
use kiln_ast::{DeclHead, DeclId, ExprId};
use kiln_source::Loc;

use kiln_ast::names::{DeclName, DeclNameKind};
use kiln_diag::DiagId;

use crate::Sema;
use crate::declspec::{DeclSpec, Declarator, DeclaratorContext, DefaultArg};
use crate::templ::args::ConvertedArgs;
use crate::templ::ctad::GuideOrigin;
use crate::templ::subst::Substituter;
use crate::type_diff::DiffArgs as _;

impl Sema<'_, '_> {
    /// The specialization of function template `tmpl` for converted
    /// arguments `args` (§6.1 step 4): found, or created with the
    /// pattern's signature substituted. In a SFINAE context (deduction)
    /// a substitution failure is captured by the caller's frame. `Err`
    /// after a diagnostic (or a captured one); the failed specialization
    /// is memoized as invalid.
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub fn get_function_spec(
        &mut self,
        tmpl: DeclId,
        args: &ConvertedArgs,
        loc: Loc,
    ) -> Result<DeclId, ()> {
        let spec = self.get_function_spec_signature(tmpl, *args, loc)?;
        self.finish_function_spec_explicit(spec)?;
        Ok(spec)
    }

    /// The current declaration generation counter (`DeclArena::decl_gen`;
    /// WP-3697).
    pub(crate) fn decl_gen(&self) -> u64 {
        self.ast.decls.decl_gen()
    }

    /// Whether `tmpl` has a live specialization for `canonical` — valid,
    /// permanently invalid (e.g. invalidated by its body or parameter ABI),
    /// or a signature/explicit-specifier failure recorded at the current
    /// declaration generation (WP-3697).
    pub(crate) fn has_live_function_spec(&self, tmpl: DeclId, canonical: ArgListId) -> bool {
        let tmpl = self.ast.first(tmpl);
        let Some(s) = self.ast.templates.find_spec(tmpl, canonical) else {
            return false;
        };
        if !self.ast.decls.get(s).has(DeclFlags::INVALID) {
            return true;
        }
        self.templ.fn_spec_failed_gen.get(&s).is_none_or(|&g| g == self.decl_gen())
    }

    /// Retires a stale failed function template specialization so a fresh
    /// substitution can run at the current declaration generation (WP-3697).
    fn retire_failed_function_spec(&mut self, tmpl: DeclId, canonical: ArgListId, s: DeclId) {
        self.ast.templates.retire_spec(tmpl, canonical, s);
        let _ = self.templ.fn_spec_failed_gen.remove(&s);
        let _ = self.templ.fn_spec_failures.remove(&s);
        let _ = self.templ.fn_spec_unformed.remove(&s);
        self.remove_extent_miss(self.ast.first(s));
        let _ = self.templ.explicit_pending.remove(&s);
    }

    /// Probes the specialization memo for `(tmpl, canonical)`: returns
    /// `Some(Ok(s))` on a valid hit, `Some(Err(()))` on a live invalid hit
    /// (emitting a trapped silent failure once on a hard use, WP-3283), or
    /// `None` when no live specialization exists (retiring any stale failed
    /// entry whose `decl_gen` is older than the current generation, WP-3697).
    fn probe_function_spec_memo(
        &mut self,
        tmpl: DeclId,
        canonical: ArgListId,
    ) -> Option<Result<DeclId, ()>> {
        let s = self.ast.templates.find_spec(tmpl, canonical)?;
        self.dm_use_fn_spec(s);
        if !self.ast.decls.get(s).has(DeclFlags::INVALID) {
            self.replay_fn_spec_sig_keys(s);
            return Some(Ok(s));
        }
        // During `replay_alias_key_root` (`-fkiln-written-ref-keys`), the
        // canonical-root replay runs immediately after the ordinary sugared
        // substitution with no new declarations parsed, so any `decl_gen`
        // advance came only from specializations formed by that ordinary run.
        // Reuse the failed specialization instead of retiring and duplicating
        // it (spec/sema-templates.md, WP-4663), and keep the replay free of
        // side effects such as re-emitted diagnostics (WP-4698).
        if self.key_scopes.replaying_alias_root.is_some() {
            return Some(Err(()));
        }
        if self.templ.fn_spec_failed_gen.get(&s).is_some_and(|&g| g != self.decl_gen()) {
            self.retire_failed_function_spec(tmpl, canonical, s);
            return None;
        }
        if self.take_silent_failure(
            s,
            &[SubstFailedKind::FunctionSignature, SubstFailedKind::ExplicitSpecifier],
        ) && let Some(d) = self.templ.fn_spec_failures.get(&s).cloned()
        {
            self.emit(d);
        }
        Some(Err(()))
    }

    /// [`Self::get_function_spec`] with the explicit-specifier left
    /// pending: deduction checks the associated constraints first and
    /// substitutes it after ([temp.deduct.general]/5, clang
    /// `instantiateExplicitSpecifierDeferred`), so a constraint that
    /// fails keeps an `explicit(expr)` that would be ill-formed for the
    /// arguments from being substituted (libstdc++ `tuple`'s
    /// `explicit(!__convertible_from_tuple_like<_UTuple>())`; §6.1).
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub(crate) fn get_function_spec_signature(
        &mut self,
        tmpl: DeclId,
        args: ConvertedArgs,
        loc: Loc,
    ) -> Result<DeclId, ()> {
        self.assert_specialization_args(tmpl, args, loc);
        let first = self.ast.first(tmpl);
        let canonical = args.canonical;
        let dm = self.dm_fn_begin();
        let r = self.get_function_spec_signature_inner(tmpl, args, loc);
        self.dm_fn_end(dm, first, canonical);
        r
    }

    #[allow(
        clippy::result_unit_err,
        clippy::too_many_lines,
        reason = "the body, split from its use-graph bracket"
    )]
    fn get_function_spec_signature_inner(
        &mut self,
        tmpl: DeclId,
        args: ConvertedArgs,
        loc: Loc,
    ) -> Result<DeclId, ()> {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("get_function_spec_signature");
        let tmpl = self.ast.first(tmpl);
        let poi = self.templ.deduce_poi.take().unwrap_or(loc);
        if let Some(hit) = self.probe_function_spec_memo(tmpl, args.canonical) {
            return hit;
        }
        let Some(pattern) = self.pattern_of(self.inst_template(tmpl)) else { return Err(()) };
        let kind = self.kind_of(pattern);
        if !kind.is_function() {
            return Err(());
        }
        // The specialization memo will retain this signature. Deduction's
        // surrounding argument frame is temporary (spec/ast.md §18.19).
        self.ast.written_refs.note_instantiation_touch(pattern, tmpl);
        self.note_quiet_specialization(tmpl);
        // A specialization escalates on its own (P2564): clang does not
        // carry an escalated pattern's `immediate` over.
        let fspec = self
            .ast
            .decls
            .function(pattern)
            .map(|x| x.spec.with_escalated(false))
            .unwrap_or_default();
        let sugared = self.settle_inst_sugar(args.sugared);
        let spec = self.builder().function_spec(
            tmpl,
            sugared,
            args.canonical,
            kind,
            QualType::ERROR,
            fspec,
        );
        // Its parameters' attributes (and signature declaration, for pre-C++17
        // redeclarations whose parameter/return exception specifications differ
        // or redeclarations with different alias sugar): the template's latest
        // valid non-friend declaration visible at the point of specialization
        // (spec/sema.md §4.5 "Parameter attributes" rule 5; WP-4238).
        let attrs_from = self.param_attrs_source(tmpl, pattern);
        let sig_from = attrs_from.unwrap_or(pattern);
        if let Some((i, _)) = self.ast.spec_info(spec) {
            self.ast.templates.update_spec(i, |s| {
                s.kind = SpecKind::ImplicitInstantiation;
                s.from = sig_from;
                s.point_of_instantiation = poi;
            });
        }
        let Some((_, margs)) = self.spec_args(spec) else { return Err(()) };
        let ctx = self.ast.decls.get(spec).ctx().unwrap_or(self.ast.tu);
        let pairs = self.inst_context_pairs(self.spec_pairs_ctx(spec, tmpl));
        // An error the enclosing SFINAE frame captures while the signature
        // is substituted (a narrowing check inside a `decltype` return
        // type) fails the specialization even when the substitution itself
        // returns `Ok`: memoize it as invalid, so the next deduction for
        // the same arguments fails too ([temp.deduct.general]/8).
        let trapped = self.sfinae_errors();
        let held = self.sfinae_warnings();
        let access = self.friend_template_access_ctx(spec);
        // An implicit guide's context is the class template's pattern: a
        // check accepted there only because the class may turn out to
        // derive from the naming class is not replayed in the pattern's
        // instantiations (they check the constructor itself).
        let guide = self.ctor_guide_class(spec).is_some();
        // A member template of a class template specialization numbers
        // in its own templated function (`S<int>::f`), not the pattern's.
        let own = self.templated_function(tmpl).unwrap_or(pattern);
        let site = self.begin_signature_mangling(tmpl, own);
        let after = self.decl_count();
        // The names its signature resolves are the specialization's
        // (spec/ast.md §18.9.2), though the frames say the template.
        let sig_key_cap = self.begin_fn_sig_key_capture(spec);
        let depth = self.inst.stack.len() as u32;
        let wkey = self
            .records_written_refs()
            .then(|| self.ast.written_refs.set_spec_key(Some((depth, spec))));
        let sig_eval = self.begin_signature_extent(spec);
        // The template's own declaration reads are the specialization's
        // (spec/ast.md §18.14.11, WP-5062).
        self.link_template_extent(tmpl);
        let r = self.in_inst_context(ctx, |s| {
            s.access_ctx = Some(access);
            let saved = if guide { s.requires_access_replay.replace(false) } else { None };
            let mut sub = Substituter::new(s, &margs);
            sub.entity = Some(spec);
            sub.map_contexts(&pairs);
            sub.param_attrs_from = attrs_from.map(|d| (pattern, d));
            let r = sub.function_spec_signature(pattern, spec);
            if guide {
                s.requires_access_replay = saved;
            }
            r
        });
        self.end_extent(sig_eval, Some(spec));
        if let Some(prev) = wkey {
            self.ast.written_refs.set_spec_key(prev);
        }
        self.end_signature_mangling(site);
        // The specialization owns the closures of its substituted
        // signature (spec/sema-lambda.md §3.6).
        self.claim_substituted_closures(after, spec, pattern);
        let captured = self.sfinae_errors() > trapped;
        let sig_ok = r.is_ok() && !captured;
        self.end_fn_sig_key_capture(sig_key_cap, spec, sig_ok);
        let warnings = self.take_sfinae_warnings(held);
        if !warnings.is_empty() && r.is_ok() && !captured {
            let _ = self.templ.suppressed_diags.insert(spec, warnings);
        }
        if r.is_err() || captured {
            // Not formed (spec/ast.md §4.1): marked when the frame trapped
            // every error. The closures it substituted keep it as their
            // owner, so nothing it created is left without one.
            self.invalidate_as(spec, SubstFailedKind::FunctionSignature);
            self.claim_failed_locals(after as usize);
            self.note_failed_formation(spec, after as usize);
            let _ = self.templ.fn_spec_failed_gen.insert(spec, self.decl_gen());
            return Err(());
        }
        if self.ast.decls.cold.explicit_expr.get(pattern).is_some_and(|&e| self.expr_needs_subst(e))
        {
            let _ = self.templ.explicit_pending.insert(spec);
        }
        self.ast.decls.bump_decl_gen();
        Ok(spec)
    }

    /// The access context the signature of specialization `spec` of a
    /// friend function template is substituted in: the specialization
    /// itself, whose effective context continues into the befriending
    /// class ([class.friend]/7, [temp.deduct.general]/8: `-> decltype(
    /// s.priv_)` of a friend defined in the class may name its private
    /// members). clang substitutes a friend template's declaration with
    /// its lexical context as the owner and the templated declaration as
    /// the current context (`FinishTemplateArgumentDeduction`).
    ///
    /// The implicit deduction guide formed from a constructor (or
    /// constructor template) names what the constructor names, so its
    /// signature is substituted with the class's access, as the
    /// constructor's declaration is ([over.match.class.deduct]/1.1,
    /// [class.access.general]/7: the parameter types of a member
    /// function are in its class's scope; `C(T, typename Base<T>::type)`
    /// with a protected `type` deduces). A user-declared guide keeps its
    /// own scope.
    ///
    /// Any other function template's specialization is its own context
    /// too (clang's `DeduceTemplateArguments` runs deduction and the final
    /// substitution under `ContextRAII(FunctionTemplate->
    /// getTemplatedDecl())`), so a class that befriends the template by a
    /// later redeclaration (`template <class T> friend B<T::I> f();`)
    /// grants its signature access ([temp.friend]/1, WP-1493).
    pub(crate) fn friend_template_access_ctx(&self, spec: DeclId) -> DeclId {
        self.ctor_guide_class(spec).unwrap_or(spec)
    }

    /// For a specialization `spec` of an implicit deduction guide formed
    /// from a constructor or constructor template (directly, or through
    /// an alias template or an inherited constructor), the class
    /// template's pattern the guide returns.
    fn ctor_guide_class(&self, spec: DeclId) -> Option<DeclId> {
        if self.kind_of(spec) != DeclKind::CXXDeductionGuide {
            return None;
        }
        let tmpl = self.ast.spec_info(spec)?.1.template;
        match self.ctad_guide_kind(spec, Some(tmpl))? {
            Some(GuideOrigin::Ctor | GuideOrigin::CtorTemplate) => {}
            _ => return None,
        }
        let pattern = self.pattern_of(tmpl)?;
        let ret = self.ast.types.proto(self.ast.decls.get(pattern).ty()?)?.ret();
        let t = &self.ast.types;
        let mut cur = ret;
        for _ in 0..64 {
            match t.view(cur.ty()) {
                TypeView::InjectedClassName { pattern, .. } => return Some(pattern),
                TypeView::TemplateSpecialization { name, .. } => {
                    let ct = t.template_decl(name)?;
                    return self.pattern_of(ct);
                }
                _ => {}
            }
            let next = t.desugar_once(cur);
            if next == cur {
                return None;
            }
            cur = next;
        }
        None
    }

    /// Substitutes the explicit-specifier [`Self::get_function_spec_signature`]
    /// left pending on function template specialization `spec`
    /// ([temp.deduct.general]/7: a failure is a substitution failure, and
    /// the specialization is memoized as invalid). `Ok` when none is
    /// pending.
    #[allow(clippy::result_unit_err, reason = "`Err` means already diagnosed")]
    pub(crate) fn finish_function_spec_explicit(&mut self, spec: DeclId) -> Result<(), ()> {
        let dm = self.dm_fn_spec_begin(spec);
        let r = self.finish_function_spec_explicit_inner(spec);
        self.dm_bracket_end(dm);
        r
    }

    #[allow(clippy::result_unit_err, reason = "the body, split from its use-graph bracket")]
    fn finish_function_spec_explicit_inner(&mut self, spec: DeclId) -> Result<(), ()> {
        if !self.templ.explicit_pending.remove(&spec) {
            return Ok(());
        }
        let Some((_, info)) = self.ast.spec_info(spec) else { return Ok(()) };
        let tmpl = info.template;
        let Some(pattern) = self.pattern_of(self.inst_template(tmpl)) else { return Err(()) };
        let Some((_, margs)) = self.spec_args(spec) else { return Err(()) };
        // A later deduction uses the completed explicit-specifier on `spec`.
        self.ast.written_refs.note_instantiation_touch(spec, tmpl);
        self.note_quiet_specialization(tmpl);
        let ctx = self.ast.decls.get(spec).ctx().unwrap_or(self.ast.tu);
        let pairs = self.inst_context_pairs(self.spec_pairs_ctx(spec, tmpl));
        let trapped = self.sfinae_errors();
        let access = self.friend_template_access_ctx(spec);
        let first = self.ast.decls.len();
        // The names its explicit-specifier resolves are the specialization's
        // (spec/ast.md §18.9.2), though the SFINAE frame says the template.
        let sig_key_cap = self.begin_fn_sig_key_capture(spec);
        let depth = self.inst.stack.len() as u32;
        let wkey = self
            .records_written_refs()
            .then(|| self.ast.written_refs.set_spec_key(Some((depth, spec))));
        let sig_eval = self.begin_signature_extent(spec);
        let r = self.in_inst_context(ctx, |s| {
            s.access_ctx = Some(access);
            let mut sub = Substituter::new(s, &margs);
            sub.entity = Some(spec);
            sub.map_contexts(&pairs);
            sub.function_spec_explicit(pattern, spec)
        });
        self.end_extent(sig_eval, Some(spec));
        if let Some(prev) = wkey {
            self.ast.written_refs.set_spec_key(prev);
        }
        let captured = self.sfinae_errors() > trapped;
        self.end_fn_sig_key_capture(sig_key_cap, spec, r.is_ok() && !captured);
        if r.is_err() || captured {
            self.invalidate_as(spec, SubstFailedKind::ExplicitSpecifier);
            self.claim_failed_locals(first);
            self.note_failed_formation(spec, first);
            let _ = self.templ.fn_spec_failed_gen.insert(spec, self.decl_gen());
            return Err(());
        }
        Ok(())
    }

    /// Whether `f` is a function template specialization (clang's
    /// `getTemplateSpecializationInfo`).
    pub(crate) fn is_function_spec(&self, f: DeclId) -> bool {
        self.ast.decls.get(f).kind().is_function()
            && self
                .ast
                .spec_info(f)
                .is_some_and(|(_, i)| self.kind_of(i.template) == DeclKind::FunctionTemplate)
    }

    /// `f<int>`: how function template specialization `spec` (of `tmpl`
    /// with `args`) prints in an instantiation note.
    pub(crate) fn function_spec_name(&self, spec: DeclId, tmpl: DeclId, args: ArgListId) -> String {
        if self.kind_of(spec) != DeclKind::CXXConversion {
            return self.fn_spec_decl_name(tmpl, args);
        }
        // A conversion function template specialization is named by its
        // substituted target type, then its arguments (`operator int<int>`).
        self.qualified_decl_name(spec)
    }

    /// clang's template argument binding string, `[with T = int, N = 3]`,
    /// for the parameters of `tmpl` and the arguments `args`.
    pub(crate) fn template_args_desc(&self, tmpl: DeclId, args: ArgListId) -> String {
        self.args_desc(tmpl, args, false, false)
    }

    /// [`Sema::template_args_desc`] for a `DeducedArgSubstitution` frame:
    /// undeduced (`Null`) arguments print as `(no value)` (clang's
    /// `getTemplateArgumentBindingsText`).
    pub(crate) fn deduced_frame_args_desc(&self, tmpl: DeclId, args: ArgListId) -> String {
        self.args_desc(tmpl, args, false, true)
    }

    /// [`Sema::template_args_desc`] for arguments a deduction produced
    /// (the failed-candidate notes): a canonical type, deduced from inside
    /// a template-id or a base class, prints fully scoped as clang prints
    /// a bare `RecordType` (`_Container = std::deque<int>`); a type named
    /// in the call or the explicit arguments carries its written sugar
    /// ([`Sema::written_bare`]).
    pub(crate) fn deduced_args_desc(&self, tmpl: DeclId, args: ArgListId) -> String {
        self.args_desc(tmpl, args, true, false)
    }

    fn args_desc(&self, tmpl: DeclId, args: ArgListId, deduced: bool, show_null: bool) -> String {
        let params = self.template_params(tmpl);
        let list = self.ast.types.args(args).to_vec();
        let mut parts = Vec::with_capacity(params.len());
        for (i, (p, a)) in params.iter().zip(list).enumerate() {
            let arg = match a.view() {
                kiln_ast::types::ArgView::Null if show_null => "(no value)".to_owned(),
                kiln_ast::types::ArgView::Null => continue,
                kiln_ast::types::ArgView::Type(q)
                    if deduced && self.ast.types.canonical(q) == q =>
                {
                    let names = crate::names::sema_names(self);
                    let opts = kiln_ast::types::PrintOptions {
                        full_scope: true,
                        ..kiln_ast::types::PrintOptions::SUGARED
                    };
                    kiln_ast::types::print_type(&self.ast.types, &names, q, opts)
                }
                _ => self.binding_arg_str(a),
            };
            parts.push(format!("{} = {}", self.binding_param_name(*p, i), arg));
        }
        format!("[with {}]", parts.join(", "))
    }

    /// Template parameter `p` (the `i`th) as a binding names it: its
    /// name, `$i` when unnamed (clang's `getTemplateArgumentBindingsText`).
    fn binding_param_name(&self, p: DeclId, i: usize) -> String {
        let n = self.decl_name(p);
        if n.is_empty() { format!("${i}") } else { n }
    }

    /// The parameter types of `f`'s function type (`ERROR`s for a
    /// declaration without a prototype).
    pub(crate) fn proto_param_types(&self, f: DeclId) -> (Vec<QualType>, bool) {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("proto_param_types");
        let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        // The written (sugared) prototype first, so mismatch notes print
        // the parameter as spelled; the canonical one as the fallback.
        if let TypeView::Function(p) = self.ast.types.view(ty.ty()) {
            return (self.ast.types.params(&p).to_vec(), p.info().variadic());
        }
        match self.ast.types.view(self.ast.types.canonical(ty).ty()) {
            TypeView::Function(p) => (self.ast.types.params(&p).to_vec(), p.info().variadic()),
            _ => (Vec::new(), false),
        }
    }
}

impl Sema<'_, '_> {
    /// Instantiates the definition of function template specialization
    /// `f` from the pattern's definition `pdef` (body `body`) at `poi`
    /// ([temp.inst]/5, §4.4).
    #[allow(
        clippy::too_many_lines,
        reason = "instantiates function spec body with optional ConstexprBody key scope"
    )]
    pub(crate) fn instantiate_function_spec_definition(
        &mut self,
        f: DeclId,
        pdef: DeclId,
        body: kiln_ast::StmtId,
        poi: Loc,
    ) {
        let Some((tmpl, args)) = self.spec_args(f) else { return };
        // Already being instantiated further up (mutually recursive
        // constexpr templates, each instantiated at its use): the
        // definition is in progress (clang's `isDefined` is true once
        // `InstantiateFunctionDefinition` has started).
        if self.inst.stack.contains(crate::templ::stack::FrameKind::FunctionSpec, f) {
            return;
        }
        if !self.push_inst_frame(crate::templ::stack::FrameKind::FunctionSpec, f, tmpl, poi) {
            return;
        }
        // In an evaluation session's run: a unit of its own, as a member
        // function's is, so a later run that calls the specialization
        // (not the function whose instantiation needed it) replays its
        // diagnostics (spec/eval-session.md §5.1, WP-2501).
        let unit = self.sess_unit_begin();
        if let Some((i, _)) = self.ast.spec_info(f) {
            self.ast.templates.update_spec(i, |s| {
                if s.point_of_instantiation == Loc::INVALID {
                    s.point_of_instantiation = poi;
                }
            });
        }
        // clang `InstantiateAttrs` from the definition (WP-1744).
        self.clone_clang_sections(f, pdef);
        let ctx = self.ast.decls.get(f).ctx().unwrap_or(self.ast.tu);
        let pairs = self.inst_context_pairs(self.spec_pairs_ctx(f, tmpl));
        self.in_inst_context(ctx, |s| {
            let pp: Vec<DeclId> = s
                .ast
                .decls
                .function(pdef)
                .map(|x| s.ast.lists.iter::<DeclId>(x.params).collect())
                .unwrap_or_default();
            let fp: Vec<DeclId> = s
                .ast
                .decls
                .function(f)
                .map(|x| s.ast.lists.iter::<DeclId>(x.params).collect())
                .unwrap_or_default();
            let lbrace = s.ast.stmts.get(body).loc();
            let rbrace = if s.ast.stmts.get(body).kind() == kiln_ast::stmt::StmtKind::CompoundStmt {
                s.ast.stmts.rbrace(body)
            } else {
                lbrace
            };
            let mut sub = Substituter::new(s, &args);
            sub.entity = Some(f);
            sub.map_contexts(&pairs);
            sub.seed_enclosing_from(pdef, f);
            sub.map_params(&pp, &fp);
            // A definition after the declaration: its own written types.
            sub.redecl_written_types(f, pdef);
            // The specialization was declared from an earlier declaration
            // whose parameters may be named differently: the body sees
            // the definition's names (clang instantiates the parameters
            // from the definition), so `T e_in` then a local `T e` is no
            // redefinition of a forward declaration's `e`; an expanded
            // pack's elements take the pack's name.
            sub.rename_params_from_pattern(&pp);
            if !sub.sema.ast.types.options().noexcept_in_type
                && sub.sema.ast.spec_info(f).is_some_and(|(_, s)| s.from != pdef)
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
            let mut inits_failed = false;
            if sub.sema.kind_of(f) == DeclKind::CXXConstructor {
                // A constructor template's ctor-initializer, as a class
                // template member's (`templ/class.rs`).
                inits_failed = sub.ctor_initializer(f, pdef);
            }
            let constexpr_body_key_scope = if sub.sema.key_scopes.constexpr_eval_instantiations != 0
                && sub.sema.ast.written_refs.subst_keys_on()
                && sub.sema.inst.stack.frames.last().is_some_and(|fr| {
                    fr.key_scope == 0
                        && fr.entity == f
                        && fr.kind == crate::templ::stack::FrameKind::FunctionSpec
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
            sub.sema.mark_template_arg_uses(pdef, &discarded);
            // After the body: a deduced return type is known
            // ([dcl.contract.res]/2).
            sub.function_contracts(f, pdef);
            // A statement of the body failed: the specialization is
            // invalid (clang's `InstantiateFunctionDefinition` marks it
            // when the body is `StmtError`), so a later call deduces it
            // as a substitution failure and an undeduced placeholder
            // return type is not deduced `void` (spec/sema-templates.md
            // §5.5).
            // A mem-initializer that failed to instantiate does too (clang's
            // `InstantiateMemInitializers`): the constructor is never
            // constant-evaluated, so no evaluation note follows (WP-374).
            // clang 22: a constexpr specialization whose body names a
            // variable whose initializer failed is invalid too.
            let named_failed = sub.failed_init_use
                && sub.sema.clang_compat >= 22
                && sub
                    .sema
                    .ast
                    .decls
                    .function(f)
                    .is_some_and(|x| x.spec.constexpr_kind() != ConstexprKind::None);
            if sub.stmt_failed || inits_failed || named_failed {
                s.invalidate(f);
            } else {
                sub.sema.ast.written_refs.note_instantiation_discards(
                    pdef,
                    &discarded,
                    sub.sema.diags.sm(),
                );
            }
            s.act_on_finish_function_def(f, b, rbrace);
        });
        self.replay_dependent_access(pdef, f);
        self.sess_window_end(crate::session::Key::Inst(f), unit);
        self.pop_inst_frame();
    }
}

/// A function template matched by the declarator of an explicit
/// specialization or instantiation ([temp.deduct.decl]).
#[derive(Clone, Copy)]
pub(crate) struct SpecMatch {
    /// The specialization deduced.
    pub(crate) spec: DeclId,
    /// The function template it specializes.
    pub(crate) template: DeclId,
}

impl Sema<'_, '_> {
    fn loc_of(&self, d: DeclId) -> Loc {
        self.ast.decls.get(d).loc()
    }

    /// Whether `template<>` or an explicit instantiation's `template`
    /// heads the declaration being parsed (not a declaration met while
    /// instantiating a class named in its qualifier).
    pub(crate) fn at_explicit_head(&self) -> bool {
        (self.templ.explicit_spec.is_some() || self.templ.explicit_inst.is_some())
            && self.inst.stack.len() == self.templ.explicit_depth
    }

    /// Whether declarator `d` of function type `ty` declares a function
    /// template specialization: after `template<>` or an explicit
    /// instantiation's `template`, or with a template-id naming a
    /// function template (§6.9).
    pub(crate) fn is_function_spec_declarator(&self, d: &Declarator, ty: QualType) -> bool {
        self.ast.types.is_function(ty)
            && (self.at_explicit_head()
                || d.missing_spec_header
                || d.spec_id
                    .as_ref()
                    .is_some_and(|s| self.kind_of(s.template) == DeclKind::FunctionTemplate))
    }

    /// The declarator `d` (function type `ty`) of an explicit
    /// specialization `template<> R f<args>(params)` or explicit
    /// instantiation `[extern] template R f<args>(params);` of a function
    /// template (§6.9, [temp.expl.spec], [temp.explicit]): the template is
    /// found by deduction from the declared type ([temp.deduct.decl]), the
    /// most specialized of several kept, then the specialization's
    /// [`SpecKind`] moves as in §4.5. An explicit specialization is a new
    /// declaration of the specialization (returned; its body follows); an
    /// explicit instantiation returns `None`. `Err` when no declaration
    /// of the name precedes an explicit specialization of an unqualified
    /// name: after "no function template matches", the caller declares
    /// it as a plain, invalid function, as clang does, so a later call
    /// resolves to it (WP-318).
    #[allow(
        clippy::too_many_lines,
        reason = "explicit specialization and explicit instantiation dispatch"
    )]
    pub(crate) fn act_on_function_spec_declarator(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        d: &Declarator,
        invalid: bool,
    ) -> Result<Option<DeclId>, ()> {
        let head = self.at_explicit_head();
        let spec_head = if head { self.templ.explicit_spec.take() } else { None };
        let inst = if head { self.templ.explicit_inst.take() } else { None };
        if spec_head.is_some() && self.templ.explicit_spec_c_linkage {
            self.templ.cur = None;
            self.templ.spec_own_header = None;
            if !self.templ.fn_def_next {
                return Ok(None);
            }
        }
        // [temp.expl.spec]/17: the `template<>` headers the qualifier's
        // implicit specializations took leave the declaration its own
        // (a function template specialization) or none (a member that
        // is not a template); clang `MatchTemplateParametersToScopeSpecifier`.
        let own_header = if inst.is_none() { self.templ.spec_own_header.take() } else { None };
        self.templ.cur = None;
        let dname = match (d.op_name, d.name) {
            (Some(op), _) => DeclName::operator(op),
            (None, Some((n, _))) => d.fn_decl_name(n),
            _ => {
                self.error(DiagId::parse_expected_unqualified_id, d.loc);
                return Ok(None);
            }
        };
        // A parameter that names no type makes the declaration invalid,
        // and clang matches no template for an invalid one
        // (`CheckFunctionTemplateSpecialization` runs only for a valid
        // declaration; WP-308).
        if invalid || d.function_params().is_some_and(|ps| ps.iter().any(|p| p.invalid)) {
            return Ok(None);
        }
        let name_loc = d.name_loc();
        if d.missing_spec_header && spec_head.is_none() && inst.is_none() {
            self.error(DiagId::sema_template_spec_needs_header, name_loc);
        }
        if inst.is_none() {
            self.warn_explicit_spec_storage(ds, d);
            if d.id_span.is_valid()
                && ds.friend.is_none()
                && let Some((crate::declspec::StorageSpec::Static, at)) = ds.storage
                && d.qualifier.is_some_and(|q| self.kind_of(q) == DeclKind::CXXRecord)
            {
                self.error(DiagId::sema_static_out_of_class, at);
            }
        }
        // [temp.expl.spec]/2, [temp.dep.general]: a class-scope explicit
        // specialization in a dependent class with no member function
        // template of the name (clang's
        // `CheckDependentFunctionTemplateSpecialization`; WP-330). The
        // declaration is dropped.
        if inst.is_none()
            && d.ctx == DeclaratorContext::Member
            && d.qualifier.is_none()
            && self.in_template()
        {
            let found = self.current_scope_with_inline_dn(dname);
            let templates = self.function_templates_in(&found);
            let Some(&template) = templates.first() else {
                self.dependent_spec_no_candidate(
                    DiagId::sema_dependent_member_spec_no_candidate,
                    &found,
                    name_loc,
                );
                return Ok(None);
            };
            if let Some(sid) = &d.spec_id {
                let written = self.ast.types.arg_list(&sid.args);
                if let Some(args) = self.by_address_fn_args(&templates, written, name_loc) {
                    return Ok(self.declare_dependent_function_spec(ds, ty, d, template, args));
                }
            }
        }
        if inst.is_none()
            && d.qualifier.is_none()
            && d.spec_id.is_none()
            && self.current_scope_with_inline_dn(dname).is_empty()
        {
            let fname = self.decl_name_str(dname);
            let msg = self.diag(DiagId::sema_fn_template_spec_no_match, name_loc).arg(fname);
            self.emit(msg);
            return Err(());
        }
        if d.spec_id.is_some()
            && (own_header == Some(false) || (!head && self.inst.stack.is_empty()))
        {
            // `template<> void A<int>::f<int>(int)` (the one header went
            // to `A<int>`) or `void operator delete<Tag>(...)` with no
            // `template<>` header ([temp.expl.spec]/1).
            self.error(DiagId::sema_template_spec_needs_header, name_loc);
            return Ok(None);
        }
        let member_only = own_header == Some(false);
        if d.spec_id.is_none()
            && own_header != Some(true)
            && let Some(m) =
                self.member_of_spec_candidate(d, dname, ty, inst.is_some(), member_only, ds.loc)
        {
            let Some(m) = m else { return Ok(None) };
            // [temp.expl.spec]/1, [temp.explicit]/3: a member function
            // of an implicit class template specialization.
            return Ok(match inst {
                Some((ext, template_loc)) => {
                    let inst_loc = ext.unwrap_or(template_loc);
                    self.note_explicit_inst_type(m, inst_loc, ty);
                    self.explicit_inst_attrs(m, &ds.attrs);
                    self.explicit_inst_annotations(m, ds, d, name_loc);
                    self.note_explicit_inst_named(m, ext.is_some());
                    self.note_written_inst_target(name_loc, m);
                    self.act_on_explicit_member_inst(
                        m,
                        ty,
                        ext.is_some(),
                        inst_loc,
                        d.qualifier_nns,
                        name_loc,
                    );
                    None
                }
                None => self.act_on_explicit_member_spec(ds, ty, d, m, name_loc),
            });
        }
        let Some(m) = self.match_function_spec(d, dname, ty, inst.is_some(), name_loc) else {
            return Ok(None);
        };
        let _ = spec_head;
        if let Some((ext, template_loc)) = inst {
            let inst_loc = ext.unwrap_or(template_loc);
            self.record_fn_inst_written_args(m.spec, d, name_loc);
            self.note_explicit_inst_type(m.spec, inst_loc, ty);
            self.note_explicit_inst_named(m.spec, ext.is_some());
            self.note_written_inst_target(name_loc, m.template);
            if !self.check_inst_exc_spec(m.spec, ty, ds.loc) {
                self.builder().push_explicit_inst_qualifier(m.spec, inst_loc, d.qualifier_nns);
                return Ok(None);
            }
            // clang merges the decl-specifier's attributes only (one after
            // the declarator is dropped; WP-2541).
            self.explicit_inst_attrs(m.spec, &ds.attrs);
            self.explicit_inst_annotations(m.spec, ds, d, name_loc);
            let n = self.decl_name(m.template);
            self.check_explicit_inst_scope(m.template, n, d.qualifier.is_some(), name_loc);
            self.act_on_explicit_function_inst(
                m,
                ty,
                d.qualifier,
                ext.is_some(),
                inst_loc,
                d.qualifier_nns,
                name_loc,
            );
            return Ok(None);
        }
        // [except.spec]/9: an explicit specialization of `operator delete` /
        // `operator delete[]` without a written exception specification is
        // implicitly non-throwing (C++11+).
        let ty = match d.op_name {
            Some(
                kiln_ast::names::OverloadedOperator::Delete
                | kiln_ast::names::OverloadedOperator::ArrayDelete,
            ) if self.std >= kiln_lex::Std::Cxx11 && self.written_exc_spec(ty) == ExcSpec::None => {
                let (ctx, _) = self.decl_contexts(d);
                let method = self.kind_of(ctx) == DeclKind::CXXRecord;
                if method || self.kind_of(self.ast.redecl_context(ctx)) != DeclKind::Namespace {
                    self.with_basic_noexcept(ty)
                } else {
                    ty
                }
            }
            _ => ty,
        };
        Ok(self.act_on_explicit_function_spec(ds, ty, d, m, name_loc))
    }

    /// `[temp.explicit]/4`: an explicit instantiation matched a non-template
    /// member function or static data member `m` that is not an instantiation
    /// of a member of a class template (a member of a non-template class, an
    /// explicit class template specialization, or an implicitly declared
    /// special member).
    pub(crate) fn diag_explicit_inst_not_instantiation(
        &mut self,
        m: DeclId,
        is_var: bool,
        loc: Loc,
    ) {
        let latest = self.latest_non_directive(m);
        let note = self.diag(DiagId::note_explicit_instantiation_here, self.loc_of(latest));
        let e = self
            .diag(DiagId::sema_explicit_inst_not_instantiation, loc)
            .arg(u8::from(is_var))
            .arg(self.qualified_decl_name(m))
            .with_note(note);
        self.emit(e);
    }

    /// `[extern] template C::C(params);` / `template C::operator T*();`:
    /// an explicit instantiation whose out-of-line constructor,
    /// conversion-function, or `operator=` declarator either wrote an explicit
    /// template-argument-list or matched no non-template member of `class`
    /// names a specialization of one of its member function templates
    /// (`templates`), deduced from the declarator's type `ty`
    /// ([temp.explicit]/4, [temp.deduct.decl]; clang
    /// `ActOnExplicitInstantiation`, which for a conversion function
    /// considers every conversion function template, [temp.mem]/6).
    /// No match or an ambiguity is diagnosed as for a named function
    /// template. Declares nothing.
    #[allow(clippy::too_many_arguments, reason = "explicit instantiation declarator parts")]
    pub(crate) fn act_on_explicit_special_template_inst(
        &mut self,
        ds: &DeclSpec,
        d: &Declarator,
        templates: &[DeclId],
        name: DeclName,
        ty: QualType,
        qual_nns: Option<kiln_ast::NnsId>,
        loc: Loc,
    ) {
        let Some((ext, template_loc)) = self.templ.explicit_inst.take() else { return };
        let inst_loc = ext.unwrap_or(template_loc);
        self.templ.cur = None;
        let notes = !matches!(name.kind(), DeclNameKind::Conversion);
        let explicit = d.spec_id.as_ref().map(|s| self.ast.types.arg_list(&s.args));
        let Some(m) =
            self.match_function_spec_noted(templates, explicit, name, ty, true, loc, notes)
        else {
            return;
        };
        self.record_fn_inst_written_args(m.spec, d, loc);
        self.note_explicit_inst_type(m.spec, inst_loc, ty);
        self.note_explicit_inst_named(m.spec, ext.is_some());
        self.note_written_inst_target(loc, m.template);
        if !self.check_inst_exc_spec(m.spec, ty, ds.loc) {
            self.builder().push_explicit_inst_qualifier(m.spec, inst_loc, qual_nns);
            return;
        }
        self.explicit_inst_attrs(m.spec, &ds.attrs);
        self.explicit_inst_annotations(m.spec, ds, d, loc);
        let n = self.decl_name(m.template);
        self.check_explicit_inst_scope(m.template, n, true, loc);
        self.act_on_explicit_function_inst(
            m,
            ty,
            d.qualifier,
            ext.is_some(),
            inst_loc,
            qual_nns,
            loc,
        );
    }

    pub(crate) fn note_explicit_inst_type(&mut self, d: DeclId, inst_loc: Loc, ty: QualType) {
        if self.ast.types.has_written_exprs(ty) {
            self.builder().push_explicit_inst_type(d, inst_loc, ty);
        }
    }

    /// `template<> C::C(params) ...` / `template<> C::operator T()`: the
    /// explicit specialization counterpart of
    /// [`Self::act_on_explicit_special_template_inst`]: an out-of-line
    /// constructor, conversion-function or `operator=` declarator after
    /// `template<>` that matched no non-template member declares the
    /// specialization of one of `templates` deduced from `ty`
    /// ([temp.expl.spec]/1, [temp.deduct.decl]; clang
    /// `CheckFunctionTemplateSpecialization`). Returns the new
    /// declaration, whose body follows.
    pub(crate) fn act_on_explicit_special_template_spec(
        &mut self,
        ds: &DeclSpec,
        d: &Declarator,
        templates: &[DeclId],
        name: DeclName,
        ty: QualType,
        loc: Loc,
    ) -> Option<DeclId> {
        // Not an enclosing declaration's head: an instantiation of a
        // class-scope specialization (`d.spec_id`, WP-3861) runs while
        // the parser may still hold `template<> template<> C<int>::C(..)`
        // pending.
        if self.at_explicit_head()
            && self.templ.explicit_spec.take().is_some()
            && self.templ.explicit_spec_c_linkage
        {
            return None;
        }
        self.templ.cur = None;
        self.warn_explicit_spec_storage(ds, d);
        let notes = !matches!(name.kind(), DeclNameKind::Conversion) || d.qualifier.is_none();
        let explicit = d
            .spec_id
            .as_ref()
            .filter(|s| !s.args.is_empty())
            .map(|s| self.ast.types.arg_list(&s.args));
        if self.in_template()
            && let (Some(written), Some(&template)) = (explicit, templates.first())
            && let Some(args) = self.by_address_fn_args(templates, written, loc)
        {
            return self.declare_dependent_function_spec(ds, ty, d, template, args);
        }
        let m = self.match_function_spec_noted(templates, explicit, name, ty, false, loc, notes)?;
        self.act_on_explicit_function_spec(ds, ty, d, m, loc)
    }

    /// Keep the written class-scope specialization for substitution.
    /// The template identifies its member name in the enclosing pattern;
    /// the declaration is matched against the instantiated overloads.
    fn declare_dependent_function_spec(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        d: &Declarator,
        template: DeclId,
        args: ArgListId,
    ) -> Option<DeclId> {
        let mut d = d.clone();
        d.spec_id.as_mut()?.args = self.ast.types.args(args).to_vec();
        let pattern = self.pattern_of(template)?;
        let n = *self.ast.decls.get(pattern);
        let h = DeclHead::new(self.ctx, n.name(), d.name_loc());
        let spec = self.explicit_spec_fnspec(ds, ty, pattern);
        // The class must replay this declaration, but lookup in the
        // pattern sees only the templates it may specialize.
        self.ast.templates.pattern_next = true;
        let f = self.builder().function(h, n.kind(), ty, spec, None);
        self.ast.decls.append_member(self.ctx, f);
        let _ = self.templ.dependent_member_specs.insert(f, template);
        Some(self.finish_explicit_spec_decl(f, ds, &d, ListId::EMPTY))
    }

    /// The function template specialization declarator `d` names
    /// (§6.9 steps 1-2, [temp.deduct.decl]): every function template
    /// found by redeclaration lookup of `name` is deduced against `ty`;
    /// of the matches the most specialized is kept ([temp.func.order]).
    /// Diagnoses no match and ambiguity (clang's
    /// `CheckFunctionTemplateSpecialization`).
    fn match_function_spec(
        &mut self,
        d: &Declarator,
        name: DeclName,
        ty: QualType,
        inst: bool,
        loc: Loc,
    ) -> Option<SpecMatch> {
        let explicit = d.spec_id.as_ref().map(|s| self.ast.types.arg_list(&s.args));
        // An explicit specialization may name a template of an inline
        // namespace ([temp.expl.spec]/3); an explicit instantiation naming a
        // class member searches base classes per [class.member.lookup] without
        // access checking ([temp.explicit]/13) and without unwrapping
        // using-declarations (matching clang `ActOnExplicitInstantiation`).
        let found = match d.qualifier {
            None => self.current_scope_with_inline_dn(name),
            Some(q)
                if inst && self.kind_of(q).payload() == kiln_ast::decl::PayloadClass::Record =>
            {
                let res = self.lookup_in_class_dn(q, name, crate::lookup::LookupKind::Ordinary);
                if self.diagnose_member_ambiguity(&res, name, loc) {
                    self.discard_explicit_nttp_resolutions(explicit);
                    return None;
                }
                res.found
                    .into_iter()
                    .filter(|&c| {
                        self.kind_of(c) != DeclKind::UsingShadow
                            && !self.ast.decls.get(c).has(DeclFlags::INVALID)
                    })
                    .collect()
            }
            Some(q) if self.kind_of(q) == DeclKind::CXXRecord => {
                let def = self.ast.definition(q).unwrap_or(q);
                // `.found` leaves shadows unstripped; `function_templates_in` keeps
                // only `DeclKind::FunctionTemplate`.
                self.lookup_in_dn(def, name, crate::lookup::LookupKind::Ordinary).found
            }
            Some(q)
                if matches!(self.kind_of(q), DeclKind::Namespace | DeclKind::TranslationUnit) =>
            {
                self.lookup_in_dn(q, name, crate::lookup::LookupKind::Ordinary)
                    .found
                    .into_iter()
                    .filter_map(|c| {
                        if self.kind_of(c) == DeclKind::UsingShadow {
                            let t = self.ast.strip_shadow(c);
                            self.decl_in_namespace_or_inline_set(q, t).then_some(t)
                        } else {
                            Some(c)
                        }
                    })
                    .collect()
            }
            Some(_) => self.prev_candidates_dn(name, d.qualifier),
        };
        let templates = self.function_templates_in(&found);
        self.match_function_spec_in(&templates, explicit, name, ty, inst, loc)
    }

    /// The function templates among `found` (first declarations, once
    /// each).
    pub(crate) fn function_templates_in(&self, found: &[DeclId]) -> Vec<DeclId> {
        let mut templates: Vec<DeclId> = Vec::new();
        for &c in found {
            if self.kind_of(c) == DeclKind::FunctionTemplate {
                let c = self.ast.first(c);
                if !templates.contains(&c) {
                    templates.push(c);
                }
            }
        }
        templates
    }

    /// [`Self::match_function_spec`] over the candidate `templates`, with
    /// the `explicit` template arguments written.
    pub(crate) fn match_function_spec_in(
        &mut self,
        templates: &[DeclId],
        explicit: Option<ArgListId>,
        name: DeclName,
        ty: QualType,
        inst: bool,
        loc: Loc,
    ) -> Option<SpecMatch> {
        self.match_function_spec_noted(templates, explicit, name, ty, inst, loc, true)
    }

    /// [`Self::match_function_spec_in`] without explicit template
    /// arguments, saying nothing when no template matches (a qualified
    /// friend declaration then reports that it matches nothing,
    /// [temp.friend]/1); an ambiguity is diagnosed as there.
    pub(crate) fn match_function_spec_quiet(
        &mut self,
        templates: &[DeclId],
        name: DeclName,
        ty: QualType,
        loc: Loc,
    ) -> Option<SpecMatch> {
        let suppress = self.clang_compat >= 22 && !self.inst.suppress_access.replace(true);
        let collecting = self.push_attempt_collector();
        let mut matches = Vec::new();
        for &ft in templates {
            if let Ok(s) = self.deduce_spec_match(ft, None, ty, false, loc) {
                let sty = self.declared_fn_type(s).unwrap_or(QualType::ERROR);
                if self.same_ignoring_exc_spec(sty, ty) {
                    matches.push(SpecMatch { spec: s, template: ft });
                }
            }
        }
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        self.propagate_selection_attempts(attempts);
        if suppress {
            self.inst.suppress_access.set(false);
        }
        match matches.len() {
            0 => None,
            1 => matches.pop(),
            _ => self.match_function_spec_in(templates, None, name, ty, false, loc),
        }
    }

    /// [`Self::deduce_decl`] for a declaration that names a specialization.
    /// An explicit specialization or a friend declaration (`inst` false)
    /// matches the template's first declaration (clang
    /// `CheckFunctionTemplateSpecialization`: `FunTmpl->getFirstDecl()`),
    /// so a specialization formed here does not have the GNU `noreturn`
    /// of a later one; one that a use formed before keeps it (WP-4505).
    fn deduce_spec_match(
        &mut self,
        ft: DeclId,
        explicit: Option<ArgListId>,
        ty: QualType,
        inst: bool,
        loc: Loc,
    ) -> Result<DeclId, Box<crate::templ::deduce_call::DeductionFailure>> {
        let before = self.decl_count();
        let r = self.deduce_decl(ft, explicit, ty, loc);
        if let Ok(s) = r
            && !inst
            && s.index() >= before
        {
            self.drop_later_gnu_noreturn(s);
        }
        r
    }

    /// Removes from function template specialization `spec`, not yet
    /// written, a GNU `noreturn` that only a later declaration of the
    /// template has ([`Substituter::function_spec_attrs`] takes it for an
    /// instantiation), and returns it. The first declaration's stays: it
    /// is part of the function type.
    pub(crate) fn drop_later_gnu_noreturn(
        &mut self,
        spec: DeclId,
    ) -> Option<kiln_ast::attr::AttrNode> {
        let template = self.ast.spec_info(spec)?.1.template;
        let pattern = self.pattern_of(self.inst_template(template))?;
        let gnu = |d: DeclId| {
            self.ast
                .lists
                .iter::<kiln_ast::AttrId>(self.ast.attrs.of_decl(d))
                .find(|&a| self.ast.attrs.get(a).is_gnu_noreturn())
        };
        if gnu(pattern).is_some() {
            return None;
        }
        let a = gnu(spec)?;
        self.builder().remove_attr(spec, a);
        Some(*self.ast.attrs.get(a))
    }

    /// How a candidate of an ambiguous explicit instantiation or
    /// specialization is named: a conversion function template
    /// specialization by its own name (`X::operator char *<char>`, clang),
    /// any other by its template and arguments.
    fn spec_name_noted(&self, conv: bool, spec: DeclId, tmpl: DeclId, args: ArgListId) -> String {
        if conv { self.qualified_decl_name(spec) } else { self.fn_spec_decl_name(tmpl, args) }
    }

    /// [`Self::match_function_spec_in`]; `notes` false lists no
    /// candidate that failed deduction (a conversion function template
    /// that does not deduce is not found by lookup, [temp.mem]/6, so
    /// clang notes none).
    #[allow(
        clippy::too_many_arguments,
        clippy::too_many_lines,
        reason = "the matcher's inputs plus the note switch and attempt collection"
    )]
    fn match_function_spec_noted(
        &mut self,
        templates: &[DeclId],
        explicit: Option<ArgListId>,
        name: DeclName,
        ty: QualType,
        inst: bool,
        loc: Loc,
        notes: bool,
    ) -> Option<SpecMatch> {
        if inst
            && let Some(written) = explicit
            && self.by_address_fn_args(templates, written, loc).is_some()
        {
            self.discard_explicit_nttp_resolutions(explicit);
            let d =
                self.diag(DiagId::sema_explicit_inst_not_known, loc).arg(self.decl_name_str(name));
            self.emit(d);
            return None;
        }
        let mut matches: Vec<SpecMatch> = Vec::new();
        let mut failures = Vec::new();
        // [temp.deduct.decl]: the exception specifications take no part
        // (clang `adjustCCAndNoReturn(..., AdjustExceptionSpec)`); the
        // caller checks the specialization's against the one written
        // ([`Self::check_inst_exc_spec`], [`Self::check_spec_exc_spec`]).
        // An explicit instantiation that writes none takes the template's
        // ([temp.explicit]/9; libstdc++'s `extern template bool
        // has_facet<...>(const locale&)` of a `throw()` template).
        let suppress = self.clang_compat >= 22 && !self.inst.suppress_access.replace(true);
        let collecting = self.push_attempt_collector();
        for &ft in templates {
            // clang notes the template lookup found: its most recent
            // declaration (an out-of-line definition).
            let at = self.loc_of(self.ast.latest(ft));
            match self.deduce_spec_match(ft, explicit, ty, inst, loc) {
                Ok(s) => {
                    let sty = self.declared_fn_type(s).unwrap_or(QualType::ERROR);
                    if self.same_ignoring_exc_spec(sty, ty) {
                        matches.push(SpecMatch { spec: s, template: ft });
                    } else if notes {
                        let n = self
                            .diag(DiagId::note_deduction_non_deduced_mismatch, at)
                            .diff_args(self, sty, ty);
                        failures.push(n);
                    }
                }
                // An invalid template is not noted (clang
                // `TemplateDeductionResult::Invalid`).
                Err(f) if f.tdk == crate::templ::deduce::Tdk::Invalid => {}
                Err(f) if notes => failures.push(self.deduction_note(ft, &f, at)),
                Err(_) => {}
            }
        }
        let attempts = if collecting {
            self.pop_attempt_collector()
        } else {
            crate::written_keys::AttemptBuf::new()
        };
        self.propagate_selection_attempts(attempts);
        if suppress {
            self.inst.suppress_access.set(false);
        }
        let fname = self.decl_name_str(name);
        if matches.is_empty() {
            let id = if inst {
                DiagId::sema_explicit_inst_not_known
            } else {
                DiagId::sema_fn_template_spec_no_match
            };
            let mut e = self.diag(id, loc).arg(fname);
            for n in failures {
                e = e.with_note(n);
            }
            self.emit(e);
            self.discard_explicit_nttp_resolutions(explicit);
            return None;
        }
        if matches.len() > 1 {
            let n = match self.ast.types.canonical_view(ty) {
                TypeView::Function(p) => p.num_params() as usize,
                _ => 0,
            };
            // [temp.deduct.partial]/3.3 uses the function types; for
            // conversion function templates, which have no parameters,
            // that orders them by their conversion types, as in a call
            // (clang `TPOC_Other` deduces from the whole function type).
            let conv = name.kind() == DeclNameKind::Conversion;
            let best = (0..matches.len()).find(|&i| {
                (0..matches.len()).all(|j| {
                    let (a, b) = (matches[i].template, matches[j].template);
                    i == j
                        || if conv {
                            self.more_specialized_conversion(a, b)
                        } else {
                            self.more_specialized(a, b, n)
                        }
                })
            });
            if let Some(i) = best {
                let m = matches.swap_remove(i);
                self.commit_explicit_nttp_resolutions(explicit, m.spec);
                return Some(m);
            }
            if inst {
                // [temp.explicit]/4, [temp.func.order]: clang's
                // `err_explicit_instantiation_ambiguous`, the candidates
                // first-declared first, each at the declaration its
                // specialization is instantiated from.
                let mut e = self.diag(DiagId::sema_explicit_inst_ambiguous, loc).arg(fname);
                for m in &matches {
                    let Some((_, info)) = self.ast.spec_info(m.spec).map(|(i, s)| (i, *s)) else {
                        continue;
                    };
                    let at = self.loc_of(self.ast.latest(m.template));
                    let note = self
                        .diag(DiagId::note_explicit_instantiation_candidate, at)
                        .arg(self.spec_name_noted(conv, m.spec, info.template, info.print_args))
                        .arg(self.template_args_desc(info.template, info.args));
                    e = e.with_note(note);
                }
                self.emit(e);
                self.discard_explicit_nttp_resolutions(explicit);
                return None;
            }
            // clang lists the candidates last-declared first, except
            // conversion function templates: its `LookupDirect` walks the
            // class's conversions in declaration order.
            let mut e = self.diag(DiagId::sema_fn_template_spec_ambiguous, loc).arg(fname);
            if !conv {
                matches.reverse();
            }
            for m in &matches {
                let Some((_, info)) = self.ast.spec_info(m.spec).map(|(i, s)| (i, *s)) else {
                    continue;
                };
                let note = self
                    .diag(DiagId::note_fn_template_spec_matched, self.loc_of(m.template))
                    .arg(self.spec_name_noted(conv, m.spec, info.template, info.print_args))
                    .arg(self.template_args_desc(info.template, info.args));
                e = e.with_note(note);
            }
            self.emit(e);
            self.discard_explicit_nttp_resolutions(explicit);
            return None;
        }
        let m = matches.pop()?;
        self.commit_explicit_nttp_resolutions(explicit, m.spec);
        Some(m)
    }

    /// The exception specification of specialization `s`, instantiated if
    /// it is still pending ([temp.inst]/14: an explicit instantiation or
    /// specialization needs it), against the one in `ty`, its explicit
    /// instantiation's or specialization's type. None while either is
    /// still unknown (dependent) or they are compatible ([except.spec]/5:
    /// both non-throwing or both potentially-throwing, except that with
    /// `strict` no specification does not match `noexcept(false)`, as
    /// clang's explicit-instantiation check without
    /// `AllowNoexceptAllMatchWithNoSpec`); else the specialization's.
    fn spec_exc_conflict(
        &mut self,
        s: DeclId,
        ty: QualType,
        loc: Loc,
        strict: bool,
    ) -> Option<ExcSpec> {
        if !self.in_template() {
            self.resolve_exception_spec(s, loc);
        }
        let sty = self.declared_fn_type(s)?;
        let (pe, ne) = (self.written_exc_spec(sty), self.written_exc_spec(ty));
        let unknown = |e: ExcSpec| {
            matches!(
                e,
                ExcSpec::Deferred(_)
                    | ExcSpec::DependentNoexcept(_)
                    | ExcSpec::NoexceptExpr { value: NoexceptValue::Dependent(_), .. }
            )
        };
        let is_false =
            |e: ExcSpec| matches!(e, ExcSpec::NoexceptExpr { value: NoexceptValue::False, .. });
        let none_vs_false =
            strict && (pe == ExcSpec::None && is_false(ne) || is_false(pe) && ne == ExcSpec::None);
        let conflict = pe.is_nothrow() != ne.is_nothrow() || none_vs_false;
        (!unknown(pe) && !unknown(ne) && conflict).then_some(pe)
    }

    /// [except.spec]/5, [temp.explicit]/9 (clang `ActOnExplicitInstantiation`
    /// → `CheckEquivalentExceptionSpec`): an explicit instantiation of type
    /// `ty` that writes an exception specification must agree with the
    /// one of specialization `s`. On a mismatch, `exception specification
    /// in explicit instantiation does not match instantiated one` at
    /// `begin` (the decl-specifiers) with `explicit instantiation refers
    /// here` at the specialization's latest declaration, and false: the
    /// explicit instantiation has no effect.
    pub(crate) fn check_inst_exc_spec(&mut self, s: DeclId, ty: QualType, begin: Loc) -> bool {
        if self.written_exc_spec(ty) == ExcSpec::None
            || self.spec_exc_conflict(s, ty, begin, true).is_none()
        {
            return true;
        }
        let latest = self.latest_non_directive(s);
        let note = self.diag(DiagId::note_explicit_instantiation_here, self.loc_of(latest));
        let e =
            self.diag(DiagId::sema_explicit_inst_exception_spec_mismatch, begin).with_note(note);
        self.emit(e);
        false
    }

    /// [except.spec]/5, [temp.expl.spec]: an explicit specialization (or a
    /// friend naming a specialization) of type `ty` declared at `loc`
    /// redeclares specialization `s`, whose exception specification is the
    /// instantiated one (clang `MergeFunctionDecl` →
    /// `CheckEquivalentExceptionSpec`, the previous declaration being `s`,
    /// moved to `loc`). Written without one where `s` is non-throwing:
    /// `'f<int>' is missing exception specification 'noexcept'` (fix-it at
    /// `fix_at`); otherwise `exception specification in declaration does
    /// not match previous declaration`; each with `previous declaration is
    /// here` at `loc`, and false: the declaration is invalid.
    pub(crate) fn check_spec_exc_spec(
        &mut self,
        s: DeclId,
        ty: QualType,
        loc: Loc,
        fix_at: Option<Loc>,
    ) -> bool {
        let Some(pe) = self.spec_exc_conflict(s, ty, loc, false) else { return true };
        let mut e = if self.written_exc_spec(ty) == ExcSpec::None {
            // clang: the specialization unqualified with its arguments.
            let mut name = self.decl_name(s);
            if let Some(i) = self.ast.spec_info(s).map(|(_, i)| *i) {
                name = self.decl_name(i.template);
                let names = crate::names::sema_names(self);
                let canon = self.ast.types.canonical_args(i.print_args);
                kiln_ast::types::write_arg_list_scoped(&self.ast.types, &names, canon, &mut name);
            }
            let spelled = self.exc_spec_spelling(pe);
            let mut e =
                self.diag(DiagId::sema_missing_exception_spec, loc).arg(name).arg(spelled.clone());
            if let Some(at) = fix_at {
                e = e.fixit(kiln_diag::FixIt::insert(at, format!(" {spelled}")));
            }
            e
        } else {
            self.diag(DiagId::sema_exception_spec_mismatch, loc)
        };
        e = e.with_note(self.diag(DiagId::note_previous_declaration, loc));
        self.emit(e);
        false
    }

    /// `template<> R f<args>(params)` for specialization `m.spec`
    /// ([temp.expl.spec]; §4.5): diagnosed after an instantiation; else
    /// a declaration of the specialization joins its redeclarations and
    /// the specialization is never instantiated from the pattern.
    fn act_on_explicit_function_spec(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        d: &Declarator,
        m: SpecMatch,
        name_loc: Loc,
    ) -> Option<DeclId> {
        let s = m.spec;
        let (i, info) = self.ast.spec_info(s).map(|(i, x)| (i, *x))?;
        // [temp.expl.spec]/3: in a scope where the template may be
        // defined (clang's `CheckTemplateSpecializationScope`; WP-235).
        if !self.check_spec_scope(info.template, false, name_loc) {
            return None;
        }
        let used = self.ast.decls.get(s).has(DeclFlags::USED) || self.ast.definition(s).is_some();
        let after_inst = match info.kind {
            SpecKind::ImplicitInstantiation => used,
            SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition => true,
            SpecKind::Undeclared | SpecKind::ExplicitSpecialization => false,
        };
        if after_inst {
            // [temp.expl.spec]/7: declared before the first use that
            // would cause an implicit instantiation.
            let explicit = u32::from(info.kind != SpecKind::ImplicitInstantiation);
            let note = self
                .diag(DiagId::note_instantiation_required_here, info.point_of_instantiation)
                .arg(explicit);
            // clang: the specialization `NamedDecl`, unqualified with its
            // arguments (`f<int>`, also for a member of `N::X<short>`).
            let mut name = self.decl_name(info.template);
            let names = crate::names::sema_names(self);
            let canon = self.ast.types.canonical_args(info.print_args);
            kiln_ast::types::write_arg_list_scoped(&self.ast.types, &names, canon, &mut name);
            let e = self
                .diag(DiagId::sema_spec_after_instantiation, name_loc)
                .arg(name)
                .with_note(note);
            self.emit(e);
            return None;
        }
        let prev = match info.kind {
            SpecKind::ExplicitSpecialization => Some(s),
            _ => self.pattern_of(self.inst_template(info.template)),
        };
        if let Some(prev) = prev {
            self.check_spec_default_args(prev, d, info.template);
        }
        // The template's calling convention was adopted for the match: a
        // different written one is merged as a redeclaration's (clang
        // `MergeFunctionDecl`; WP-1843).
        let ty = match self.ast.decls.get(s).ty() {
            Some(sty) => {
                // Previously declared by this declaration, or by the first
                // explicit specialization (`Ast::contract_first`), not by
                // the template.
                let at = match info.kind {
                    SpecKind::ExplicitSpecialization => {
                        self.ast.decls.get(self.ast.contract_first(s)).loc()
                    }
                    _ => name_loc,
                };
                self.merge_cc_noted(ty, sty, s, name_loc, Some(at))
            }
            None => ty,
        };
        if !self.check_spec_exc_spec(s, ty, name_loc, crate::except::missing_exc_spec_fixit_loc(d))
        {
            return None;
        }
        let fspec = self.explicit_spec_fnspec(ds, ty, s);
        self.ast.templates.update_spec(i, |x| {
            x.kind = SpecKind::ExplicitSpecialization;
            x.from = info.template;
            if !used {
                x.point_of_instantiation = Loc::INVALID;
            }
        });
        let lexical = self.ctx;
        let (f, matched_params) = if info.kind == SpecKind::ExplicitSpecialization {
            (self.builder().function_spec_redecl(s, lexical, name_loc, ty, fspec), ListId::EMPTY)
        } else {
            (s, self.declare_first_function_spec(s, lexical, name_loc, ty, fspec))
        };
        let f = self.finish_explicit_spec_decl(f, ds, d, matched_params);
        if d.op_name.is_some_and(|op| {
            matches!(
                op,
                kiln_ast::names::OverloadedOperator::New
                    | kiln_ast::names::OverloadedOperator::ArrayNew
                    | kiln_ast::names::OverloadedOperator::Delete
                    | kiln_ast::names::OverloadedOperator::ArrayDelete
            )
        }) {
            let written_static = d.id_span.is_valid()
                && ds.friend.is_none()
                && matches!(ds.storage, Some((crate::declspec::StorageSpec::Static, _)));
            let fname = self.decl_name_str(self.ast.decls.get(f).name());
            if self.check_new_delete_scope(f, &fname, written_static) {
                self.invalidate(f);
                if f != s {
                    self.invalidate(s);
                }
            }
        }
        Some(f)
    }

    /// [dcl.fct.default]/4 with [temp.expl.spec]: a default argument
    /// the declaration `prev` before an explicit specialization `d` of
    /// function `named` does not have is "not permitted" there, at each
    /// such parameter (clang `MergeCXXFunctionDecl`'s
    /// `err_template_spec_default_arg`). A default `prev` has is left to
    /// the redefinition check.
    fn check_spec_default_args(&mut self, prev: DeclId, d: &Declarator, named: DeclId) {
        let Some(params) = d.function_params() else { return };
        if params.iter().all(|p| p.default_arg == DefaultArg::None) {
            return;
        }
        let olds = self.param_decls(prev);
        for (i, p) in params.iter().enumerate() {
            if p.default_arg == DefaultArg::None
                || olds.get(i).is_some_and(|&o| self.param_has_default(o))
            {
                continue;
            }
            let at = p.name.map_or(p.loc, |(_, l)| l);
            let name = self.decl_name_str(self.ast.decls.get(named).name());
            let e = self.diag(DiagId::sema_template_spec_default_arg, at).arg(name);
            self.emit(e);
        }
    }

    /// Appends `(loc, w)` for an explicit instantiation of function template
    /// specialization `spec` that wrote `<...>`, seeding any earlier explicit
    /// specialization redeclarations' written arguments in source order on
    /// first insertion (spec/ast.md §8.3, WP-3766).
    fn record_fn_inst_written_args(&mut self, spec: DeclId, d: &Declarator, loc: Loc) {
        let Some(sid) = &d.spec_id else { return };
        let w = self.resolved_written_arg_list(&sid.args);
        let first = self.ast.first(spec);
        if !self.ast.templates.has_spec_written_args_extra(first) {
            let mut prior: Vec<(Loc, ArgListId)> = self
                .ast
                .redecls_of(first)
                .filter_map(|r| {
                    Some((self.ast.decls.get(r).loc(), self.ast.templates.args_as_written(r)?))
                })
                .collect();
            prior.reverse();
            for (ploc, pw) in prior {
                self.ast.templates.push_spec_written_args(first, ploc, pw);
            }
        }
        self.ast.templates.push_spec_written_args(first, loc, w);
    }

    /// The first non-friend, non-directive explicit specialization declaration
    /// in `first`'s redeclaration chain (`skip_first` excludes the in-class
    /// instantiated member declaration of a class template specialization),
    /// used for `note_previous_template_specialization`.
    fn first_explicit_spec_decl(&self, first: DeclId, skip_first: bool) -> DeclId {
        self.ast
            .redecls_of(first)
            .filter(|&r| {
                (!skip_first || r != first)
                    && !self.ast.decls.get(r).misc().expl_inst_directive()
                    && self.ast.decls.get(r).misc().friend() == kiln_ast::decl::FriendKind::None
            })
            .last()
            .unwrap_or_else(|| self.skip_friend_redecls(self.latest_non_directive(first)))
    }

    fn record_function_inst_redecl(
        &mut self,
        target: DeclId,
        lexical: DeclId,
        qualifier: Option<DeclId>,
        name_loc: Loc,
        ty: QualType,
    ) {
        let fspec = self
            .ast
            .decls
            .function(self.latest_non_directive(target))
            .map(|x| x.spec)
            .unwrap_or_default();
        let redecl = self.builder().function_inst_redecl(target, lexical, name_loc, ty, fspec);
        self.note_spec_written_ns(redecl, qualifier, lexical);
        self.note_explicit_inst_decl(redecl);
    }

    /// `[extern] template R f<args>(params);` for specialization `m.spec`
    /// ([temp.explicit]; §4.5): an explicit instantiation definition
    /// instantiates the definition (now or at the end of the translation
    /// unit) and lists the specialization in the current context so that
    /// it is emitted; a declaration only records the kind.
    #[allow(clippy::too_many_arguments, reason = "explicit instantiation directive parts")]
    fn act_on_explicit_function_inst(
        &mut self,
        m: SpecMatch,
        ty: QualType,
        qualifier: Option<DeclId>,
        declaration: bool,
        inst_loc: Loc,
        qual_nns: Option<kiln_ast::NnsId>,
        name_loc: Loc,
    ) {
        let s = m.spec;
        let Some((i, info)) = self.ast.spec_info(s).map(|(i, x)| (i, *x)) else { return };
        self.builder().push_explicit_inst_qualifier(s, inst_loc, qual_nns);
        let name = self.unqualified_decl_name(s);
        let lexical = self.ctx;
        let first_explicit =
            matches!(info.kind, SpecKind::Undeclared | SpecKind::ImplicitInstantiation);
        match (info.kind, declaration) {
            (
                SpecKind::ExplicitSpecialization | SpecKind::ExplicitInstantiationDeclaration,
                true,
            ) => {
                self.record_function_inst_redecl(s, lexical, qualifier, name_loc, ty);
                return;
            }
            (SpecKind::ExplicitSpecialization, false) => {
                // [temp.explicit]/12 (clang: no effect, a warning).
                let def = self.first_explicit_spec_decl(s, false);
                let note =
                    self.diag(DiagId::note_previous_template_specialization, self.loc_of(def));
                let e = self
                    .diag(DiagId::sema_explicit_inst_after_spec_ignored, name_loc)
                    .arg(name)
                    .with_note(note);
                self.emit(e);
                self.record_function_inst_redecl(s, lexical, qualifier, name_loc, ty);
                return;
            }
            (SpecKind::ExplicitInstantiationDefinition, false) => {
                // [temp.spec.general]/5: at most once.
                let note = self.diag(
                    DiagId::note_previous_explicit_instantiation,
                    info.point_of_instantiation,
                );
                let e = self
                    .diag(DiagId::sema_explicit_inst_duplicate, name_loc)
                    .arg(name)
                    .with_note(note);
                self.emit(e);
                return;
            }
            (SpecKind::ExplicitInstantiationDefinition, true) => {
                // [temp.explicit]/11.
                let note = self.diag(
                    DiagId::note_explicit_instantiation_definition_here,
                    info.point_of_instantiation,
                );
                let e = self
                    .diag(DiagId::sema_explicit_inst_declaration_after_definition, name_loc)
                    .with_note(note);
                self.emit(e);
                return;
            }
            _ => {}
        }
        let used = self.ast.decls.get(s).has(DeclFlags::USED);
        let kind = if declaration {
            SpecKind::ExplicitInstantiationDeclaration
        } else {
            SpecKind::ExplicitInstantiationDefinition
        };
        self.ast.templates.update_spec(i, |x| {
            x.kind = kind;
            if !used || x.point_of_instantiation == Loc::INVALID {
                x.point_of_instantiation = name_loc;
            }
        });
        if first_explicit {
            let s_ctx = self.ast.decls.get(s).ctx().unwrap_or(self.ast.tu);
            if lexical != s_ctx && !self.ast.decls.get(s).has(DeclFlags::HAS_LEXICAL_CTX) {
                let _ = self.ast.decls.set_lexical_ctx(s, lexical);
            }
            self.note_spec_written_ns(s, qualifier, lexical);
            if declaration {
                self.record_function_inst_redecl(s, lexical, qualifier, name_loc, ty);
                return;
            }
            self.module_note_explicit_inst_def(s);
            if self.ast.decls.member_list(lexical).is_some() {
                self.ast.decls.append_member(lexical, s);
            }
            self.instantiate_function_definition(s, name_loc);
            if self.ast.definition(s).is_none() {
                self.queue_instantiation(s, name_loc);
                let first = self.ast.first(s);
                self.ast.templates.add_late_explicit_inst(first);
            }
            return;
        }
        self.module_note_explicit_inst_def(s);
        let anchor = self.explicit_inst_anchor();
        self.record_function_inst_redecl(s, lexical, qualifier, name_loc, ty);
        self.instantiate_function_definition(s, name_loc);
        if self.ast.definition(s).is_none() {
            self.queue_instantiation(s, name_loc);
            let first = self.ast.first(s);
            self.ast.templates.add_late_explicit_inst(first);
        } else if let Some(after) = anchor {
            self.ast.templates.add_explicit_member_inst(after, s);
        }
    }

    /// The member function of an implicit class template specialization
    /// that `template<> R C<args>::f(params)` (or `template R
    /// C<args>::f(params);`) names: `None` when the qualifier is not such
    /// a specialization or names a member function template (then the
    /// declarator is a function template specialization; not when
    /// `member_only`, the qualifier having taken every `template<>`),
    /// `Some(None)` after a diagnostic.
    #[allow(clippy::option_option, reason = "not a candidate / diagnosed / the member")]
    fn member_of_spec_candidate(
        &mut self,
        d: &Declarator,
        name: DeclName,
        ty: QualType,
        inst: bool,
        member_only: bool,
        exc_loc: Loc,
    ) -> Option<Option<DeclId>> {
        let q = d.qualifier?;
        if self.kind_of(q).payload() != kiln_ast::decl::PayloadClass::Record {
            return None;
        }
        if inst {
            return self.explicit_inst_member_candidate(q, d, name, ty, exc_loc);
        }
        let in_spec =
            self.ast.spec_info(q).is_some_and(|(_, x)| x.kind != SpecKind::ExplicitSpecialization)
                || self.ast.member_spec_info(q).is_some();
        if !in_spec {
            return None;
        }
        let def = self.ast.definition(q).unwrap_or(q);
        // `.found` leaves shadows unstripped; the loop below skips non-functions
        // and non-templates.
        let mut cands: Vec<DeclId> =
            self.lookup_in_dn(def, name, crate::lookup::LookupKind::Ordinary).found;
        // An invalid out-of-line declaration is not found (clang does
        // not add it to its context).
        cands.retain(|&c| !self.ast.decls.get(c).has(DeclFlags::INVALID));
        // A non-template member that matches wins over the member
        // templates of the same name (clang's `CheckMemberSpecialization`
        // tries the non-templates first); explicit template arguments name a
        // template's specialization.
        let templates = cands.iter().any(|&c| self.kind_of(c) == DeclKind::FunctionTemplate);
        if templates && d.spec_id.is_some() {
            return None;
        }
        let mut exc = None;
        let mut close = None;
        for &c in &cands {
            if self.kind_of(c).payload() != kiln_ast::decl::PayloadClass::Function
                || self.ast.member_spec_info(self.ast.first(c)).is_none()
            {
                continue;
            }
            let Some(pty) = self.declared_fn_type(c) else { continue };
            // The member's calling convention is adopted for the match; a
            // different written one is merged as a redeclaration's
            // (`Sema::act_on_explicit_member_spec`; clang
            // `MergeFunctionDecl`; WP-1843).
            let ty = self.with_cc_of(ty, pty);
            if self.ast.types.same_type(pty, ty) {
                let c = self.most_constrained_member_match(c, &cands, ty, d.name_loc());
                if close.is_none() && self.spec_unsatisfied(c, d.name_loc()) {
                    // [temp.expl.spec]: a member whose constraints are not
                    // satisfied by the class's arguments is not a member
                    // of the specialization; the definition matches nothing.
                    close = Some(c);
                    continue;
                }
                return Some(Some(self.ast.first(c)));
            }
            if exc.is_none() && self.same_ignoring_exc_spec(pty, ty) {
                exc = Some(c);
            }
        }
        if templates && !member_only {
            return None;
        }
        if let Some(p) = exc {
            // An implicit or explicitly defaulted member is rejected
            // first (clang `MergeFunctionDecl`).
            if let Some((id, sel)) = self.defaulted_member_definition(p) {
                self.emit(self.diag(id, d.name_loc()).arg(sel));
                return Some(None);
            }
            // [except.spec]/5.
            let e = self.diag(DiagId::sema_exception_spec_mismatch, d.name_loc());
            let e = self.note_prev(e, p, false);
            self.emit(e);
            return Some(None);
        }
        // `template<> X C<int>::x();` for a static data member `x`
        // declares a function ([dcl.ambig.res]/1), not the member's
        // value-initialized definition ([temp.expl.spec]/14; clang
        // `MergeFunctionDecl`).
        if let Some(o) = self.non_function_member(&cands) {
            let e = self
                .diag(DiagId::sema_redefinition_different_kind, d.name_loc())
                .arg(self.decl_name_str(name));
            let e = self.note_prev(e, o, true);
            self.emit(e);
            return Some(None);
        }
        // [dcl.meaning.general]/2 (clang's `err_member_decl_does_not_match`).
        let id = if self.templ.fn_def_next {
            DiagId::sema_member_def_no_match
        } else {
            DiagId::sema_member_decl_no_match
        };
        let e = self
            .diag(id, d.name_loc())
            .arg(self.decl_name_str(name))
            .arg(self.class_context_str(q));
        let e = self.with_class_defined_note(e, q);
        let e = match close {
            Some(c) => {
                let loc = self.ast.decls.get(c).loc();
                e.with_note(self.diag(DiagId::note_member_def_close_match, loc))
            }
            None => e,
        };
        self.emit(e);
        Some(None)
    }

    /// `[temp.explicit]/4`, `[temp.explicit]/13`, `[class.member.lookup]`:
    /// resolves an explicit instantiation of a member function without an
    /// explicit template-argument-list in class `q` (searching base classes
    /// without access checking and without unwrapping using-declarations,
    /// matching clang `ActOnExplicitInstantiation`).
    ///
    /// Matches non-template member functions before considering member
    /// function templates (skipping class-scope explicit specializations of
    /// member templates so they reach the template path):
    /// - returns `Some(Some(m))` when an instantiated member of a class
    ///   template specialization (direct or inherited from a base) matched;
    /// - returns `Some(None)` after diagnosing ambiguity, a non-instantiation
    ///   member (`sema_explicit_inst_not_instantiation`), an exception
    ///   specification or constraint failure, or no match;
    /// - returns `None` when no non-template member matched and member
    ///   function templates are present to try via `match_function_spec`.
    #[allow(clippy::option_option, reason = "try templates / diagnosed / the member")]
    fn explicit_inst_member_candidate(
        &mut self,
        q: DeclId,
        d: &Declarator,
        name: DeclName,
        ty: QualType,
        exc_loc: Loc,
    ) -> Option<Option<DeclId>> {
        let found = self.lookup_in_class_dn(q, name, crate::lookup::LookupKind::Ordinary);
        if self.diagnose_member_ambiguity(&found, name, d.name_loc()) {
            return Some(None);
        }
        let cands: Vec<DeclId> = found
            .found
            .into_iter()
            .filter(|&c| {
                self.kind_of(c) != DeclKind::UsingShadow
                    && !self.ast.decls.get(c).has(DeclFlags::INVALID)
            })
            .collect();
        let templates = cands.iter().any(|&c| self.kind_of(c) == DeclKind::FunctionTemplate);
        let mut exc: Option<(DeclId, QualType)> = None;
        for &c in &cands {
            if self.kind_of(c).payload() != kiln_ast::decl::PayloadClass::Function
                || self.ast.described_template(c).is_some()
            {
                continue;
            }
            let first = self.ast.first(c);
            // Class-scope explicit specializations of a member function
            // template are template specializations, not non-template members;
            // let the template path match them (producing
            // `-Winstantiation-after-specialization`).
            if self
                .ast
                .spec_info(first)
                .is_some_and(|(_, i)| self.kind_of(i.template) == DeclKind::FunctionTemplate)
            {
                continue;
            }
            let Some(pty) = self.declared_fn_type(c) else { continue };
            let ty_cc = self.with_cc_of(ty, pty);
            if self.ast.member_spec_info(first).is_some() {
                if self.ast.types.same_type(pty, ty_cc) {
                    let best = self.most_constrained_member_match(c, &cands, ty_cc, d.name_loc());
                    if self.clang_compat >= 22 && self.explicit_inst_unsatisfied(best, d, name) {
                        return Some(None);
                    }
                    return Some(Some(self.ast.first(best)));
                }
                if exc.is_none() && self.same_ignoring_exc_spec(pty, ty_cc) {
                    let best = self.most_constrained_member_match(c, &cands, pty, d.name_loc());
                    // [except.spec]/4 (C++11): an explicit instantiation need
                    // not repeat the exception specification (libc++'s
                    // extern template list omits `noexcept`).
                    if self.written_exc_spec(ty_cc) == ExcSpec::None {
                        if self.clang_compat >= 22 && self.explicit_inst_unsatisfied(best, d, name)
                        {
                            return Some(None);
                        }
                        return Some(Some(self.ast.first(best)));
                    }
                    exc = Some((self.ast.first(best), ty_cc));
                }
            } else if self.same_ignoring_exc_spec(pty, ty_cc) {
                if self.clang_compat >= 22 && self.explicit_inst_unsatisfied(first, d, name) {
                    return Some(None);
                }
                let exc_loc = if exc_loc.is_valid() { exc_loc } else { d.name_loc() };
                if self.check_inst_exc_spec(first, ty_cc, exc_loc) {
                    self.diag_explicit_inst_not_instantiation(first, false, d.name_loc());
                }
                return Some(None);
            }
        }
        if let Some((first, ty_cc)) = exc {
            let exc_loc = if exc_loc.is_valid() { exc_loc } else { d.name_loc() };
            if self.check_inst_exc_spec(first, ty_cc, exc_loc) {
                if self.clang_compat >= 22 && self.explicit_inst_unsatisfied(first, d, name) {
                    return Some(None);
                }
                return Some(Some(first));
            }
            return Some(None);
        }
        if templates {
            return None;
        }
        let e = self
            .diag(DiagId::sema_explicit_inst_not_known, d.name_loc())
            .arg(self.decl_name_str(name));
        self.emit(e);
        Some(None)
    }

    /// Member `c` of a class template specialization has a trailing
    /// requires-clause its arguments do not satisfy.
    fn spec_unsatisfied(&mut self, c: DeclId, loc: Loc) -> bool {
        self.check_function_constraints(c, loc).is_some_and(|sat| !self.sat_ok(sat))
    }

    /// clang 22 (`-fclang-compat=22`): an explicit instantiation whose
    /// declarator matches member function `c` of a class template
    /// specialization only by type, with `c`'s trailing requires-clause
    /// not satisfied, has no viable candidate ([temp.explicit]/10 skips
    /// such a member only in a class's explicit instantiation;
    /// [over.match.viable]/3). Diagnosed (true) with the satisfaction
    /// notes; clang 19 instantiates the member (WP-1448).
    /// Of the members of a class template specialization whose type is
    /// `ty` (the first, `first`, among `cands`), the one an explicit
    /// specialization or instantiation `C<args>::f` names: the one whose
    /// constraints are satisfied, and of several, the most constrained
    /// ([temp.expl.spec]/1 with [temp.constr.order]/5; clang
    /// `CheckMemberSpecialization` / `getMoreConstrainedFunction`):
    /// `void f(); void f() requires C<T>;` in `S<T>`, then
    /// `template<> void S<X>::f()` specializes the second when `C<X>`
    /// holds. `first` itself when no other member has that type (no
    /// allocation), or when no single candidate is more constrained than
    /// the rest.
    fn most_constrained_member_match(
        &mut self,
        first: DeclId,
        cands: &[DeclId],
        ty: QualType,
        loc: Loc,
    ) -> DeclId {
        let same = |s: &mut Self, c: DeclId| {
            s.kind_of(c).payload() == kiln_ast::decl::PayloadClass::Function
                && s.ast.member_spec_info(s.ast.first(c)).is_some()
                && s.declared_fn_type(c).is_some_and(|p| s.ast.types.same_type(p, ty))
        };
        let firsts = |s: &Self, c: DeclId| s.ast.first(c);
        let f0 = firsts(self, first);
        let others = cands.iter().any(|&c| firsts(self, c) != f0 && same(self, c));
        if !others {
            return first;
        }
        let mut viable: Vec<(DeclId, Vec<ExprId>)> = Vec::new();
        for &c in cands {
            let f = firsts(self, c);
            if !same(self, c) || viable.iter().any(|v| v.0 == f) {
                continue;
            }
            if let Some(sat) = self.check_function_constraints(f, loc)
                && !self.sat_ok(sat)
            {
                continue;
            }
            let r = self.ast.templates.trailing_requires.get(f).copied();
            viable.push((f, r.into_iter().collect()));
        }
        let Some(mut best) = viable.first().map(|v| v.0) else { return first };
        let mut best_r = viable[0].1.clone();
        for (f, r) in &viable[1..] {
            if self.more_constrained(*f, r, best, &best_r) {
                best = *f;
                best_r.clone_from(r);
            }
        }
        let unique =
            viable.iter().all(|(f, r)| *f == best || self.more_constrained(best, &best_r, *f, r));
        if unique { best } else { first }
    }

    fn explicit_inst_unsatisfied(&mut self, c: DeclId, d: &Declarator, name: DeclName) -> bool {
        let loc = d.name_loc();
        let Some(sat) = self.check_function_constraints(c, loc) else { return false };
        if self.sat_ok(sat) {
            return false;
        }
        if self.sat_hard_error_diagnosed(sat) {
            return true;
        }
        let note = self
            .diag(DiagId::note_ovl_candidate_kind_not_viable, self.ast.decls.get(c).loc())
            .arg("function")
            .arg("constraints not satisfied");
        let e = self
            .diag(DiagId::sema_explicit_inst_no_candidate, loc)
            .arg(self.decl_name_str(name))
            .with_note(note);
        let e = self.with_sat_notes(e, sat);
        self.emit(e);
        true
    }

    /// Where the definition of member `m` of a class template
    /// specialization was first required: its point of instantiation,
    /// else where its instantiation was queued.
    fn member_use_loc(&self, m: DeclId, poi: Loc) -> Loc {
        if poi != Loc::INVALID {
            return poi;
        }
        self.inst.pending.iter().find(|p| p.decl == m).map_or(Loc::INVALID, |p| p.poi)
    }

    /// The [`kiln_ast::decl::FnSpec`] of an explicit specialization
    /// declared with `ds` (function type `ty`), keeping `old`'s storage
    /// class (`static` is not repeated).
    fn explicit_spec_fnspec(
        &self,
        ds: &DeclSpec,
        ty: QualType,
        old: DeclId,
    ) -> kiln_ast::decl::FnSpec {
        let mut fspec = kiln_ast::decl::FnSpec::new();
        if ds.inline.is_some() {
            fspec = fspec.with_inline(true);
        }
        if ds.constexpr.is_some() {
            fspec = fspec.with_constexpr_kind(ConstexprKind::Constexpr).with_implicit_inline(true);
        } else if ds.consteval.is_some() {
            fspec = fspec.with_constexpr_kind(ConstexprKind::Consteval).with_implicit_inline(true);
        }
        let variadic = self.ast.types.proto(ty).is_some_and(|p| p.info().variadic());
        fspec = fspec.with_variadic(variadic);
        let old = self.ast.decls.function(old).map(|x| x.spec).unwrap_or_default();
        fspec
            .with_storage(old.storage())
            .with_explicit(old.is_explicit())
            .with_explicit_object(old.has_explicit_object())
    }

    /// The annotations written on an explicit instantiation of function
    /// `s`, a declaration of it ([temp.explicit], [dcl.attr.annotation]/1):
    /// after those instantiated from the pattern, which are substituted
    /// first (GCC 16.1 lists them in that order).
    fn explicit_inst_annotations(&mut self, s: DeclId, ds: &DeclSpec, d: &Declarator, loc: Loc) {
        let mut attrs: Vec<_> = ds.attrs.iter().chain(&d.attrs).copied().collect();
        if !self.has_annotations(&attrs) {
            return;
        }
        let first = self.ast.first(s);
        self.require_annotations(first, loc);
        let latest = self.ast.latest(s);
        self.take_annotations(latest, &mut attrs);
    }

    /// An explicit specialization `s` is its own entity: the annotations
    /// instantiated from the pattern onto its first (implicitly created)
    /// declaration are dropped; it has only those written on its own
    /// declarations ([dcl.attr.annotation]/3 instantiates annotations
    /// only for an instantiation; spec/annotations.md §5; GCC 16.1).
    /// Deferred ones are skipped by `instantiate_annotations`, which
    /// still substitutes the pattern parameters' (GCC keeps those).
    fn drop_pattern_annotations(&mut self, s: DeclId) {
        if self.ast.annots.has_list(s) {
            self.ast.annots.clear(s);
        }
    }

    /// Promotes the match to its written declaration. References and
    /// specialization keys already naming it retain the same identity.
    /// It keeps the match's attributes except `no_builtin`, which belongs
    /// to the template's definition alone (clang: not an
    /// `InheritableAttr`; WP-4505). A GNU `noreturn` of a later declaration
    /// is still there only when a use formed the match
    /// ([`Self::deduce_spec_match`]): it becomes the declaration's own,
    /// since the image reader, which forms the match again, cannot know.
    pub(crate) fn declare_first_function_spec(
        &mut self,
        spec: DeclId,
        lexical: DeclId,
        loc: Loc,
        ty: QualType,
        fspec: kiln_ast::decl::FnSpec,
    ) -> ListId {
        let params = self.ast.decls.function(spec).map_or(ListId::EMPTY, |f| f.params);
        self.uninstantiated_exc.remove(&spec);
        self.drop_pattern_annotations(spec);
        let noreturn = self.drop_later_gnu_noreturn(spec);
        let no_builtin = self
            .ast
            .lists
            .iter::<kiln_ast::AttrId>(self.ast.attrs.of_decl(spec))
            .find(|&a| self.ast.attrs.get(a).kind == kiln_ast::attr::AttrKind::NO_BUILTIN);
        if let Some(a) = no_builtin {
            self.builder().remove_attr(spec, a);
        }
        self.builder().declare_first_function_spec(spec, lexical, loc, ty, fspec);
        if let Some(n) = noreturn {
            let a = self.ast.attrs.push(n);
            self.builder().append_attrs(spec, &[a]);
        }
        params
    }

    /// Carry the primary template's inheritable parameter attributes and
    /// the match's annotations and defaults to the first written
    /// specialization. A default may already be materialized by an
    /// earlier unevaluated call.
    pub(crate) fn carry_function_spec_params(&mut self, f: DeclId, matched_params: ListId) {
        if matched_params == ListId::EMPTY {
            return;
        }
        let written = self.param_decls(f);
        self.inherit_function_spec_param_attrs(f, &written);
        for (i, new) in written.into_iter().enumerate() {
            let Some(old) = self.ast.lists.at::<DeclId>(matched_params, i) else { break };
            self.carry_matched_param_annotations(old, new);
            let pending = self.inst.lazy_defaults.remove(&old);
            if self.param_has_default(new) {
                continue;
            }
            if let Some(e) = self.ast.decls.param(old).and_then(|p| p.default_arg) {
                let _ = self.ast.decls.set_default_arg(new, e);
            } else if let Some(source) = pending {
                self.ast.decls.mark_default_arg_pending(new);
                self.inst.lazy_defaults.insert(new, source);
            }
        }
    }

    /// The new declaration of an explicit specialization `s` (of a
    /// function template, or a member function of a class template
    /// specialization) with its parameters, its own annotations
    /// ([dcl.attr.annotation]/1) and its own attributes.
    fn finish_explicit_spec_decl(
        &mut self,
        f: DeclId,
        ds: &DeclSpec,
        d: &Declarator,
        matched_params: ListId,
    ) -> DeclId {
        let lexical = self.ctx;
        // The template arguments as written on this declaration (an
        // instantiation-dependent `sizeof(sizeof(f(T())))` in a class
        // template stays an expression), beside the converted ones of
        // its `SpecInfo` (spec/ast.md §8.3, WP-3142).
        if let Some(sid) = &d.spec_id {
            let w = self.resolved_written_arg_list(&sid.args);
            self.ast.templates.set_args_as_written(f, w, false);
            let first = self.ast.first(f);
            if self.ast.templates.has_spec_written_args_extra(first) {
                let at = self.ast.decls.get(f).loc();
                self.ast.templates.push_spec_written_args(first, at, w);
            }
        }
        // Its namespace definition is the one it is written in or its
        // qualifier names, not its template's (clang's `DeclContext` of a
        // function template specialization; spec/ast.md §4.1
        // `written_ns`, WP-2626, WP-4738).
        self.note_spec_written_ns(f, d.qualifier, lexical);
        if let Some(nns) = d.qualifier_nns {
            self.builder().set_decl_qualifier(f, nns);
        }
        let params: Vec<crate::declspec::ParamInfo> =
            d.function_params().map(<[crate::declspec::ParamInfo]>::to_vec).unwrap_or_default();
        let (defaults, _) = self.merge_default_args(None, false, &params, true);
        self.create_params(f, &params, &defaults);
        self.carry_function_spec_params(f, matched_params);
        if self.kind_of(lexical) == DeclKind::CXXRecord {
            self.set_member_access(f);
        }
        // Its own attributes ([dcl.attr]; clang `ProcessDeclAttributes` on
        // the specialization's declaration), on top of those its first
        // declaration took from the template (clang 19 merges the
        // specialization with that declaration: a `[[deprecated]]` or
        // `[[nodiscard]]` primary still applies; WP-1221).
        let mut attrs: Vec<_> = ds.attrs.iter().chain(&d.attrs).copied().collect();
        // The function type attributes are in the declared type
        // (`Sema::apply_cc_attrs` before the template was matched).
        attrs.retain(|&a| !self.ast.attrs.get(a).kind.is_fn_type_attr());
        self.take_annotations(f, &mut attrs);
        self.add_pragma_attrs(f, &mut attrs);
        if !attrs.is_empty() {
            self.check_decl_attrs(f, &mut attrs);
            self.check_optnone_conflicts(f, &mut attrs);
        }
        if !attrs.is_empty() {
            self.builder().prepend_attrs(f, &attrs);
        }
        f
    }

    /// `template<> R C<args>::f(params)` for member `m` of an implicit
    /// specialization ([temp.expl.spec]/1, §4.5): the member is no longer
    /// instantiated from the pattern.
    fn act_on_explicit_member_spec(
        &mut self,
        ds: &DeclSpec,
        ty: QualType,
        d: &Declarator,
        m: DeclId,
        name_loc: Loc,
    ) -> Option<DeclId> {
        let (i, info) = self.ast.member_spec_info(m).map(|(i, x)| (i, *x))?;
        if !self.check_member_function_specialization(m, info, name_loc) {
            return None;
        }
        // An implicit `operator==` ([class.compare.default]/4) or an
        // explicitly defaulted member is not redefined (clang
        // `MergeFunctionDecl`, ahead of the `constexpr` check).
        if let Some((id, sel)) = self.defaulted_member_definition(m) {
            self.emit(self.diag(id, name_loc).arg(sel));
            return None;
        }
        self.check_spec_default_args(m, d, m);
        // A written calling convention other than the member's (WP-1843).
        let ty = match self.declared_fn_type(m) {
            Some(pty) => self.merge_cc(ty, pty, m, name_loc),
            None => ty,
        };
        let fspec = self.explicit_spec_fnspec(ds, ty, m);
        // [dcl.constexpr]/1: the member's declarations agree on
        // `constexpr`/`consteval` (clang merges the specialization with
        // the instantiated member, `err_constexpr_redecl_mismatch`).
        let (ok, nk) = (self.fn_spec(m).constexpr_kind(), fspec.constexpr_kind());
        if ok != nk {
            let e = self
                .diag(DiagId::sema_constexpr_redecl_mismatch, name_loc)
                .arg(nk as u8)
                .arg(self.decl_name_str(self.ast.decls.get(m).name()))
                .arg(ok as u8);
            let e = self.note_prev(e, m, false);
            self.emit(e);
            return None;
        }
        self.ast.templates.update_member_spec(i, |x| {
            x.kind = SpecKind::ExplicitSpecialization;
            x.point_of_instantiation = Loc::INVALID;
        });
        if info.kind != SpecKind::ExplicitSpecialization {
            // The member keeps what its in-class declaration said about
            // virtuality ([class.virtual]; clang's `isVirtual` reads the
            // canonical declaration): dropping it would drop the member's
            // vtable slot (WP-164).
            let old = self.ast.decls.function(m).map(|x| x.spec).unwrap_or_default();
            let member = fspec
                .with_virtual(old.is_virtual())
                .with_pure(old.is_pure())
                .with_virtual_written(old.virtual_written())
                .with_override(old.is_override())
                .with_final(old.is_final());
            self.ast.decls.respecify_function(m, member);
            self.drop_pattern_annotations(m);
        }
        let lexical = self.ctx;
        let f = self.builder().function_spec_redecl(m, lexical, name_loc, ty, fspec);
        Some(self.finish_explicit_spec_decl(f, ds, d, ListId::EMPTY))
    }

    /// `template<> T C<args>::s ...;` for static data member `m` of an
    /// implicit class template specialization ([temp.expl.spec]/1): the
    /// member's definition is no longer instantiated from the pattern
    /// (clang `CheckMemberSpecialization`). `None` after a diagnostic
    /// ([temp.expl.spec]/7); otherwise `Some(replaced_deferred)` where
    /// `replaced_deferred` is true when a deferred in-class inline/constexpr
    /// definition was replaced by this explicit specialization.
    pub(crate) fn act_on_explicit_member_var_spec(
        &mut self,
        m: DeclId,
        name_loc: Loc,
    ) -> Option<bool> {
        if self.at_explicit_head()
            && self.templ.explicit_spec.is_some()
            && self.templ.explicit_spec_c_linkage
        {
            return None;
        }
        let first = self.ast.first(m);
        let Some((i, info)) = self.ast.member_spec_info(first).map(|(i, x)| (i, *x)) else {
            return Some(false);
        };
        let after_inst = match info.kind {
            SpecKind::ImplicitInstantiation => {
                self.ast.decls.get(first).has(DeclFlags::USED)
                    || info.point_of_instantiation != Loc::INVALID
            }
            SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition => true,
            SpecKind::Undeclared | SpecKind::ExplicitSpecialization => false,
        };
        if after_inst {
            let explicit = u32::from(info.kind != SpecKind::ImplicitInstantiation);
            let at = self.member_use_loc(first, info.point_of_instantiation);
            let note = self.diag(DiagId::note_instantiation_required_here, at).arg(explicit);
            let e = self
                .diag(DiagId::sema_spec_after_instantiation, name_loc)
                .arg(self.decl_name_str(self.ast.decls.get(first).name()))
                .with_note(note);
            self.emit(e);
            return None;
        }
        self.ast.templates.update_member_spec(i, |x| {
            x.kind = SpecKind::ExplicitSpecialization;
            x.point_of_instantiation = Loc::INVALID;
        });
        self.inst.member_defs.remove(&first);
        let replaced_deferred = self.inst.deferred_inits.remove(&first);
        Some(replaced_deferred)
    }

    /// [temp.expl.spec]/7: each explicit specialization of a member
    /// function must precede the first use that instantiates its definition.
    fn check_member_function_specialization(
        &mut self,
        m: DeclId,
        info: kiln_ast::templates::MemberSpecInfo,
        name_loc: Loc,
    ) -> bool {
        let used = self.ast.decls.get(m).has(DeclFlags::USED) || self.ast.definition(m).is_some();
        let after_inst = match info.kind {
            SpecKind::ImplicitInstantiation => used,
            SpecKind::ExplicitInstantiationDeclaration
            | SpecKind::ExplicitInstantiationDefinition => true,
            SpecKind::Undeclared | SpecKind::ExplicitSpecialization => false,
        };
        if after_inst {
            // [temp.expl.spec]/7.
            let explicit = u32::from(info.kind != SpecKind::ImplicitInstantiation);
            let at = self.member_use_loc(m, info.point_of_instantiation);
            let note = self.diag(DiagId::note_instantiation_required_here, at).arg(explicit);
            let e = self
                .diag(DiagId::sema_spec_after_instantiation, name_loc)
                .arg(self.decl_name_str(self.ast.decls.get(m).name()))
                .with_note(note);
            self.emit(e);
            return false;
        }
        true
    }

    /// After `template<>`, an out-of-line redeclaration `p` of a
    /// constructor, destructor, conversion function, or `operator=` of an
    /// implicit class template specialization explicitly specializes it
    /// ([temp.expl.spec]/1, §4.5): it is no longer instantiated from the
    /// pattern (clang `CheckMemberSpecialization`). Static data members go
    /// through `act_on_explicit_member_var_spec`. Returns false after
    /// diagnosing [temp.expl.spec]/7 (explicit specialization after
    /// instantiation). The head is consumed before the body is parsed.
    pub(crate) fn mark_member_explicit_spec(
        &mut self,
        p: DeclId,
        d: &Declarator,
        is_dtor: bool,
        name_loc: Loc,
    ) -> bool {
        if self.templ.explicit_spec.is_none() || !self.at_explicit_head() {
            return true;
        }
        self.templ.explicit_spec = None;
        self.templ.spec_own_header = None;
        if self.templ.explicit_spec_c_linkage {
            return false;
        }
        let first = self.ast.first(p);
        let Some((i, info)) = self.ast.member_spec_info(first).map(|(i, x)| (i, *x)) else {
            return true;
        };
        let after_inst = if is_dtor {
            // clang diagnoses explicit specialization of a destructor after
            // `extern template` or after an explicit instantiation definition
            // of a defaulted/deleted destructor, whereas an already-instantiated
            // user-provided body falls through to redefinition (or accepts a
            // declaration-only specialization), and implicit uses do not block
            // specialization.
            match info.kind {
                SpecKind::ExplicitInstantiationDeclaration => true,
                SpecKind::ExplicitInstantiationDefinition => !self
                    .ast
                    .redecls_of(first)
                    .any(|r| self.ast.decls.function(r).is_some_and(|x| x.body.is_some())),
                SpecKind::Undeclared
                | SpecKind::ImplicitInstantiation
                | SpecKind::ExplicitSpecialization => false,
            }
        } else {
            let used = self.ast.decls.get(first).has(DeclFlags::USED)
                || self.ast.definition(first).is_some();
            match info.kind {
                SpecKind::ImplicitInstantiation => {
                    used && self.defaulted_member_definition(first).is_none()
                }
                SpecKind::ExplicitInstantiationDeclaration
                | SpecKind::ExplicitInstantiationDefinition => true,
                SpecKind::Undeclared | SpecKind::ExplicitSpecialization => false,
            }
        };
        if after_inst {
            let explicit = u32::from(info.kind != SpecKind::ImplicitInstantiation);
            let at = self.member_use_loc(first, info.point_of_instantiation);
            let note = self.diag(DiagId::note_instantiation_required_here, at).arg(explicit);
            let e = self
                .diag(DiagId::sema_spec_after_instantiation, name_loc)
                .arg(self.decl_name_str(self.ast.decls.get(first).name()))
                .with_note(note);
            self.emit(e);
            return false;
        }
        if self.kind_of(first) == DeclKind::CXXConstructor {
            self.check_spec_default_args(p, d, first);
        }
        if info.kind == SpecKind::ImplicitInstantiation {
            self.ast.templates.update_member_spec(i, |x| {
                x.kind = SpecKind::ExplicitSpecialization;
                x.point_of_instantiation = Loc::INVALID;
            });
            if !self.ast.decls.get(first).has(DeclFlags::USED) {
                // [temp.expl.spec]/12: clear the unused instantiation's
                // inline flags before the specialization can inherit
                // them. A used destructor with a deferred definition
                // keeps the inline status of its existing declaration.
                let spec = self.fn_spec(first).with_inline(false).with_implicit_inline(false);
                self.ast.decls.respecify_function(first, spec);
            }
        }
        true
    }

    /// `[extern] template R C<args>::f(params);` for member `m` of a
    /// class template specialization ([temp.explicit]/3, §4.5).
    pub(crate) fn act_on_explicit_member_inst(
        &mut self,
        m: DeclId,
        ty: QualType,
        declaration: bool,
        inst_loc: Loc,
        qual_nns: Option<kiln_ast::NnsId>,
        name_loc: Loc,
    ) {
        let Some((i, info)) = self.ast.member_spec_info(m).map(|(i, x)| (i, *x)) else { return };
        self.builder().push_explicit_inst_qualifier(m, inst_loc, qual_nns);
        let pattern = self.ast.instantiated_from(m).unwrap_or(m);
        let n = self.decl_name(m);
        self.check_explicit_inst_scope(pattern, n, true, name_loc);
        let name = self.unqualified_decl_name(m);
        let lexical = self.ctx;
        match (info.kind, declaration) {
            (
                SpecKind::ExplicitSpecialization | SpecKind::ExplicitInstantiationDeclaration,
                true,
            ) => {
                self.record_function_inst_redecl(m, lexical, None, name_loc, ty);
                return;
            }
            (SpecKind::ExplicitSpecialization, false) => {
                let def = self.first_explicit_spec_decl(m, true);
                let note =
                    self.diag(DiagId::note_previous_template_specialization, self.loc_of(def));
                let e = self
                    .diag(DiagId::sema_explicit_inst_after_spec_ignored, name_loc)
                    .arg(name)
                    .with_note(note);
                self.emit(e);
                self.record_function_inst_redecl(m, lexical, None, name_loc, ty);
                return;
            }
            (SpecKind::ExplicitInstantiationDefinition, false) => {
                let note = self.diag(
                    DiagId::note_previous_explicit_instantiation,
                    info.point_of_instantiation,
                );
                let e = self
                    .diag(DiagId::sema_explicit_inst_duplicate, name_loc)
                    .arg(name)
                    .with_note(note);
                self.emit(e);
                return;
            }
            (SpecKind::ExplicitInstantiationDefinition, true) => {
                let note = self.diag(
                    DiagId::note_explicit_instantiation_definition_here,
                    info.point_of_instantiation,
                );
                let e = self
                    .diag(DiagId::sema_explicit_inst_declaration_after_definition, name_loc)
                    .with_note(note);
                self.emit(e);
                return;
            }
            _ => {}
        }
        let kind = if declaration {
            SpecKind::ExplicitInstantiationDeclaration
        } else {
            SpecKind::ExplicitInstantiationDefinition
        };
        self.ast.templates.update_member_spec(i, |x| {
            x.kind = kind;
            x.point_of_instantiation = name_loc;
        });
        // [temp.explicit]/2, spec/ast.md §4.1 (WP-4738): create a written
        // redeclaration in `lexical` so this member explicit instantiation
        // owns its enclosing lexical/written opening without mutating the
        // in-class member `m` or clobbering any earlier `extern template`.
        let anchor = (!declaration).then(|| self.explicit_inst_anchor()).flatten();
        self.record_function_inst_redecl(m, lexical, None, name_loc, ty);
        if !declaration {
            self.module_note_explicit_inst_def(m);
            // [temp.explicit]/10: clang hands the definition to codegen
            // where the explicit instantiation appears.
            if let Some(after) = anchor {
                self.ast.templates.add_explicit_member_inst(after, m);
            }
            self.instantiate_function_definition(m, name_loc);
            // [temp.explicit]/10, [dcl.fct.def.default]/5: an in-class
            // explicitly defaulted or deleted member is already defined on
            // its first declaration (not awaiting a late out-of-line
            // definition; WP-3972).
            let first = self.ast.first(m);
            let in_class_defined = self.ast.decls.function(first).is_some_and(|x| {
                x.spec.defaulted() != kiln_ast::decl::Defaulted::No || x.spec.is_deleted()
            });
            if !in_class_defined && self.ast.definition(m).is_none() {
                self.queue_instantiation(m, name_loc);
                self.ast.templates.add_late_explicit_inst(first);
            }
        }
    }
}

impl Sema<'_, '_> {
    /// `base.template name<targs>` / `base->template name`
    /// ([temp.names]/5): on a type-dependent object a
    /// `CXXDependentScopeMemberExpr`; on any other object the member
    /// access, which must name a member template
    /// ([`Self::act_on_member_template_args`] takes `targs`). Also forms
    /// a dependent member access again at instantiation.
    #[allow(clippy::too_many_arguments, reason = "the parts of a member template-id")]
    pub fn act_on_template_member(
        &mut self,
        base: ExprId,
        name: DeclName,
        targs: Option<ArgListId>,
        template_kw: bool,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        self.act_on_template_member_q(base, None, name, targs, template_kw, loc, op_loc, arrow)
    }

    /// [`Sema::act_on_template_member`] with an optional
    /// nested-name-specifier before the name (`e.N::template f<T>`,
    /// WP-121).
    #[allow(clippy::too_many_arguments, reason = "the operands of a member access")]
    pub fn act_on_template_member_q(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        name: DeclName,
        targs: Option<ArgListId>,
        template_kw: bool,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        self.template_member_in(
            base,
            qual,
            None,
            None,
            name,
            targs,
            (template_kw, false),
            loc,
            op_loc,
            arrow,
        )
    }

    #[allow(clippy::too_many_arguments, reason = "the operands of a member access")]
    pub(crate) fn act_on_template_member_bound(
        &mut self,
        base: ExprId,
        bound_base: Option<DeclId>,
        name: DeclName,
        targs: Option<ArgListId>,
        template_kw: bool,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        self.template_member_in(
            base,
            None,
            bound_base,
            None,
            name,
            targs,
            (template_kw, false),
            loc,
            op_loc,
            arrow,
        )
    }

    /// [`Sema::act_on_template_member_q`] using an already-instantiated
    /// definition-time found set (`TemplateTables::dependent_member_found`;
    /// WP-4869).
    #[allow(clippy::too_many_arguments, reason = "the operands of a member access")]
    pub(crate) fn act_on_template_member_found(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        bound_base: Option<DeclId>,
        found: crate::lookup::Found,
        name: DeclName,
        targs: Option<ArgListId>,
        template_kw: bool,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        self.template_member_in(
            base,
            qual,
            bound_base,
            Some(found),
            name,
            targs,
            (template_kw, false),
            loc,
            op_loc,
            arrow,
        )
    }

    /// [`Sema::act_on_template_member_q`] for a member name the parser
    /// read after `template` (`e.template f`, `e.N::template f<T>`):
    /// without a template argument list a function or variable template
    /// (or a dependent name) is ill-formed ([temp.names]/6, C++26; clang's
    /// `missing_template_arg_list_after_template_kw`, an error by
    /// default). Not re-diagnosed at instantiation.
    #[allow(clippy::too_many_arguments, reason = "the operands of a member access")]
    pub fn act_on_template_kw_member_q(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        name: DeclName,
        targs: Option<ArgListId>,
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        let no_args = targs.is_none();
        self.template_member_in(
            base,
            qual,
            None,
            None,
            name,
            targs,
            (true, no_args),
            loc,
            op_loc,
            arrow,
        )
    }

    /// `(template_kw, no_args)`: `no_args` diagnoses a missing template
    /// argument list ([`Sema::act_on_template_kw_member_q`]).
    #[allow(clippy::too_many_arguments, reason = "the operands of a member access")]
    fn template_member_in(
        &mut self,
        base: ExprId,
        qual: Option<crate::using::Qualifier>,
        bound_base: Option<DeclId>,
        pre_found: Option<crate::lookup::Found>,
        name: DeclName,
        targs: Option<ArgListId>,
        (template_kw, no_args): (bool, bool),
        loc: Loc,
        op_loc: Loc,
        arrow: bool,
    ) -> ExprId {
        if let Some(e) = self.try_dependent_member_q_in(
            base,
            qual,
            name,
            targs,
            template_kw,
            loc,
            arrow,
            pre_found.is_none(),
        ) {
            if let Some(owner) = bound_base {
                self.ast.note_dependent_using_owner(e, owner);
            }
            if let Some(ref pf) = pre_found {
                self.note_dep_member_found_from(e, pf);
            }
            if no_args {
                self.diag_missing_template_arg_list(loc);
            }
            if op_loc != loc {
                let _ = self.ast.templates.member_op_loc.insert(e, op_loc);
            }
            return e;
        }
        let e = self.act_on_member_in_kw(
            base,
            qual,
            bound_base,
            pre_found,
            name,
            template_kw,
            loc,
            op_loc,
            arrow,
        );
        if self.is_err_expr(e) {
            return e;
        }
        if !self.is_member_template_ref(e) {
            if targs.is_none() && !template_kw {
                return e;
            }
            let mut d = self
                .diag(DiagId::sema_template_kw_refers_to_non_template, loc)
                .arg(self.decl_name_str(name));
            let found_member = if self.ast.exprs.get(e).kind()
                == kiln_ast::expr::ExprKind::MemberExpr
            {
                let decl = self.ast.exprs.decl(e);
                let at = self.ast.decls.get(decl).loc();
                d = d.with_note(self.diag(DiagId::note_declared_non_template, at));
                Some(self.ast.exprs.decl_ref_extra(e).and_then(|x| x.found_decl).unwrap_or(decl))
            } else {
                None
            };
            self.emit(d);
            let naming = self.ast.written_refs.take_last_naming(e, e);
            let r = match found_member {
                Some(f) => self.recover_unusable_decl(&[e], loc, f),
                None => self.recover_err(&[e], loc),
            };
            if let Some(naming) = naming {
                self.note_last_naming(r, naming);
            }
            return r;
        }
        if no_args {
            self.diag_missing_template_arg_list(loc);
        }
        match targs {
            Some(l) => self.act_on_member_template_args(e, l),
            None => self.act_on_member_without_template_args(e),
        }
    }

    /// For `e.template name` / `p->template name` on a completed concrete class
    /// object (`qual == None`, after `member_object`), checks whether `name`
    /// resolves in the searched class (`bound_base.unwrap_or(def)`) — or, if
    /// not found there outside template instantiation, in the enclosing lexical
    /// scope, matching clang's `isTemplateName` lookup — unambiguously and
    /// exclusively to non-template declarations (such as a nested non-template
    /// class or a namespace in `s->template old::X<int>::k()`), diagnosing
    /// `sema_template_kw_refers_to_non_template` with
    /// `note_declared_non_template` before `member_access_in` would report a
    /// missing member or type-member error (WP-5530).
    pub(crate) fn diagnose_template_kw_non_template(
        &mut self,
        base: ExprId,
        def: DeclId,
        bound_base: Option<DeclId>,
        name: DeclName,
        loc: Loc,
    ) -> Option<ExprId> {
        let sym = name.as_ident()?;
        // The class `member_access_in` searches and the naming class it records
        // for an unqualified name.
        let search_def = bound_base.unwrap_or(def);
        let is_class_tmpl = |d: DeclId| {
            self.is_member_template_decl(d)
                || (self.kind_of(d) == DeclKind::CXXRecord && self.ast.spec_info(d).is_some())
        };
        // In clang's `isTemplateName` lexical-scope fallback after `.`/`->`,
        // only non-function templates (class, alias, variable, concept, and
        // template template parameters) count as templates; a namespace-scope
        // function template is diagnosed as a non-template.
        let is_lex_tmpl = |d: DeclId| {
            matches!(
                self.kind_of(d),
                DeclKind::ClassTemplate
                    | DeclKind::TypeAliasTemplate
                    | DeclKind::VarTemplate
                    | DeclKind::Concept
                    | DeclKind::TemplateTemplateParm
            ) || (self.kind_of(d) == DeclKind::CXXRecord
                && (self.ast.described_template(self.ast.first(d)).is_some()
                    || self.ast.spec_info(d).is_some()))
        };
        let class_found =
            self.lookup_in_class_dn(search_def, name, crate::lookup::LookupKind::Ordinary);
        let (decl, via, naming) = if !class_found.decls.is_empty() {
            if class_found.ambiguity.is_some()
                || self.placeholder_ambiguity(&class_found.decls)
                || class_found.decls.iter().any(|&d| is_class_tmpl(d))
            {
                return None;
            }
            let d = class_found.decls[0];
            let via = class_found.found.first().copied().unwrap_or(d);
            let via = self.ast.indirect_field_leaf(via).unwrap_or(via);
            let naming = if bound_base.is_some() { def } else { class_found.naming.unwrap_or(def) };
            (d, via, Some(naming))
        } else if self.inst.stack.is_empty() {
            let lex_found = self.lookup_name_unrecorded(sym, crate::lookup::LookupKind::Ordinary);
            if lex_found.decls.is_empty()
                || self.is_ambiguous_lookup(&lex_found)
                || is_lex_tmpl(lex_found.decls[0])
            {
                return None;
            }
            let d = lex_found.decls[0];
            (d, d, None)
        } else {
            return None;
        };
        let at = self.ast.decls.get(decl).loc();
        let d = self
            .diag(DiagId::sema_template_kw_refers_to_non_template, loc)
            .arg(self.decl_name_str(name))
            .with_note(self.diag(DiagId::note_declared_non_template, at));
        self.emit(d);
        let r = self.recover_unusable_decl(&[base], loc, via);
        if let Some(naming) = naming {
            self.note_last_naming(r, naming);
        }
        Some(r)
    }

    /// clang's `missing_template_arg_list_after_template_kw` at the name
    /// after `template` ([temp.names]/6).
    pub fn diag_missing_template_arg_list(&mut self, loc: Loc) {
        let d = self.diag(DiagId::parse_missing_template_arg_list_after_template_kw, loc);
        self.emit(d);
    }

    /// [temp.names]/7.3.2: whether the dependent member access `e`
    /// (`this->f`, `x.f` on an object of type `X<P...>` inside `X`, an unqualified name that lookup in the current
    /// instantiation finds with more than one declaration, so the access
    /// stays dependent) names a member template, so a `<` after it starts
    /// a template argument list without `template` (libstdc++ variant's
    /// `this->emplace<__index>(...)`).
    ///
    /// `qual` is the context the access's nested-name-specifier
    /// nominates (`e.N::f`). The name is then a qualified name whose
    /// lookup context is `N` ([basic.lookup.qual.general]/2), looked up
    /// where it appears unless `N` is dependent and not the current
    /// instantiation (/3): `p->impl::create<U>()` with a type-dependent
    /// `p` and a non-dependent class `impl`, or `this->C::f<int>()` /
    /// `this->B::f<int>()` naming an overloaded member template of the
    /// current instantiation or of a non-dependent base (WP-1530).
    pub fn dependent_member_names_template(&self, e: ExprId, qual: Option<DeclId>) -> bool {
        let n = self.ast.exprs.get(e);
        if n.kind() != kiln_ast::expr::ExprKind::CXXDependentScopeMemberExpr
            || n.aux() & 2 != 0
            || self.ast.templates.expr_targs.get(e).is_some()
        {
            return false;
        }
        if self.ast.templates.expr_nns.get(e).is_some() {
            let Some(q) = qual else { return false };
            let c = self.type_name_qualifier(q);
            if self.kind_of(c) != DeclKind::CXXRecord
                || self.is_dependent_ctx(q)
                || self.is_unentered_dependent_class(c)
            {
                return false;
            }
            let name = self.ast.dependent_member_name(e);
            return self
                .lookup_qualified_dn(c, name, crate::lookup::LookupKind::Ordinary)
                .decls
                .iter()
                .any(|&d| self.is_member_template_decl(d));
        }
        let Some(base) = ExprId::from_raw(n.a()) else { return false };
        let bt = self.ety(base);
        let obj = if n.aux() & 1 != 0 {
            if !self.ast.types.is_pointer(bt) {
                return false;
            }
            self.pointee_sugared(bt)
        } else {
            Some(bt)
        };
        // `X<P...>` written inside `X` names the current instantiation as
        // its injected-class-name does ([temp.dep.type]/1.2).
        let rec = obj.and_then(|o| {
            self.ast.types.as_record(o).or_else(|| self.friend_current_instantiation(o))
        });
        let Some(rec) = rec else { return false };
        let name = self.ast.dependent_member_name(e);
        self.lookup_in_class_dn(rec, name, crate::lookup::LookupKind::Ordinary)
            .decls
            .iter()
            .any(|&d| self.is_member_template_decl(d))
    }

    /// A declaration whose name followed by `<` starts a template
    /// argument list ([temp.names]/7.3.2).
    fn is_member_template_decl(&self, d: DeclId) -> bool {
        matches!(
            self.kind_of(d),
            DeclKind::FunctionTemplate
                | DeclKind::ClassTemplate
                | DeclKind::VarTemplate
                | DeclKind::TypeAliasTemplate
        )
    }

    /// The dependent member access `e` (see
    /// [`Self::dependent_member_names_template`]) with the template
    /// arguments `targs`: formed again, lookup and all, at instantiation.
    pub fn act_on_dependent_member_template_args(&mut self, e: ExprId, targs: ArgListId) -> ExprId {
        let n = self.ast.exprs.get(e);
        let (base, arrow, loc) = (ExprId::from_raw(n.a()), n.aux() & 1 != 0, n.loc());
        let name = self.ast.dependent_member_name(e);
        let op = self.ast.templates.member_op_loc.get(e).copied();
        let nns = self.ast.templates.expr_nns.get(e).copied();
        let begin = self.ast.templates.expr_begin.get(e).copied();
        let x = self.builder().dependent_member(base, arrow, name, false, nns, Some(targs), loc);
        if let Some(op) = op {
            let _ = self.ast.templates.member_op_loc.insert(x, op);
        }
        if let Some(b) = begin {
            let _ = self.ast.templates.expr_begin.insert(x, b);
        }
        x
    }

    /// The member template-id `e<targs>` of the overloaded member access
    /// `e` naming a member function template ([temp.names]/3,
    /// [temp.arg.explicit]): the arguments are recorded for the call.
    /// Dependent arguments make it a dependent member access
    /// (`CXXDependentScopeMemberExpr`, clang's type-dependent
    /// `UnresolvedMemberExpr`) formed again, lookup and all, at
    /// instantiation.
    pub fn act_on_member_template_args(&mut self, e: ExprId, targs: ArgListId) -> ExprId {
        let targs = if self.explicit_args_name_templated(targs)
            && let Some(member) = self.member_overload(e)
            && let Some(overload) = self.ovl.members.get(&member)
        {
            let decls = overload.decls.clone();
            let loc = self.eloc(member);
            self.by_address_fn_args(&decls, targs, loc).unwrap_or(targs)
        } else {
            targs
        };
        let dependent = self
            .ast
            .types
            .arg_list_flags(targs)
            .intersects(kiln_ast::types::TypeFlags::DEPENDENT_INSTANTIATION);
        let dep_var = self.member_overload(e).is_some_and(|x| {
            self.ovl.members.get(&x).is_some_and(|m| {
                self.kind_of(m.decls[0]) == DeclKind::VarTemplate
                    && (self.ast.decls.get(m.decls[0]).has(DeclFlags::DEPENDENT_CTX)
                        || self.ast.types.is_dependent(m.obj_ty))
            })
        });
        if !dependent && !dep_var {
            if let Some(x) = self.member_overload(e)
                && self
                    .ovl
                    .members
                    .get(&x)
                    .is_some_and(|m| self.kind_of(m.decls[0]) == DeclKind::VarTemplate)
            {
                return self.member_var_template_id(x, targs);
            }
            let _ = self.set_member_template_args(e, targs);
            return e;
        }
        let Some(x) = self.member_overload(e) else { return e };
        let Some(m) = self.ovl.members.remove(&x) else { return e };
        let loc = self.ast.exprs.get(x).loc();
        // `p->f<T>` through `operator->` ([over.ref]/1): keep the resolved
        // `operator->` chain on the base (matching clang's
        // `UnresolvedMemberExpr` / `CXXDependentScopeMemberExpr` over
        // `CXXOperatorCallExpr`) so the `->` written-reference row and
        // definition-time member lookup see the resolved pointee class, and
        // each link is rebuilt at instantiation (`rebuild_operator_arrow`).
        // `this->Base::g<T>()` keeps its qualifier: at instantiation `g`
        // is looked up in `Base`, not in the object's class, which may
        // declare a non-template `g` of its own ([basic.lookup.qual]/1;
        // lld's `ObjFile<ELFT>::getObj`).
        self.builder().dependent_member(
            Some(m.base),
            m.arrow,
            m.name,
            false,
            m.nns,
            Some(targs),
            loc,
        )
    }
}
