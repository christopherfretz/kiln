//! Surrogate call functions ([over.call.object]/2; clang
//! `AddSurrogateCandidate`, `NoteSurrogateCandidate`): a call `x(args)`
//! on a class object also considers each non-explicit conversion
//! function of `x` to a pointer or reference to function `R(P...)` as a
//! candidate `R f(conv-type, P...)`.

use kiln_ast::decl::DeclKind;
use kiln_ast::types::{FuncProto, TypeView};
use kiln_ast::{DeclId, ExprId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;

use super::ics::{UdcVia, UserConv};
use super::{CandidateFailure, CandidateKind, Ics, IcsOptions, OverloadCandidateSet};
use crate::Sema;
use crate::conv::StandardConversion;

impl Sema<'_, '_> {
    /// The function type a surrogate for conversion function `conv`
    /// calls: its result type without a reference and then a pointer.
    pub(crate) fn surrogate_proto(&self, conv: DeclId) -> Option<FuncProto> {
        let t = self.conversion_result_type(conv);
        let t = self.non_reference(t);
        let t = if self.ast.types.is_pointer(t) { self.ast.types.pointee(t)? } else { t };
        self.ast.types.proto(t).copied()
    }

    /// Adds the surrogate call functions of the object `obj` (the set's
    /// object argument) after its `operator()` candidates.
    pub(crate) fn add_surrogates(&mut self, set: &mut OverloadCandidateSet, obj: ExprId) {
        let t = self.ety(obj);
        if !self.closure_call_decides(t) {
            self.note_conversion_read(t);
        }
        for (found, f) in self.conversion_functions(t) {
            if self.kind_of(f) != DeclKind::CXXConversion || self.fn_spec(f).is_explicit() {
                continue;
            }
            let Some(proto) = self.surrogate_proto(f) else { continue };
            let cm = self.begin_cand_attempt_bracket(set);
            self.add_surrogate(set, f, found, &proto);
            self.end_cand_attempt_bracket(cm, set);
        }
    }

    /// Whether an object of type `t` is a closure whose `operator()` is viable
    /// wherever its conversion to a pointer to function is as a surrogate, and
    /// so better: both have the same parameters ([expr.prim.lambda.closure]/9),
    /// and the surrogate converts the object. The conversion is `const`, so the
    /// `operator()` of a `mutable` lambda is not viable for a `const` object;
    /// and it has none of the `enable_if` conditions of the `operator()`.
    fn closure_call_decides(&self, t: QualType) -> bool {
        let call_op = self
            .ast
            .types
            .as_record(t)
            .and_then(|r| self.ast.closure_lambda(r))
            .and_then(|l| self.ast.exprs.lambdas.get(l).call_op);
        call_op.is_some_and(|f| {
            !self.has_explicit_object(f)
                && !self.has_enable_if(f)
                && (self.is_static_method(f)
                    || self.method_object_quals(f).0.is_const()
                    || !self.ast.types.effective_quals(t).is_const())
        })
    }

    fn add_surrogate(
        &mut self,
        set: &mut OverloadCandidateSet,
        f: DeclId,
        found: DeclId,
        proto: &FuncProto,
    ) {
        self.ovl.stats.candidates += 1;
        let mut cand = self.new_candidate(f, found, CandidateKind::Surrogate);
        let start = u32::try_from(set.ics.len()).unwrap_or(u32::MAX);
        let Some(o) = set.object else { return };
        let obj = self.object_ics(&o, f);
        match obj {
            Ics::Standard(before) => {
                // A user-defined conversion whose first step is the object
                // binding (clang records it so).
                let to = before.to_types[2];
                let after = StandardConversion::identity(to, to, before.rb);
                set.ics.push(Ics::UserDefined(UserConv {
                    before,
                    func: Some(f),
                    found: Some(found),
                    after,
                    via: UdcVia::ConvFn,
                }));
            }
            bad => {
                set.ics.push(bad);
                cand.viable = false;
                cand.failure = CandidateFailure::BadConversion { arg: u16::MAX };
            }
        }
        let params: Vec<QualType> = self.ast.types.params(proto).to_vec();
        let variadic = proto.info().variadic();
        let nargs = set.args.len();
        // [over.match.viable]/3: a conversion function whose trailing
        // requires-clause is not satisfied (a templated lambda's, which
        // has its call operator's, [expr.prim.lambda.closure]/9) yields
        // no surrogate (clang `AddSurrogateCandidate`).
        let unsat = if cand.viable {
            self.check_function_constraints(f, set.loc).filter(|&s| !self.sat_ok(s))
        } else {
            None
        };
        if !cand.viable {
        } else if let Some(sat) = unsat {
            cand.viable = false;
            cand.failure = CandidateFailure::ConstraintsNotSatisfied { sat };
        } else if nargs > params.len() && !variadic {
            cand.viable = false;
            cand.failure = CandidateFailure::TooManyArgs {
                max: u16::try_from(params.len()).unwrap_or(u16::MAX),
            };
        } else if nargs < params.len() {
            cand.viable = false;
            cand.failure = CandidateFailure::TooFewArgs {
                min: u16::try_from(params.len()).unwrap_or(u16::MAX),
            };
        } else {
            for i in 0..nargs {
                let a = set.args[i];
                let x = match params.get(i) {
                    Some(&p) => self.try_implicit_conversion(&a, p, IcsOptions::NONE),
                    None => Ics::Ellipsis,
                };
                set.ics.push(x);
                if x.is_bad() {
                    cand.viable = false;
                    cand.failure = CandidateFailure::BadConversion {
                        arg: u16::try_from(i).unwrap_or(u16::MAX),
                    };
                    break;
                }
            }
        }
        cand.ics = start..u32::try_from(set.ics.len()).unwrap_or(u32::MAX);
        set.cands.push(cand);
    }

    /// clang `NoteSurrogateCandidate`: "conversion candidate of type
    /// 'R (*)(P...)'", the function type desugared.
    pub(crate) fn surrogate_note(&mut self, conv: DeclId) -> Diag {
        // The return type as written (`conversion_result_type` is
        // canonical).
        let fty0 = self.ast.decls.get(conv).ty().unwrap_or(QualType::ERROR);
        let t = match self.ast.types.view(self.ast.types.desugar_top(fty0).ty()) {
            TypeView::Function(p) => p.ret(),
            _ => self.conversion_result_type(conv),
        };
        let (lref, rref) = match self.ast.types.canonical_view(t) {
            TypeView::LValueRef(_) => (true, false),
            TypeView::RValueRef(_) => (false, true),
            _ => (false, false),
        };
        let t = self.non_reference(t);
        let ptr = self.ast.types.is_pointer(t);
        let t = if ptr { self.pointee_sugared(t).unwrap_or(t) } else { t };
        // clang `getAs<FunctionType>()`: the sugar is stripped, the
        // function node (with its trailing-return spelling) kept.
        let fty = self.ast.types.desugar_top(t);
        // clang's `desugarForDiagnostic` keeps the trailing-return spelling
        // (the canonical type drops it): the `aka` form is the function
        // with canonical parts.
        let aka_fty = match self.ast.types.view(fty.ty()) {
            TypeView::Function(p) if p.info().trailing_return() => {
                let params: Vec<QualType> = self
                    .ast
                    .types
                    .params(&p)
                    .iter()
                    .map(|&q| self.ast.types.canonical(q))
                    .collect();
                let exc = self.ast.types.exc_spec(&p);
                let ret = self.ast.types.canonical(p.ret());
                Some(self.ast.types.function(ret, &params, p.info(), exc))
            }
            _ => None,
        };
        let wrap = |s: &mut Self, mut f: QualType| {
            if ptr {
                f = s.ast.types.pointer_to(f);
            }
            if rref {
                f = s.ast.types.rvalue_ref_to(f);
            }
            if lref {
                f = s.ast.types.lvalue_ref_to(f);
            }
            f
        };
        let fty = wrap(self, fty);
        let arg = match aka_fty {
            Some(a) => {
                let a = wrap(self, a);
                let (w, c) = (self.ty_str(fty), self.ty_str(a));
                if w == c { format!("'{w}'") } else { format!("'{w}' (aka '{c}')") }
            }
            None => self.ty_arg(fty),
        };
        let at = self.ast.decls.get(conv).loc();
        self.diag(DiagId::note_ovl_surrogate_candidate, at).arg(arg)
    }

    /// `obj(args)` through the surrogate for conversion function `f`:
    /// the call of the converted object (clang
    /// `BuildCallToObjectOfClassType`).
    pub(crate) fn call_surrogate(
        &mut self,
        obj: ExprId,
        f: DeclId,
        found: DeclId,
        args: &[ExprId],
        loc: Loc,
        end: Loc,
    ) -> ExprId {
        let callee = self.call_conversion_function(obj, f, found, loc);
        if self.is_err_expr(callee) {
            return self.recover_err(args, loc);
        }
        self.act_on_call(callee, args, loc, end)
    }
}
