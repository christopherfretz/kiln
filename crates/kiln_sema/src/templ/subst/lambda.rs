//! Substitution into a lambda-expression ([temp.inst]/2,
//! [expr.prim.lambda.closure]/2; clang `TreeTransform::TransformLambdaExpr`,
//! spec/sema-lambda.md §9): each instantiation of the enclosing template
//! gets a closure type of its own. The lambda is replayed through the
//! actions the parser calls: the explicit captures (init-capture
//! initializers substituted), the call operator's signature with
//! substituted parameter and trailing return types, then the body and the
//! function contract specifiers, whose rebuilt uses capture implicitly again.

use kiln_ast::ExprId;
use kiln_ast::decl::{ConstexprKind, DeclKind, FnStorage, InitStyle};
use kiln_ast::expr::ExprKind;
use kiln_ast::ids::{LambdaId, RawId};
use kiln_ast::lambda::{LambdaCapture, LambdaMangling};
use kiln_ast::names::OverloadedOperator;
use kiln_ast::types::{ArgView, Quals, RefQual, TemplateArg, TypeView};
use kiln_source::Loc;

use super::{DeclOrPack, LambdaRoot, SubstFail, SubstResult, Substituter};
use crate::declspec::{Chunk, Declarator, DeclaratorContext};
use crate::lambda::{LambdaCaptureSpec, LambdaIntroducer, LambdaSpecifiers};
use crate::templ::args::{LevelMode, MultiLevelArgs};
use crate::templ::pack::{Expansion, PackOperand};
use crate::templ::stack::FrameKind;

/// [`Substituter::lambda_rebuild`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum LambdaRebuild {
    /// A closure type like the parser's: a later substitution builds
    /// another where it is dependent.
    Dependent,
    /// The closure type is not dependent.
    Final,
    /// A pattern whose uses have no mangling number, itself marked with
    /// this one.
    Unnumbered(u32),
}

impl Substituter<'_, '_, '_> {
    /// The owner of the closure of `lambda`, rebuilt from the pattern
    /// closure `pattern`: the instantiation of the pattern's
    /// (spec/sema-lambda.md §3.6).
    fn inherit_closure_owner(&mut self, lambda: LambdaId, pattern: kiln_ast::DeclId) {
        let closure = self.sema.ast.exprs.lambdas.get(lambda).closure;
        let locals = &self.locals;
        self.sema.inherit_closure_owner(closure, pattern, |o| match locals.get(&o) {
            Some(&DeclOrPack::Decl(x)) => Some(x),
            _ => None,
        });
    }

    /// The lexical context of a closure built while checking a requirement
    /// in a deferred noexcept-specifier, including through enclosing
    /// lambda bodies. At Clang compatibility 19 the semantic contexts
    /// determine ABI numbering; at 22 these closures are unnumbered (WP-4503).
    /// The requirement body holds the source when checking leaves only a
    /// satisfaction value.
    fn exception_requirement_context(&self) -> Option<kiln_ast::DeclId> {
        let mut frames = self.sema.inst.stack.frames.iter().rev();
        let body = frames.next()?;
        if !body.kind.is_constraint_substitution()
            || self.sema.kind_of(body.entity) != DeclKind::RequiresExprBody
        {
            return None;
        }
        let exception = frames.find(|f| {
            !f.kind.is_constraint_substitution() && f.kind != FrameKind::LambdaSubstitution
        })?;
        if exception.kind != FrameKind::ExceptionSpec {
            return None;
        }

        // A lambda body changes the current context to its call operator.
        // Follow only such bodies back to this exception specification.
        let ast = &self.sema.ast;
        let mut ctx = self.sema.ctx;
        while ctx != exception.entity {
            let closure = ast.decls.get(ctx).ctx()?;
            let lambda = ast.closure_lambda(closure)?;
            if ast.exprs.lambdas.get(lambda).call_op != Some(ctx) {
                return None;
            }
            ctx = ast.decls.get(closure).ctx()?;
        }
        Some(body.entity)
    }

    /// The number of open lambdas around the innermost class being defined
    /// or the default template argument being rebuilt: the later ones are
    /// in what is rebuilt.
    fn pattern_lambda_base(&self) -> usize {
        let base = self.sema.lambda_base;
        if self.sema.templ.member_head_default {
            return base.max(self.sema.templ.member_head_lambdas);
        }
        base
    }

    /// Whether pattern lambda `l` names a template parameter of a generic
    /// lambda being rebuilt around it, a level this substitution retains:
    /// `X` while `T` is substituted in `decltype([]<class X>(X *p)
    /// noexcept(noexcept([](auto) requires C<X> {}(0))) {}((T *)0))`. What
    /// is built from `l` is then a pattern still, substituted again with
    /// `X` when the enclosing operator is instantiated, so its closure type
    /// is dependent ([temp.dep.type]/9) and it is not
    /// [`crate::Sema::substituted_lambda_never_dependent`].
    ///
    /// A member template's own parameter does not count: its signature is
    /// substituted from the original pattern again, and a closure type in
    /// it is mangled as the class's (spec/sema-lambda.md §9). In a default
    /// template argument every retained parameter counts, those of the head
    /// being rebuilt (not open yet) included: what is built from the
    /// default is what each use substitutes.
    fn lambda_names_enclosing_lambda_param(&self, l: LambdaId) -> bool {
        if self.sema.templ.member_head_default && !self.member_pattern_type {
            return self.lambda_names_retained_param(l, true);
        }
        let open = self.sema.lambdas.get(self.pattern_lambda_base()..).unwrap_or_default();
        let Some(heads) = open.first().and_then(|o| self.sema.templ.heads.get(o.heads..)) else {
            return false;
        };
        if heads.is_empty() {
            return false;
        }
        // The walk gives up on nesting too deep, depths past 63 and a few
        // declarations it cannot see through. "Names it" is then the safe
        // answer: a closure that did not need it is rebuilt once more, while
        // one taken as final reads the wrong level without a diagnostic.
        let Some(named) = self.sema.lambda_outer_depths(l, true) else { return true };
        (0..64_u16).any(|d| {
            named & (1 << d) != 0
                && self.args.level(d).is_none_or(|l| l.mode == LevelMode::Retain)
                && heads.iter().any(|h| h.depth == self.args.retained_depth(d))
        })
    }

    /// Whether pattern lambda `l`, without its own constraints unless
    /// `constraints`, names a template parameter this substitution retains
    /// (or the walk cannot tell).
    fn lambda_names_retained_param(&self, l: LambdaId, constraints: bool) -> bool {
        self.sema.lambda_outer_depths(l, constraints).is_none_or(|named| {
            (0..64_u16).any(|d| {
                named & (1 << d) != 0
                    && self.args.level(d).is_none_or(|l| l.mode == LevelMode::Retain)
            })
        })
    }

    /// Whether the constraints of pattern lambda `l` name a template
    /// parameter this substitution retains that is no enclosing lambda's.
    fn constraint_names_use_param(&self, l: LambdaId) -> bool {
        let open = self.sema.lambdas.get(self.pattern_lambda_base()..).unwrap_or_default();
        let heads = open.first().and_then(|o| self.sema.templ.heads.get(o.heads..));
        let heads = heads.unwrap_or_default();
        self.sema.lambda_constraint_depths(l).is_none_or(|named| {
            (0..64_u16).any(|d| {
                named & (1 << d) != 0
                    && self.args.level(d).is_none_or(|l| l.mode == LevelMode::Retain)
                    && heads.iter().all(|h| h.depth != self.args.retained_depth(d))
            })
        })
    }

    /// The call operator template of `l`, a generic lambda, and whether it
    /// is constrained.
    fn generic_lambda_constrained(&self, l: LambdaId) -> Option<bool> {
        let op = self.sema.ast.exprs.lambdas.get(l).call_op?;
        let t = self.sema.ast.described_template(op)?;
        Some(!self.sema.associated_constraints(t).is_empty())
    }

    /// Whether pattern lambda `l`, a generic lambda that names no parameter
    /// of an enclosing one, is rebuilt with that lambda's parameters all the
    /// same, because another generic lambda in the same
    /// [`Substituter::lambda_root`] names one. What is built from `l` alone
    /// would keep its own parameters one level deeper than what is built
    /// from the other, and constraints order two overloads only when their
    /// parameters are the same ([temp.func.order]/6.2.2):
    /// `Over{[](auto) requires (sizeof(X) == 4) {}, [](auto) {}}` in the
    /// declarator of `[]<class X>(X)`. Nothing to order when neither is
    /// constrained.
    fn lambda_group(&self, l: LambdaId) -> bool {
        let (Some(constrained), Some(root)) =
            (self.generic_lambda_constrained(l), self.lambda_root)
        else {
            return false;
        };
        let all = match root {
            LambdaRoot::Lambda(r) => self.sema.lambdas_in(None, Some(r)),
            LambdaRoot::Default(a) => self.sema.lambdas_in(Some(a), None),
        };
        // The outermost lambda is the one whose parameters are named.
        all.is_none_or(|v| {
            v.into_iter().any(|x| {
                x != l
                    && root != LambdaRoot::Lambda(x)
                    && self.generic_lambda_constrained(x).is_some_and(|c| c || constrained)
                    && self.lambda_names_enclosing_lambda_param(x)
            })
        })
    }

    /// Whether a lambda that is not generic, `l` or one in it, has a
    /// constraint that names a retained parameter declared outside `l`,
    /// with no generic lambda in `l` around it: no level is ever known for
    /// the constraint unless each use has a closure type of its own.
    fn constraint_needs_use(&self, l: LambdaId) -> bool {
        let Some(outer) = self.sema.lambda_outer_depths(l, true) else { return false };
        let retained = (0..64_u16)
            .filter(|&d| self.args.level(d).is_none_or(|l| l.mode == LevelMode::Retain))
            .fold(0, |m, d| m | outer & (1 << d));
        let Some(all) = self.sema.lambdas_in(None, Some(l)) else { return false };
        let generic = |x: LambdaId| self.generic_lambda_constrained(x).is_some();
        let in_generic = |x: LambdaId| {
            all.iter().any(|&y| {
                y != x
                    && generic(y)
                    && self.sema.lambdas_in(None, Some(y)).is_none_or(|v| v.contains(&x))
            })
        };
        all.iter().any(|&x| {
            !generic(x)
                && self.sema.lambda_constraint_depths(x).is_some_and(|c| c & retained != 0)
                && !in_generic(x)
        })
    }

    /// How what is built from pattern lambda `l` is used.
    ///
    /// In a default template argument of a member template being rebuilt for
    /// a class template specialization, each use has a closure type of its
    /// own, but a number in the class's context would depend on the order of
    /// the uses in the translation unit, so that two of them could give one
    /// symbol to two functions. (In a function the order is the same
    /// everywhere.) So there a use gets no number
    /// ([`LambdaMangling::PER_USE`]). A default that can hand on the closure
    /// type has such uses only for a constraint that can be checked in no
    /// other way ([`Substituter::constraint_needs_use`]); any other lambda in
    /// it stays one closure for all uses, as every lambda in the type of a
    /// member alias or variable template does.
    fn lambda_rebuild(&self, l: LambdaId) -> LambdaRebuild {
        if !self.sema.substituted_lambda_never_dependent() {
            return LambdaRebuild::Dependent;
        }
        if self.member_pattern_type && self.constraint_names_use_param(l) {
            return LambdaRebuild::Final;
        }
        if self.outermost_in_default() {
            if self.integral_default {
                return if self.lambda_names_retained_param(l, true) || self.lambda_group(l) {
                    LambdaRebuild::Unnumbered(LambdaMangling::PER_USE_IN_VALUE)
                } else {
                    LambdaRebuild::Final
                };
            }
            return if self.constraint_needs_use(l) {
                LambdaRebuild::Unnumbered(LambdaMangling::PER_USE)
            } else {
                LambdaRebuild::Final
            };
        }
        if self.lambda_names_enclosing_lambda_param(l) || self.lambda_group(l) {
            LambdaRebuild::Dependent
        } else {
            LambdaRebuild::Final
        }
    }

    /// Whether a lambda rebuilt here is in a default template argument
    /// outside a function, and in no other lambda of it (one that is, is
    /// rebuilt with that lambda).
    fn outermost_in_default(&self) -> bool {
        self.sema.templ.member_head_default
            && !self.sema.kind_of(self.sema.ctx).is_function()
            && self.sema.lambdas.len() <= self.pattern_lambda_base()
    }

    /// The lambda-expression `e` of the pattern.
    pub(crate) fn lambda_expr(&mut self, e: ExprId, loc: Loc) -> SubstResult<ExprId> {
        let id = self.sema.ast.exprs.lambda_id(e);
        let op = self.sema.ast.exprs.lambdas.get(id).call_op;
        let generic = op.is_some_and(|f| self.sema.ast.described_template(f).is_some());
        let root = self.lambda_root;
        if generic && root.is_none() {
            self.lambda_root = Some(LambdaRoot::Lambda(id));
        }
        // One closure for all uses of the default: what is in it is built as
        // in the type of a member alias template.
        let member = self.member_pattern_type;
        if self.outermost_in_default()
            && !self.integral_default
            && self.sema.substituted_lambda_never_dependent()
        {
            self.member_pattern_type = !self.constraint_needs_use(id);
        }
        let r = self.rebuild_lambda(id, loc);
        self.member_pattern_type = member;
        self.lambda_root = root;
        r
    }

    #[allow(clippy::too_many_lines, reason = "full lambda substitution pipeline in one place")]
    fn rebuild_lambda(&mut self, id: LambdaId, loc: Loc) -> SubstResult<ExprId> {
        let data = self.sema.ast.exprs.lambdas.get(id).clone();
        let (Some(call_op), Some(body)) = (data.call_op, data.body) else {
            return Err(SubstFail);
        };
        // A generic lambda: its template parameter list is substituted
        // (its own parameters one level shallower per substituted level,
        // as a member template's are) and its body rebuilt as a pattern.
        let head = match self.sema.ast.described_template(call_op) {
            Some(t) => Some((t, self.sema.ast.template_info(t).ok_or(SubstFail)?.params)),
            None => None,
        };
        // The explicit captures; the implicit ones are found again in the
        // rebuilt body (clang stops at the first implicit capture).
        let pat_caps = self
            .sema
            .ast
            .clause_extents
            .is_on()
            .then(|| self.sema.ast.clause_extents.lambda_captures(id).cloned())
            .flatten();
        let mut intro = LambdaIntroducer {
            lbracket: data.lbracket,
            rbracket: data.rbracket,
            default: data.default,
            default_loc: data.default_loc,
            default_comma: pat_caps.as_ref().map_or(Loc::INVALID, |p| p.default_comma),
            captures: Vec::new(),
        };
        let mut cap_items = Vec::new();
        let init_vars = self.lambda_captures(
            &data.captures,
            &mut intro,
            pat_caps.as_ref().map(|p| &*p.items),
            &mut cap_items,
        )?;
        let rebuild = self.lambda_rebuild(id);
        let never_dependent = rebuild == LambdaRebuild::Final;
        // A constraint that names a parameter no level will be known for.
        let shared = self.member_pattern_type && self.constraint_names_use_param(id)
            || self.sema.inst.concepts.shared_member_closures.contains(&data.closure);
        let always_dependent = self.sema.substituted_lambda_always_dependent();
        let pattern_number = data.mangling.number;
        let unnumbered = !matches!(rebuild, LambdaRebuild::Unnumbered(_))
            && matches!(pattern_number, LambdaMangling::PER_USE | LambdaMangling::PER_USE_IN_VALUE);
        let lexical_ctx = self.exception_requirement_context();
        let lambda = self.sema.act_on_lambda_start_in(
            &intro,
            never_dependent,
            always_dependent,
            lexical_ctx,
        );
        if let Some(pat) = pat_caps {
            self.sema.ast.clause_extents.record_lambda_captures(
                lambda,
                pat.lbracket,
                pat.rbracket,
                pat.default_loc,
                pat.default_comma,
                cap_items,
            );
        }
        self.inherit_closure_owner(lambda, data.closure);
        if lexical_ctx.is_some()
            && let Some(owner) = self.sema.ast.closure_owner(data.closure)
        {
            let closure = self.sema.ast.exprs.lambdas.get(lambda).closure;
            self.sema.ast.set_closure_owner(closure, owner);
        }
        // The init-capture variables, in order (several pattern
        // variables share a name after an earlier expansion of an
        // init-capture pack); an expanded pack maps to all its elements.
        // Mapped before the declarator, where they are in scope (P2036).
        let caps = self.sema.ast.exprs.lambdas.get(lambda).captures.clone();
        let mut news = caps.iter().filter(|c| c.init).filter_map(|c| c.var);
        for (v, n) in init_vars {
            let vars: Vec<kiln_ast::DeclId> = news.by_ref().take(n.unwrap_or(1)).collect();
            match n {
                Some(_) => {
                    for &x in &vars {
                        self.sema.note_verified_inst_pattern(x, v);
                    }
                    let l = self.sema.ast.lists.push(&vars);
                    self.locals.insert(v, DeclOrPack::Pack(l));
                }
                None => {
                    if let Some(&x) = vars.first() {
                        self.sema.note_verified_inst_pattern(x, v);
                        self.locals.insert(v, DeclOrPack::Decl(x));
                    }
                }
            }
        }
        if let Some((_, params)) = head
            && self.open_substituted_head(params).is_err()
        {
            self.sema.act_on_lambda_error(lambda);
            return Err(SubstFail);
        }
        let Some(d) = self.lambda_declarator(call_op, &data, loc) else {
            self.sema.act_on_lambda_error(lambda);
            self.forget_pattern_params(call_op);
            return Err(SubstFail);
        };
        let specs = self.lambda_specifiers(call_op, &data, loc);
        if unnumbered {
            self.sema.lambda_mangle.inherited = Some(LambdaMangling::default());
        }
        self.sema.act_on_lambda_declarator(lambda, d, &specs);
        if let LambdaRebuild::Unnumbered(n) = rebuild {
            self.sema.ast.exprs.lambdas.get_mut(lambda).mangling.number = n;
        }
        let new = self.sema.ast.exprs.lambdas.get(lambda);
        let (closure, new_op) = (new.closure, new.call_op);
        if unnumbered && pattern_number == LambdaMangling::PER_USE {
            self.sema.lambda_mangle.unnumbered_uses.insert(closure);
        }
        if shared {
            self.sema.inst.concepts.shared_member_closures.insert(closure);
        }
        self.locals.insert(data.closure, DeclOrPack::Decl(closure));
        self.sema.note_written_tl_pattern(closure, data.closure);
        // Every member of the rebuilt closure rolls up to the pattern
        // closure's member of the same role (spec/ast.md §29.6.5).
        if self.sema.ast.odr_uses.is_on() {
            let (i, p) = (self.sema.ast.first(closure), self.sema.ast.first(data.closure));
            self.sema.ast.odr_uses.note_closure_pattern(i, p);
        }
        let Some(new_op) = new_op else {
            self.sema.act_on_lambda_error(lambda);
            self.forget_pattern_params(call_op);
            return Err(SubstFail);
        };
        self.locals.insert(call_op, DeclOrPack::Decl(new_op));
        self.sema.note_written_tl_pattern(new_op, call_op);
        self.sema.note_verified_inst_pattern(new_op, call_op);
        // The pattern call operator's attributes (`always_inline`,
        // `noinline`, `flatten`, `cold`, ...), as for any instantiated
        // function (clang `TransformLambdaExpr` → `InstantiateAttrs`): the
        // rebuilt specifiers carry none. A generic lambda's new call
        // operator is itself a pattern, whose specializations take them
        // from it (`function_spec_attrs`).
        self.class_attrs(new_op, call_op);
        // A generic lambda's dependent access checks are replayed by the
        // instantiations of the new call operator.
        self.sema.copy_dependent_access(call_op, new_op);
        if head.is_some() {
            self.sema.copy_template_arg_uses(call_op, new_op);
        }
        if self.lambda_constraints(head.map(|h| h.0), call_op, new_op, loc).is_err() {
            self.sema.act_on_lambda_error(lambda);
            self.forget_pattern_params(call_op);
            return Err(SubstFail);
        }
        self.lambda_default_args(call_op, new_op);
        let rbrace = self.sema.ast.stmts.rbrace(body);
        // The body is substituted under a frame of its own, so an error in
        // it says "while substituting into a lambda expression here" (at
        // the body's `{`) above the enclosing specialization's notes, and
        // is never a substitution failure (CWG2672; clang
        // `TransformLambdaExpr`, spec/sema-templates.md §10.1).
        let lbrace = self.sema.ast.stmts.get(body).loc();
        if !self.sema.push_inst_frame(FrameKind::LambdaSubstitution, new_op, new_op, lbrace) {
            self.sema.act_on_lambda_error(lambda);
            self.forget_pattern_params(call_op);
            return Err(SubstFail);
        }
        let (errors, body_errors) = (self.sema.diags.error_count(), self.sema.inst.body_errors);
        let checked = self.sema.inst.checked_decl_errors;
        let outer_return_failed = std::mem::take(&mut self.lambda_return_failed);
        self.lambda_bodies += 1;
        let b = self.body(body);
        // A named result needs the type deduced by the body. Keep the
        // operator's parameters, captures, and instantiation frame active
        // while rebuilding its predicates, including those of a generic
        // operator that will be instantiated again when called.
        // [temp.decls.general]/3 treats the contracts as separate
        // definitions. [temp.inst]/13 instantiates them with the
        // declaration of a non-generic call operator, and
        // [temp.deduct.general] excludes them from the immediate context.
        // The hard frame therefore also covers a predicate in a requirement.
        let contract_failed = !self.lambda_return_failed
            && !self.probe_done()
            && self.function_contracts(new_op, call_op);
        self.lambda_bodies -= 1;
        let return_failed = std::mem::replace(&mut self.lambda_return_failed, outer_return_failed);
        self.sema.pop_inst_frame();
        self.forget_pattern_params(call_op);
        // A body that reported an error of its own (not one of another
        // body instantiated meanwhile) fails the lambda-expression, as
        // clang's `TransformLambdaExpr` returns `ExprError` for an invalid
        // body: no closure with a `void` call operator is left to cascade
        // ("cannot initialize ... with an rvalue of type 'void'"), and the
        // enclosing statement fails like any other (§5.5). A failed
        // `static_assert` is no such error: its declaration is kept, the
        // body is valid, and a constant evaluation of the lambda goes on
        // to report the next independent error (WP-1247). Nor is a failed
        // consteval block, a declaration of the same kind (WP-1257).
        let nested = self.sema.inst.body_errors.saturating_sub(body_errors)
            + self.sema.inst.checked_decl_errors.saturating_sub(checked);
        // So does a `return` that failed without an error of its own in a
        // call operator with a placeholder return type (clang marks it
        // invalid; `Substituter::lambda_return_failed`).
        if self.sema.diags.error_count().saturating_sub(errors) > nested
            || return_failed
            || contract_failed
        {
            self.sema.act_on_lambda_error(lambda);
            return Err(SubstFail);
        }
        if self.probe_done() {
            // The body reached the pack a probe looks for (the statement
            // failed and was recovered): the probe fails here instead of
            // completing a lambda with a truncated body.
            self.sema.act_on_lambda_error(lambda);
            return Err(SubstFail);
        }
        self.finish_leading_expr(data.lbracket, rbrace);
        Ok(self.sema.act_on_lambda_end(lambda, b, rbrace))
    }

    /// The explicit captures of the pattern into `intro`; the
    /// init-capture variables of the pattern, in order, each with
    /// the number of captures an expanded init-capture pack became.
    #[allow(clippy::too_many_lines, reason = "simple, init, and pack captures in one loop")]
    fn lambda_captures(
        &mut self,
        captures: &[LambdaCapture],
        intro: &mut LambdaIntroducer,
        pat_items: Option<&[kiln_ast::clause_extents::LambdaCaptureItemExtent]>,
        out_items: &mut Vec<kiln_ast::clause_extents::LambdaCaptureItemExtent>,
    ) -> SubstResult<Vec<(kiln_ast::DeclId, Option<usize>)>> {
        let mut init_vars = Vec::new();
        for (pat_idx, c) in captures.iter().filter(|c| !c.implicit).enumerate() {
            let pat_item = pat_items.and_then(|ps| ps.get(pat_idx)).copied();
            if c.ellipsis.is_valid()
                && let Some(v) = c.var.filter(|_| c.init)
            {
                // An init-capture pack `...xs = init`
                // ([expr.prim.lambda.capture]/17): one init-capture per
                // element of the expanded pattern, all named `xs`; kept
                // as a pack when the expansion stays unexpanded.
                let (i, style) = self.init_capture_init(v)?;
                let name = self.sema.ast.decls.get(v).name().as_ident().map(|s| (s, c.loc));
                let pats = [crate::templ::pack_empty::PackPattern::Expr(i)];
                let elems = match self.expand_patterns(&pats, Some(c.ellipsis), false, |s| {
                    s.initializer(i, style)?.ok_or(SubstFail)
                })? {
                    Expansion::Elements(xs) => {
                        init_vars.push((v, Some(xs.len())));
                        xs.into_iter().map(|x| (None, x)).collect()
                    }
                    Expansion::Unexpanded(x) => {
                        init_vars.push((v, None));
                        vec![(Some(c.ellipsis), x)]
                    }
                };
                for (ellipsis, x) in elems {
                    if let Some(it) = pat_item {
                        out_items.push(it);
                    }
                    intro.captures.push(LambdaCaptureSpec {
                        kind: c.kind,
                        name,
                        loc: c.loc,
                        end: Loc::INVALID,
                        comma: Loc::INVALID,
                        ellipsis,
                        init: Some((style, x)),
                        var: Some(v),
                    });
                }
                continue;
            }
            if c.ellipsis.is_valid() {
                // A simple-capture pack `ts...` / `&ts...`
                // ([expr.prim.lambda.capture]/18): one capture per
                // parameter the function parameter pack expanded to.
                // A capture pack names a variable (the parser rejected
                // anything else, so it has none only after an error).
                let Some(pv) = c.var.filter(|_| !c.init) else { return Err(SubstFail) };
                let params = match self.locals.get(&pv) {
                    Some(&DeclOrPack::Pack(l)) => {
                        self.sema.ast.lists.iter::<kiln_ast::DeclId>(l).collect::<Vec<_>>()
                    }
                    // Keep mode: the pack belongs to a retained level (a
                    // generic lambda's parameter pack while the enclosing
                    // template is instantiated) and stays a capture pack.
                    Some(&DeclOrPack::Decl(v)) if self.sema.is_pack_decl(v) => {
                        if let Some(it) = pat_item {
                            out_items.push(it);
                        }
                        intro.captures.push(self.capture_pack_kept(c, v));
                        continue;
                    }
                    // Not a local of this substitution: the pack as
                    // instantiated elsewhere (clang `FindInstantiatedDecl`),
                    // or a failed local's (a structured binding pack whose
                    // declaration failed, already diagnosed: the capture
                    // fails too).
                    _ => {
                        let v = self.find_instantiated_decl(pv, c.loc)?;
                        if self.sema.is_pack_decl(v) {
                            if let Some(it) = pat_item {
                                out_items.push(it);
                            }
                            intro.captures.push(self.capture_pack_kept(c, v));
                            continue;
                        }
                        vec![v]
                    }
                };
                for v in params {
                    if let Some(it) = pat_item {
                        out_items.push(it);
                    }
                    let name = self.sema.ast.decls.get(v).name().as_ident().map(|s| (s, c.loc));
                    intro.captures.push(LambdaCaptureSpec {
                        kind: c.kind,
                        name,
                        loc: c.loc,
                        end: Loc::INVALID,
                        comma: Loc::INVALID,
                        ellipsis: None,
                        init: None,
                        var: Some(v),
                    });
                }
                continue;
            }
            let name = c
                .var
                .and_then(|v| self.sema.ast.decls.get(v).name().as_ident())
                .map(|s| (s, c.loc));
            let init = match c.var.filter(|_| c.init) {
                Some(v) => {
                    let (i, style) = self.init_capture_init(v)?;
                    init_vars.push((v, None));
                    match self.initializer(i, style)? {
                        Some(x) => Some((style, x)),
                        // `initializer` is `None` only for a
                        // default-initialized variable (a construction with
                        // neither parentheses nor arguments).
                        None => unreachable!(
                            "an init-capture's initializer is written: its type is deduced \
                             from it ([expr.prim.lambda.capture]/6), and one without is invalid \
                             and has no `init`"
                        ),
                    }
                }
                None => None,
            };
            // A simple capture names its variable again directly: the
            // name may not be in scope (a nested lambda instantiated with
            // its enclosing generic lambda's call operator).
            // An init-capture names the pattern's variable (no duplicate
            // check: an expanded pack's elements share a name).
            let var = match c.var {
                Some(v) if c.init => Some(v),
                Some(v) => Some(self.find_instantiated_decl(v, c.loc)?),
                None => None,
            };
            if let Some(it) = pat_item {
                out_items.push(it);
            }
            intro.captures.push(LambdaCaptureSpec {
                kind: c.kind,
                name,
                loc: c.loc,
                end: Loc::INVALID,
                comma: Loc::INVALID,
                ellipsis: None,
                init,
                var,
            });
        }
        Ok(init_vars)
    }

    /// Simple-capture pack `c` kept as a capture pack of `v` (a pack of
    /// a level not substituted yet).
    fn capture_pack_kept(&self, c: &LambdaCapture, v: kiln_ast::DeclId) -> LambdaCaptureSpec {
        let name = self.sema.ast.decls.get(v).name().as_ident().map(|s| (s, c.loc));
        LambdaCaptureSpec {
            kind: c.kind,
            name,
            loc: c.loc,
            end: Loc::INVALID,
            comma: Loc::INVALID,
            ellipsis: Some(c.ellipsis),
            init: None,
            var: Some(v),
        }
    }

    /// The initializer of pattern init-capture variable `v` with its
    /// syntax ([expr.prim.lambda.capture]/6: as for a variable).
    fn init_capture_init(&self, v: kiln_ast::DeclId) -> SubstResult<(ExprId, InitStyle)> {
        let x = self.sema.ast.decls.var(v).ok_or(SubstFail)?;
        Ok((x.init.ok_or(SubstFail)?, x.spec.init_style()))
    }

    /// The lambda-declarator of pattern call operator `call_op`: the
    /// parameters (created now, mapped from the pattern's), the
    /// exception specification and the trailing return type
    /// substituted. `None` after a failure (diagnosed).
    fn lambda_declarator(
        &mut self,
        call_op: kiln_ast::DeclId,
        data: &kiln_ast::lambda::LambdaData,
        loc: Loc,
    ) -> Option<Declarator> {
        let t = self.sema.ast.types.desugar_top(self.decl_ty(call_op));
        let TypeView::Function(p) = self.sema.ast.types.view(t.ty()) else { return None };
        let info = p.info();
        let params = self.param_infos(call_op).ok()?;
        let trailing = if data.explicit_result {
            let (ret_scope, _) = self.ret_written_scope(call_op, true, loc);
            let r = self.with_written_expr_scope(ret_scope, |s| s.ty(p.ret(), loc)).ok()?;
            let arrow = self.sema.templ.trailing_arrow.get(&call_op).copied().unwrap_or(loc);
            Some((r, arrow))
        } else {
            None
        };
        // The noexcept-specifier is substituted with the declaration but
        // is never in the immediate context of a deduction that reached
        // the lambda ([temp.deduct.general]/8, P4149R1): inside a SFINAE
        // context an error in it is an error, under an exception
        // specification frame. (clang 22 still treats it as a
        // substitution failure; outside SFINAE nothing changes.)
        let dependent = self.sema.noexcept_needs_subst(self.sema.ast.types.exc_spec(&p));
        let framed = dependent
            && self.sema.inst.stack.is_sfinae()
            && self.sema.push_inst_frame(FrameKind::ExceptionSpec, call_op, call_op, loc);
        self.sema.set_lambda_exception_spec_open(true);
        let exc = self.exc_spec(&p, call_op, loc);
        self.sema.set_lambda_exception_spec_open(false);
        if framed {
            self.sema.pop_inst_frame();
        }
        let exc = exc.ok()?;
        let mut d = Declarator::new(DeclaratorContext::Member, data.lbracket);
        d.op_name = Some(OverloadedOperator::Call);
        // A lambda's call operator: its return type is the implied `auto`
        // of [expr.prim.lambda.closure]/3, not a written decl-specifier,
        // so the C++11 deduced-return gate exempts it as in the pattern
        // (WP-1213).
        d.lambda = true;
        // The trailing requires-clause, unsubstituted (checked through
        // `member_constraints`).
        d.trailing_requires = self.sema.ast.templates.trailing_requires.get(call_op).copied();
        if let Some(&(l, _)) = self.sema.inst.concepts.placeholder_locs.get(&call_op) {
            d.trailing_constraint = l;
        }
        d.chunks.push(Chunk::Function {
            params,
            variadic: info.variadic(),
            loc: data.lbracket,
            rparen: data.lbracket,
            exc,
            quals: Quals::NONE,
            ref_qual: RefQual::None,
            trailing,
            ambiguous: false,
            no_proto: false,
        });
        Some(d)
    }

    /// The lambda-specifier-seq of the pattern lambda `data` with call
    /// operator `call_op`.
    fn lambda_specifiers(
        &self,
        call_op: kiln_ast::DeclId,
        data: &kiln_ast::lambda::LambdaData,
        loc: Loc,
    ) -> LambdaSpecifiers {
        let ast = &self.sema.ast;
        let spec = ast.decls.function(call_op).map(|f| f.spec);
        // `constexpr` as written shows on the static invoker only.
        let explicit_constexpr = ast
            .closure_invoker(data.closure)
            .and_then(|i| ast.decls.function(i))
            .is_some_and(|f| f.spec.constexpr_kind() == ConstexprKind::Constexpr);
        LambdaSpecifiers {
            mutable: data.mutable.then_some(loc),
            constexpr: explicit_constexpr.then_some(loc),
            consteval: spec
                .is_some_and(|s| s.constexpr_kind() == ConstexprKind::Consteval)
                .then_some(loc),
            static_: spec.is_some_and(|s| s.storage() == FnStorage::Static).then_some(loc),
            explicit_params: data.explicit_params,
            attrs: Vec::new(),
        }
    }

    /// Maps the init-capture variables of pattern call operator `pat` to
    /// those of `new`, the call operator substituted from it, for a
    /// constraint of `new` (`entity`, `Sema::constraint_lambda_captures`)
    /// that names them (P2036, [basic.scope.lambda];
    /// clang `LambdaScopeForCallOperatorInstantiationRAII` adds the
    /// instantiated captures to the scope). An expanded init-capture pack
    /// `...xs = init` maps to its elements, the run of captures named `xs`
    /// in `new` ([expr.prim.lambda.capture]/17).
    pub(crate) fn seed_init_captures(&mut self, entity: kiln_ast::DeclId) {
        let Some((pat, new)) = self.sema.constraint_lambda_captures(entity) else { return };
        self.map_init_captures_pair(pat, new);
    }

    /// Maps the init-capture variables of pattern call operator `pat` to
    /// those of `new` when they belong to different closures. Already-mapped
    /// entries stay.
    fn map_init_captures_pair(&mut self, pat: kiln_ast::DeclId, new: kiln_ast::DeclId) {
        let (Some(lp), Some(ln)) =
            (self.sema.lambda_of_call_op(pat), self.sema.lambda_of_call_op(new))
        else {
            return;
        };
        if lp == ln {
            return;
        }
        let inits = |s: &Self, l| -> Vec<(kiln_ast::DeclId, bool)> {
            let caps = &s.sema.ast.exprs.lambdas.get(l).captures;
            caps.iter()
                .filter(|c| c.init)
                .filter_map(|c| Some((c.var?, c.ellipsis.is_valid())))
                .collect()
        };
        let (olds, news) = (inits(self, lp), inits(self, ln));
        let mut j = 0;
        let mut map = Vec::with_capacity(olds.len());
        for (o, pack) in olds {
            if !pack || news.get(j).is_some_and(|&(_, p)| p) {
                let Some(&(n, _)) = news.get(j) else { return };
                j += 1;
                map.push((o, DeclOrPack::Decl(n)));
                continue;
            }
            let name = self.sema.ast.decls.get(o).name();
            let start = j;
            while news.get(j).is_some_and(|&(n, p)| !p && self.sema.ast.decls.get(n).name() == name)
            {
                j += 1;
            }
            let elems: Vec<kiln_ast::DeclId> = news[start..j].iter().map(|x| x.0).collect();
            map.push((o, DeclOrPack::Pack(self.sema.ast.lists.push(&elems))));
        }
        for (o, n) in map {
            if !matches!(n, DeclOrPack::Decl(d) if d == o) {
                self.locals.entry(o).or_insert(n);
            }
        }
    }

    /// Maps the parameters of the functions around the pattern of
    /// constrained `entity` (a lambda's call operator or its template, a
    /// member function of a local class) to those of the functions around
    /// `entity`, outward while the two contexts correspond: a constraint
    /// may name a parameter of an enclosing generic lambda in an
    /// unevaluated operand (`[](auto v) { return []() requires
    /// C<decltype(v)> {}; }`), which names the enclosing specialization's
    /// parameter ([temp.constr.atomic]/3; clang's
    /// `LambdaScopeForCallOperatorInstantiationRAII` adds the enclosing
    /// lambdas' instantiated parameters to the scope).
    pub(crate) fn seed_enclosing_params(&mut self, entity: kiln_ast::DeclId) {
        let Some(&(pat, _)) = self.sema.inst.concepts.member_constraints.get(&entity) else {
            return;
        };
        self.seed_enclosing_from(pat, entity);
    }

    /// Walks `(pat, inst)` outward in lockstep while their enclosing
    /// declarations correspond and differ, registering enclosing pattern/
    /// instantiated classes in [`Self::pairs`], mapping enclosing function
    /// parameters and lambda init-captures into [`Self::locals`], and
    /// recording enclosing functions in [`Self::enclosing_fns`] for lazy
    /// local-declaration lookup (WP-3953, WP-4097).
    pub(crate) fn seed_enclosing_from(&mut self, pat: kiln_ast::DeclId, inst: kiln_ast::DeclId) {
        let unwrap_tmpl = |s: &Self, d: kiln_ast::DeclId| match s.sema.kind_of(d) {
            DeclKind::FunctionTemplate => s.sema.templated_function(d),
            _ => Some(d),
        };
        let (Some(mut p), Some(mut n)) = (unwrap_tmpl(self, pat), unwrap_tmpl(self, inst)) else {
            return;
        };
        if p == n {
            return;
        }
        let parent_skip_req = |s: &Self, d: kiln_ast::DeclId| -> Option<kiln_ast::DeclId> {
            let mut c = s.sema.ast.decls.get(d).ctx()?;
            while s.sema.kind_of(c) == DeclKind::RequiresExprBody {
                c = s.sema.ast.decls.get(c).ctx()?;
            }
            Some(c)
        };
        let mut class_pairs = Vec::new();
        loop {
            let child_n = n;
            let (Some(pc), Some(nc)) = (parent_skip_req(self, p), parent_skip_req(self, n)) else {
                break;
            };
            (p, n) = (pc, nc);
            if self.sema.kind_of(p) != self.sema.kind_of(n) {
                break;
            }
            if self.sema.kind_of(p) == DeclKind::CXXRecord && p != n {
                class_pairs.push((p, n));
            }
            if self.sema.kind_of(p).is_function() {
                if p != n {
                    self.map_enclosing_params(p, n);
                    self.map_init_captures_pair(p, n);
                }
                self.enclosing_fns.push((p, n, child_n));
            }
            if p == n {
                break;
            }
        }
        for &(pc, nc) in class_pairs.iter().rev() {
            if !self.pairs.iter().any(|&(a, _)| a == pc) {
                self.map_context(pc, nc);
            }
            let first = self.sema.ast.first(pc);
            if first != pc && !self.pairs.iter().any(|&(a, _)| a == first) {
                self.map_context(first, nc);
            }
        }
    }

    /// Lazily maps enclosing function-body locals if `d` is declared inside
    /// one of the enclosing pattern functions recorded by
    /// [`Self::seed_enclosing_params`]. Avoids walking enclosing bodies when
    /// a constraint names no enclosing locals (WP-3953).
    pub(crate) fn maybe_seed_enclosing_locals(&mut self, d: kiln_ast::DeclId) {
        if self.enclosing_locals_seeded || self.enclosing_fns.is_empty() {
            return;
        }
        let Some(mut ctx) = self.sema.ast.decls.get(d).ctx() else {
            return;
        };
        if self.sema.kind_of(d) == DeclKind::EnumConstant
            && self.sema.kind_of(ctx) == DeclKind::Enum
        {
            let Some(ec) = self.sema.ast.decls.get(ctx).ctx() else {
                return;
            };
            ctx = ec;
        }
        let ctx_first = self.sema.ast.first(ctx);
        if !self.enclosing_fns.iter().any(|&(p, _, _)| self.sema.ast.first(p) == ctx_first) {
            return;
        }
        self.seed_all_enclosing_locals();
    }

    /// Expands all recorded [`Self::enclosing_fns`] into [`Self::locals`]
    /// at most once per substitution.
    pub(crate) fn seed_all_enclosing_locals(&mut self) {
        if self.enclosing_locals_seeded || self.enclosing_fns.is_empty() {
            return;
        }
        self.enclosing_locals_seeded = true;
        let fns = self.enclosing_fns.clone();
        for (p, n, child_n) in fns {
            self.map_enclosing_locals(p, n, child_n);
        }
    }

    /// Maps pattern function `p`'s local declarations (`Var`, `Binding`,
    /// `Enum` and its `EnumConstant`s, local `CXXRecord`, `Typedef`,
    /// `TypeAlias`, `Function`, `NamespaceAlias`) to those instantiated in
    /// `n` along the lexical scope path to `child_n`, matched by
    /// `(kind, name, loc)` with ambiguity rejection (duplicate keys in the
    /// same candidate set stay unmapped rather than letting a later
    /// expansion iteration win). Allows deferred constraints on lambdas or
    /// local class members to resolve enclosing `constexpr` /
    /// `static constexpr` locals, local enums, and local types across
    /// arbitrary nesting, `template for` expansions, and after the enclosing
    /// function finishes (WP-3953).
    fn map_enclosing_locals(
        &mut self,
        p: kiln_ast::DeclId,
        n: kiln_ast::DeclId,
        child_n: kiln_ast::DeclId,
    ) {
        let is_local = |k: DeclKind| {
            matches!(
                k,
                DeclKind::Var
                    | DeclKind::Binding
                    | DeclKind::Enum
                    | DeclKind::CXXRecord
                    | DeclKind::Typedef
                    | DeclKind::TypeAlias
                    | DeclKind::Function
                    | DeclKind::NamespaceAlias
            )
        };
        let n_def = self.sema.ast.definition(n).unwrap_or(n);
        let mut n_decls = Vec::new();
        if let Some(frame) =
            self.sema.inst.stack.frames.iter().rev().find(|f| f.entity == n || f.entity == n_def)
        {
            n_decls.extend_from_slice(&frame.subst_locals);
        } else if let Some(body) = self.sema.ast.decls.function(n_def).and_then(|f| f.body) {
            let target_decl = self.sema.ast.definition(child_n).unwrap_or(child_n);
            if !collect_locals_for_target(&self.sema.ast, body, target_decl, &mut n_decls) {
                n_decls.clear();
                collect_body_locals(&self.sema.ast, body, false, &mut n_decls);
            }
        }
        if n_decls.is_empty() {
            return;
        }
        let p_def = self.sema.ast.definition(p).unwrap_or(p);
        let Some(p_body) = self.sema.ast.decls.function(p_def).and_then(|f| f.body) else {
            return;
        };
        let mut p_decls = Vec::new();
        collect_body_locals(&self.sema.ast, p_body, true, &mut p_decls);
        let mut target: kiln_source::fx::FxHashMap<_, Option<kiln_ast::DeclId>> =
            kiln_source::fx::FxHashMap::default();
        for d in n_decls {
            let node = self.sema.ast.decls.get(d);
            let kind = node.kind();
            if is_local(kind) {
                let key = (kind, node.name(), node.loc());
                target
                    .entry(key)
                    .and_modify(|slot| {
                        if *slot != Some(d) {
                            *slot = None;
                        }
                    })
                    .or_insert(Some(d));
            }
        }
        if target.is_empty() {
            return;
        }
        let mut enum_pairs = Vec::new();
        for d in p_decls {
            let node = self.sema.ast.decls.get(d);
            let kind = node.kind();
            if !is_local(kind) || self.sema.init_capture_owner(d).is_some() {
                continue;
            }
            if let Some(&Some(x)) = target.get(&(kind, node.name(), node.loc())) {
                if x != d {
                    self.locals.entry(d).or_insert(DeclOrPack::Decl(x));
                }
                if kind == DeclKind::Enum && x != d {
                    enum_pairs.push((d, x));
                }
            }
        }
        for (pe, ne) in enum_pairs {
            let mut n_consts: kiln_source::fx::FxHashMap<_, Option<kiln_ast::DeclId>> =
                kiln_source::fx::FxHashMap::default();
            for nc in self.sema.ast.decls.members(ne) {
                let node = self.sema.ast.decls.get(nc);
                if node.kind() == DeclKind::EnumConstant {
                    n_consts
                        .entry((node.name(), node.loc()))
                        .and_modify(|slot| {
                            if *slot != Some(nc) {
                                *slot = None;
                            }
                        })
                        .or_insert(Some(nc));
                }
            }
            for pc in self.sema.ast.decls.members(pe) {
                let node = self.sema.ast.decls.get(pc);
                if node.kind() == DeclKind::EnumConstant
                    && let Some(&Some(nc)) = n_consts.get(&(node.name(), node.loc()))
                {
                    self.locals.entry(pc).or_insert(DeclOrPack::Decl(nc));
                }
            }
        }
    }

    /// Maps pattern function `p`'s parameters to those of `n`, a
    /// specialization (or rebuilt pattern) of it: one to one for non-packs and
    /// retained packs, and a pack to the slice of parameters its expansion
    /// produced. Parameters already mapped stay.
    fn map_enclosing_params(&mut self, p: kiln_ast::DeclId, n: kiln_ast::DeclId) {
        let params = |s: &Self, f: kiln_ast::DeclId| -> Vec<kiln_ast::DeclId> {
            s.sema
                .ast
                .decls
                .function(f)
                .map(|x| s.sema.ast.lists.iter::<kiln_ast::DeclId>(x.params).collect())
                .unwrap_or_default()
        };
        let (pp, np) = (params(self, p), params(self, n));
        let is_pack = |s: &Self, d: kiln_ast::DeclId| {
            s.sema
                .ast
                .decls
                .param(d)
                .is_some_and(|x| x.flags & kiln_ast::decl::ParamData::PACK != 0)
        };
        let packs = pp.iter().filter(|&&d| is_pack(self, d)).count();
        let extra = (np.len() + packs).saturating_sub(pp.len());
        let lens: Vec<Option<usize>> = if packs > 1 {
            pp.iter()
                .map(|&d| if is_pack(self, d) { self.param_pack_len(d) } else { None })
                .collect()
        } else {
            Vec::new()
        };
        let mut j = 0;
        for (k, &a) in pp.iter().enumerate() {
            let retained = np.get(j).is_some_and(|&b| is_pack(self, b));
            let len = match lens.get(k) {
                Some(&len) => len,
                None if is_pack(self, a) && packs == 1 && !retained => Some(extra),
                None => None,
            };
            if let Some(len) = len {
                let end = (j + len).min(np.len());
                let elems = self.sema.ast.lists.push(&np[j..end]);
                self.locals.entry(a).or_insert(DeclOrPack::Pack(elems));
                j = end;
            } else if let Some(&b) = np.get(j) {
                self.locals.entry(a).or_insert(DeclOrPack::Decl(b));
                j += 1;
            }
        }
    }

    /// The call operator's constraints stay the pattern's, checked with
    /// this instantiation's levels outside the operator's own (as a class
    /// template member's, `ConceptState::member_constraints`,
    /// spec/sema-templates.md).
    fn lambda_constraints(
        &mut self,
        pattern_template: Option<kiln_ast::DeclId>,
        call_op: kiln_ast::DeclId,
        new_op: kiln_ast::DeclId,
        loc: Loc,
    ) -> SubstResult<()> {
        let (pat, new) = match pattern_template {
            Some(t) => match self.sema.ast.described_template(new_op) {
                Some(x) if !self.sema.associated_constraints(t).is_empty() => (t, x),
                _ => return Ok(()),
            },
            None if self.sema.ast.templates.trailing_requires.get(call_op).is_some() => {
                (call_op, new_op)
            }
            None => return Ok(()),
        };
        let (first, args) = self.composed_constraint_levels(pat, self.args.clone(), loc)?;
        let packs = self.constraint_packs(first);
        let args = self.lambda_constraint_levels(&packs, args, loc)?;
        self.record_composed_constraints(new, pat, first, args);
        self.pick_constraint_locals(new, &packs, loc)
    }

    /// Records that `new`, rebuilt from `pat`, has `pat`'s constraints
    /// checked with `args` outside its own level
    /// (`ConceptState::member_constraints`). A pattern that is itself
    /// rebuilt from an enclosing template's (a lambda or a local class in
    /// a generic lambda in a template, `[]<class U>(U) { return []<class
    /// V>(V) requires C<T, U, V> {}; }`: the inner lambda was rebuilt when
    /// the template was instantiated, with `U` retained) keeps the
    /// original's constraints, so they are checked with the levels that
    /// pattern recorded, its retained levels this instantiation's
    /// ([temp.constr.decl]/3, [temp.constr.atomic]/3): else the
    /// parameters of the levels in between stay dependent.
    pub(crate) fn record_member_constraints(
        &mut self,
        new: kiln_ast::DeclId,
        pat: kiln_ast::DeclId,
        args: MultiLevelArgs,
        loc: Loc,
    ) -> SubstResult<()> {
        let (first, args) = self.composed_constraint_levels(pat, args, loc)?;
        self.record_composed_constraints(new, pat, first, args);
        Ok(())
    }

    /// The pattern whose constraints `pat`'s are, and `args`, levels of
    /// `pat`, as that pattern's.
    fn composed_constraint_levels(
        &mut self,
        pat: kiln_ast::DeclId,
        args: MultiLevelArgs,
        loc: Loc,
    ) -> SubstResult<(kiln_ast::DeclId, MultiLevelArgs)> {
        Ok(match self.sema.inst.concepts.member_constraints.get(&pat).cloned() {
            Some((p0, a0)) if p0 != pat => (p0, self.compose_levels(a0, args, loc)?),
            _ => (pat, args),
        })
    }

    /// [`Self::record_member_constraints`] of `new`, rebuilt from `from`,
    /// whose constraints are the original pattern `pat`'s, with `pat`'s
    /// levels `args`.
    fn record_composed_constraints(
        &mut self,
        new: kiln_ast::DeclId,
        from: kiln_ast::DeclId,
        pat: kiln_ast::DeclId,
        args: MultiLevelArgs,
    ) {
        let prev_locals = self.sema.open_fn_constraint_locals(from);
        self.sema.inst.concepts.member_constraints.insert(new, (pat, args));
        if self.sema.constraint_has_enclosing_fn(new)
            && (!self.locals.is_empty() || prev_locals.is_some())
        {
            let captured = self.capture_member_constraint_locals(prev_locals.as_deref());
            if !captured.is_empty() {
                self.sema.insert_open_fn_constraint_locals(new, captured);
            }
        }
    }

    /// Captures and composes enclosing local-declaration mappings from
    /// `prev` (if this pattern was already rebuilt by an outer substitution)
    /// and `self.locals`, for deferred constraint satisfaction of a local
    /// entity (WP-3975, WP-3981).
    fn capture_member_constraint_locals(
        &mut self,
        prev: Option<&[(kiln_ast::DeclId, DeclOrPack)]>,
    ) -> Vec<(kiln_ast::DeclId, DeclOrPack)> {
        let mut map: kiln_source::fx::FxHashMap<kiln_ast::DeclId, DeclOrPack> =
            kiln_source::fx::FxHashMap::default();
        if let Some(prev) = prev {
            for &(k, v) in prev {
                let mapped = match v {
                    DeclOrPack::Decl(d) => self.locals.get(&d).copied().unwrap_or(v),
                    DeclOrPack::Pack(l) => {
                        let ds: Vec<kiln_ast::DeclId> = self.sema.ast.lists.iter(l).collect();
                        let mut changed = false;
                        let mut out = Vec::with_capacity(ds.len());
                        for d in ds {
                            match self.locals.get(&d).copied() {
                                Some(DeclOrPack::Decl(x)) => {
                                    changed |= x != d;
                                    out.push(x);
                                }
                                Some(DeclOrPack::Pack(l2)) => {
                                    changed = true;
                                    out.extend(self.sema.ast.lists.iter::<kiln_ast::DeclId>(l2));
                                }
                                None => out.push(d),
                            }
                        }
                        if changed { DeclOrPack::Pack(self.sema.ast.lists.push(&out)) } else { v }
                    }
                };
                if !matches!(mapped, DeclOrPack::Decl(d) if d == k) {
                    map.insert(k, mapped);
                }
            }
        }
        for (&k, &v) in &self.locals {
            if !matches!(v, DeclOrPack::Decl(d) if d == k) {
                map.entry(k).or_insert(v);
            }
        }
        // A template parameter is read from the levels. One mapped here is
        // that of a head rebuilt while its level was retained, which
        // `sizeof...` would keep naming once the level is known.
        let mut out: Vec<_> =
            map.into_iter().filter(|&(k, _)| self.sema.ast.template_parm(k).is_none()).collect();
        out.sort_unstable_by_key(|&(k, _)| k.raw());
        out
    }

    /// `outer`, levels recorded against an original pattern whose
    /// retained levels (explicit, or implicit past its end) are the levels
    /// of the rebuilt pattern being substituted with `inner`: `outer`'s
    /// substituted levels (their arguments substituted with `inner` where
    /// they still name its parameters), each retained one replaced by
    /// `inner`'s next level, then `inner`'s remaining levels.
    fn compose_levels(
        &mut self,
        outer: MultiLevelArgs,
        inner: MultiLevelArgs,
        loc: Loc,
    ) -> SubstResult<MultiLevelArgs> {
        let mut rest = inner.levels.into_iter();
        let mut out = MultiLevelArgs::new();
        for l in outer.levels {
            match l.mode {
                LevelMode::Substitute => {
                    let args = if self.sema.levels_dependent(&MultiLevelArgs { levels: vec![l] }) {
                        self.args(l.args, loc)?
                    } else {
                        l.args
                    };
                    out.push(args, l.assoc, LevelMode::Substitute);
                }
                LevelMode::Retain => out.levels.push(rest.next().unwrap_or(l)),
            }
        }
        out.levels.extend(rest);
        Ok(out)
    }

    /// The levels the constraints of an original pattern (a call operator
    /// or its template), which name `packs` unexpanded, are checked with:
    /// `args`, this substitution's as the pattern's. A pack of an enclosing
    /// template that the constraints name unexpanded makes the
    /// lambda-expression contain it ([temp.variadic]/5), so an expansion
    /// around the lambda expands it even when nothing else in the lambda
    /// names it: it is
    /// reached here (a probe stops at it, [`Self::pack_reached`]), and
    /// its argument becomes the element being substituted, so
    /// `[]<class U>() requires C<U, Ts> {}...` checks `C<U, Ti>` for the
    /// `i`th closure.
    fn lambda_constraint_levels(
        &mut self,
        packs: &[kiln_ast::DeclId],
        mut args: MultiLevelArgs,
        loc: Loc,
    ) -> SubstResult<MultiLevelArgs> {
        if self.pack.keep && self.pack_index.is_none() {
            return Ok(args);
        }
        for &p in packs {
            let Some(info) = self.sema.ast.template_parm(p).copied() else { continue };
            let Some(level) = args.levels.get(usize::from(info.depth)) else { continue };
            if level.mode != LevelMode::Substitute {
                continue;
            }
            let level_args = level.args;
            let mut list: Vec<TemplateArg> = self.sema.ast.types.args(level_args).to_vec();
            let Some(slot) = list.get_mut(usize::from(info.index)) else { continue };
            let ArgView::Pack(l) = slot.view() else { continue };
            let elems = self.sema.ast.types.args(l);
            let n = u32::try_from(elems.len()).unwrap_or(u32::MAX);
            let i = self.pack_reached(n, |s| s.parm_pack_name(Some(p)), loc)?;
            let Some(&elem) = self.sema.ast.types.args(l).get(i as usize) else {
                return Err(SubstFail);
            };
            *slot = elem;
            let new_args = self.sema.ast.types.arg_list(&list);
            if let Some(level) = args.levels.get_mut(usize::from(info.depth)) {
                level.args = new_args;
            }
        }
        Ok(args)
    }

    /// The packs the constraints of `pat` (a call operator or its template)
    /// name unexpanded.
    fn constraint_packs(&self, pat: kiln_ast::DeclId) -> Vec<kiln_ast::DeclId> {
        let exprs = if self.sema.ast.template_info(pat).is_some() {
            self.sema.associated_constraints(pat)
        } else {
            self.sema.ast.templates.trailing_requires.get(pat).copied().into_iter().collect()
        };
        let mut packs = Vec::new();
        for e in exprs {
            for p in self.sema.unexpanded_packs(PackOperand::Expr(e)) {
                if !packs.contains(&p) {
                    packs.push(p);
                }
            }
        }
        packs
    }

    /// [`Self::lambda_constraint_levels`] for a function parameter pack (or
    /// another pack of locals) among `packs`: the constraints of `new` name
    /// the element being substituted
    /// (`FnState::member_constraint_locals`).
    fn pick_constraint_locals(
        &mut self,
        new: kiln_ast::DeclId,
        packs: &[kiln_ast::DeclId],
        loc: Loc,
    ) -> SubstResult<()> {
        if self.pack.keep && self.pack_index.is_none()
            || packs.iter().all(|&p| self.sema.ast.template_parm(p).is_some())
        {
            return Ok(());
        }
        let Some(mut locals) = self.sema.open_fn_constraint_locals(new) else { return Ok(()) };
        for (p, v) in &mut locals {
            let DeclOrPack::Pack(l) = *v else { continue };
            if !packs.contains(p) {
                continue;
            }
            let elems: Vec<kiln_ast::DeclId> = self.sema.ast.lists.iter(l).collect();
            let n = u32::try_from(elems.len()).unwrap_or(u32::MAX);
            let i = self.pack_reached(n, |s| s.parm_pack_name(Some(*p)), loc)?;
            *v = DeclOrPack::Decl(*elems.get(i as usize).ok_or(SubstFail)?);
        }
        self.sema.insert_open_fn_constraint_locals(new, locals);
        Ok(())
    }

    /// The default arguments of pattern call operator `pat` on `f`; the
    /// pattern's parameters stay mapped to `f`'s for the body.
    fn lambda_default_args(&mut self, pat: kiln_ast::DeclId, f: kiln_ast::DeclId) {
        let params = |s: &Self, x: kiln_ast::DeclId| -> Vec<kiln_ast::DeclId> {
            s.sema
                .ast
                .decls
                .function(x)
                .map(|fd| s.sema.ast.lists.iter::<kiln_ast::DeclId>(fd.params).collect())
                .unwrap_or_default()
        };
        let pp = params(self, pat);
        let fp = params(self, f);
        if pp.iter().any(|&p| self.sema.ast.decls.param(p).is_some_and(|x| x.default_arg.is_some()))
        {
            self.default_args(pat, f);
        }
        self.map_params(&pp, &fp);
    }

    /// Inside a lambda body being rebuilt, a shared (non-dependent)
    /// expression still uses `this` and the enclosing variables in the
    /// new closure: each potentially evaluated `this` in it is captured
    /// (clang `MarkThisReferenced` on an unchanged `CXXThisExpr`), and so
    /// is each variable it names, as a fresh reference would capture it
    /// (clang `MarkDeclRefReferenced` on an unchanged `DeclRefExpr`):
    /// at once if it cannot be usable in constant expressions, else at
    /// the end of the full-expression (the shared reference's
    /// `pending_odr` entry, or a potential capture while the rebuilt body
    /// is still dependent; WP-581).
    pub(crate) fn note_shared_captures(&mut self, e: ExprId) {
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            let n = *self.sema.ast.exprs.get(x);
            match n.kind() {
                ExprKind::CXXThisExpr => self.sema.note_this_use(n.loc()),
                ExprKind::DeclRefExpr => {
                    let d = self.sema.ast.exprs.decl(x);
                    if matches!(
                        self.sema.kind_of(d),
                        DeclKind::Var | DeclKind::ParmVar | DeclKind::Binding
                    ) {
                        let _ = self.sema.capture_at_decl_ref(d, n.loc());
                        if self.sema.in_template() && self.sema.unevaluated == 0 {
                            self.sema.note_potential_capture(x, d);
                        }
                    }
                }
                // Unevaluated operands and nested closures (their own
                // captures are complete) are not uses.
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXTypeidExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::LambdaExpr
                | ExprKind::RequiresExpr => {}
                _ => self.sema.ast.exprs.children_into(x, &self.sema.ast.lists, &mut stack),
            }
        }
    }
}

/// Pushes `d` and any structured bindings of a decomposition declaration to
/// `out`.
fn push_local_decl(ast: &kiln_ast::Ast, d: kiln_ast::DeclId, out: &mut Vec<kiln_ast::DeclId>) {
    out.push(d);
    if let Some(bs) = ast.decls.decomp_bindings(d) {
        out.extend(ast.lists.iter::<kiln_ast::DeclId>(bs));
    }
}

/// Whether expression `root` contains a `LambdaExpr` whose closure record is
/// `target` (including inside init-capture initializers or GNU statement
/// expressions, whose declared locals are appended to `out` if `target` is
/// found inside them).
fn expr_has_target(
    ast: &kiln_ast::Ast,
    root: ExprId,
    target: kiln_ast::DeclId,
    out: &mut Vec<kiln_ast::DeclId>,
) -> bool {
    let mut stack = vec![root];
    while let Some(e) = stack.pop() {
        match ast.exprs.get(e).kind() {
            ExprKind::LambdaExpr => {
                let data = ast.exprs.lambdas.get(ast.exprs.lambda_id(e));
                if data.closure == target {
                    return true;
                }
                for cap in &data.captures {
                    if cap.init
                        && let Some(v) = cap.var
                        && let Some(init) = ast.decls.var(v).and_then(|x| x.init)
                    {
                        stack.push(init);
                    }
                }
            }
            ExprKind::RequiresExpr => {
                if let Some(rq) = ast.requires_of(e) {
                    for &r in ast.templates.requirements(rq) {
                        match r {
                            kiln_ast::templates::Requirement::Simple(x)
                            | kiln_ast::templates::Requirement::Nested(x) => stack.push(x),
                            kiln_ast::templates::Requirement::Compound { expr, .. } => {
                                stack.push(expr);
                            }
                            kiln_ast::templates::Requirement::Type(..) => {}
                        }
                    }
                }
            }
            ExprKind::StmtExpr => {
                let mark = out.len();
                if collect_locals_for_target(ast, ast.exprs.stmt_expr_body(e), target, out) {
                    return true;
                }
                out.truncate(mark);
            }
            _ => ast.exprs.children_into(e, &ast.lists, &mut stack),
        }
    }
    false
}

/// Checks whether `v` is `target` or its initializer contains `target`,
/// otherwise appends `v` (and any decomposition bindings) to `out`.
fn visit_var_for_target(
    ast: &kiln_ast::Ast,
    v: kiln_ast::DeclId,
    target: kiln_ast::DeclId,
    out: &mut Vec<kiln_ast::DeclId>,
) -> bool {
    if v == target {
        return true;
    }
    if let Some(init) = ast.decls.var(v).and_then(|x| x.init)
        && expr_has_target(ast, init, target, out)
    {
        return true;
    }
    push_local_decl(ast, v, out);
    false
}

/// Walks statement `s` tracking lexical scopes to locate `target` (a closure
/// `CXXRecord` or local `CXXRecord` declared in the enclosing function). On
/// `true`, `out` contains only the local declarations in lexical scope along
/// the path to `target` (isolating individual `template for` expansion
/// iterations and sibling blocks).
#[allow(clippy::too_many_lines, reason = "exhaustive dispatch over scoped statement kinds")]
fn collect_locals_for_target(
    ast: &kiln_ast::Ast,
    s: kiln_ast::StmtId,
    target: kiln_ast::DeclId,
    out: &mut Vec<kiln_ast::DeclId>,
) -> bool {
    use kiln_ast::stmt::StmtKind;
    let (stmts, lists) = (&ast.stmts, &ast.lists);
    match stmts.get(s).kind() {
        StmtKind::CompoundStmt => {
            let mark = out.len();
            for c in lists.iter::<kiln_ast::StmtId>(stmts.compound_body(s)) {
                if collect_locals_for_target(ast, c, target, out) {
                    return true;
                }
            }
            out.truncate(mark);
            false
        }
        StmtKind::DeclStmt => {
            for d in lists.iter::<kiln_ast::DeclId>(stmts.decl_stmt_decls(s)) {
                if visit_var_for_target(ast, d, target, out) {
                    return true;
                }
            }
            false
        }
        StmtKind::ExprStmt => expr_has_target(ast, stmts.expr_stmt_expr(s), target, out),
        StmtKind::ReturnStmt => {
            stmts.return_value(s).is_some_and(|e| expr_has_target(ast, e, target, out))
        }
        StmtKind::CoreturnStmt => {
            stmts.coreturn_operand(s).is_some_and(|e| expr_has_target(ast, e, target, out))
        }
        StmtKind::CoroutineBodyStmt => {
            collect_locals_for_target(ast, stmts.coroutine_body(s).body, target, out)
        }
        StmtKind::IfStmt => {
            let mark = out.len();
            let i = *stmts.if_data(s);
            if i.init.is_some_and(|x| collect_locals_for_target(ast, x, target, out))
                || i.cond_var.is_some_and(|v| visit_var_for_target(ast, v, target, out))
                || i.cond.is_some_and(|e| expr_has_target(ast, e, target, out))
            {
                return true;
            }
            let branch_mark = out.len();
            if i.then.is_some_and(|x| collect_locals_for_target(ast, x, target, out)) {
                return true;
            }
            out.truncate(branch_mark);
            if i.els.is_some_and(|x| collect_locals_for_target(ast, x, target, out)) {
                return true;
            }
            out.truncate(mark);
            false
        }
        StmtKind::SwitchStmt => {
            let mark = out.len();
            let w = *stmts.switch_data(s);
            if w.init.is_some_and(|x| collect_locals_for_target(ast, x, target, out))
                || w.cond_var.is_some_and(|v| visit_var_for_target(ast, v, target, out))
                || expr_has_target(ast, w.cond, target, out)
                || collect_locals_for_target(ast, w.body, target, out)
            {
                return true;
            }
            out.truncate(mark);
            false
        }
        StmtKind::CaseStmt => {
            let c = *stmts.case_data(s);
            expr_has_target(ast, c.lhs, target, out)
                || c.rhs.is_some_and(|e| expr_has_target(ast, e, target, out))
                || collect_locals_for_target(ast, c.sub, target, out)
        }
        StmtKind::DefaultStmt => collect_locals_for_target(ast, stmts.default_sub(s), target, out),
        StmtKind::LabelStmt | StmtKind::AttributedStmt => {
            collect_locals_for_target(ast, stmts.sub_stmt(s), target, out)
        }
        StmtKind::WhileStmt | StmtKind::ForStmt => {
            let mark = out.len();
            let l = *stmts.loop_data(s);
            if l.init.is_some_and(|x| collect_locals_for_target(ast, x, target, out))
                || l.cond_var.is_some_and(|v| visit_var_for_target(ast, v, target, out))
                || l.cond.is_some_and(|e| expr_has_target(ast, e, target, out))
                || l.inc.is_some_and(|e| expr_has_target(ast, e, target, out))
                || l.body.is_some_and(|x| collect_locals_for_target(ast, x, target, out))
            {
                return true;
            }
            out.truncate(mark);
            false
        }
        StmtKind::DoStmt => {
            let mark = out.len();
            let l = *stmts.loop_data(s);
            if l.body.is_some_and(|x| collect_locals_for_target(ast, x, target, out))
                || l.cond.is_some_and(|e| expr_has_target(ast, e, target, out))
            {
                return true;
            }
            out.truncate(mark);
            false
        }
        StmtKind::CXXForRangeStmt => {
            let mark = out.len();
            let r = *stmts.range_for_data(s);
            if r.init.is_some_and(|x| collect_locals_for_target(ast, x, target, out))
                || visit_var_for_target(ast, r.range, target, out)
                || visit_var_for_target(ast, r.loop_var, target, out)
                || collect_locals_for_target(ast, r.body, target, out)
            {
                return true;
            }
            out.truncate(mark);
            false
        }
        StmtKind::CXXExpansionStmt => {
            let mark = out.len();
            let x = *stmts.expansion_data(s);
            if x.init.is_some_and(|st| collect_locals_for_target(ast, st, target, out)) {
                return true;
            }
            if stmts.expansion_expanded(s) {
                for p in lists.iter::<kiln_ast::StmtId>(x.prelude) {
                    if collect_locals_for_target(ast, p, target, out) {
                        return true;
                    }
                }
                let exp_mark = out.len();
                for exp in lists.iter::<kiln_ast::StmtId>(x.expansions) {
                    if collect_locals_for_target(ast, exp, target, out) {
                        return true;
                    }
                    out.truncate(exp_mark);
                }
            } else if x.range_init.is_some_and(|e| expr_has_target(ast, e, target, out))
                || lists.iter::<ExprId>(x.exprs).any(|e| expr_has_target(ast, e, target, out))
                || visit_var_for_target(ast, x.decl, target, out)
                || collect_locals_for_target(ast, x.body, target, out)
            {
                return true;
            }
            out.truncate(mark);
            false
        }
        StmtKind::CXXTryStmt => {
            let mark = out.len();
            if collect_locals_for_target(ast, stmts.try_block(s), target, out) {
                return true;
            }
            out.truncate(mark);
            for h in lists.iter::<kiln_ast::StmtId>(stmts.try_handlers(s)) {
                if collect_locals_for_target(ast, h, target, out) {
                    return true;
                }
            }
            out.truncate(mark);
            false
        }
        StmtKind::CXXCatchStmt => {
            let mark = out.len();
            if let Some(v) = stmts.catch_var(s) {
                if v == target {
                    return true;
                }
                push_local_decl(ast, v, out);
            }
            if collect_locals_for_target(ast, stmts.catch_block(s), target, out) {
                return true;
            }
            out.truncate(mark);
            false
        }
        _ => false,
    }
}

/// Collects every local declaration (`DeclStmt`s, condition variables, catch
/// variables, range-for variables, expansion-statement variables, plus any
/// decomposition bindings) within statement `root`, in statement order.
/// When `include_expansion_patterns` is true, also walks the pattern `decl`
/// and `body` of expanded `CXXExpansionStmt`s (needed when the enclosing
/// function is a non-template function whose `template for` expanded in place).
fn collect_body_locals(
    ast: &kiln_ast::Ast,
    root: kiln_ast::StmtId,
    include_expansion_patterns: bool,
    out: &mut Vec<kiln_ast::DeclId>,
) {
    use kiln_ast::stmt::StmtKind;
    let mut stack = vec![root];
    let (stmts, lists) = (&ast.stmts, &ast.lists);
    while let Some(s) = stack.pop() {
        match stmts.get(s).kind() {
            StmtKind::CompoundStmt => {
                let kids: Vec<_> = lists.iter::<kiln_ast::StmtId>(stmts.compound_body(s)).collect();
                stack.extend(kids.into_iter().rev());
            }
            StmtKind::CoroutineBodyStmt => stack.push(stmts.coroutine_body(s).body),
            StmtKind::DeclStmt => {
                for d in lists.iter::<kiln_ast::DeclId>(stmts.decl_stmt_decls(s)) {
                    push_local_decl(ast, d, out);
                }
            }
            StmtKind::IfStmt => {
                let i = *stmts.if_data(s);
                if let Some(v) = i.cond_var {
                    push_local_decl(ast, v, out);
                }
                stack.extend([i.els, i.then, i.init].into_iter().flatten());
            }
            StmtKind::SwitchStmt => {
                let w = *stmts.switch_data(s);
                if let Some(v) = w.cond_var {
                    push_local_decl(ast, v, out);
                }
                stack.extend([Some(w.body), w.init].into_iter().flatten());
            }
            StmtKind::CaseStmt => stack.push(stmts.case_data(s).sub),
            StmtKind::DefaultStmt => stack.push(stmts.default_sub(s)),
            StmtKind::LabelStmt | StmtKind::AttributedStmt => stack.push(stmts.sub_stmt(s)),
            StmtKind::WhileStmt | StmtKind::ForStmt => {
                let l = *stmts.loop_data(s);
                if let Some(v) = l.cond_var {
                    push_local_decl(ast, v, out);
                }
                stack.extend([l.body, l.init].into_iter().flatten());
            }
            StmtKind::DoStmt => stack.extend(stmts.loop_data(s).body),
            StmtKind::CXXForRangeStmt => {
                let r = *stmts.range_for_data(s);
                push_local_decl(ast, r.loop_var, out);
                stack.extend([Some(r.body), r.init].into_iter().flatten());
            }
            StmtKind::CXXExpansionStmt => {
                let x = *stmts.expansion_data(s);
                if stmts.expansion_expanded(s) {
                    let kids: Vec<_> = lists
                        .iter::<kiln_ast::StmtId>(x.prelude)
                        .chain(lists.iter::<kiln_ast::StmtId>(x.expansions))
                        .collect();
                    stack.extend(kids.into_iter().rev());
                    if include_expansion_patterns {
                        push_local_decl(ast, x.decl, out);
                        stack.push(x.body);
                    }
                } else {
                    push_local_decl(ast, x.decl, out);
                    stack.push(x.body);
                }
                stack.extend(x.init);
            }
            StmtKind::CXXTryStmt => {
                let hs: Vec<_> = lists.iter::<kiln_ast::StmtId>(stmts.try_handlers(s)).collect();
                stack.extend(hs.into_iter().rev());
                stack.push(stmts.try_block(s));
            }
            StmtKind::CXXCatchStmt => {
                if let Some(v) = stmts.catch_var(s) {
                    push_local_decl(ast, v, out);
                }
                stack.push(stmts.catch_block(s));
            }
            _ => {}
        }
    }
}
