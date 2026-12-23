//! Lambda captures ([expr.prim.lambda.capture]; WP-075,
//! spec/sema-lambda.md §3).
//!
//! A name of a variable of an enclosing function, or `this`, used in a
//! lambda's compound-statement is captured by every lambda between the
//! use and the entity's home (clang `tryCaptureVariable` /
//! `CheckCXXThisCapture`). Explicit captures are processed at the
//! introducer; implicit ones at the odr-use: at once for a variable that
//! cannot be usable in constant expressions, else at the end of the
//! full-expression once the use is known not to be `non_odr_use_constant`.
//! The closure's members and their initializers are made at the lambda's
//! `}` ([`Sema::finish_captures`]).

use kiln_ast::decl::{DeclFlags, DeclKind, DefinitionBits, InitStyle, VarSpec};
use kiln_ast::expr::{ExprDeps, ExprFlags, ExprKind, UnaryOp};
use kiln_ast::ids::{ExprId, LambdaId};
use kiln_ast::lambda::{CaptureDefault, CaptureKind, LambdaCapture};
use kiln_ast::names::DeclName;
use kiln_ast::types::{AutoKeyword, Quals};
use kiln_ast::{DeclHead, DeclId, QualType};
use kiln_diag::{DiagId, FixIt};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, Span};

use super::{LambdaIntroducer, LambdaScope};
use crate::Sema;
use crate::class::InitEntity;
use crate::conv::bases::{BaseSearch, ambiguous_paths_string, find_base};
use crate::declspec::ParamInfo;
use crate::init::Initializer;
use crate::lookup::LookupKind;
use crate::scope::ScopeKind;

/// Whether a declaration of kind `k` names an entity a lambda can
/// capture ([expr.prim.lambda.capture]/4: a local entity, [basic.pre]/9):
/// a variable, a structured binding or a result binding.
fn is_capturable_kind(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::Var | DeclKind::ParmVar | DeclKind::Binding | DeclKind::ContractResultName
    )
}

/// How a variable is being captured (clang `TryCaptureKind`).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum TryCapture {
    /// Through a capture-default.
    Implicit,
    /// A simple-capture `x` of the lambda being introduced.
    ExplicitByCopy,
    /// A simple-capture `&x` of the lambda being introduced.
    ExplicitByRef,
}

/// The outcome of [`Sema::try_capture_var`].
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub(crate) enum Captured {
    /// The variable is not from outside the innermost lambda (or has no
    /// automatic storage duration): nothing to capture.
    NotNeeded,
    /// Captured by every lambda up to its home: the type of an
    /// id-expression naming it ([expr.prim.id.unqual]/3).
    Yes(QualType),
    /// It cannot be captured (diagnosed when building).
    Failed,
}

/// An init-capture whose variable is declared when the body opens.
#[derive(Copy, Clone, Debug)]
pub(crate) struct InitCapture {
    /// Its index among the lambda's captures.
    pub(crate) index: usize,
    pub(crate) name: Symbol,
    /// Its variable, with its deduced type and converted initializer.
    pub(crate) var: DeclId,
}

impl Sema<'_, '_> {
    /// The lambda whose function call operator is `f`.
    pub(crate) fn lambda_of_call_op(&self, f: DeclId) -> Option<LambdaId> {
        self.ast.call_op_lambda(f)
    }

    /// Whether the current context is a lambda body nested in a templated
    /// entity other than a generic lambda's call operator: a function or
    /// class template, a member of one, or an instantiation of either
    /// (WP-1640: where GCC 16.1 rejects `alignas(*&i)` under `[=]`).
    pub(crate) fn lambda_in_enclosing_template(&self) -> bool {
        let mut c = self.ctx;
        let mut in_lambda = false;
        // Bounded like `capture_chain`.
        for _ in 0..4096 {
            let call_op = self
                .lambda_of_call_op(c)
                .or_else(|| self.ast.instantiated_from(c).and_then(|p| self.lambda_of_call_op(p)));
            if let Some(l) = call_op {
                in_lambda = true;
                let Some(p) = self.lambda_parent(l) else { return false };
                c = p;
                continue;
            }
            match self.ast.decls.get(c).kind() {
                DeclKind::TranslationUnit | DeclKind::Namespace => return false,
                DeclKind::ClassTemplatePartialSpecialization => return in_lambda,
                _ if self.ast.described_template(c).is_some()
                    || self.ast.instantiated_from(c).is_some()
                    || self.ast.partial_spec_info(c).is_some() =>
                {
                    return in_lambda;
                }
                _ => {}
            }
            let Some(p) = self.ast.decls.lexical_ctx(c).or_else(|| self.ast.decls.get(c).ctx())
            else {
                return false;
            };
            c = p;
        }
        false
    }

    /// The enclosing context used to check captures.
    fn lambda_parent(&self, l: LambdaId) -> Option<DeclId> {
        // Clang 22 diagnoses captures across an enumeration at the use.
        // Local enum lambdas still share the surrounding numbering stream.
        if self.clang_compat >= 22
            && let Some(scope) = self.lambdas.iter().rev().find(|s| s.id == l)
            && self.kind_of(scope.saved_ctx) == DeclKind::Enum
        {
            return Some(scope.saved_ctx);
        }
        self.ast.decls.get(self.ast.exprs.lambdas.get(l).closure).ctx()
    }

    /// The open lambda `l`'s saved state.
    fn lambda_scope_mut(&mut self, l: LambdaId) -> Option<&mut LambdaScope> {
        self.lambdas.iter_mut().rev().find(|s| s.id == l)
    }

    /// The type of the member holding capture `i` of lambda `l`.
    fn capture_type(&self, l: LambdaId, i: usize) -> QualType {
        if let Some(s) = self.lambdas.iter().rev().find(|s| s.id == l)
            && let Some(&t) = s.cap_tys.get(i)
        {
            return t;
        }
        self.ast.exprs.lambdas.get(l).captures[i]
            .field
            .and_then(|f| self.ast.decls.get(f).ty())
            .unwrap_or(QualType::ERROR)
    }

    /// The lambda whose init-capture declares variable `d`.
    pub(crate) fn init_capture_owner(&self, d: DeclId) -> Option<(LambdaId, usize)> {
        let f = self.ast.decls.get(d).ctx()?;
        let l = self.lambda_of_call_op(f)?;
        let i = self
            .ast
            .exprs
            .lambdas
            .get(l)
            .captures
            .iter()
            .position(|c| c.init && c.var == Some(d))?;
        Some((l, i))
    }

    /// True if `d` is a variable or parameter with automatic storage
    /// duration ([basic.stc.auto]).
    pub(crate) fn has_local_storage(&self, d: DeclId) -> bool {
        match self.kind_of(d) {
            // A result binding is a local entity ([basic.pre]/9): a lambda
            // in its postcondition captures it (spec/contracts.md §5).
            DeclKind::ParmVar | DeclKind::ContractResultName => true,
            DeclKind::Var => {
                let Some(v) = self.ast.decls.var(d) else { return false };
                v.spec.tls() == kiln_ast::decl::TlsKind::None && !self.has_static_storage(d)
            }
            // A structured binding has its decomposition's storage
            // ([expr.prim.lambda.capture]/12 captures it as an entity).
            DeclKind::Binding => {
                self.ast.decls.binding_decomp(d).is_some_and(|v| self.has_local_storage(v))
            }
            _ => false,
        }
    }

    /// clang `VarDecl::mightBeUsableInConstantExpressions`: a reference,
    /// a `constexpr` variable or a `const` non-volatile integral or
    /// enumeration variable (not a parameter). Such a use is captured only
    /// once it is known to be an odr-use.
    pub(crate) fn might_be_constant(&self, d: DeclId) -> bool {
        if self.kind_of(d) != DeclKind::Var {
            return false;
        }
        let Some(t) = self.ast.decls.get(d).ty() else { return false };
        if self.ast.types.is_reference(t) {
            return true;
        }
        if self.ast.decls.var(d).is_some_and(|v| v.spec.is_constexpr()) {
            return true;
        }
        let q = self.ast.types.effective_quals(t);
        q.is_const() && !q.is_volatile() && self.is_integral_or_enum(t)
    }

    /// True if a use of variable `d` here may need a capture: it is a
    /// local of another function, or an init-capture.
    /// Whether context `c` is (lexically) nested in `outer`.
    fn is_nested_in(&self, c: DeclId, outer: DeclId) -> bool {
        let mut c = Some(c);
        for _ in 0..4096 {
            let Some(x) = c else { return false };
            if x == outer {
                return true;
            }
            c = self.ast.decls.lexical_ctx(x).or_else(|| self.ast.decls.get(x).ctx());
        }
        false
    }

    /// Whether `d` is declared in a block scope opened inside the
    /// innermost class scope, that of class `c` (a statement expression
    /// in one of its default member initializers or default arguments).
    fn local_of_open_block_in(&self, d: DeclId, c: DeclId) -> bool {
        let mut found = false;
        for s in self.scopes.iter().rev() {
            if s.kind == ScopeKind::Record {
                return found && s.entity.is_some_and(|e| self.ast.first(e) == self.ast.first(c));
            }
            found |= s.is_local() && s.locals.iter().any(|l| l.1 == d);
        }
        false
    }

    pub(crate) fn may_need_capture(&self, d: DeclId) -> bool {
        is_capturable_kind(self.kind_of(d))
            && (self.ast.decls.get(d).ctx() != Some(self.ctx)
                || self.init_capture_owner(d).is_some())
            && (self.has_local_storage(d) || self.init_capture_owner(d).is_some())
    }

    /// The lambdas between the current context and variable `d`'s home
    /// `home` that capture `d` anew, innermost first, and the capture
    /// they start from (an existing capture, or `d`'s own init-capture
    /// `owner`); `Err` with the outcome when no capture is possible.
    #[allow(clippy::type_complexity, reason = "a private helper's result")]
    fn capture_chain(
        &mut self,
        d: DeclId,
        loc: Loc,
        top: Option<LambdaId>,
        home: DeclId,
        owner: Option<(LambdaId, usize)>,
        build: bool,
    ) -> Result<(Vec<LambdaId>, Option<(LambdaId, usize)>), Captured> {
        let mut chain: Vec<LambdaId> = top.into_iter().collect();
        let mut start = None;
        let mut c = self.ctx;
        for _ in 0..4096 {
            if c == home {
                start = owner;
                break;
            }
            if let Some(l) = self.lambda_of_call_op(c) {
                let data = self.ast.exprs.lambdas.get(l);
                if let Some(i) = data.captures.iter().position(|x| x.var == Some(d)) {
                    start = Some((l, i));
                    break;
                }
                // A generic lambda's call operator being instantiated:
                // its closure is complete, and the pattern captured every
                // variable a specialization may odr-use. A use that is not
                // one still has the type a capture would give it under a
                // capture-default ([expr.prim.id.unqual]/3).
                if !self.lambdas.iter().any(|s| s.id == l) {
                    // An odr-use the pattern could not decide (a use in an
                    // instantiation-dependent full-expression, or the range
                    // of an expansion statement) of a variable no lambda
                    // can capture: diagnosed in the instantiation, as clang
                    // does (`tryCaptureVariable` there). Only a variable
                    // that might be usable in constant expressions has its
                    // capture deferred; any other was diagnosed when named.
                    if build
                        && top.is_none()
                        && data.default == CaptureDefault::None
                        && self.might_be_constant(d)
                    {
                        self.diagnose_impcap(d, loc, l, true);
                        return Err(Captured::Failed);
                    }
                    if build || data.default == CaptureDefault::None {
                        return Err(Captured::NotNeeded);
                    }
                    chain.push(l);
                    let Some(p) = self.lambda_parent(l) else { return Err(Captured::Failed) };
                    c = p;
                    continue;
                }
                if data.default == CaptureDefault::None {
                    if build {
                        self.diagnose_impcap(d, loc, l, false);
                    }
                    return Err(Captured::Failed);
                }
                // [expr.prim.lambda.capture]/7, [class.union.anon]/1: a
                // member of a block-scope anonymous union names a member
                // of its unnamed variable, which has no name to capture
                // (clang `isVariableCapturable`'s
                // `err_lambda_capture_anonymous_var`).
                if self.ast.decls.get(d).name().is_empty() {
                    if build {
                        let note = self.diag(DiagId::note_declared_at, self.ast.decls.get(d).loc());
                        let msg = self
                            .diag(DiagId::sema_lambda_capture_anonymous_var, loc)
                            .with_note(note);
                        self.emit(msg);
                    }
                    return Err(Captured::Failed);
                }
                chain.push(l);
                let Some(p) = self.lambda_parent(l) else { return Err(Captured::Failed) };
                c = p;
                continue;
            }
            if self.kind_of(c) == DeclKind::RequiresExprBody
                && let Some(p) = self.ast.decls.get(c).ctx()
            {
                c = p;
                continue;
            }
            // [basic.def.odr]/10: a local class's or enumeration's scope
            // between the variable's and the odr-use (a bit-field width,
            // an enumerator's value, a member's array bound) makes the
            // variable not odr-usable there, inside a lambda or not
            // (clang `getParentOfCapturingContextOrNull`). C has no such
            // rule: `enum { Z = sizeof(int[m]) }` is only not a constant.
            let tag_scope =
                !self.is_c() && matches!(self.kind_of(c), DeclKind::CXXRecord | DeclKind::Enum);
            // A local of a statement expression in a default member
            // initializer or default argument of the local class `c`
            // ([`Sema::block_decl_ctx`]): named in the same initializer,
            // it is the variable's own block (WP-2474).
            if tag_scope && self.local_of_open_block_in(d, c) {
                start = owner;
                break;
            }
            // A reference from outside any function nested in the
            // variable's (a default argument, an instantiated exception
            // specification) has nothing to capture in.
            if !(self.ast.decls.get(c).kind().is_function() || tag_scope)
                || !self.is_nested_in(c, home)
            {
                return Err(Captured::NotNeeded);
            }
            if build {
                self.diagnose_enclosing_local(d, loc, home);
            }
            return Err(Captured::Failed);
        }
        Ok((chain, start))
    }

    /// clang `tryCaptureVariable`: captures variable `d`, named at `loc`,
    /// in every lambda between the current context and its home, the
    /// innermost as `kind` (`top` is the lambda being introduced for an
    /// explicit capture). Without `build` only computes the outcome.
    pub(crate) fn try_capture_var(
        &mut self,
        d: DeclId,
        loc: Loc,
        kind: TryCapture,
        top: Option<LambdaId>,
        ellipsis: Loc,
        build: bool,
    ) -> Captured {
        if !is_capturable_kind(self.kind_of(d)) {
            return Captured::NotNeeded;
        }
        let owner = self.init_capture_owner(d);
        if owner.is_none() && !self.has_local_storage(d) {
            return Captured::NotNeeded;
        }
        // An init-capture named in its call operator's constraint is the
        // variable (P2036; `ConceptState::lambda_constraint`).
        if owner.is_some_and(|(l, _)| self.inst.concepts.lambda_constraint.contains(&l)) {
            return Captured::NotNeeded;
        }
        let Some(home) = self.ast.decls.get(d).ctx() else { return Captured::NotNeeded };
        let (chain, start) = match self.capture_chain(d, loc, top, home, owner, build) {
            Ok(x) => x,
            Err(c) => return c,
        };
        if chain.is_empty() && start.is_none() {
            return Captured::NotNeeded;
        }
        if let Some((l, i)) = start {
            self.mark_capture_used(l, i, build);
        }
        let (mut cap, mut rf) = if let Some((l, i)) = start {
            let cap = self.capture_type(l, i);
            let data = self.ast.exprs.lambdas.get(l);
            let copy = data.captures[i].kind == CaptureKind::ByCopy;
            let konst = copy && self.lambda_capture_const(l);
            let mut rf = self.non_reference(cap);
            if konst {
                rf = self.ast.types.qualify(rf, Quals::CONST);
            }
            (cap, rf)
        } else {
            let t = self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
            (t, self.non_reference(t))
        };
        let mut fresh: Vec<LambdaId> = Vec::new();
        // clang `tryCaptureVariable`: once a capture fails, the inner
        // lambdas' captures of the same use are not diagnosed again.
        let mut invalid = false;
        for (j, &l) in chain.iter().enumerate().rev() {
            let explicit = j == 0 && top == Some(l);
            let data = self.ast.exprs.lambdas.get(l);
            let init_at = if explicit { loc } else { data.default_loc };
            let by_ref = if explicit {
                kind == TryCapture::ExplicitByRef
            } else {
                data.default == CaptureDefault::ByRef
            };
            let mutable = !self.lambda_capture_const(l);
            if by_ref {
                cap = self.ast.types.lvalue_ref_to(rf);
            } else {
                // [expr.prim.lambda.capture]/10: the member has the
                // referenced type of a reference to an object.
                if self.ast.types.is_reference(cap) {
                    let p = self.non_reference(cap);
                    if !self.ast.types.is_function(p) {
                        cap = p;
                    }
                }
                rf = self.non_reference(cap);
                if !mutable && !self.ast.types.is_reference(cap) {
                    rf = self.ast.types.qualify(rf, Quals::CONST);
                }
                if build && !invalid {
                    let cap_idx = self.ast.exprs.lambdas.get(l).captures.len() as u32;
                    invalid = self.check_by_copy_capture(d, cap, loc, init_at, cap_idx);
                }
            }
            if invalid && let Some(s) = self.lambda_scope_mut(l) {
                s.capture_failed = true;
            }
            if build {
                let c = LambdaCapture {
                    kind: if by_ref { CaptureKind::ByRef } else { CaptureKind::ByCopy },
                    var: Some(d),
                    field: None,
                    loc,
                    ellipsis,
                    implicit: !explicit,
                    init: false,
                };
                self.add_capture(l, c, cap);
                if !explicit {
                    fresh.push(l);
                }
            }
        }
        if build {
            self.note_contract_capture_use(Some(d), loc, &fresh);
        }
        // A pack names its pattern ([temp.variadic]/5), as an uncaptured
        // pack's `DeclRefExpr`: a use of an init-capture pack `xs` of type
        // `auto...` names an element of a type deduced at instantiation,
        // a dependent type (clang deduces the pattern's `auto` as
        // dependent), not `const auto...`.
        if let kiln_ast::types::TypeView::PackExpansion { pattern, .. } =
            self.ast.types.view(rf.ty())
        {
            rf = if self.contains_undeduced_auto(pattern) {
                QualType::DEPENDENT
            } else {
                self.ast.types.qualify(pattern, rf.quals())
            };
        }
        Captured::Yes(rf)
    }

    /// clang `captureInLambda` for a by-copy capture of `d` as a member
    /// of type `cap` at `loc` ([expr.prim.lambda.capture]/10: the member
    /// is an object of that type, so the type is complete, sized and not
    /// abstract; [basic.types.general]/5, [class.abstract]/3), and not a
    /// variable length array, diagnosed at `init_at`. A dependent type is
    /// checked as the lambda is instantiated. True after an error.
    fn check_by_copy_capture(
        &mut self,
        d: DeclId,
        cap: QualType,
        loc: Loc,
        init_at: Loc,
        cap_idx: u32,
    ) -> bool {
        // A reference to a function stays a reference member (/10), and a
        // reference type is never incomplete ([basic.types.general]/5).
        if self.ast.types.is_dependent(cap)
            || cap == QualType::ERROR
            || self.ast.types.is_reference(cap)
        {
            return false;
        }
        // A variable length array (GNU extension) cannot be copied into a
        // member: clang's `BuildCaptureInit` initializes the member from
        // the array, at the capture (an implicit one at the
        // capture-default), which C forbids for a VLA.
        if matches!(
            self.ast.types.canonical_view(cap),
            kiln_ast::types::TypeView::VariableArray { .. }
        ) {
            self.error(DiagId::sema_vla_no_init, init_at);
            return true;
        }
        // `RequireCompleteSizedType`: an SVE vector has no size (a closure
        // member of it would be a sizeless field).
        let sizeless = self.ast.types.is_sizeless(cap);
        let collecting = !self.has_local_attempt_sink() && self.push_attempt_collector();
        let complete = !sizeless && self.require_complete(cap, loc);
        if collecting {
            let attempts = self.pop_attempt_collector();
            if !attempts.is_empty() {
                if let Some(tl) = self.note_token_less_lambda_capture(
                    kiln_ast::written_refs::TokenLessCause::None,
                    init_at,
                    cap_idx,
                ) {
                    self.attach_selection_attempts(
                        crate::performer::Performer::hook(tl, init_at),
                        attempts,
                    );
                } else {
                    self.propagate_selection_attempts(attempts);
                }
            }
        }
        if !complete {
            let msg = self
                .diag(DiagId::sema_capture_of_incomplete_or_sizeless_type, loc)
                .arg(self.decl_arg(d))
                .arg(u8::from(sizeless))
                .arg(self.ty_arg(cap));
            let msg = if sizeless { msg } else { self.incomplete_note(msg, cap) };
            self.emit(msg);
            return true;
        }
        // `RequireNonAbstractType`.
        let Some(c) = self.abstract_class(cap) else { return false };
        let msg = self.diag(DiagId::sema_capture_of_abstract_type, loc).arg(self.ty_arg(cap));
        let msg = self.pure_virtual_notes(msg, c);
        self.emit(msg);
        true
    }

    /// Whether a capture by copy of lambda `l` is `const` in its body
    /// ([expr.prim.id.unqual]/3): with an explicit object parameter, when
    /// the parameter's (referenced) type is const-qualified; otherwise
    /// unless the lambda is `mutable` (clang
    /// `LambdaScopeInfo::lambdaCaptureShouldBeConst`).
    ///
    /// The call operator is the one being analysed: inside a
    /// specialization of a generic lambda's call operator (its body
    /// instantiated), that specialization's explicit object parameter
    /// decides, so `const Self&` makes the captures const there and
    /// `Self&` does not (WP-364).
    pub(crate) fn lambda_capture_const(&self, l: LambdaId) -> bool {
        let data = self.ast.exprs.lambdas.get(l);
        let op = self.current_call_op(l).or(data.call_op);
        let obj = op.filter(|&f| self.has_explicit_object(f)).and_then(|f| {
            let x = self.ast.decls.function(f)?;
            self.ast.lists.iter::<DeclId>(x.params).next()
        });
        match obj.and_then(|p| self.ast.decls.get(p).ty()) {
            Some(t) => {
                let t = self
                    .ast
                    .types
                    .pointee(t)
                    .filter(|_| self.ast.types.is_reference(t))
                    .unwrap_or(t);
                self.ast.types.canonical(t).quals().contains(Quals::CONST)
            }
            None => !data.mutable,
        }
    }

    /// The call operator of lambda `l` (or a specialization of it) that
    /// encloses the current context, if any.
    fn current_call_op(&self, l: LambdaId) -> Option<DeclId> {
        let mut c = self.ctx;
        for _ in 0..4096 {
            if self.lambda_of_call_op(c) == Some(l) {
                return Some(c);
            }
            c = self.ast.decls.get(c).ctx()?;
        }
        None
    }

    /// [temp.dep.expr]/3 (P0847): whether a use of variable `d` in the
    /// current context names a capture by copy (existing, or implied by a
    /// `=` default) of a lambda whose explicit object parameter has a
    /// dependent type; such a use is type-dependent, its constness being
    /// that of each specialization's object parameter (clang
    /// `isCapturedByCopyInLambdaWithExplicitObjectParameter`).
    pub(crate) fn captured_by_copy_in_dependent_object_lambda(&self, d: DeclId) -> bool {
        let Some(home) = self.ast.decls.get(d).ctx() else { return false };
        let mut c = self.ctx;
        for _ in 0..4096 {
            if c == home {
                return false;
            }
            if let Some(l) = self.lambda_of_call_op(c) {
                let dependent = self.has_explicit_object(c)
                    && self
                        .ast
                        .decls
                        .function(c)
                        .and_then(|x| self.ast.lists.iter::<DeclId>(x.params).next())
                        .and_then(|p| self.ast.decls.get(p).ty())
                        .is_some_and(|t| self.ast.types.is_dependent(t));
                let data = self.ast.exprs.lambdas.get(l);
                if dependent {
                    let by_copy = match data.captures.iter().find(|x| x.var == Some(d)) {
                        Some(x) => x.kind == CaptureKind::ByCopy,
                        None => data.default == CaptureDefault::ByCopy,
                    };
                    if by_copy {
                        return true;
                    }
                }
                let Some(p) = self.lambda_parent(l) else { return false };
                c = p;
                continue;
            }
            if self.kind_of(c) == DeclKind::RequiresExprBody
                && let Some(p) = self.ast.decls.get(c).ctx()
            {
                c = p;
                continue;
            }
            return false;
        }
        false
    }

    /// `this` of type `ty` at `loc` (`implicit` for a member named without
    /// `this->`), type-dependent where the innermost enclosing lambda
    /// that captures `*this` has an explicit object parameter of
    /// dependent type that is not known to be const: the copy is const
    /// in a specialization whose object parameter is, so `this`, `x` and
    /// `decltype((x))` of a member `x` depend on it, as a variable
    /// captured by copy does ([temp.dep.expr]/3, [expr.prim.this]/2,
    /// [expr.prim.lambda.closure]/5; clang and GCC re-form them in each
    /// specialization; WP-1472).
    pub(crate) fn build_this(&mut self, ty: QualType, implicit: bool, loc: Loc) -> ExprId {
        let e = self.builder().this_expr(ty, implicit, loc);
        if self.this_depends_on_object_parameter() {
            self.ast.exprs.mark_type_dependent(e);
        }
        e
    }

    /// See [`Self::build_this`].
    fn this_depends_on_object_parameter(&self) -> bool {
        let mut c = self.ctx;
        for _ in 0..4096 {
            let Some(l) = self.lambda_of_call_op(c) else {
                if self.kind_of(c) == DeclKind::RequiresExprBody
                    && let Some(p) = self.ast.decls.get(c).ctx()
                {
                    c = p;
                    continue;
                }
                return false;
            };
            let data = self.ast.exprs.lambdas.get(l);
            if data.captures.iter().any(|x| x.kind == CaptureKind::StarThis) {
                if !self.has_explicit_object(c) {
                    return false;
                }
                let Some(t) = self
                    .ast
                    .decls
                    .function(c)
                    .and_then(|x| self.ast.lists.iter::<DeclId>(x.params).next())
                    .and_then(|p| self.ast.decls.get(p).ty())
                else {
                    return false;
                };
                if !self.ast.types.is_dependent(t) {
                    return false;
                }
                let t = self
                    .ast
                    .types
                    .pointee(t)
                    .filter(|_| self.ast.types.is_reference(t))
                    .unwrap_or(t);
                return !self.ast.types.canonical(t).quals().contains(Quals::CONST);
            }
            let Some(p) = self.lambda_parent(l) else { return false };
            c = p;
        }
        false
    }

    /// [expr.prim.lambda.closure]/5 (P0847) for a call at `loc` of `f`:
    /// [`Self::check_lambda_explicit_object_type`] for a specialization
    /// of a generic lambda's call operator (a non-template one was
    /// checked where it was declared). Returns false after an error.
    pub(crate) fn check_lambda_explicit_object_call(&mut self, f: DeclId, loc: Loc) -> bool {
        let Some(l) = self.ast.call_op_lambda(f) else { return true };
        let op = self.ast.exprs.lambdas.get(l).call_op;
        if op.is_some_and(|op| self.ast.first(op) == self.ast.first(f)) {
            return true;
        }
        self.check_lambda_explicit_object_type(f, loc)
    }

    /// [expr.prim.lambda.closure]/5 (P0847): the explicit object
    /// parameter of `f`, the call operator of a lambda with a
    /// lambda-capture, is of the closure type or of a class publicly and
    /// unambiguously derived from it (clang
    /// `DiagnoseInvalidExplicitObjectParameterInLambda`). Reports a
    /// violation at `loc` and returns false.
    pub(crate) fn check_lambda_explicit_object_type(&mut self, f: DeclId, loc: Loc) -> bool {
        if !self.has_explicit_object(f) {
            return true;
        }
        let Some(l) = self.ast.call_op_lambda(f) else { return true };
        let data = self.ast.exprs.lambdas.get(l);
        if data.default == CaptureDefault::None && data.captures.is_empty() {
            return true;
        }
        let closure = data.closure;
        let Some(p) =
            self.ast.decls.function(f).and_then(|x| self.ast.lists.iter::<DeclId>(x.params).next())
        else {
            return true;
        };
        let Some(t) = self.ast.decls.get(p).ty() else { return true };
        let t = self.ast.types.pointee(t).filter(|_| self.ast.types.is_reference(t)).unwrap_or(t);
        let t = QualType::unqual(self.ast.types.canonical(t).ty());
        if self.ast.types.is_dependent(t) || t == QualType::ERROR {
            return true;
        }
        let Some(r) = self.ast.types.as_record(t) else {
            return self.lambda_object_not_derived(t, loc);
        };
        if self.ast.first(r) == self.ast.first(closure) {
            return true;
        }
        let closure_ty = QualType::unqual(self.ast.types.record_type(closure));
        match find_base(self, r, closure) {
            BaseSearch::NotDerived => self.lambda_object_not_derived(t, loc),
            BaseSearch::Unique(path) => {
                self.check_lambda_object_base_access(t, closure_ty, &path, loc)
            }
            BaseSearch::Ambiguous(paths) => {
                let shown = ambiguous_paths_string(self, t, &paths);
                let m = self
                    .diag(DiagId::sema_explicit_object_lambda_ambiguous_base, loc)
                    .arg(self.ty_arg(closure_ty))
                    .arg(shown);
                self.emit(m);
                false
            }
        }
    }

    /// `the type must be the same as, or derived from the lambda`.
    fn lambda_object_not_derived(&mut self, t: QualType, loc: Loc) -> bool {
        let m = self
            .diag(DiagId::sema_explicit_object_lambda_capture_type, loc)
            .arg(self.ty_arg(t))
            .arg(0u8);
        self.emit(m);
        false
    }

    /// Records capture `c` of open lambda `l` with member type `ty`.
    fn add_capture(&mut self, l: LambdaId, c: LambdaCapture, ty: QualType) {
        self.ast.exprs.lambdas.get_mut(l).captures.push(c);
        if let Some(s) = self.lambda_scope_mut(l) {
            s.cap_tys.push(ty);
            s.cap_use.push(0);
        }
    }

    /// clang `Capture::markUsed`: capture `i` of lambda `l` is named, as
    /// an odr-use when `odr` (`-Wunused-lambda-capture`). No-op once the
    /// lambda is complete.
    fn mark_capture_used(&mut self, l: LambdaId, i: usize, odr: bool) {
        if let Some(u) = self.lambda_scope_mut(l).and_then(|s| s.cap_use.get_mut(i)) {
            *u |= if odr { 1 } else { 2 };
        }
    }

    /// The index of lambda `l`'s `this` / `*this` capture.
    fn this_capture_index(&self, l: LambdaId) -> Option<usize> {
        self.ast
            .exprs
            .lambdas
            .get(l)
            .captures
            .iter()
            .position(|c| matches!(c.kind, CaptureKind::This | CaptureKind::StarThis))
    }

    /// The type of a use of variable `d` at `loc` and whether it refers
    /// to an enclosing variable or capture (clang
    /// `getCapturedDeclRefType`), and the immediate capture of a variable
    /// that cannot be usable in constant expressions.
    pub(crate) fn capture_at_decl_ref(&mut self, d: DeclId, loc: Loc) -> Option<QualType> {
        if !self.may_need_capture(d) {
            return None;
        }
        let r = self.try_capture_var(d, loc, TryCapture::Implicit, None, Loc::INVALID, false);
        // A discarded statement only formally odr-uses `d` (clang's
        // `OdrUseContext::FormallyOdrUsed`): nothing is captured.
        if self.unevaluated == 0 && !self.might_be_constant(d) && !self.in_discarded_statement() {
            let _ = self.try_capture_var(d, loc, TryCapture::Implicit, None, Loc::INVALID, true);
        }
        match r {
            Captured::Yes(t) => Some(t),
            _ => None,
        }
    }

    /// At the end of a full-expression: a use of `d` at `loc` that is an
    /// odr-use captures it, if it might be usable in constant expressions
    /// (any other was captured when named).
    pub(crate) fn capture_odr_use(&mut self, d: DeclId, loc: Loc) {
        if self.might_be_constant(d) && self.may_need_capture(d) && !self.in_discarded_statement() {
            let _ = self.try_capture_var(d, loc, TryCapture::Implicit, None, Loc::INVALID, true);
        }
    }

    /// Whether an odr-use of captured entity `d` named here denotes a
    /// member of a closure object: some lambda between the current
    /// context and `d`'s scope captures it by copy, explicitly or by its
    /// `=` default ([expr.prim.lambda.capture]/11; a by-reference capture
    /// of a by-copy capture names the outer closure's member, /12). The
    /// Oven reads it ([`ExprFlags::NAMES_CLOSURE_COPY`]) for a name
    /// evaluated outside a call of the call operator, where no closure
    /// object exists (spec/sema-lambda.md §7).
    ///
    /// [`ExprFlags::NAMES_CLOSURE_COPY`]: kiln_ast::expr::ExprFlags::NAMES_CLOSURE_COPY
    pub(crate) fn odr_use_names_closure_copy(&self, d: DeclId) -> bool {
        let Some(home) = self.ast.decls.get(d).ctx() else { return false };
        let mut c = self.ctx;
        // Bounded like `capture_chain`.
        for _ in 0..4096 {
            if c == home {
                return false;
            }
            if let Some(l) = self.lambda_of_call_op(c) {
                let data = self.ast.exprs.lambdas.get(l);
                let kind = match data.captures.iter().find(|x| x.var == Some(d)) {
                    Some(x) => x.kind,
                    None => match data.default {
                        CaptureDefault::ByCopy => CaptureKind::ByCopy,
                        CaptureDefault::ByRef => CaptureKind::ByRef,
                        CaptureDefault::None => return false,
                    },
                };
                if kind == CaptureKind::ByCopy {
                    return true;
                }
                let Some(p) = self.lambda_parent(l) else { return false };
                c = p;
                continue;
            }
            let Some(p) = self.ast.decls.lexical_ctx(c).or_else(|| self.ast.decls.get(c).ctx())
            else {
                return false;
            };
            c = p;
        }
        false
    }

    /// Whether the lambda whose body is the current context captures
    /// entity `d` by reference, explicitly or by its `&` default (when
    /// [`Sema::odr_use_names_closure_copy`] holds, an enclosing lambda's
    /// copy: [expr.prim.lambda.capture]/12).
    pub(crate) fn innermost_capture_by_ref(&self, d: DeclId) -> bool {
        let c = self.ctx;
        let Some(l) = self
            .lambda_of_call_op(c)
            .or_else(|| self.ast.instantiated_from(c).and_then(|p| self.lambda_of_call_op(p)))
        else {
            return false;
        };
        let data = self.ast.exprs.lambdas.get(l);
        match data.captures.iter().find(|x| x.var == Some(d)) {
            Some(x) => x.kind == CaptureKind::ByRef,
            None => data.default == CaptureDefault::ByRef,
        }
    }

    /// Whether `e` (parentheses and implicit casts looked through) names
    /// a local of an enclosing function that the lambdas in between
    /// cannot capture: its use is (or will be) `err_lambda_impcap`, so a
    /// declaration initialized from it is not diagnosed again
    /// (`expansion.rs`). A probe: nothing is captured or diagnosed.
    pub(crate) fn names_uncaptured_local(&mut self, e: ExprId) -> bool {
        let e = self.ignore_paren_imp_casts(e);
        if self.lambdas.is_empty() || self.ast.exprs.get(e).kind() != ExprKind::DeclRefExpr {
            return false;
        }
        let d = self.ast.exprs.decl(e);
        if !self.may_need_capture(d) {
            return false;
        }
        let loc = self.eloc(e);
        let tl = self.token_less_rollback_mark();
        let (r, _) = self.capturing(|s| {
            s.try_capture_var(d, loc, TryCapture::Implicit, None, Loc::INVALID, false)
        });
        self.rollback_token_less(tl);
        matches!(r, Captured::Failed)
    }

    /// A use `e` of variable `d` in a dependent context (a generic
    /// lambda's body, or a lambda in a template): when `d` is a local of
    /// an enclosing function that might be usable in constant
    /// expressions, its capture waits for the end of the full-expression
    /// ([`Sema::resolve_potential_captures`]); any other was captured
    /// when named. A reference whose initializer is a constant
    /// expression is never captured (clang `DoMarkPotentialCapture`).
    pub(crate) fn note_potential_capture(&mut self, e: ExprId, d: DeclId) {
        if self.lambdas.is_empty() || !self.might_be_constant(d) || !self.may_need_capture(d) {
            return;
        }
        let is_ref =
            self.ast.types.is_reference(self.ast.decls.get(d).ty().unwrap_or(QualType::ERROR));
        if is_ref && self.usable_in_constant_expressions(d) {
            return;
        }
        self.potential_caps.push(e);
    }

    /// The end of a full-expression `full` in a dependent context:
    /// [expr.prim.lambda.capture]/7-8 (clang
    /// `CheckIfAnyEnclosingLambdasMustCaptureAnyPotentialCaptures`).
    /// Each potential capture is captured by the enclosing lambdas unless
    /// `full` is not instantiation-dependent and the use is a potential
    /// result `constant` (an lvalue-to-rvalue conversion is applied to
    /// it) of a variable usable in constant expressions, which is no
    /// odr-use. A generic lambda's call operator is instantiated after
    /// its closure type is complete, so this is where a captured
    /// reference such as `const T& r = *p; [&](const auto& x) { return x
    /// == r; }` gets its member (WP-581). When no lambda can capture it,
    /// the use is diagnosed now if it must be an odr-use in every
    /// instantiation.
    pub(crate) fn resolve_potential_captures(
        &mut self,
        full: ExprId,
        constant: &crate::expr::ConstantCandidates,
        deferred_l2r: Option<&crate::expr::ConstantCandidates>,
        by_call: &mut crate::expr::CallOperands,
    ) {
        let dependent = self.ast.exprs.get(full).deps().intersects(ExprDeps::TYPE_VALUE_INST);
        let caps = std::mem::take(&mut self.potential_caps);
        self.resolve_potential_capture_list(
            caps,
            dependent,
            constant,
            deferred_l2r,
            Some((full, by_call)),
        );
    }

    /// [`Sema::resolve_potential_captures`] of the potential captures
    /// `caps`, as those of a full-expression that is `dependent` and
    /// whose lvalue-to-rvalue operands are `constant`; `deferred_l2r`
    /// names potential results whose lvalue-to-rvalue conversion awaits a
    /// dependent non-reference return type (WP-4011); `full` is the
    /// full-expression, when known.
    pub(crate) fn resolve_potential_capture_list(
        &mut self,
        caps: Vec<ExprId>,
        dependent: bool,
        constant: &crate::expr::ConstantCandidates,
        deferred_l2r: Option<&crate::expr::ConstantCandidates>,
        mut full: Option<(ExprId, &mut crate::expr::CallOperands)>,
    ) {
        for r in caps {
            let d = self.ast.exprs.decl(r);
            if !dependent && constant.contains(r) && self.usable_in_constant_expressions(d) {
                continue;
            }
            let dep = dependent || deferred_l2r.is_some_and(|c| c.contains(r));
            // An odr-use in a template definition, as at the end of a
            // full-expression outside one (`act_on_full_expr_at`).
            if !dep
                && !self.capture_reads_variable
                && self.ast.exprs.get(r).kind() == ExprKind::DeclRefExpr
                && self.ast.exprs.get(r).has(ExprFlags::REFERS_TO_ENCLOSING)
                && self.odr_use_names_closure_copy(d)
                && !full
                    .as_mut()
                    .is_some_and(|(f, c)| self.closure_copy_reads_variable(*f, r, constant, c))
            {
                self.ast.exprs.mark_names_closure_copy(r);
            }
            let loc = self.eloc(r);
            let probe =
                self.try_capture_var(d, loc, TryCapture::Implicit, None, Loc::INVALID, false);
            if matches!(probe, Captured::Yes(_)) || !dep || self.never_constant(d) {
                let _ =
                    self.try_capture_var(d, loc, TryCapture::Implicit, None, Loc::INVALID, true);
            }
        }
    }

    /// clang `VariableCanNeverBeAConstantExpression`: variable `d`, with a
    /// non-dependent type and initializer, is not usable in constant
    /// expressions.
    fn never_constant(&mut self, d: DeclId) -> bool {
        let Some(t) = self.ast.decls.get(d).ty() else { return false };
        if self.is_dependent_type(t) {
            return false;
        }
        match self.ast.decls.var(d).and_then(|v| v.init) {
            None => true,
            Some(init) if self.expr_is_value_dependent(init) => false,
            Some(_) => !self.usable_in_constant_expressions(d),
        }
    }

    /// `err_lambda_impcap` for variable `d` used at `loc` in lambda `l`,
    /// which has no capture-default, with clang's notes and fix-it notes
    /// (`buildLambdaCaptureFixit`). In an instantiated call operator
    /// (`instantiated`) clang's introducer range is the `[` alone, so the
    /// capture fix-it notes are there too (clang 19 and 22).
    fn diagnose_impcap(&mut self, d: DeclId, loc: Loc, l: LambdaId, instantiated: bool) {
        let name = self.decl_name(d);
        let data = self.ast.exprs.lambdas.get(l);
        let lbracket = data.lbracket;
        let rbracket = if instantiated { lbracket } else { data.rbracket };
        // In an instantiation clang counts an init-capture as a captured
        // variable too (no capture-default notes after `[k = 0]`).
        let explicit_vars = data.captures.iter().any(|c| {
            !c.implicit
                && (!c.init || instantiated)
                && matches!(c.kind, CaptureKind::ByCopy | CaptureKind::ByRef)
        });
        let mut msg = self.diag(DiagId::sema_lambda_impcap, loc).arg(name.clone());
        msg = msg.with_note(
            self.diag(DiagId::note_entity_declared_at, self.ast.decls.get(d).loc())
                .arg(format!("'{name}'")),
        );
        msg = msg.with_note(self.diag(DiagId::note_lambda_decl, lbracket));
        // An unnamed variable (a block-scope anonymous union's) has no
        // name to add to the capture list (clang 19 and 22).
        if !name.is_empty() {
            msg = msg.with_note(
                self.diag(DiagId::note_lambda_capture_by_value, rbracket).arg(name.clone()),
            );
            msg = msg.with_note(self.diag(DiagId::note_lambda_capture_by_ref, rbracket).arg(name));
        }
        if !explicit_vars {
            let at = lbracket.with_offset(1);
            msg = msg.with_note(self.diag(DiagId::note_lambda_default_by_value, at));
            msg = msg.with_note(self.diag(DiagId::note_lambda_default_by_ref, at));
        }
        self.emit(msg);
    }

    /// A use at `loc` of local `d` of `home` from a context that cannot
    /// capture (a local class's member function).
    fn diagnose_enclosing_local(&mut self, d: DeclId, loc: Loc, home: DeclId) {
        let name = self.decl_name(d);
        let what = if self.lambda_of_call_op(home).is_some() {
            "lambda expression".to_string()
        } else {
            format!("function '{}'", self.decl_name(home))
        };
        let note = self
            .diag(DiagId::note_entity_declared_at, self.ast.decls.get(d).loc())
            .arg(format!("'{name}'"));
        let msg = self
            .diag(DiagId::sema_reference_to_local_in_enclosing, loc)
            .arg(name)
            .arg(what)
            .with_note(note);
        self.emit(msg);
    }

    /// Whether `this` named here could be captured by every enclosing
    /// lambda up to the member function without a diagnostic: each
    /// captured it already or has a *capture-default*
    /// ([expr.prim.lambda.capture]/8; clang's `CheckCXXThisCapture` with
    /// `BuildAndDiagnose` false).
    pub(crate) fn this_capturable(&self) -> bool {
        let mut c = self.ctx;
        // Open lambdas whose introducer finished (`act_on_lambda_start`)
        // but whose `call_op` is not yet in `self.ctx` (template-head or
        // trailing requires-clauses, trailing return type, noexcept;
        // WP-3953): an uncapturing enclosing lambda blocks `this` capture.
        let mut dc = c;
        while self.kind_of(dc) == DeclKind::RequiresExprBody {
            let Some(p) = self.ast.decls.get(dc).ctx() else { break };
            dc = p;
        }
        for l in self.lambdas.get(self.lambda_base..).unwrap_or_default().iter().rev() {
            if !l.body_open && l.saved_ctx == dc {
                let data = self.ast.exprs.lambdas.get(l.id);
                if data.this_capture().is_some() {
                    return self.current_this().is_some();
                }
                if data.default == CaptureDefault::None {
                    return false;
                }
            }
        }
        for _ in 0..4096 {
            let Some(l) = self.lambda_of_call_op(c) else {
                if self.kind_of(c) == DeclKind::RequiresExprBody
                    && let Some(p) = self.ast.decls.get(c).ctx()
                {
                    c = p;
                    continue;
                }
                break;
            };
            let data = self.ast.exprs.lambdas.get(l);
            if data.this_capture().is_some() {
                break;
            }
            if data.default == CaptureDefault::None {
                return false;
            }
            let Some(p) = self.lambda_parent(l) else { break };
            c = p;
        }
        self.current_this().is_some()
    }

    /// clang `CheckCXXThisCapture`: captures `this` named at `loc` in
    /// every lambda up to the enclosing member function; `top` is the
    /// lambda being introduced by an explicit `this` (`true`: `*this`).
    /// False after an error.
    pub(crate) fn capture_this(&mut self, loc: Loc, top: Option<(LambdaId, bool)>) -> bool {
        let mut chain: Vec<LambdaId> = top.map(|t| t.0).into_iter().collect();
        let mut c = self.ctx;
        for _ in 0..4096 {
            let Some(l) = self.lambda_of_call_op(c) else {
                if self.kind_of(c) == DeclKind::RequiresExprBody
                    && let Some(p) = self.ast.decls.get(c).ctx()
                {
                    c = p;
                    continue;
                }
                break;
            };
            if let Some(i) = self.this_capture_index(l) {
                self.mark_capture_used(l, i, true);
                break;
            }
            let data = self.ast.exprs.lambdas.get(l);
            if data.default == CaptureDefault::None {
                let rbracket = data.rbracket;
                // A `this` named in a requires-expression substituted in a
                // SFINAE context fails the requirement, not the lambda
                // (WP-3281; as a default member initializer, define.rs).
                if let Some(f) = data.call_op
                    && !self.sfinae_traps()
                {
                    self.invalidate(f);
                }
                let mut msg = self.diag(DiagId::sema_this_capture, loc).arg(1u32);
                if top.is_none() {
                    msg =
                        msg.with_note(self.diag(DiagId::note_lambda_this_capture_fixit, rbracket));
                }
                self.emit(msg);
                return false;
            }
            chain.push(l);
            let Some(p) = self.lambda_parent(l) else { break };
            c = p;
        }
        let Some(this_ty) = self.current_this() else { return false };
        let fresh: Vec<LambdaId> = chain
            .iter()
            .enumerate()
            .filter(|&(j, &l)| !(j == 0 && top.is_some_and(|t| t.0 == l)))
            .map(|(_, &l)| l)
            .collect();
        self.note_contract_capture_use(None, loc, &fresh);
        for (j, &l) in chain.iter().enumerate() {
            let explicit = j == 0 && top.is_some_and(|t| t.0 == l);
            let star = explicit && top.is_some_and(|t| t.1);
            let ty = if star {
                let t = self.pointee_sugared(this_ty).unwrap_or(QualType::ERROR);
                // The closure member is a copy of `*this`
                // ([expr.prim.lambda.capture]/15): clang's copy
                // initialization of it rejects an abstract class.
                self.require_non_abstract_alloc(loc, t);
                t
            } else {
                this_ty
            };
            let c = LambdaCapture {
                kind: if star { CaptureKind::StarThis } else { CaptureKind::This },
                var: None,
                field: None,
                loc,
                ellipsis: Loc::INVALID,
                implicit: !explicit,
                init: false,
            };
            self.add_capture(l, c, ty);
        }
        true
    }

    /// [expr.prim.lambda.closure]/10 (P2900R14): a reference at `loc` to
    /// the local entity `d` (`None`: `*this`) that the open lambdas
    /// `fresh` have just captured implicitly. A lambda for which the
    /// reference is in one of its contract assertions (its call
    /// operator's function contract assertions, or a `contract_assert`
    /// in its body, a nested lambda's included) remembers a fresh capture
    /// as contract-only; a reference outside its contract assertions
    /// clears that. Free when no contract assertion is open and none is
    /// pending.
    fn note_contract_capture_use(&mut self, d: Option<DeclId>, loc: Loc, fresh: &[LambdaId]) {
        if self.contract_ctx.is_empty() && self.lambdas.iter().all(|s| s.contract_caps.is_empty()) {
            return;
        }
        for i in 0..self.lambdas.len() {
            // A contract assertion opened while lambda `i` was open is
            // one of its own or lies in its body.
            let inside = self.contract_ctx.iter().any(|c| c.lambdas > i);
            let s = &mut self.lambdas[i];
            if inside {
                if fresh.contains(&s.id) {
                    s.contract_caps.push((d, loc));
                }
            } else if !s.contract_caps.is_empty() {
                s.contract_caps.retain(|x| x.0 != d);
            }
        }
    }

    /// At a lambda's end: each implicit capture `caps` left referenced
    /// only in the lambda's contract assertions makes the program
    /// ill-formed ([expr.prim.lambda.closure]/10: "adding a contract
    /// assertion to an existing C++ program cannot cause additional
    /// captures"); GCC 16.1's wording. The enclosing lambda does not
    /// report the same reference again.
    pub(crate) fn check_contract_only_captures(&mut self, caps: &[(Option<DeclId>, Loc)]) {
        for &(d, loc) in caps {
            let name = d.map_or_else(|| "this".to_string(), |d| self.decl_name(d));
            let mut msg =
                self.diag(DiagId::sema_contract_only_implicit_capture, loc).arg(name.clone());
            if let Some(d) = d {
                msg = msg.with_note(
                    self.diag(DiagId::note_entity_declared_at, self.ast.decls.get(d).loc())
                        .arg(format!("'{name}'")),
                );
            }
            self.emit(msg);
            if let Some(outer) = self.lambdas.last_mut() {
                outer.contract_caps.retain(|x| *x != (d, loc));
            }
        }
    }

    /// A potentially-evaluated use of `this` at `loc` (written, or the
    /// implicit object of a member access) captures it.
    pub(crate) fn note_this_use(&mut self, loc: Loc) {
        self.watch_this_use(loc, true);
        if self.unevaluated == 0 && !self.lambdas.is_empty() {
            let _ = self.capture_this(loc, None);
        }
    }

    /// [expr.prim.lambda.capture]/5: a lambda parameter does not have the
    /// name of an explicit capture (simple, init or pack capture; implicit
    /// captures do not count). Reported at the parameter's name with a note
    /// at the capture (clang `err_parameter_shadow_capture`). Checked in
    /// the pattern only.
    pub(crate) fn check_param_shadows_capture(&mut self, id: LambdaId, params: &[ParamInfo]) {
        if !self.inst.stack.is_empty() {
            return;
        }
        let caps: Vec<(DeclId, Loc)> = self
            .ast
            .exprs
            .lambdas
            .get(id)
            .captures
            .iter()
            .filter(|c| !c.implicit)
            .filter_map(|c| Some((c.var?, c.loc)))
            .collect();
        if caps.is_empty() {
            return;
        }
        for p in params {
            let Some((sym, ploc)) = p.name else { continue };
            let name = DeclName::ident(sym);
            let Some(&(var, cloc)) =
                caps.iter().find(|&&(v, _)| self.ast.decls.get(v).name() == name)
            else {
                continue;
            };
            let note = self
                .diag(DiagId::note_var_explicitly_captured_here, cloc)
                .arg(self.decl_arg(var))
                .arg(true);
            let msg = self.diag(DiagId::sema_parameter_shadow_capture, ploc).with_note(note);
            self.emit(msg);
        }
    }

    /// [temp.local]/6: an explicit capture (simple, by-reference or init)
    /// with the name of a parameter of the lambda's own
    /// *template-parameter-list* redeclares it: "declaration of 'x'
    /// shadows template parameter" at the capture, with a note at the
    /// parameter (clang, `expr.prim.lambda.capture/p5.cpp`). An enclosing
    /// template's parameters do not count. Checked in the pattern only;
    /// `heads` is the template-head depth before the lambda.
    pub(crate) fn check_capture_shadows_template_param(&mut self, id: LambdaId, heads: usize) {
        if !self.inst.stack.is_empty() {
            return;
        }
        let tparams = self.head_params_from(heads);
        if tparams.is_empty() {
            return;
        }
        let caps: Vec<(DeclId, Loc)> = self
            .ast
            .exprs
            .lambdas
            .get(id)
            .captures
            .iter()
            .filter(|c| !c.implicit)
            .filter_map(|c| Some((c.var?, c.loc)))
            .collect();
        for (var, cloc) in caps {
            let name = self.ast.decls.get(var).name();
            let Some(sym) = name.as_ident() else { continue };
            if let Some(&p) = tparams.iter().find(|&&p| self.ast.decls.get(p).name() == name) {
                self.diag_template_param_shadow(sym, cloc, p);
            }
        }
    }

    /// The explicit captures of lambda `id` ([expr.prim.lambda.capture]/2-8;
    /// clang `ActOnLambdaExpressionAfterIntroducer`).
    #[allow(clippy::too_many_lines, reason = "one arm per capture form, as clang")]
    pub(crate) fn act_on_explicit_captures(&mut self, id: LambdaId, intro: &LambdaIntroducer) {
        // Each name with whether it is an init-capture and its variable.
        let mut names: Vec<(Symbol, bool, Option<DeclId>)> = Vec::new();
        for c in &intro.captures {
            let Some((sym, nloc)) = c.name else {
                // `this` / `*this`.
                if self.ast.exprs.lambdas.get(id).this_capture().is_some() {
                    let msg = self.diag(DiagId::sema_capture_more_than_once, c.loc).arg("this");
                    self.emit(msg);
                    continue;
                }
                if self.current_this().is_none() {
                    let msg = self.diag(DiagId::sema_this_capture, c.loc).arg(0u32);
                    self.emit(msg);
                    continue;
                }
                let _ = self.capture_this(c.loc, Some((id, c.kind == CaptureKind::StarThis)));
                continue;
            };
            let text = self.ast.symbols().as_str(sym).to_string();
            if let Some((style, init)) = &c.init {
                // clang skips an init-capture whose initializer is invalid.
                if self.initializer_has_error(init) {
                    continue;
                }
                // An instantiated init-capture (`var` names the
                // pattern's variable, templ/subst/lambda.rs) was checked
                // in the pattern; the elements of an expanded
                // init-capture pack `...xs = init` share a name.
                // [basic.scope.scope]/5 (P2169): init-captures `_` are
                // name-independent.
                let placeholder = self.is_placeholder_name(sym);
                let repeated = names.iter().any(|&(s, _, _)| s == sym);
                if c.var.is_none()
                    && repeated
                    && placeholder
                    && names.iter().all(|e| e.0 != sym || e.1)
                {
                    self.diagnose_placeholder_redecl(nloc);
                } else if c.var.is_none() && repeated {
                    let msg = self.diag(DiagId::sema_capture_more_than_once, nloc).arg(text);
                    self.emit(msg);
                    continue;
                }
                names.push((sym, true, c.var));
                let by_ref = c.kind == CaptureKind::ByRef;
                self.add_init_capture(id, sym, nloc, by_ref, c.ellipsis, *style, init.clone());
                continue;
            }
            let default = intro.default;
            if c.kind == CaptureKind::ByRef && default == CaptureDefault::ByRef {
                self.error(DiagId::sema_ref_capture_with_ref_default, nloc);
                continue;
            }
            if c.kind == CaptureKind::ByCopy && default == CaptureDefault::ByCopy {
                self.error(DiagId::sema_copy_capture_with_copy_default, nloc);
                continue;
            }
            let found = match c.var {
                Some(v) => {
                    crate::lookup::Found { decls: vec![v], found: vec![v], ..Default::default() }
                }
                None => self.lookup_name(sym, LookupKind::Ordinary),
            };
            if found.is_empty() {
                let msg = self.diag(DiagId::sema_undeclared_var_use, nloc).arg(text);
                self.emit(msg);
                continue;
            }
            let Some(var) = found.single().filter(|&d| is_capturable_kind(self.kind_of(d))) else {
                let field = found.single().is_some_and(|d| self.kind_of(d) == DeclKind::Field);
                let id = if field {
                    DiagId::sema_capture_class_member
                } else {
                    DiagId::sema_capture_not_variable
                };
                let msg = self.diag(id, nloc).arg(text);
                self.emit(msg);
                continue;
            };
            if c.var.is_none() {
                // The written capture name (spec/ast.md §18.4).
                self.note_written_capture(nloc, var);
            }
            // The elements of a capture pack instantiated from
            // `ts...` share a name, not a variable (templ/subst/lambda.rs
            // names each one).
            // A capture of `_` after an init-capture `_` (clang).
            if let Some(&(_, init, _)) = names.iter().find(|&&(s, i, v)| {
                s == sym
                    && (c.var.is_none() || v == Some(var))
                    && !(i && self.is_placeholder_name(s))
            }) {
                let msg = self.diag(DiagId::sema_capture_more_than_once, nloc).arg(text);
                self.emit(msg);
                if !init {
                    self.invalidate(var);
                }
                continue;
            }
            names.push((sym, false, Some(var)));
            if self.ast.decls.get(var).flags().contains(DeclFlags::INVALID) {
                continue;
            }
            if !self.has_local_storage(var) {
                let note = self
                    .diag(DiagId::note_entity_declared_at, self.ast.decls.get(var).loc())
                    .arg(format!("'{text}'"));
                let msg =
                    self.diag(DiagId::sema_capture_not_automatic, nloc).arg(text).with_note(note);
                self.emit(msg);
                continue;
            }
            let kind = if c.kind == CaptureKind::ByRef {
                TryCapture::ExplicitByRef
            } else {
                TryCapture::ExplicitByCopy
            };
            // clang `DiagnoseUseOfDecl` of the captured variable in the
            // call operator's context: its target features are the
            // translation unit's (a lambda does not inherit the enclosing
            // function's `target`); a pushed `#pragma clang attribute`
            // `target` reaches the call operator, so the check then waits
            // for it (`check_explicit_sve_captures`).
            if self.ambient().pragma_attrs.is_empty() {
                self.check_explicit_sve_capture(var, nloc, None);
            }
            let ellipsis = c.ellipsis.unwrap_or(Loc::INVALID);
            let _ = self.try_capture_var(var, nloc, kind, Some(id), ellipsis, true);
        }
        // The written ranges, for `-Wunused-lambda-capture`, when every
        // explicit capture was accepted (clang gives up on the lambda
        // otherwise).
        let explicit =
            self.ast.exprs.lambdas.get(id).captures.iter().filter(|c| !c.implicit).count();
        if explicit == intro.captures.len()
            && let Some(s) = self.lambda_scope_mut(id)
        {
            s.cap_ranges.extend(intro.captures.iter().map(|c| (c.loc, c.end)));
        }
    }

    /// The SVE target check of an explicit capture of `var` at `loc`
    /// against function `f`'s features (`None`: the translation unit's).
    fn check_explicit_sve_capture(&mut self, var: DeclId, loc: Loc, f: Option<DeclId>) {
        if let Some(t) = self.ast.decls.get(var).ty()
            && self.ast.types.is_sizeless(t)
        {
            self.check_sve_support_in(f, t, loc);
        }
    }

    /// The SVE target checks of lambda `id`'s explicit captures against
    /// its call operator `f` when a `#pragma clang attribute` was pushed
    /// (see [`Sema::act_on_explicit_captures`]).
    pub(crate) fn check_explicit_sve_captures(&mut self, id: LambdaId, f: DeclId) {
        if self.ambient().pragma_attrs.is_empty() {
            return;
        }
        let caps: Vec<(DeclId, Loc)> = (self.ast.exprs.lambdas.get(id).captures.iter())
            .filter(|c| !c.implicit && !c.init)
            .filter_map(|c| Some((c.var?, c.loc)))
            .collect();
        for (v, loc) in caps {
            self.check_explicit_sve_capture(v, loc, Some(f));
        }
    }

    /// clang `DiagnoseUnusedLambdaCapture` from `BuildLambdaExpr`: at the
    /// end of lambda `id` (scope `top`) outside a dependent context, each
    /// explicit capture that was never odr-used (`-Wunused-lambda-capture`),
    /// unless copying it may have side effects (an init-capture whose
    /// initializer may, a volatile copy, a copy of a class that is
    /// incomplete or not trivially copyable or destructible), it is an
    /// init-capture `_`, or a generic lambda's init-capture named without
    /// an odr-use. The fix-it removes the capture with the comma before it
    /// (after the last used capture or the default), or the comma after it
    /// when nothing used precedes it.
    pub(crate) fn diagnose_unused_lambda_captures(&mut self, id: LambdaId, top: &LambdaScope) {
        if top.cap_ranges.is_empty()
            || self.in_template()
            || !self.diags.is_enabled(DiagId::sema_unused_lambda_capture)
        {
            return;
        }
        let data = self.ast.exprs.lambdas.get(id);
        let (default, default_loc, lbracket) = (data.default, data.default_loc, data.lbracket);
        let n = top.cap_ranges.len();
        let generic = top.call_template.is_some();
        let mut has_prev = default != CaptureDefault::None;
        let mut prev = if has_prev { default_loc } else { lbracket };
        for (i, &(begin, end)) in top.cap_ranges.iter().enumerate() {
            let Some(&c) = self.ast.exprs.lambdas.get(id).captures.get(i) else { break };
            let used = top.cap_use.get(i).copied().unwrap_or(1);
            let mut diagnosed = false;
            if used & 1 == 0 && !(generic && used & 2 != 0 && c.init) {
                let fix = if !end.is_valid() {
                    None
                } else if !has_prev && i + 1 != n {
                    self.token_end(end)
                        .and_then(|e| Some(Span::new(begin, self.next_token_end(e)?)))
                } else {
                    self.token_end(prev).zip(self.token_end(end)).map(|(b, e)| Span::new(b, e))
                };
                let ty = top.cap_tys.get(i).copied().unwrap_or(QualType::ERROR);
                if !self.capture_has_side_effects(c, ty) && !self.capture_is_placeholder(c) {
                    let name = match c.var {
                        Some(v) => self.decl_arg(v),
                        None => "'this'".to_string(),
                    };
                    let mut d = self
                        .diag(DiagId::sema_unused_lambda_capture, c.loc)
                        .arg(name)
                        .arg(u32::from(used & 2 != 0));
                    if let Some(f) = fix.filter(|f| !f.lo.is_macro() && !f.hi.is_macro()) {
                        d = d.fixit(FixIt::remove(f));
                    }
                    // The elements of an expanded capture pack share a
                    // location; clang warns for each.
                    self.emit(d.allow_duplicate());
                    diagnosed = true;
                }
            }
            if end.is_valid() {
                has_prev |= !diagnosed;
                prev = end;
            }
        }
    }

    /// clang `CaptureHasSideEffects` for capture `c` whose member has
    /// type `ty`.
    fn capture_has_side_effects(&self, c: LambdaCapture, ty: QualType) -> bool {
        if c.init
            && let Some(v) = c.var
            && let Some(init) = self.ast.decls.var(v).and_then(|x| x.init)
            && self.has_possible_side_effects(init)
        {
            return true;
        }
        if !matches!(c.kind, CaptureKind::ByCopy | CaptureKind::StarThis) {
            return false;
        }
        if ty.quals().is_volatile() {
            return true;
        }
        let base = self.base_element(ty);
        let Some(r) = self.ast.types.as_record(base) else { return false };
        let bits = self.defn_bits(r);
        !bits.contains(DefinitionBits::COMPLETE)
            || !bits.contains(DefinitionBits::TRIVIAL_COPY_CTOR)
            || !bits.contains(DefinitionBits::TRIVIAL_DTOR)
    }

    /// An init-capture `_` ([basic.scope.scope]/5; clang
    /// `isPlaceholderVar`).
    fn capture_is_placeholder(&self, c: LambdaCapture) -> bool {
        c.init
            && c.var.is_some_and(|v| {
                self.ast.decls.get(v).name().as_ident().is_some_and(|s| self.is_placeholder_name(s))
            })
    }

    /// `at` plus the length of the token after the whitespace there:
    /// where clang's printed fix-it range ends for a token range ending
    /// at `at` (`Lexer::MeasureTokenLength` lexes raw from `at`).
    fn next_token_end(&self, at: Loc) -> Option<Loc> {
        let sm = self.diags.sm();
        let (file, pos) = sm.offset_of(at)?;
        let text = sm.text(file).as_bytes();
        let ws = text.get(pos as usize..)?.iter().take_while(|c| c.is_ascii_whitespace()).count();
        let tok = at.with_offset(u32::try_from(ws).ok()?);
        let len = sm.same_entry_distance(tok, self.token_end(tok)?)?;
        Some(at.with_offset(len))
    }

    /// Whether init-capture initializer `init` holds an invalid
    /// expression at its top level (the parser's recovery).
    fn initializer_has_error(&self, init: &Initializer) -> bool {
        match init {
            Initializer::Expr(e) => self.is_error_expr(*e),
            Initializer::Paren(es, ..) => es.iter().any(|&e| self.is_error_expr(e)),
            Initializer::List(l) => Self::list_exprs(l).iter().any(|&e| self.is_error_expr(e)),
        }
    }

    /// The init-capture `name initializer` (`&name initializer` when
    /// `by_ref`) of lambda `id` ([expr.prim.lambda.capture]/6): its
    /// variable is declared as if by `auto name initializer;` (`auto
    /// &name initializer;`), with the same deduction
    /// ([dcl.type.auto.deduct]: `{e}` deduces from `e`, `= {e, ...}` an
    /// `std::initializer_list`, `(e)` from `e`, more than one expression
    /// is ill-formed) and the same initialization: `( ... )` and `{ ... }`
    /// direct-initialize, `=` copy-initializes ([dcl.init.general]/15-16).
    /// The variable is published when the introducer ends
    /// ([`Sema::create_init_capture_vars`]) and declared when the body
    /// opens. With `ellipsis`, an init-capture pack `...name initializer`
    /// ([expr.prim.lambda.capture]/17): the initializer is the pattern,
    /// which must name an unexpanded pack, and the variable is a pack of
    /// type `auto...` (clang `buildLambdaInitCaptureInitialization` with
    /// an ellipsis), expanded when the enclosing template is
    /// instantiated.
    #[allow(clippy::too_many_arguments, reason = "the parts of one written capture")]
    fn add_init_capture(
        &mut self,
        id: LambdaId,
        name: Symbol,
        loc: Loc,
        by_ref: bool,
        ellipsis: Option<Loc>,
        style: InitStyle,
        init: Initializer,
    ) {
        let auto = self.ast.types.auto_type(AutoKeyword::Auto, None, None, None, false);
        let declared = if by_ref { self.ast.types.lvalue_ref_to(auto) } else { auto };
        let ctx = self.ctx;
        let independent = self.is_placeholder_name(name);
        let v =
            self.builder().init_capture_var(ctx, DeclName::ident(name), loc, declared, independent);
        self.ast.decls.mark_var(v, VarSpec::new().with_init_style(style));
        let index = self.ast.exprs.lambdas.get(id).captures.len();
        let kind = if by_ref { CaptureKind::ByRef } else { CaptureKind::ByCopy };
        let ellipsis = ellipsis.filter(|&l| {
            let packs = Self::initializer_exprs(&init)
                .iter()
                .any(|&e| self.ast.exprs.get(e).deps().contains(ExprDeps::UNEXPANDED_PACK));
            if !packs {
                self.error(DiagId::sema_pack_expansion_without_packs, l);
            }
            packs
        });
        let (ty, conv) = if ellipsis.is_some() {
            // The pattern stays as written, as one expression (a
            // dependent variable initializer's form); each element is
            // deduced and initialized when the pack is expanded.
            // The element type is the dependent `auto` (clang deduces the
            // pattern `auto` against a dependent initializer), so `xs(a)`
            // in the declarator is a dependent call (WP-1497).
            let pattern = self.dependent_initializer(&init);
            let elem = self.dependent_auto(declared);
            (self.ast.types.pack_expansion(elem, None), pattern)
        } else {
            let direct = style == InitStyle::List;
            self.note_var_placeholder(v, declared);
            let collecting = !self.has_local_attempt_sink() && self.push_attempt_collector();
            // Deduced as `auto x <init>`, reported in clang's lambda-capture
            // wording (`deduce_var_auto` reads the entity).
            let ty = self
                .with_init_entity(crate::init::entity::CAPTURE, |s| {
                    s.deduce_var_auto(v, declared, &init, loc, direct)
                })
                .unwrap_or(QualType::ERROR);
            // The member is an object of the deduced type: clang's
            // initialization of it rejects an abstract class.
            if !by_ref {
                self.require_non_abstract_alloc(loc, ty);
            }
            // A dependent initializer is kept for instantiation, as a
            // variable's (`dependent_init_form`); clang
            // `InitializedEntity::InitializeLambdaCapture` otherwise.
            let conv = match self.dependent_init_form(ty, &init) {
                Some(e) => e,
                None => self.with_init_entity(crate::init::entity::CAPTURE, |s| {
                    s.perform_init(ty, init, loc, direct)
                }),
            };
            if collecting {
                let attempts = self.pop_attempt_collector();
                if !attempts.is_empty() {
                    if let Some(tl) = self.note_token_less_lambda_capture(
                        kiln_ast::written_refs::TokenLessCause::Decl(self.ast.first(v)),
                        loc,
                        index as u32,
                    ) {
                        self.attach_selection_attempts(
                            crate::performer::Performer::hook(tl, loc),
                            attempts,
                        );
                    } else {
                        self.propagate_selection_attempts(attempts);
                    }
                }
            }
            (ty, conv)
        };
        self.ast.decls.set_ty(v, ty);
        let _ = self.builder().set_var_init(v, conv);
        if by_ref && ellipsis.is_none() && !self.is_dependent_type(ty) {
            self.fix_ref_init_capture(v);
        }
        let c = LambdaCapture {
            kind,
            var: Some(v),
            field: None,
            loc,
            ellipsis: ellipsis.unwrap_or(Loc::INVALID),
            implicit: false,
            init: true,
        };
        self.add_capture(id, c, ty);
        if let Some(s) = self.lambda_scope_mut(id) {
            s.init_caps.push(InitCapture { index, name, var: v });
        }
    }

    /// A by-reference init-capture `v` is never usable in constant
    /// expressions: the lambda's body reads the closure's field (spec/ast.md
    /// §9.2; clang takes no verdict on it, and neither clang nor GCC
    /// accepts it in a constant expression of the body).
    fn fix_ref_init_capture(&mut self, v: DeclId) {
        if self.ast.decls.begin_eval(v).is_ok() {
            self.ast.decls.finish_eval(v, None);
            self.ast.decls.set_init_final(v);
        }
    }

    /// The top-level expressions of initializer `init`.
    fn initializer_exprs(init: &Initializer) -> Vec<ExprId> {
        match init {
            Initializer::Expr(e) => vec![*e],
            Initializer::Paren(es, ..) => es.clone(),
            Initializer::List(l) => Self::list_exprs(l),
        }
    }

    /// `init` kept as written, as one expression: the expression itself,
    /// a `ParenListExpr` or an `InitListExpr` (what
    /// `templ/subst` rebuilds an [`Initializer`] from, per the
    /// variable's init style).
    fn dependent_initializer(&mut self, init: &Initializer) -> ExprId {
        match init {
            Initializer::Expr(e) => *e,
            Initializer::Paren(es, ..) if es.len() == 1 && !self.is_braced_arg(es[0]) => es[0],
            Initializer::Paren(es, l, r) => {
                let es = self.dependent_args(es);
                self.builder().paren_list(&es, *l, *r)
            }
            Initializer::List(l) => self.dependent_init_list(l),
        }
    }

    /// The init-capture variables of lambda `id`, at its introducer: in
    /// scope in the *lambda-declarator* ([expr.prim.lambda.capture]/6,
    /// P2036, a DR) through [`Sema::lambda_init_captures_named`], in the
    /// enclosing context until the call operator adopts them
    /// ([`Sema::declare_init_captures`]).
    pub(crate) fn create_init_capture_vars(&mut self, id: LambdaId) {
        let caps: Vec<InitCapture> =
            self.lambda_scope_mut(id).map(|s| std::mem::take(&mut s.init_caps)).unwrap_or_default();
        let vars: Vec<(Symbol, DeclId)> = caps.iter().map(|ic| (ic.name, ic.var)).collect();
        debug_assert!(
            caps.iter()
                .all(|ic| self.ast.exprs.lambdas.get(id).captures[ic.index].var == Some(ic.var)),
            "init-capture variable recorded on its capture"
        );
        if let Some(s) = self.lambda_scope_mut(id) {
            s.init_cap_vars = vars;
        }
    }

    /// The init-capture variable named `name` of a lambda whose
    /// introducer was at scope depth `depth` (found by unqualified lookup
    /// before the scopes below it, after the lambda's template and
    /// function parameters).
    /// Several name-independent init-captures `_` are all found
    /// ([basic.scope.scope]/5), in declaration order.
    pub(crate) fn lambda_init_captures_named(&self, depth: usize, name: Symbol) -> Vec<DeclId> {
        let Some(s) = self
            .lambdas
            .iter()
            .rev()
            .filter(|s| s.scope_base == depth)
            .find(|s| s.init_cap_vars.iter().any(|e| e.0 == name))
        else {
            return Vec::new();
        };
        let mut v: Vec<DeclId> =
            s.init_cap_vars.iter().filter(|e| e.0 == name).map(|e| e.1).collect();
        let last = v.len() - 1;
        if !self.ast.decls.get(v[last]).misc().name_independent() {
            v.drain(..last);
        }
        v
    }

    /// Declares the init-capture variables of lambda `id`, whose call
    /// operator `f` is opening its body, in the body's scope: `f`
    /// adopts the variables [`Sema::create_init_capture_vars`] made.
    pub(crate) fn declare_init_captures(&mut self, id: LambdaId, f: DeclId) {
        let vars: Vec<(Symbol, DeclId)> =
            self.lambda_scope_mut(id).map(|s| s.init_cap_vars.clone()).unwrap_or_default();
        let dependent = self.ast.templates.dependent_depth > 0;
        for (name, v) in vars {
            self.ast.decls.set_init_capture_owner(v, f, dependent);
            self.push_local(name, v);
        }
    }

    /// The type of `this` in the body of lambda `id` whose enclosing
    /// `this` has type `outer`: a `*this` capture designates the
    /// closure's copy, `const` unless the lambda is `mutable`
    /// ([expr.prim.this]/2, [expr.prim.lambda.closure]/5).
    pub(crate) fn lambda_body_this(
        &mut self,
        id: LambdaId,
        outer: Option<QualType>,
    ) -> Option<QualType> {
        let data = self.ast.exprs.lambdas.get(id);
        let Some(i) = data.captures.iter().position(|c| c.kind == CaptureKind::StarThis) else {
            return outer;
        };
        let konst = self.lambda_capture_const(id);
        let mut t = self.capture_type(id, i);
        if konst {
            t = self.ast.types.qualify(t, Quals::CONST);
        }
        Some(self.ast.types.pointer_to(t))
    }

    /// The enclosing `this` type visible inside lambda `id` (closure `closure`),
    /// walking out of nested lambdas ([expr.prim.this]/2,
    /// [expr.prim.lambda.closure]/12; WP-716, WP-4814). When `body` is `true`,
    /// applies `[*this]` `const` qualification via [`Self::lambda_body_this`];
    /// declarator contexts (trailing return type, `noexcept`, `requires`) pass
    /// `body = false`.
    pub(crate) fn closure_enclosing_this(
        &mut self,
        closure: DeclId,
        id: LambdaId,
        body: bool,
    ) -> Option<QualType> {
        let outer = self.ast.decls.get(closure).ctx()?;
        let outer_this = match self.kind_of(outer) {
            k if k.is_function() && self.is_lambda_call_op(outer) => {
                self.instantiated_lambda_this(outer)
            }
            k if k.is_function() => self.method_this_type(outer),
            DeclKind::CXXRecord => {
                let owner = self.ast.closure_owner(closure)?;
                match self.kind_of(owner) {
                    DeclKind::Field => {
                        let t = self.this_class_type(outer);
                        Some(self.ast.types.pointer_to(t))
                    }
                    k if k.is_function() => self.method_this_type(owner),
                    _ => None,
                }
            }
            _ => None,
        };
        if body { self.lambda_body_this(id, outer_this) } else { outer_this }
    }

    /// The type of `this` in the body of `f`, a specialization of a
    /// generic lambda's call operator instantiated after the lambda
    /// (spec/sema-lambda.md): the `this` of the context enclosing the
    /// closure type, not the closure's own ([expr.prim.this]/2,
    /// [expr.prim.lambda.closure]/12), as clang's `getCurrentThisType`
    /// walks out of lambdas. That context is a member function (or
    /// another lambda's call operator), or the class whose default member
    /// initializer holds a lambda that may capture `this`.
    pub(crate) fn instantiated_lambda_this(&mut self, f: DeclId) -> Option<QualType> {
        let closure = self.ast.decls.get(f).ctx()?;
        let id = self.ast.decls.record(closure).and_then(|r| r.lambda)?;
        self.closure_enclosing_this(closure, id, true)
    }

    /// `sizeof`/`alignof` of the type `q` in a lambda body (clang
    /// `CreateUnaryExprOrTypeTraitExpr`): when `q` names a variably
    /// modified typedef declared outside the lambda, each lambda between
    /// here and the typedef's function captures its bounds.
    /// The operand `e` (of type `ty`) of a `sizeof` in a lambda: when
    /// `ty` is variably modified the operand is potentially evaluated
    /// (clang `CreateUnaryExprOrTypeTraitExpr`'s
    /// `TransformToPotentiallyEvaluated`, [expr.sizeof] GNU extension),
    /// so each enclosing variable it names, outside nested unevaluated
    /// operands and lambdas, is an odr-use the lambdas capture, and their
    /// array bounds with them ([`Sema::vla_bound_captures`]).
    pub(crate) fn capture_vla_operand(&mut self, e: ExprId, ty: QualType) {
        if self.lambdas.is_empty()
            || self.unevaluated != 0
            || !self.ast.types.qflags(ty).contains(kiln_ast::types::TypeFlags::VARIABLY_MODIFIED)
        {
            return;
        }
        self.note_vla_type_use(ty);
        let mut stack = vec![e];
        while let Some(x) = stack.pop() {
            match self.ast.exprs.get(x).kind() {
                ExprKind::UnaryExprOrTypeTraitExpr
                | ExprKind::CXXNoexceptExpr
                | ExprKind::CXXTypeidExpr
                | ExprKind::LambdaExpr => continue,
                ExprKind::DeclRefExpr => {
                    let d = self.ast.exprs.decl(x);
                    if self.may_need_capture(d) {
                        self.ast.exprs.clear_unevaluated_non_odr_use(x);
                        let loc = self.eloc(x);
                        let _ = self.try_capture_var(
                            d,
                            loc,
                            TryCapture::Implicit,
                            None,
                            Loc::INVALID,
                            true,
                        );
                    }
                }
                _ => {}
            }
            self.ast.exprs.children_into(x, &self.ast.lists, &mut stack);
        }
    }

    /// A use of the variably modified type `q` in a lambda body, whatever
    /// syntax produced it (a typedef, `decltype`, `typeof` / `__typeof__`
    /// of any expression, a type-id naming such a type): each of its
    /// variable length array bounds (through pointers, references and
    /// arrays) that was built before a lambda between here and the
    /// enclosing function started (so evaluated outside it, where its
    /// array type was declared) is captured by that lambda
    /// ([`CaptureKind::VlaBound`]). A bound written inside the lambda is
    /// evaluated there and is not captured.
    pub(crate) fn note_vla_type_use(&mut self, q: QualType) {
        use kiln_ast::types::{TypeFlags, TypeView};
        if self.lambdas.is_empty()
            || !self.ast.types.qflags(q).contains(TypeFlags::VARIABLY_MODIFIED)
        {
            return;
        }
        let star = self.ast.types.vla_star_bound;
        let mut sizes = Vec::new();
        let mut t = q;
        for _ in 0..64 {
            if !self.ast.types.qflags(t).contains(TypeFlags::VARIABLY_MODIFIED) {
                break;
            }
            match self.ast.types.canonical_view(t) {
                TypeView::VariableArray { elem, size } => {
                    if Some(size) != star {
                        sizes.push(size);
                    }
                    t = elem;
                }
                TypeView::ConstantArray(a) => t = a.elem,
                TypeView::IncompleteArray(e)
                | TypeView::Pointer(e)
                | TypeView::LValueRef(e)
                | TypeView::RValueRef(e) => t = e,
                _ => break,
            }
        }
        for size in sizes {
            let mut c = self.ctx;
            for _ in 0..4096 {
                let Some(l) = self.lambda_of_call_op(c) else { break };
                let Some(s) = self.lambda_scope_mut(l) else { break };
                // Built after the lambda started: evaluated in its body (or
                // a nested lambda's), so neither it nor an enclosing one
                // captures it.
                if size.index() as usize > s.first_expr {
                    break;
                }
                if !s.vla_bounds.contains(&size) {
                    s.vla_bounds.push(size);
                }
                let Some(p) = self.lambda_parent(l) else { break };
                c = p;
            }
        }
    }

    /// The variable length array bounds lambda `id` captures (clang
    /// `captureVariablyModifiedType`, GNU extension): those of the types
    /// of its captured variables (a VLA or a pointer or reference to one,
    /// by reference; a pointer to one by copy), through pointers,
    /// references and arrays, and the bounds `extra`, each once, with the
    /// location of the capture that brought it. A `[*]` bound is never
    /// captured.
    fn vla_bound_captures(&self, id: LambdaId, extra: &[ExprId]) -> Vec<(ExprId, Loc)> {
        let data = self.ast.exprs.lambdas.get(id);
        let mut out: Vec<(ExprId, Loc)> = Vec::new();
        let star = self.ast.types.vla_star_bound;
        let walk = |mut q: QualType, loc: Loc, out: &mut Vec<(ExprId, Loc)>| {
            for _ in 0..64 {
                if !self.ast.types.qflags(q).contains(kiln_ast::types::TypeFlags::VARIABLY_MODIFIED)
                {
                    return;
                }
                match self.ast.types.canonical_view(q) {
                    kiln_ast::types::TypeView::VariableArray { elem, size } => {
                        if Some(size) != star && !out.iter().any(|&(b, _)| b == size) {
                            out.push((size, loc));
                        }
                        q = elem;
                    }
                    kiln_ast::types::TypeView::ConstantArray(a) => q = a.elem,
                    kiln_ast::types::TypeView::IncompleteArray(e)
                    | kiln_ast::types::TypeView::Pointer(e)
                    | kiln_ast::types::TypeView::LValueRef(e)
                    | kiln_ast::types::TypeView::RValueRef(e) => q = e,
                    _ => return,
                }
            }
        };
        for c in &data.captures {
            if !matches!(c.kind, CaptureKind::ByCopy | CaptureKind::ByRef) {
                continue;
            }
            if let Some(t) = c.var.and_then(|v| self.ast.decls.get(v).ty()) {
                walk(t, c.loc, &mut out);
            }
        }
        let at = if data.default_loc.is_valid() { data.default_loc } else { data.lbracket };
        for &size in extra {
            if !out.iter().any(|&(b, _)| b == size) {
                out.push((size, at));
            }
        }
        out
    }

    /// At the `}` of lambda `id` (the enclosing context restored): the
    /// closure's unnamed members, one per capture in order
    /// ([expr.prim.lambda.capture]/10-12), and their initializers
    /// ([expr.prim.lambda.capture]/15), and clang's deprecation of an
    /// implicit `this` capture by `[=]`.
    pub(crate) fn finish_captures(
        &mut self,
        id: LambdaId,
        closure: DeclId,
        cap_tys: &[QualType],
        vla_bounds: &[ExprId],
    ) {
        let bounds = self.vla_bound_captures(id, vla_bounds);
        let mut cap_tys = cap_tys.to_vec();
        for &(_, loc) in &bounds {
            let c = LambdaCapture {
                kind: CaptureKind::VlaBound,
                var: None,
                field: None,
                loc,
                ellipsis: Loc::INVALID,
                implicit: true,
                init: false,
            };
            self.ast.exprs.lambdas.get_mut(id).captures.push(c);
            cap_tys.push(self.size_type());
        }
        let data = self.ast.exprs.lambdas.get(id);
        // Before C++20 every closure type is so (C++17
        // [expr.prim.lambda.closure]/11: no default constructor and a
        // deleted copy assignment operator).
        if data.default != CaptureDefault::None
            || !data.captures.is_empty()
            || self.std < kiln_lex::Std::Cxx20
        {
            self.ast.decls.set_definition_bits(closure, DefinitionBits::LAMBDA_CAPTURES);
        }
        if data.captures.is_empty() {
            return;
        }
        let caps = data.captures.clone();
        let mut bounds = bounds.into_iter().map(|(b, _)| b);
        let (default, default_loc) = (data.default, data.default_loc);
        let mut inits = Vec::with_capacity(caps.len());
        for (i, c) in caps.iter().enumerate() {
            let ty = cap_tys.get(i).copied().unwrap_or(QualType::ERROR);
            let h = DeclHead::new(closure, DeclName::EMPTY, c.loc).flags(DeclFlags::IMPLICIT);
            let field = self.builder().field(h, ty, None, 0);
            self.ast.exprs.lambdas.get_mut(id).captures[i].field = Some(field);
            let at = if c.implicit { default_loc } else { c.loc };
            let cap_place = self.retarget_lambda_capture_place(c, field, at, i as u32);
            let init = match c.kind {
                CaptureKind::This => {
                    if c.implicit && default == CaptureDefault::ByCopy {
                        let note = self.diag(DiagId::note_deprecated_this_capture, default_loc);
                        let msg =
                            self.diag(DiagId::sema_deprecated_this_capture, c.loc).with_note(note);
                        self.emit(msg);
                    }
                    let t = self.current_this().unwrap_or(ty);
                    Some(self.builder().this_expr(t, c.implicit, at))
                }
                CaptureKind::StarThis => {
                    let t = self.current_this().unwrap_or(QualType::ERROR);
                    let this = self.builder().this_expr(t, c.implicit, at);
                    let obj = self.builtin_unary(UnaryOp::Deref, this, at);
                    if self.is_dependent_type(ty) {
                        // Initialized when instantiated.
                        Some(obj)
                    } else {
                        self.init_lambda_capture_field(cap_place, field, at, i as u32, |s| {
                            s.init_subobject_from(ty, obj, InitEntity::Field(field), at).ok()
                        })
                    }
                }
                // The bound expression itself: codegen copies the value
                // computed where the array type was declared.
                CaptureKind::VlaBound => bounds.next(),
                _ if c.init => c.var.and_then(|v| self.ast.decls.var(v).and_then(|x| x.init)),
                _ => c.var.and_then(|v| {
                    let r = self.build_decl_ref_extra(v, at, None);
                    self.init_lambda_capture_field(cap_place, field, at, i as u32, |s| {
                        s.init_subobject_from(ty, r, InitEntity::Field(field), at).ok()
                    })
                }),
            };
            inits.push(init.unwrap_or_else(|| self.act_on_error_expr(&[], at)));
        }
        let list = self.builder().list(&inits);
        self.ast.exprs.lambdas.get_mut(id).inits = Some(list);
    }

    /// Runs capture-field initialization `f`, attaching any raised attempts to
    /// `existing` or emitting a `LambdaCapture` row for `(field, at, cap_idx)`
    /// on demand only when attempts actually occur.
    fn init_lambda_capture_field<R>(
        &mut self,
        existing: Option<crate::performer::Performer>,
        field: DeclId,
        at: Loc,
        cap_idx: u32,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if existing.is_some() {
            return self.with_selection_place(existing, f);
        }
        let collecting = !self.has_local_attempt_sink() && self.push_attempt_collector();
        let res = f(self);
        if collecting {
            let attempts = self.pop_attempt_collector();
            if !attempts.is_empty() {
                if let Some(tl) = self.note_token_less_lambda_capture(
                    kiln_ast::written_refs::TokenLessCause::Decl(self.ast.first(field)),
                    at,
                    cap_idx,
                ) {
                    self.attach_selection_attempts(
                        crate::performer::Performer::hook(tl, at),
                        attempts,
                    );
                } else {
                    self.propagate_selection_attempts(attempts);
                }
            }
        }
        res
    }

    /// Retargets any `LambdaCapture` token-less row already emitted for capture
    /// `c` (by `add_init_capture` or `check_by_copy_capture`) to `Decl(field)`.
    fn retarget_lambda_capture_place(
        &mut self,
        c: &LambdaCapture,
        field: DeclId,
        at: Loc,
        cap_idx: u32,
    ) -> Option<crate::performer::Performer> {
        use kiln_ast::written_refs::{TokenLessCause, TokenLessRole};
        if !self.ast.written_refs.subst_keys_on() || !self.records_written_refs() {
            return None;
        }
        let field_cause = TokenLessCause::Decl(self.ast.first(field));
        if c.init
            && let Some(v) = c.var
        {
            let var_cause = TokenLessCause::Decl(self.ast.first(v));
            let existing = self
                .ast
                .written_refs
                .token_less_ids_for_cause(var_cause)
                .find(|(_, row)| row.role == TokenLessRole::LambdaCapture && row.index == cap_idx)
                .map(|(id, _)| id);
            if let Some(tl) = existing {
                let tl = self.ast.written_refs.replace_token_less_cause_by_id(tl, field_cause);
                return Some(crate::performer::Performer::hook(tl, at));
            }
        }
        if let Some(tl) =
            self.existing_token_less_id_indexed(at, TokenLessRole::LambdaCapture, cap_idx)
            && self.ast.written_refs.token_less(tl).cause == TokenLessCause::None
        {
            let tl = self.ast.written_refs.replace_token_less_cause_by_id(tl, field_cause);
            return Some(crate::performer::Performer::hook(tl, at));
        }
        None
    }
}
