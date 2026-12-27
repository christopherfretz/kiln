//! Uses of deprecated entities ([dcl.attr.deprecated]/4; spec/sema.md
//! "Deprecation warnings"): clang's `DiagnoseUseOfDecl` availability
//! check, reduced to `[[deprecated]]` / `__attribute__((deprecated))` and
//! clang's `unavailable` (an error, WP-954; suppressed only in an
//! unavailable context).
//!
//! A use is warned (`-Wdeprecated-declarations`) unless it occurs in a
//! deprecated context: inside a deprecated declaration (or a declaration
//! nested in one), or in the decl-specifiers, declarator or initializer
//! of a declaration that is itself deprecated (clang's delayed
//! diagnostics, `ShouldDiagnoseAvailabilityInContext`).
//!
//! Also the deprecated uses of volatile of [depr.volatile.type]
//! (`-Wdeprecated-volatile`): volatile-qualified parameter types, the
//! increment / decrement of a volatile object, the use of the result of
//! an assignment to one, and a volatile structured binding declaration.

use kiln_ast::attr::{AttrKind, AttrNode};
use kiln_ast::decl::{DeclFlags, DeclKind};
use kiln_ast::expr::{BinaryOp, ExprKind};
use kiln_ast::templates::SpecKind;
use kiln_ast::types::TypeView;
use kiln_ast::{AttrId, DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;

use crate::Sema;
use crate::availability::{AvailResult, Verdict};
use crate::declspec::ParamInfo;

impl Sema<'_, '_> {
    /// The availability governing a use of `d` and the declaration it
    /// was found on (the one the note names), when the use is diagnosed
    /// (deprecated or unavailable): `d`'s own (clang
    /// `Decl::getAvailability`, [`Sema::availability_verdict`]); when `d`
    /// is available, an enumerator's enumeration's, or the class or
    /// enumeration a typedef or alias names (clang
    /// `ShouldDiagnoseAvailabilityOfDecl`).
    fn deprecation_of(&mut self, d: DeclId) -> Option<(Verdict, DeclId)> {
        let v = self.availability_verdict(d);
        let (v, owner) = if v.result == AvailResult::Available {
            match self.kind_of(d) {
                DeclKind::EnumConstant => {
                    let e = self.ast.decls.get(d).ctx()?;
                    if self.kind_of(e) != DeclKind::Enum {
                        return None;
                    }
                    (self.availability_verdict(e), e)
                }
                DeclKind::Typedef | DeclKind::TypeAlias => {
                    let u = self.ast.decls.typedef(d)?.underlying;
                    let tag = self.ast.types.as_record(u).or_else(|| self.ast.types.as_enum(u))?;
                    let tag = self.ast.latest(tag);
                    (self.availability_verdict(tag), tag)
                }
                _ => return None,
            }
        } else {
            (v, d)
        };
        (v.result >= AvailResult::Deprecated).then_some((v, owner))
    }

    /// `d`'s own `kind` attribute (`deprecated` or `unavailable`; clang
    /// `Decl::isDeprecated` / `isUnavailable`). A class template
    /// specialization not yet instantiated has its template pattern's:
    /// clang's `CheckTemplateIdType` instantiates the pattern's
    /// attributes onto it before diagnosing the use.
    pub(crate) fn own_avail(&self, d: DeclId, kind: AttrKind) -> Option<AttrId> {
        if self.kind_of(d) == DeclKind::Namespace || self.ast.class_keeps_own_attrs(d) {
            // Not inherited by a reopening (`act_on_namespace_attrs`), nor
            // by a later declaration of an explicit or partial
            // specialization of a class template (WP-5800).
            let l = self.ast.latest(d);
            return self
                .ast
                .lists
                .iter::<AttrId>(self.ast.attrs.of_decl(l))
                .find(|&a| self.ast.attrs.get(a).kind == kind);
        }
        if let Some(a) = self.find_attr(self.ast.latest(d), kind) {
            return Some(a);
        }
        let from = self.avail_pattern(d)?;
        // A variable template specialization has those of the first
        // declaration of its pattern (`Ast::var_spec_attr_decls`; a member
        // template's out-of-line definition comes too late for a use).
        let from = if self.ast.decls.var(from).is_some() {
            self.ast.first(from)
        } else {
            self.ast.latest(from)
        };
        self.find_attr(from, kind)
    }

    /// The declaration whose attributes `d` has when it has none of its
    /// own: a specialization's template pattern, whose attributes clang
    /// instantiates onto it.
    pub(crate) fn avail_pattern(&self, d: DeclId) -> Option<DeclId> {
        if self.kind_of(d) == DeclKind::EnumConstant {
            // An enumerator of a member enumeration of a class template
            // specialization has its pattern's (clang `InstantiateAttrs` in
            // `TemplateDeclInstantiator::VisitEnumConstantDecl`; WP-1552).
            return self.ast.instantiated_from(d);
        }
        if self.ast.decls.var(d).is_some() {
            // An implicit or explicitly instantiated variable template
            // specialization has its pattern's (the primary template's
            // variable or the partial specialization it was instantiated
            // from; clang `InstantiateAttrs` in
            // `BuildVariableInstantiation`).
            let (_, info) = self.ast.spec_info(d)?;
            if matches!(info.kind, SpecKind::Undeclared | SpecKind::ExplicitSpecialization)
                || info.from == d
            {
                return None;
            }
            return Some(info.from);
        }
        self.ast.decls.record(d)?;
        let (_, info) = self.ast.spec_info(d)?;
        if info.kind != SpecKind::Undeclared {
            return None;
        }
        self.pattern_of(info.template)
    }

    /// Whether `d` is a `Friend` declaration whose befriended function or
    /// function template failed semantic validation (`DeclFlags::INVALID`),
    /// where clang's `ActOnFriendFunctionDecl` returns null and discards
    /// delayed availability diagnostics rather than evaluating them in the
    /// enclosing namespace.
    pub fn is_invalid_friend_decl(&self, d: DeclId) -> bool {
        if self.kind_of(d) != DeclKind::Friend {
            return false;
        }
        let kiln_ast::decl::FriendTarget::Decl(t) = self.ast.decls.friend_target(d) else {
            return false;
        };
        let target = self.pattern_of(t).unwrap_or(t);
        self.is_invalid_decl(target)
    }

    /// Unwraps `ctx` to the semantic declaration whose availability and
    /// enclosing semantic contexts govern uses in its decl-specifiers and
    /// declarator (clang `ShouldDiagnoseAvailabilityInContext`).
    ///
    /// A friend function or friend function template is wrapped in a `Friend`
    /// node whose context is the lexical befriending class, whereas the friend
    /// itself lives in its semantic context (the enclosing namespace or, for a
    /// qualified member friend, the befriended class). Invalid friend
    /// declarations, friend type declarations, and friend class template
    /// declarations remain in the befriending class. A template declaration's
    /// availability attributes sit on its pattern.
    fn avail_context_start(&self, ctx: DeclId) -> DeclId {
        let mut d = ctx;
        if self.kind_of(d) == DeclKind::Friend
            && !self.is_invalid_friend_decl(d)
            && let kiln_ast::decl::FriendTarget::Decl(t) = self.ast.decls.friend_target(d)
            && (self.kind_of(t).is_function() || self.kind_of(t) == DeclKind::FunctionTemplate)
        {
            d = t;
        }
        if matches!(
            self.kind_of(d),
            DeclKind::FunctionTemplate
                | DeclKind::ClassTemplate
                | DeclKind::VarTemplate
                | DeclKind::TypeAliasTemplate
        ) && let Some(p) = self.pattern_of(d)
        {
            d = p;
        }
        d
    }

    /// Whether `ctx` or a context enclosing it is unavailable (`unavail`)
    /// or either deprecated or unavailable: a deprecated use there is not
    /// warned, an unavailable one only in an unavailable context (clang
    /// `ShouldDiagnoseAvailabilityInContext`, which walks the semantic
    /// contexts).
    fn in_avail_context(&mut self, ctx: DeclId, unavail: bool) -> bool {
        let mut cur = Some(self.avail_context_start(ctx));
        for _ in 0..256 {
            let Some(x) = cur else { return false };
            let check = self.pattern_of(x).unwrap_or(x);
            let r = self.availability_verdict(check).result;
            let hit =
                if unavail { r == AvailResult::Unavailable } else { r >= AvailResult::Deprecated };
            if hit {
                return true;
            }
            cur = self.ast.decls.get(x).ctx();
        }
        false
    }

    /// How a declaration names itself in a diagnostic (clang
    /// `getNameForDiagnostic`): a template specialization prints its
    /// template arguments, `f<int>`, `X<int *, int>`, `v<long>`.
    pub(crate) fn name_for_diagnostic(&self, d: DeclId) -> String {
        let mut name = self.decl_name(d);
        if let Some((_, i)) = self.ast.spec_info(d) {
            let names = crate::names::sema_names(self);
            let types = &self.ast.types;
            if self.ast.decls.record(d).is_some() {
                kiln_ast::types::write_arg_list_scoped_of(
                    types,
                    &names,
                    d,
                    i.print_args,
                    &mut name,
                );
            } else if self.ast.decls.var(d).is_some() {
                // clang `VarTemplateSpecializationDecl::getNameForDiagnostic`:
                // canonical, without trailing defaulted arguments, even
                // for an explicit specialization written with a typedef
                // (`g<L *>` is `'g<long *>'`).
                let args = types.canonical_args(i.print_args);
                kiln_ast::types::write_arg_list_scoped_of(types, &names, d, args, &mut name);
            } else if self.ast.decls.function(d).is_some() {
                // clang's function template specialization keeps the
                // canonical arguments (`CanonicalBuilder`); the deduced
                // ones carry the call arguments' sugar.
                let args = types.canonical_args(i.args);
                let names = names.typed_args_of(d);
                kiln_ast::types::write_arg_list_scoped_of(types, &names, d, args, &mut name);
            }
        } else if let Some((_, i)) = self.ast.partial_spec_info(d) {
            // clang `ClassTemplatePartialSpecializationDecl::getNameForDiagnostic`
            // / `VarTemplatePartialSpecializationDecl::getNameForDiagnostic`:
            // prints the specialization's arguments as written (preserving
            // typedefs, qualifiers, written expressions, and omitting defaults),
            // falling back to the converted arguments.
            let names = crate::names::sema_names(self);
            let args = self.ast.templates.args_as_written(d).unwrap_or(i.args);
            kiln_ast::types::write_arg_list(&self.ast.types, &names, args, &mut name);
        }
        name
    }

    /// `[[deprecated]]` ([dcl.attr.deprecated]/4): warns a use of `d` at
    /// `loc`, naming `d`; the note names the declaration the attribute is
    /// on. Inside a declaration's delay point (its decl-specifiers and
    /// declarator, at parse time) the warning waits for the declaration
    /// ([`Sema::flush_delayed_deprecations`]).
    pub(crate) fn diagnose_deprecated(&mut self, d: DeclId, loc: Loc) {
        // A use reads the declaration of what it names (spec/ast.md
        // §18.14.11, WP-5062).
        self.probe_named_extent(d);
        // [basic.link]/15: in a module interface, a use may make its
        // declaration an exposure (`modules/exposure.rs`).
        self.module_note_use(d, loc);
        // clang's `DiagnoseUseOfDecl` reports a specialization's held-back
        // substitution warnings first (spec/sema-templates.md §5.7).
        self.emit_suppressed_diags(d, loc);
        self.diagnose_if_use(d, loc);
        self.warn_deprecated_use(d, loc);
    }

    /// The `[[deprecated]]` part of [`Sema::diagnose_deprecated`] alone:
    /// for a constructor selected by overload resolution (clang
    /// `PerformConstructorInitialization`'s `DiagnoseUseOfDecl`), whose
    /// `diagnose_if` conditions the call checks with its arguments.
    pub(crate) fn warn_deprecated_use(&mut self, d: DeclId, loc: Loc) {
        if let Some((v, owner)) = self.deprecation_of(d) {
            self.warn_availability(d, v, owner, None, loc);
        }
        self.warn_used_but_marked_unused(d, loc);
    }

    /// Whether `d` (or, for an instantiated specialization, its template
    /// pattern) carries attribute `kind` (GNU `unused` or C++17
    /// `maybe_unused`).
    fn has_unused_attr(&self, d: DeclId, kind: AttrKind) -> bool {
        self.own_avail(d, kind).is_some()
            || (self
                .ast
                .spec_info(d)
                .is_none_or(|(_, info)| info.kind != SpecKind::ExplicitSpecialization)
                && self
                    .ast
                    .instantiated_from(d)
                    .is_some_and(|from| self.find_attr(self.ast.latest(from), kind).is_some()))
    }

    /// `-Wused-but-marked-unused` (clang `DiagnoseUseOfDecl`, WP-4162): warns
    /// when a declaration marked with GNU `unused` (`__attribute__((unused))`,
    /// `[[gnu::unused]]`) or `#pragma unused` (`AttrKind::UNUSED`, not C++17
    /// `[[maybe_unused]]` which is `AttrKind::MAYBE_UNUSED`) is referenced.
    ///
    /// Suppressed when the immediate enclosing function (`self.func`) is itself
    /// marked `unused` or `maybe_unused`, matching clang's
    /// `getCurFunctionDecl()->hasAttr<UnusedAttr>()` check; nested lambdas and
    /// local-class member functions have their own `FnState` and still warn.
    pub(crate) fn warn_used_but_marked_unused(&mut self, d: DeclId, loc: Loc) {
        if !self.diags.is_enabled(DiagId::sema_used_but_marked_unused) {
            return;
        }
        if let Some(cur_fn) = self.func.as_ref().map(|f| f.decl)
            && (self.has_unused_attr(cur_fn, AttrKind::UNUSED)
                || self.has_unused_attr(cur_fn, AttrKind::MAYBE_UNUSED))
        {
            return;
        }
        if !self.has_unused_attr(d, AttrKind::UNUSED) {
            return;
        }
        let name = self.name_for_diagnostic(d);
        if name.is_empty() {
            return;
        }
        let msg = self.diag(DiagId::sema_used_but_marked_unused, loc).arg(name).per_instantiation();
        self.emit(msg);
    }

    /// An alias template-id names its pattern even when the aliased type is
    /// cached. Clang 19 diagnoses the alias inside its substitution frame,
    /// and Clang 22 opens the frame afterwards.
    pub(crate) fn warn_alias_template_availability(
        &mut self,
        tmpl: DeclId,
        pattern: DeclId,
        loc: Loc,
    ) {
        if !self.ast.decls.get(pattern).has(DeclFlags::HAS_ATTRS) {
            return;
        }
        let verdict = self.availability_verdict(pattern);
        if verdict.result < AvailResult::Deprecated {
            return;
        }
        if self.clang_compat >= 22 || self.delay_alias_availability() {
            self.warn_availability(pattern, verdict, pattern, None, loc);
        } else if self.push_inst_frame(
            crate::templ::stack::FrameKind::AliasTemplate,
            pattern,
            tmpl,
            loc,
        ) {
            self.warn_availability(pattern, verdict, pattern, None, loc);
            self.pop_inst_frame();
        }
    }

    /// True if `self.ctx` equals `target` directly or after unwrapping any
    /// enclosing lambda call operators and closure classes: Clang's
    /// `DelayedDiagnostics` remains active across a lambda expression inside a
    /// declaration or variable initializer, whereas entering a non-lambda class
    /// or function body pushes an undelayed state.
    fn ctx_in_depr_scope(&self, target: DeclId) -> bool {
        let mut ctx = self.ctx;
        if ctx == target {
            return true;
        }
        for _ in 0..256 {
            if self.is_lambda_call_op(ctx) {
                let Some(closure) = self.ast.decls.get(ctx).ctx() else { break };
                let Some(parent) = self.ast.decls.get(closure).ctx() else { break };
                ctx = parent;
            } else if self.ast.decls.record(ctx).is_some_and(|r| r.lambda.is_some()) {
                let Some(parent) = self.ast.decls.get(ctx).ctx() else { break };
                ctx = parent;
            } else {
                break;
            }
            if ctx == target {
                return true;
            }
        }
        false
    }

    /// The variable whose initializer is currently active when `self.ctx` is
    /// still within that initializer (directly or inside nested lambdas), not
    /// inside a non-lambda local class or member function defined within it.
    /// Checks the innermost initializer delay point first (which also covers
    /// in-place static member initializers without setting `self.depr_init`
    /// for module exposure), falling back to `self.depr_init` when a variable
    /// has no explicit initializer delay point.
    pub(crate) fn active_depr_init(&self) -> Option<DeclId> {
        if let Some(&(point, _, v)) = self.depr_points.iter().rev().find(|&&(_, _, v)| v.is_some())
        {
            return self.ctx_in_depr_scope(point).then_some(v).flatten();
        }
        let v = self.depr_init?;
        let vctx = self.ast.decls.get(v).ctx().unwrap_or(self.ast.tu);
        self.ctx_in_depr_scope(vctx).then_some(v)
    }

    /// Translation-unit and namespace-scope alias templates stay in the
    /// caller's declaration context (clang's `CheckTemplateIdType` enters a
    /// new `ContextRAII` whenever `!Alias->getDeclContext()->isFileContext()`,
    /// where `isFileContext` is `TranslationUnit | Namespace` only — not
    /// `LinkageSpec`, `Export`, or class contexts), and
    /// `BuildVariableInstantiation` (`VarTemplateInstantiation`) also stays
    /// in the caller's declaration context without pushing an undelayed
    /// state, so only frames of those kinds inherit an active delay point.
    pub(crate) fn only_delayable_frames(&self) -> bool {
        self.inst.stack.frames.iter().all(|f| {
            (f.kind == crate::templ::stack::FrameKind::AliasTemplate
                && matches!(
                    self.kind_of(self.ast.decls.get(f.template).ctx().unwrap_or(self.ast.tu)),
                    DeclKind::TranslationUnit | DeclKind::Namespace
                ))
                || f.kind == crate::templ::stack::FrameKind::VarTemplateInstantiation
        })
    }

    /// The context that opened the active deprecation delay point, unwrapping
    /// any qualified declarator scopes entered while parsing the declarator
    /// suffix (`friend void Other::dep_mf(Old*);`, `void Other::dep_mf(Old*)`).
    fn depr_delay_ctx(&self) -> DeclId {
        let mut cur = self.ctx;
        for r in self.declarator_records.iter().rev() {
            if r.ctx == cur {
                cur = r.saved_ctx;
            } else {
                break;
            }
        }
        cur
    }

    fn delay_alias_availability(&self) -> bool {
        if self.trap_now().is_some() || !self.only_delayable_frames() {
            return false;
        }
        let Some(&(point, delay_in_fn, _)) = self.depr_points.last() else {
            return false;
        };
        // A qualified declarator (`friend void Other::dep_mf(Old*);`) enters
        // its qualifier's scope; the delay point is the enclosing one (WP-4848).
        if !self.ctx_in_depr_scope(point) && self.depr_delay_ctx() != point {
            return false;
        }
        delay_in_fn || !self.kind_of(self.ctx).is_function() || self.active_depr_init().is_some()
    }

    /// [`Sema::warn_deprecated_use`] of member function template `t`
    /// named by an overloaded operator call (clang `CreateFunctionRefExpr`
    /// calls `DiagnoseUseOfDecl` on the found template and then on the
    /// specialization): the template is deprecated when its pattern is,
    /// and the note is at the template itself (clang 19 and 22 warn
    /// `'operator()'` and `'operator()<int>'` for a generic lambda).
    pub(crate) fn warn_deprecated_template_use(&mut self, t: DeclId, loc: Loc) {
        let Some(pattern) = self.pattern_of(t) else { return };
        let Some((v, _)) = self.deprecation_of(pattern) else { return };
        let at = self.ast.decls.get(t).loc();
        self.warn_availability(t, v, t, Some(at), loc);
    }

    /// The warning of a use at `loc` of `d`, whose availability `v` is
    /// `owner`'s; a deprecation's note at `note_at`, if given.
    fn warn_availability(
        &mut self,
        d: DeclId,
        v: Verdict,
        owner: DeclId,
        note_at: Option<Loc>,
        loc: Loc,
    ) {
        if self.key_scopes.replaying_alias_root.is_some() {
            return;
        }
        // An alias's type-id can reference an unavailable entity in a
        // context that suppresses the diagnostic. Check again at each use,
        // including when this substitution is nested in another alias.
        let mut in_alias_frame = false;
        for frame in &mut self.inst.stack.frames {
            if frame.kind == crate::templ::stack::FrameKind::AliasTemplate {
                frame.availability_checked = true;
                in_alias_frame = true;
            }
        }
        let unavail = v.result == AvailResult::Unavailable;
        let name = self.name_for_diagnostic(d);
        let text = v.text;
        let (plain, with_msg) = if unavail {
            (DiagId::sema_unavailable, DiagId::sema_unavailable_msg)
        } else {
            (DiagId::sema_deprecated, DiagId::sema_deprecated_msg)
        };
        let msg = match text {
            Some(t) => self.diag(with_msg, loc).arg(name).arg(t),
            None => self.diag(plain, loc).arg(name),
        };
        // clang `DoEmitAvailabilityWarning`: the note is at the
        // declaration the use found (its latest redeclaration, or the
        // one that wrote an inherited `availability`); a deprecation's at
        // its `deprecated` attribute when it has one.
        let deprecated_at = if unavail {
            None
        } else {
            note_at.or_else(|| {
                self.own_avail(owner, AttrKind::DEPRECATED).map(|a| self.ast.attrs.get(a).loc)
            })
        };
        let at = match deprecated_at {
            Some(at) => at,
            None => self.availability_note_loc(owner),
        };
        let note = if unavail {
            self.diag(DiagId::note_marked_unavailable, at)
        } else {
            self.diag(DiagId::note_marked_deprecated, at)
        };
        let mut msg = msg.with_note(note.arg(self.name_for_diagnostic(owner)));
        if note_at.is_some() || in_alias_frame {
            // The template's warning shares the specialization's id and
            // location, and alias-template substitutions share the alias's
            // `using` location across uses and repeated occurrences; each
            // prints (WP-4835).
            msg = msg.allow_duplicate();
        }
        if self.kind_of(d) == DeclKind::TypeAlias && self.ast.described_template(d).is_some() {
            msg = msg.per_instantiation();
        }
        if self.delay_alias_availability() {
            let level = self.depr_points.len();
            let seq = self.next_delayed_seq();
            self.delayed_deprecations.push((level, msg, unavail, seq));
            return;
        }
        if self.in_avail_context(self.ctx, unavail)
            || (self.only_delayable_frames() && self.in_depr_init_context(unavail))
        {
            return;
        }
        self.emit(msg);
    }

    /// The attribute-specifier-seq of namespace definition `ns`
    /// ([namespace.def]/1, [dcl.attr.grammar]/5). It belongs to this
    /// definition only: a reopening neither inherits nor adds to it, and a
    /// name lookup finding the namespace names its latest definition
    /// (clang merges no namespace attributes), so `[[deprecated]]` warns
    /// only while that definition is the latest. On an unnamed namespace
    /// `[[deprecated]]` is ignored with a warning, as clang does.
    /// Attributes whose subject excludes namespaces (such as
    /// `maybe_unused`, `unused`, `nodiscard`, `weak`) are diagnosed with
    /// clang's wording and dropped (WP-4169).
    pub fn act_on_namespace_attrs(&mut self, ns: DeclId, attrs: &[AttrId]) {
        let mut attrs = attrs.to_vec();
        self.add_pragma_attrs(ns, &mut attrs);
        if attrs.is_empty() {
            return;
        }
        self.take_annotations(ns, &mut attrs);
        self.check_alignas_subject(ns, &mut attrs);
        self.check_init_priority(ns, &mut attrs);
        self.check_ctor_dtor_attrs(ns, &mut attrs);
        self.check_cleanup_attrs(ns, &mut attrs);
        self.check_internal_linkage_attrs(ns, &mut attrs);
        self.check_tls_model_attrs(ns, &mut attrs);
        self.check_code_model_attrs(ns, &mut attrs);
        self.check_error_attrs(ns, &mut attrs);
        self.check_triaged_attrs(ns, &mut attrs);
        self.check_visibility_attrs(ns, &mut attrs);
        if attrs.iter().any(|&a| self.ast.attrs.get(a).kind == AttrKind::VISIBILITY) {
            self.push_namespace_visibility(ns);
        }
        self.check_fmv_attrs(ns, &mut attrs);
        let mut kept = Vec::with_capacity(attrs.len());
        for &a in &attrs {
            let attr = *self.ast.attrs.get(a);
            if attr.kind == AttrKind::DEPRECATED && self.ast.decls.get(ns).name().is_empty() {
                let d = self.diag(DiagId::sema_deprecated_anonymous_namespace, attr.loc);
                self.emit(d);
                continue;
            }
            // `abi_tag` applies to an inline, named namespace (an inline
            // one reopened without `inline` included); clang ignores it
            // elsewhere with a warning, "non-inline" before "anonymous"
            // (spec/abi.md §8.15). Without arguments it tags with the
            // namespace's name (clang `handleAbiTagAttr`).
            if attr.kind == AttrKind::ABI_TAG {
                let name = self.ast.decls.get(ns).name();
                let inline = self
                    .ast
                    .decls
                    .namespace(self.ast.first(ns))
                    .is_some_and(kiln_ast::decl::NamespaceData::is_inline);
                if name.is_empty() || !inline {
                    let d =
                        self.diag(DiagId::sema_abi_tag_namespace, attr.loc).arg(u32::from(inline));
                    self.emit(d);
                    continue;
                }
                if attr.b != 0
                    && let Some(sym) = name.as_ident()
                {
                    let tagged = AttrNode { a: sym.index(), b: 0, ..attr };
                    kept.push(self.ast.attrs.push(tagged));
                    continue;
                }
                kept.push(a);
                continue;
            }
            if attr.kind == AttrKind::AVAILABILITY {
                if self.check_availability_subject(DeclKind::Namespace, attr) {
                    kept.push(a);
                }
                continue;
            }
            if self.check_namespace_attr(ns, a, attr) {
                kept.push(a);
            }
        }
        self.merge_availability_attrs(ns, &mut kept);
        if !kept.is_empty() {
            self.ast.attrs.mark_checked(&kept);
            let _ = self.builder().attach_attrs(ns, &kept);
        }
    }

    /// Namespace `ns` named at `loc` by a nested-name-specifier, a
    /// using-directive or a namespace-alias-definition: a use
    /// ([dcl.attr.deprecated]/4). A namespace alias is not: clang warns
    /// only where the alias is defined.
    pub fn act_on_namespace_name_use(&mut self, ns: DeclId, loc: Loc) {
        if self.kind_of(ns) == DeclKind::Namespace {
            self.diagnose_deprecated(ns, loc);
        }
    }

    /// The nested-name-specifier component `n` just formed, its `::` at
    /// `cc`: a namespace it names is used there, and so is a typedef or
    /// alias written as the component (clang's
    /// `BuildCXXNestedNameSpecifier` diagnoses both at the `::`). One
    /// named through a using-declaration is not diagnosed (clang checks
    /// the shadow). Every typedef or alias in the written type's sugar
    /// chain has its declaration extent read
    /// ([`Sema::probe_named_extent`]). A class or enumeration written as
    /// the component is not diagnosed here; clang warns for a deprecated
    /// one (WP-5112).
    pub fn act_on_nns_component_use(&mut self, n: kiln_ast::ids::NnsId, cc: Loc) {
        match self.ast.types.nns_view(n) {
            kiln_ast::types::Nns::Namespace { ns, .. } => self.act_on_namespace_name_use(ns, cc),
            kiln_ast::types::Nns::Type { ty, .. } => {
                let shadowed = self.nns_shadowed_typedef.take();
                let mut written = true;
                let mut t = ty;
                for _ in 0..64 {
                    match self.ast.types.view(t.ty()) {
                        TypeView::Typedef { decl, underlying } => {
                            #[cfg(debug_assertions)]
                            let skip = self.key_scopes.fault_skip_nns_probe;
                            #[cfg(not(debug_assertions))]
                            let skip = false;
                            if !skip {
                                if written && shadowed != Some(decl) {
                                    self.diagnose_type_name_use(decl, cc, false);
                                } else {
                                    self.probe_named_extent(decl);
                                }
                            }
                            written = false;
                            t = underlying;
                        }
                        TypeView::Elaborated { named, .. } => t = named,
                        TypeView::Using { underlying, .. } => {
                            written = false;
                            t = underlying;
                        }
                        _ => break,
                    }
                }
            }
            _ => {}
        }
    }

    /// A type-name or elaborated-type-specifier naming `d` at `loc`: a
    /// class, enumeration, typedef or alias is a use (a template name is
    /// not; its specialization is, [`Sema::diagnose_template_id_use`]).
    ///
    /// Suppresses availability diagnostics when `injected_class_name` is true:
    /// in clang, an injected-class-name is an implicit member declaration with
    /// no availability attributes of its own, so `friend void f(DS*);` inside a
    /// `[[deprecated]]` class `DS` does not warn on `DS` while `::DS` does.
    pub(crate) fn diagnose_type_name_use(
        &mut self,
        d: DeclId,
        loc: Loc,
        injected_class_name: bool,
    ) {
        if matches!(
            self.kind_of(d),
            DeclKind::CXXRecord
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::Enum
                | DeclKind::Typedef
                | DeclKind::TypeAlias
        ) {
            if injected_class_name {
                self.module_note_use(d, loc);
                self.emit_suppressed_diags(d, loc);
                self.diagnose_if_use(d, loc);
                self.warn_used_but_marked_unused(d, loc);
            } else {
                self.diagnose_deprecated(d, loc);
            }
        }
    }

    /// A template-id naming class template specialization `spec`, with
    /// the template name at `loc` (clang `CheckTemplateIdType`), also
    /// when re-formed by substitution. Copies `deprecated`/`unavailable`
    /// from the primary template onto an undeclared specialization before
    /// diagnosing (clang `InstantiateAttrsForDecl`), so a later implicit
    /// or explicit instantiation matching a plain partial specialization
    /// retains it, while a specialization first formed by an explicit
    /// instantiation matching a plain partial does not acquire it.
    pub(crate) fn diagnose_template_id_use(&mut self, spec: DeclId, loc: Loc) {
        if let Some((_, info)) = self.ast.spec_info(spec)
            && info.kind == SpecKind::Undeclared
        {
            self.inherit_primary_avail_attrs(spec, info.template);
        }
        self.diagnose_deprecated(spec, loc);
    }

    /// clang 22's diagnostic of class template specialization `spec`,
    /// just implicitly instantiated at `poi`: its `availability`
    /// attributes (or `deprecated`/`unavailable` from a partial
    /// specialization or out-of-line member class template definition)
    /// arrive with the definition (`InstantiateClass`), so a
    /// specialization the template-id found available (no `deprecated`
    /// or `unavailable` of the primary template) is diagnosed at the
    /// point of instantiation (the variable, the expression, the base
    /// specifier) when they make it deprecated or unavailable. clang 19
    /// has no such diagnostic: only a later template-id naming the
    /// instantiated specialization reports it.
    pub(crate) fn diagnose_instantiated_availability(&mut self, spec: DeclId, poi: Loc) {
        if self.clang_compat < 22 {
            return;
        }
        if let Some((v, owner)) = self.deprecation_of(spec) {
            self.warn_availability(spec, v, owner, None, poi);
        }
    }

    /// Opens a deprecation delay point (clang's `ParsingDeclRAIIObject`):
    /// deprecation warnings until the matching
    /// [`Sema::end_delayed_deprecation_to`] wait for the declaration they
    /// belong to. Returns the level to close to. Every access delay point
    /// ([`Sema::begin_delayed_access`]) is one too; the parser opens one
    /// alone around a member-declaration's decl-specifiers and first
    /// declarator.
    pub fn begin_delayed_deprecation(&mut self) -> usize {
        self.begin_delayed_deprecation_with(false)
    }

    /// Like [`Sema::begin_delayed_deprecation`], also delaying when `self.ctx`
    /// is a function if `delay_in_fn` is true (keyword-started block-scope
    /// declarations).
    pub fn begin_delayed_deprecation_with(&mut self, delay_in_fn: bool) -> usize {
        let level = self.depr_points.len();
        self.depr_points.push((self.ctx, delay_in_fn, None));
        level
    }

    /// Opens a deprecation delay point for an in-place variable or static
    /// member initializer belonging to `var`, delaying even in function scope
    /// and inside nested lambdas without modifying `self.depr_init`.
    pub fn begin_delayed_init_deprecation(&mut self, var: Option<DeclId>) -> usize {
        let level = self.depr_points.len();
        self.depr_points.push((self.ctx, true, var));
        level
    }

    /// Watermark into `delayed_deprecations` for
    /// [`Sema::discard_delayed_deprecations_since`].
    pub fn delayed_deprecation_mark(&self) -> usize {
        self.delayed_deprecations.len()
    }

    /// Drops delayed availability diagnostics recorded since `mark` without
    /// altering open delay points, delayed access checks, or module exposure
    /// tracking (clang's `SuppressAccessChecks` around a declarator).
    pub fn discard_delayed_deprecations_since(&mut self, mark: usize) {
        self.delayed_deprecations.truncate(mark.min(self.delayed_deprecations.len()));
    }

    /// Drops delayed availability diagnostics held at the innermost open
    /// deprecation delay point without altering delayed access checks or
    /// module exposure tracking (clang's uncompleted `ParsingDeclRAIIObject`
    /// for an alias template declaration).
    pub fn discard_top_delayed_deprecations(&mut self) {
        let Some(top) = self.depr_points.len().checked_sub(1) else {
            return;
        };
        let keep = self.delayed_deprecations.iter().take_while(|&&(l, ..)| l <= top).count();
        self.delayed_deprecations.truncate(keep);
    }

    /// Closes the deprecation delay points opened above `level` for
    /// declaration `decl` (`None`: the current context); none if they
    /// were already closed.
    pub fn end_delayed_deprecation_to(&mut self, level: usize, decl: Option<DeclId>) {
        while self.depr_points.len() > level {
            let l = self.depr_points.len();
            let popped = self.depr_points.pop();
            let check_outer_init = popped.is_none_or(|(_, _, v)| v.is_none());
            self.flush_delayed_deprecations(l, decl, check_outer_init);
        }
        self.module_drop_declarator_uses(level);
    }

    /// Closes and discards deprecation delay points opened above `level`
    /// (clang's `ParsingDeclRAIIObject::abort()`, e.g. when a template
    /// head belongs to an alias template whose declaration never
    /// completes the template-head delay pool).
    pub fn drop_delayed_deprecations_to(&mut self, level: usize) {
        let popped = self.depr_points.len().saturating_sub(level);
        if popped > 0 {
            self.pop_delayed_deprecations(popped, true);
        }
    }

    /// Closes the innermost `n` deprecation delay points without
    /// emitting: `drop` discards their warnings (clang's
    /// `PopParsingDeclaration` with no declaration); otherwise they join
    /// the enclosing point, or are emitted now when there is none
    /// (clang's `redelay`).
    pub(crate) fn pop_delayed_deprecations(&mut self, n: usize, drop: bool) {
        let level = self.depr_points.len().saturating_sub(n);
        self.depr_points.truncate(level);
        self.module_drop_declarator_uses(level);
        if drop {
            let keep = self.delayed_deprecations.iter().take_while(|&&(l, ..)| l <= level).count();
            self.delayed_deprecations.truncate(keep);
        } else if level == 0 {
            self.flush_delayed_deprecations(1, None, true);
        } else {
            for (l, ..) in &mut self.delayed_deprecations {
                *l = (*l).min(level);
            }
        }
    }

    /// Sets the static data member whose in-class initializer is being parsed
    /// so deprecation/availability warnings in the initializer are suppressed
    /// when the member is deprecated or unavailable, without making the member
    /// a module-exposure owner ([basic.link]/15.1.2).
    pub fn enter_member_depr_init(&mut self, v: Option<DeclId>) -> Option<DeclId> {
        std::mem::replace(&mut self.member_depr_init, v)
    }

    /// Restores the enclosing member deprecation initializer context.
    pub fn exit_member_depr_init(&mut self, prev: Option<DeclId>) {
        self.member_depr_init = prev;
    }

    fn in_depr_init_context(&mut self, unavail: bool) -> bool {
        self.active_depr_init().is_some_and(|v| self.in_avail_context(v, unavail))
            || self.member_depr_init.is_some_and(|v| self.in_avail_context(v, unavail))
    }

    /// Drains the deprecation warnings held at `level` and above (with
    /// their recording sequence numbers), or returns empty if `decl` is
    /// an invalid friend declaration.
    pub(crate) fn take_delayed_deprecations(
        &mut self,
        level: usize,
        decl: Option<DeclId>,
    ) -> Vec<(Diag, bool, u64)> {
        let Some(start) = self.delayed_deprecations.iter().position(|&(l, ..)| l >= level) else {
            return Vec::new();
        };
        let held: Vec<(Diag, bool, u64)> =
            self.delayed_deprecations.drain(start..).map(|(_, d, u, s)| (d, u, s)).collect();
        if decl.is_some_and(|d| self.is_invalid_friend_decl(d)) { Vec::new() } else { held }
    }

    /// Emits one previously delayed deprecation warning unless suppressed by
    /// `at` (or an outer initializer context when `check_outer_init`).
    pub(crate) fn emit_delayed_deprecation(
        &mut self,
        d: Diag,
        unavail: bool,
        at: DeclId,
        check_outer_init: bool,
    ) {
        if self.in_avail_context(at, unavail)
            || (check_outer_init && self.in_depr_init_context(unavail))
        {
            return;
        }
        self.emit(d);
    }

    /// Emits the deprecation warnings held at `level` and above for
    /// declaration `decl`, unless `decl` (or, with none, the current
    /// context) is deprecated or in a deprecated context.
    fn flush_delayed_deprecations(
        &mut self,
        level: usize,
        decl: Option<DeclId>,
        check_outer_init: bool,
    ) {
        let held = self.take_delayed_deprecations(level, decl);
        if held.is_empty() {
            return;
        }
        let at = decl.unwrap_or(self.ctx);
        for (d, unavail, _) in held {
            self.emit_delayed_deprecation(d, unavail, at, check_outer_init);
        }
    }

    /// [depr.volatile.type]/2 (C++20 [dcl.fct]/4): each volatile-qualified
    /// parameter of a function declarator is deprecated, warned at the
    /// parameter (clang `GetFullTypeForDeclarator`; the caller checks the
    /// language mode).
    /// [depr.volatile.type]/3 (C++20 [expr.ass]/5): a simple assignment
    /// to volatile-qualified `lhs` is deprecated unless it is a
    /// discarded-value expression or an unevaluated operand (clang
    /// `CheckAssignmentOperands` records the left operand; a discarded
    /// one is dropped by [`Sema::discard_volatile_assign`]; the rest are
    /// warned at the end of the body or initializer,
    /// [`Sema::warn_volatile_assigns`]).
    pub(crate) fn note_volatile_assign(&mut self, lhs: ExprId) {
        if self.std < kiln_lex::Std::Cxx20
            || self.in_unevaluated()
            || !self.ast.types.effective_quals(self.ety(lhs)).is_volatile()
        {
            return;
        }
        match self.func.as_mut() {
            Some(f) => f.volatile_assigns.push(lhs),
            None => self.volatile_assigns.push(lhs),
        }
    }

    /// clang `CheckUnusedVolatileAssignment`: discarded-value expression
    /// `e`, ignoring parentheses and implicit conversions, is a simple
    /// assignment whose use is not deprecated.
    pub(crate) fn discard_volatile_assign(&mut self, e: ExprId) {
        let list = match self.func.as_ref() {
            Some(f) => &f.volatile_assigns,
            None => &self.volatile_assigns,
        };
        if list.is_empty() {
            return;
        }
        let mut x = e;
        while matches!(
            self.ast.exprs.get(x).kind(),
            ExprKind::ParenExpr | ExprKind::ImplicitCastExpr
        ) {
            x = self.ast.exprs.operand(x);
        }
        let ex = &self.ast.exprs;
        if ex.get(x).kind() != ExprKind::BinaryOperator || ex.binary_op(x) != BinaryOp::Assign {
            return;
        }
        let lhs = ex.children(x, &self.ast.lists)[0];
        let list = match self.func.as_mut() {
            Some(f) => &mut f.volatile_assigns,
            None => &mut self.volatile_assigns,
        };
        list.retain(|&l| l != lhs);
    }

    /// Warns the volatile assignments of [`Sema::note_volatile_assign`]
    /// still pending at the end of their body or initializer (clang
    /// `PopExpressionEvaluationContext`), at the left operand.
    pub(crate) fn warn_volatile_assigns(&mut self, pending: Vec<ExprId>) {
        for l in pending {
            let at = self.begin_loc(l);
            let d = self
                .diag(DiagId::sema_deprecated_volatile_assign, at)
                .arg(self.ty_arg(self.ety(l)));
            self.emit(d);
        }
    }

    /// [depr.volatile.type]/1 (C++20 [expr.pre.incr]/1, [expr.post.incr]/1):
    /// an increment or decrement of a volatile-qualified operand of type
    /// `t` is deprecated, warned at operator `loc` (clang
    /// `CheckIncrementDecrementOperand`).
    pub(crate) fn check_volatile_inc_dec(&mut self, inc: bool, t: QualType, loc: Loc) {
        if self.std >= kiln_lex::Std::Cxx20 && self.ast.types.effective_quals(t).is_volatile() {
            let d = self
                .diag(DiagId::sema_deprecated_volatile_incdec, loc)
                .arg(if inc { "0" } else { "1" })
                .arg(self.ty_arg(t));
            self.emit(d);
        }
    }

    pub(crate) fn check_volatile_params(&mut self, params: &[ParamInfo]) {
        for p in params {
            if !self.ast.types.effective_quals(p.ty).contains(kiln_ast::types::Quals::VOLATILE) {
                continue;
            }
            let at = p
                .decl
                .map_or_else(|| p.name.map_or(p.loc, |n| n.1), |pd| self.ast.decls.get(pd).loc());
            let d = self.diag(DiagId::sema_deprecated_volatile_param, at).arg(self.ty_arg(p.ty));
            self.emit(d);
        }
    }
}
