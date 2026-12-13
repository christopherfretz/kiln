//! Overload resolution (spec/sema-overload.md): candidate sets, implicit
//! conversion sequences, the best viable function, and their
//! diagnostics.
//!
//! Every overloaded context runs `begin_set` → `add_*` → `best_viable` →
//! perform or diagnose → `end_set` (§1.2). Sets come from a pool on
//! [`Sema`] so steady-state resolution allocates nothing (§1.4).

pub(crate) mod address;
pub(crate) mod adl;
pub(crate) mod alloc;
pub(crate) mod arrow;
pub(crate) mod best;
pub(crate) mod builtin;
pub(crate) mod call;
pub(crate) mod defer;
pub(crate) mod diag;
pub(crate) mod ics;
pub(crate) mod member;
pub(crate) mod oper;
pub(crate) mod redecl;
pub(crate) mod redecl_index;
pub(crate) mod surrogate;
pub(crate) mod udc;

use std::ops::Range;

use kiln_ast::decl::DeclFlags;
use kiln_ast::types::RefQual;
use kiln_ast::{AttrId, DeclId, QualType};
use kiln_source::Loc;

pub(crate) use ics::{ArgInfo, BadKind, Ics, IcsOptions};

use crate::Sema;
use crate::conv::{RefBinding, StandardConversion};

/// What a candidate set resolves (spec/sema-overload.md §10.1).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, kiln_snap::Snap)]
pub(crate) enum SetKind {
    /// A call ([over.match.call]) or constructor call ([over.match.ctor]).
    #[default]
    Normal,
    /// [over.match.copy]: copy-initialization of a class by a
    /// user-defined conversion.
    CopyInit,
    /// [over.match.conv]: a non-class object from a class.
    ConvToNonClass,
    /// [over.match.ref]: a reference bound to the result of a conversion
    /// function.
    ConvToRef {
        /// The reference is an lvalue reference.
        lvalue: bool,
    },
    /// [over.match.list] phase 1 (initializer-list constructors) or 2.
    ListCtor {
        /// 1 or 2.
        phase: u8,
    },
    /// [over.over]: the address of an overloaded function. WP-068a
    /// resolves non-template targets without a set (`address.rs`); the
    /// kind is for WP-071's template candidates.
    #[allow(dead_code, reason = "WP-071: [over.over] with function templates")]
    Address,
}

/// The kind of a candidate (spec/sema-overload.md §10.1; `Surrogate`,
/// `Builtin` and `DeductionGuide` are WP-068b and S3T).
#[derive(Clone, Copy, PartialEq, Eq, Debug, kiln_snap::Snap)]
pub(crate) enum CandidateKind {
    /// A non-member function (or a static member called without an
    /// object).
    Function,
    /// A member function with an object argument.
    Method,
    /// A constructor.
    Ctor,
    /// A conversion function ([over.match.copy], [over.match.conv],
    /// [over.match.ref]).
    ConvFn,
    /// A built-in operator ([over.built]): `decl` is `None` and the
    /// parameter types are [`Candidate::builtin`].
    Builtin,
    /// A surrogate call function ([over.call.object]/2): `decl` is the
    /// conversion function to a pointer or reference to function.
    Surrogate,
}

/// Why a candidate is not viable.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, kiln_snap::Snap)]
pub(crate) enum CandidateFailure {
    /// Viable.
    #[default]
    None,
    /// More arguments than parameters (and not variadic).
    TooManyArgs {
        /// The parameter count.
        max: u16,
    },
    /// Fewer arguments than parameters without defaults.
    TooFewArgs {
        /// The parameters without a default argument.
        min: u16,
    },
    /// Argument `arg` (0-based; `u16::MAX` the object) has no implicit
    /// conversion sequence.
    BadConversion {
        /// The argument.
        arg: u16,
    },
    /// Template argument deduction failed (WP-071).
    BadDeduction,
    /// The trailing requires-clause of a non-template function is not
    /// satisfied ([over.match.viable]/3).
    ConstraintsNotSatisfied {
        /// Why.
        sat: crate::templ::concepts::SatId,
    },
    /// An `explicit` constructor or conversion function in
    /// copy-initialization ([over.match.copy]/1.1).
    Explicit,
    /// The result of a conversion function does not convert to the
    /// target ([over.match.conv]/1).
    BadFinalConversion,
    /// A conversion function asked to convert an object to its own
    /// class or to a base of it ([class.conv.fct]/1; clang
    /// `ovl_fail_trivial_conversion`).
    TrivialConversion,
    /// A constructor template specialization that would take its own
    /// class by value to copy an object of it ([class.copy.ctor]/5).
    IllegalCtor,
    /// An inherited constructor that would copy or move a base
    /// subobject of the constructed class ([over.match.funcs.general]/8).
    InhCtorSlice {
        /// Its first parameter is an rvalue reference.
        moving: bool,
    },
    /// An `enable_if` condition is false or not a constant expression
    /// (clang `ovl_fail_enable_if`; spec/sema.md "The `enable_if`
    /// attribute").
    EnableIf {
        /// The attribute whose condition failed.
        attr: AttrId,
    },
}

/// A rewritten comparison candidate's form ([over.match.oper]/3.4;
/// clang `OverloadCandidateRewriteKind`).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default, kiln_snap::Snap)]
pub(crate) enum Rewrite {
    /// Not rewritten.
    #[default]
    None,
    /// `y @ x` for `x @ y` (a reversed `==` or `<=>`).
    Reversed,
    /// A different operator: `==` for `!=`, `<=>` for a relational
    /// operator.
    Different,
    /// A different operator with the operands reversed.
    DifferentReversed,
}

impl Rewrite {
    /// The parameters take the operands in reverse order.
    pub(crate) fn is_reversed(self) -> bool {
        matches!(self, Rewrite::Reversed | Rewrite::DifferentReversed)
    }

    /// The same rewrite with the operands reversed.
    pub(crate) fn reversed(self) -> Rewrite {
        match self {
            Rewrite::None | Rewrite::Reversed => Rewrite::Reversed,
            Rewrite::Different | Rewrite::DifferentReversed => Rewrite::DifferentReversed,
        }
    }
}

/// One candidate function (spec/sema-overload.md §10.1).
#[derive(Clone, Debug, kiln_snap::Snap)]
pub(crate) struct Candidate {
    /// The function (`None` for built-in candidates, WP-068b).
    pub decl: Option<DeclId>,
    /// The declaration lookup found (a `UsingShadowDecl`, or `decl`).
    pub found: DeclId,
    /// The function template a specialization came from (WP-071).
    pub template: Option<DeclId>,
    /// The candidate's kind.
    pub kind: CandidateKind,
    /// The candidate's conversion sequences in the set's `ics`: the
    /// object slot first when the set has an object argument.
    #[snap(with = "range_u32")]
    pub ics: Range<u32>,
    /// Viable ([over.match.viable]).
    pub viable: bool,
    /// Why not, when not viable.
    pub failure: CandidateFailure,
    /// The rewritten form ([over.match.oper]/3.4).
    pub rewrite: Rewrite,
    /// Found only by argument-dependent lookup.
    pub adl_only: bool,
    /// One of the candidates an ambiguity is reported between.
    pub ambiguous_mark: bool,
    /// [over.match.best]/2.2: the conversion of the result of a
    /// conversion function to the destination.
    pub final_conv: Option<StandardConversion>,
    /// A built-in candidate's parameter types (the second is
    /// [`QualType::ERROR`] for a unary operator).
    pub builtin: [QualType; 2],
    /// `BadDeduction`: why the template's deduction failed (§10.4).
    pub deduction: Option<Box<crate::templ::deduce_call::DeductionFailure>>,
    /// A template specialization's parameters made non-dependent by
    /// its explicit template arguments, by index (CWG1391, §10.4).
    pub explicit_nondep: u64,
}

/// The result of overload resolution (spec/sema-overload.md §10.1).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum OvlOutcome {
    /// Candidate `.0` is the best viable function.
    Success(u32),
    /// No candidate is viable.
    NoViable,
    /// No viable candidate is better than all others.
    Ambiguous,
    /// The best viable function, `.0`, is deleted.
    Deleted(u32),
}

/// The one way to make a candidate: `Candidate::new` is private to this
/// module, so every candidate a resolution considers passes G2 of the
/// trait read set (spec/ast.md §18.14.11, WP-5055 §3.4).
mod make {
    use super::{Candidate, CandidateFailure, CandidateKind, Rewrite};
    use crate::Sema;
    use kiln_ast::{DeclId, QualType};

    impl Candidate {
        /// A viable candidate with no conversion sequences yet.
        fn new(f: DeclId, found: DeclId, kind: CandidateKind) -> Candidate {
            Candidate {
                decl: Some(f),
                found,
                template: None,
                kind,
                ics: 0..0,
                viable: true,
                failure: CandidateFailure::None,
                rewrite: Rewrite::None,
                adl_only: false,
                ambiguous_mark: false,
                final_conv: None,
                builtin: [QualType::ERROR; 2],
                deduction: None,
                explicit_nondep: 0,
            }
        }

        /// A viable built-in candidate with parameter types `params`.
        pub(crate) fn builtin(params: [QualType; 2]) -> Candidate {
            Candidate {
                decl: None,
                kind: CandidateKind::Builtin,
                builtin: params,
                ..Candidate::new(DeclId::new(1), DeclId::new(1), CandidateKind::Builtin)
            }
        }
    }

    impl Sema<'_, '_> {
        /// A viable candidate for function `f` (found as `found`) with no
        /// conversion sequences yet. G2 (WP-5055): the open trait
        /// evaluations read its semantic and lexical class and its return
        /// type.
        pub(crate) fn new_candidate(
            &self,
            f: DeclId,
            found: DeclId,
            kind: CandidateKind,
        ) -> Candidate {
            self.note_function_read(f);
            Candidate::new(f, found, kind)
        }
    }
}

impl Candidate {
    /// The function (meaningless for a built-in candidate, whose `decl`
    /// is `None`).
    pub(crate) fn func(&self) -> DeclId {
        self.decl.unwrap_or(self.found)
    }
}

/// A set of candidate functions for one resolution
/// (spec/sema-overload.md §10.1). Pooled: see [`OverloadScratch`].
#[derive(Clone, Debug, kiln_snap::Snap)]
#[allow(clippy::struct_excessive_bools, reason = "independent per-set flags, not a state machine")]
pub(crate) struct OverloadCandidateSet {
    /// What is resolved.
    pub kind: SetKind,
    /// Where (the primary diagnostic's location).
    pub loc: Loc,
    /// The arguments, once.
    pub args: Vec<ArgInfo>,
    /// The object argument of a member call or conversion.
    pub object: Option<ArgInfo>,
    /// The candidates in insertion (= note) order.
    pub cands: Vec<Candidate>,
    /// The candidates' conversion sequences, indexed by `Candidate::ics`.
    pub ics: Vec<Ics>,
    /// The target of a conversion ([over.match.copy], [over.match.conv],
    /// [over.match.ref]) or address resolution.
    pub target: QualType,
    /// A lookup buffer, also used for de-duplication.
    pub found: Vec<DeclId>,
    /// Parameter types of the candidate being added.
    pub params: Vec<QualType>,
    /// An operator set ([over.match.oper]): `object` is the first operand,
    /// which a non-member candidate takes as its first parameter.
    pub oper: bool,
    /// The number of arguments clang's candidate notes count
    /// (`CompareOverloadCandidatesForDisplay::NumArgs`) beyond `args`:
    /// 1 for an operator set other than a call, whose argument list
    /// includes the first operand.
    pub note_extra_args: usize,
    /// The operator of the built-in candidates, for their notes.
    pub builtin_op: Option<kiln_ast::names::OverloadedOperator>,
    /// Pairs `(c1, c2)` of viable function template specializations
    /// whose template is more specialized for `c1`
    /// ([over.match.best.general]/2.5), precomputed by
    /// `order_template_candidates` because `better` cannot deduce.
    pub tmpl_order: Vec<(u32, u32)>,
    /// A function never added as a candidate: the defaulted comparison
    /// being analyzed or synthesized ([class.compare.default]/1, clang's
    /// `DefaultedFn` exclusion). Compared by first declaration.
    pub exclude: Option<DeclId>,
    /// The set resolves in two phases (clang 21+, `clang_compat >= 22`;
    /// see `defer.rs`): function templates named without explicit
    /// template arguments are not deduced when added but recorded in
    /// `deferred`, and deduced only if no non-template candidate is a
    /// perfect match. Set by the contexts clang's
    /// `shouldDeferTemplateArgumentDeduction` admits.
    pub two_phase: bool,
    /// A candidate was added that forbids picking a perfect match before
    /// the templates are deduced (clang
    /// `DisableResolutionByPerfectCandidate`): a constructor template
    /// with a value-dependent *explicit-specifier*, or a conversion
    /// function template of an initialization by constructor.
    pub no_perfect: bool,
    /// The template candidates not yet deduced, in the order they were
    /// added (they are appended to `cands` in that order).
    pub deferred: Vec<defer::Deferred>,
    /// Debug builds only: the candidates of trials the use graph recorded
    /// as discarded (spec/ast.md §18.14.14), none of which may be viable
    /// at selection.
    pub dm_discarded: Vec<u32>,
}

impl Default for OverloadCandidateSet {
    fn default() -> Self {
        OverloadCandidateSet {
            kind: SetKind::Normal,
            loc: Loc::INVALID,
            args: Vec::new(),
            object: None,
            cands: Vec::new(),
            ics: Vec::new(),
            target: QualType::ERROR,
            found: Vec::new(),
            params: Vec::new(),
            oper: false,
            note_extra_args: 0,
            builtin_op: None,
            tmpl_order: Vec::new(),
            exclude: None,
            two_phase: false,
            no_perfect: false,
            deferred: Vec::new(),
            dm_discarded: Vec::new(),
        }
    }
}

impl OverloadCandidateSet {
    /// Empties the set, keeping its allocations.
    pub(crate) fn clear(&mut self) {
        self.kind = SetKind::Normal;
        self.loc = Loc::INVALID;
        self.args.clear();
        self.object = None;
        self.cands.clear();
        self.ics.clear();
        self.target = QualType::ERROR;
        self.found.clear();
        self.params.clear();
        self.oper = false;
        self.note_extra_args = 0;
        self.builtin_op = None;
        self.tmpl_order.clear();
        self.exclude = None;
        self.two_phase = false;
        self.no_perfect = false;
        self.deferred.clear();
        self.dm_discarded.clear();
    }

    /// Adds `cand` as a non-viable candidate failing with `failure`.
    pub(crate) fn push_non_viable(&mut self, mut cand: Candidate, failure: CandidateFailure) {
        cand.viable = false;
        cand.failure = failure;
        self.cands.push(cand);
    }

    /// The conversion sequences of candidate `c`.
    pub(crate) fn ics_of(&self, c: u32) -> &[Ics] {
        let r = &self.cands[c as usize].ics;
        &self.ics[r.start as usize..r.end as usize]
    }

    /// The indices of the viable candidates.
    pub(crate) fn viable(&self) -> impl Iterator<Item = u32> + '_ {
        self.cands
            .iter()
            .enumerate()
            .filter(|(_, c)| c.viable)
            .map(|(i, _)| u32::try_from(i).unwrap_or(u32::MAX))
    }

    /// Candidate `c`.
    pub(crate) fn cand(&self, c: u32) -> &Candidate {
        &self.cands[c as usize]
    }
}

/// Bench counters (spec/bench.md `ovl.*`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub struct OverloadStats {
    /// Candidate sets resolved.
    pub sets: u64,
    /// Candidates added.
    pub candidates: u64,
    /// Implicit conversion sequences computed.
    pub ics: u64,
    /// Built-in candidates added (WP-068b).
    pub builtin_candidates: u64,
    /// The largest set.
    pub max_set: u64,
}

/// A one-candidate call's per-specialization written reference
/// (spec/ast.md §18.9.4), parked by `resolve_unresolved_call` until
/// `act_on_call` knows whether the candidate is viable: the row names
/// `func` only when the arguments convert.
#[derive(Debug)]
pub(crate) struct SingleWrittenSpec {
    /// The reference to the candidate the call's callee became.
    pub callee: kiln_ast::ExprId,
    /// The rebuilt overload set the pattern entry awaits.
    pub set: kiln_ast::ExprId,
    /// The pattern entry.
    pub entry: kiln_ast::written_refs::WrittenRefId,
    /// The pending specialization recording outcome once viability is known.
    pub target: Option<kiln_ast::written_refs::PendingSpec>,
    /// The pending substitution key scope once viability is known.
    pub subst: Option<kiln_ast::written_refs::ScopeRef>,
    /// The candidate and its found declaration.
    pub func: DeclId,
    pub found: DeclId,
    /// The lookup-context (naming) class of a class member lookup.
    pub naming: Option<DeclId>,
    /// The looked-up name (WP-3885).
    pub name: kiln_ast::names::DeclName,
    /// What argument-dependent lookup saw.
    pub facts: Option<adl::AdlFacts>,
}

/// The pool of candidate sets (spec/sema-overload.md §1.4): nested
/// resolutions take one each; pool depth = nesting depth.
#[derive(Debug, Default, kiln_snap::Snap)]
pub(crate) struct OverloadScratch {
    /// Not in a snapshot: scratch: pooled candidate sets, cleared before each use.
    #[snap(skip)]
    pool: Vec<OverloadCandidateSet>,
    /// Braced-init-list arguments being resolved (an [`ArgInfo::list`]
    /// indexes here).
    pub lists: Vec<crate::init::InitList>,
    /// Counters.
    pub stats: OverloadStats,
    /// The set of the last constructor selection that failed
    /// (`Missing`/`Ambiguous`), kept for its diagnostic notes.
    pub failed: Option<OverloadCandidateSet>,
    /// What lookup found for an `UnresolvedLookupExpr` callee beyond its
    /// decls, kept only when there is something to keep (a using-shadow
    /// or a naming class): consumed by [`Sema::resolve_unresolved_call`].
    pub ule_found: kiln_source::fx::FxHashMap<kiln_ast::ExprId, UleFound>,
    /// The overload set an overloaded member access (a `MemberExpr` of
    /// type [`QualType::OVERLOAD`], kiln's `UnresolvedMemberExpr`) names:
    /// consumed by [`Sema::resolve_member_call`].
    pub members: kiln_source::fx::FxHashMap<kiln_ast::ExprId, OvlMember>,
    /// The function template-ids resolved to their one specialization
    /// without a target ([`Sema::resolve_single_template_id`]): the
    /// `DeclRefExpr` to the template-id's `UnresolvedLookupExpr`. clang
    /// keeps such an operand an overload set, which a candidate note
    /// and an assignment's diagnostic name.
    pub template_id_refs: kiln_source::fx::FxHashMap<kiln_ast::ExprId, kiln_ast::ExprId>,
    /// Of [`Self::template_id_refs`], the early resolutions that numbered
    /// lambdas in their templates' signatures: per numbering key, the
    /// last number before the resolution and the one its resolutions
    /// (the early one and its re-runs) have reached, so a target that
    /// re-resolves it to another specialization takes those numbers over
    /// ([`Sema::retarget_template_id`], spec/sema-lambda.md §3.5).
    pub template_id_numbers: kiln_source::fx::FxHashMap<kiln_ast::ExprId, Vec<address::IdNumber>>,
    /// The conversion sequences a template candidate's deduction
    /// computed for its function template-id arguments of non-dependent
    /// parameters ([temp.deduct.call]/10): the candidate reuses them, as
    /// clang's `CheckNonDependentConversions` sequences are, so the
    /// template-id is not resolved again (spec/sema-lambda.md §3.5).
    pub nondep_ics: Vec<(kiln_ast::ExprId, Ics)>,
    /// How many user-defined conversions are being applied
    /// ([`Sema::user_convert`]).
    pub udc_depth: u8,
    /// The `DeclRefExpr` a one-candidate call through an
    /// argument-dependent name resolved to (clang's
    /// `UnresolvedLookupExpr` callee): its argument errors are
    /// overload-resolution ones ("no matching function"), where a name
    /// without ADL (qualified, parenthesized, block-scope) reports the
    /// conversion directly. Consumed by [`Sema::act_on_call`].
    pub adl_single: Option<kiln_ast::ExprId>,
    /// Not in a snapshot: scratch of a call being built. The written
    /// references of one-candidate calls in an instantiation, parked
    /// until the call's arguments convert (spec/ast.md §18.9.4):
    /// innermost last.
    #[snap(skip)]
    pub single_specs: Vec<SingleWrittenSpec>,
    /// The `get<i>` name of a structured binding's tuple-like
    /// initializer ([dcl.struct.bind]/4): argument-dependent lookup only,
    /// built by clang's `BuildCallExpr`, so not the C++20 extension of a
    /// written ADL-only template-id ([`Sema::diagnose_adl_only_template_id`]).
    pub binding_get: Option<kiln_ast::ExprId>,
    /// The member access an overloaded member call resolved to
    /// ([`Sema::resolve_member_call`]): its `enable_if` conditions were
    /// checked by overload resolution, so the call does not check them
    /// again (clang checks them directly only for a call that did not
    /// go through overload resolution). Consumed by
    /// [`Sema::try_member_call`].
    pub resolved_member: Option<kiln_ast::ExprId>,
    /// The conversion targets of complete classes, for built-in operator
    /// candidates (`sema.ovl.conv_types`).
    pub conv_types: kiln_source::fx::FxHashMap<DeclId, builtin::ConvTargets>,
    /// One built-in resolution's conversion sequences, by (operand,
    /// parameter type, [`IcsOptions`] bits).
    pub builtin_memo: kiln_source::fx::FxHashMap<(u8, QualType, u8), Ics>,
    /// Not in a snapshot: transient, `None` at a snapshot point. Recovery
    /// expression of an ambiguous member lookup whose candidate set contained
    /// a member template, consumed by member access parsing to skip a
    /// following template argument list (`[temp.names]/3`,
    /// `[class.member.lookup]/6`).
    #[snap(skip)]
    pub ambiguous_member_template: Option<kiln_ast::ExprId>,
}

/// Snapshot of [`OverloadScratch`] extents for guarded scratch expression
/// rollback (WP-5207).
#[derive(Clone, Copy, Debug)]
pub(crate) struct OvlExprMark {
    lists: usize,
    nondep_ics: usize,
    single_specs: usize,
    template_id_refs: usize,
}

impl OverloadScratch {
    pub(crate) fn expr_mark(&self) -> OvlExprMark {
        OvlExprMark {
            lists: self.lists.len(),
            nondep_ics: self.nondep_ics.len(),
            single_specs: self.single_specs.len(),
            template_id_refs: self.template_id_refs.len(),
        }
    }

    pub(crate) fn can_rollback_exprs(&self, mark: &OvlExprMark, limit: u32) -> bool {
        if self.lists.len() != mark.lists
            || self.nondep_ics.len() != mark.nondep_ics
            || self.single_specs.len() != mark.single_specs
        {
            return false;
        }
        if self.template_id_refs.len() != mark.template_id_refs
            && self.template_id_refs.iter().any(|(&k, &v)| k.index() <= limit && v.index() > limit)
        {
            return false;
        }
        true
    }

    pub(crate) fn forget_expr_range(&mut self, first: u32, last: u32, limit: u32) {
        let in_range = |e: kiln_ast::ExprId| e.index() >= first && e.index() <= last;
        for raw in first..=last {
            let e = kiln_ast::ExprId::new(raw);
            if !self.ule_found.is_empty() {
                self.ule_found.remove(&e);
            }
            if !self.members.is_empty() {
                self.members.remove(&e);
            }
            if !self.template_id_refs.is_empty() {
                self.template_id_refs.remove(&e);
            }
            if !self.template_id_numbers.is_empty() {
                self.template_id_numbers.remove(&e);
            }
        }
        if self.adl_single.is_some_and(in_range) {
            self.adl_single = None;
        }
        if self.binding_get.is_some_and(in_range) {
            self.binding_get = None;
        }
        if self.resolved_member.is_some_and(in_range) {
            self.resolved_member = None;
        }
        if self.ambiguous_member_template.is_some_and(in_range) {
            self.ambiguous_member_template = None;
        }
        if !self.members.is_empty() {
            self.members.retain(|_, m| m.base.index() <= limit);
        }
        for s in &mut self.pool {
            s.args.clear();
            s.object = None;
        }
        if let Some(f) = self.failed.as_ref() {
            let dangling = f.args.iter().any(|a| a.expr.is_some_and(in_range))
                || f.object.as_ref().and_then(|o| o.expr).is_some_and(in_range);
            if dangling {
                self.failed = None;
            }
        }
    }

    /// Asserts no field of [`OverloadScratch`] retains a rolled-back
    /// [`ExprId`](kiln_ast::ExprId) above `limit` (WP-5207). Exhaustive over
    /// every field.
    #[cfg(debug_assertions)]
    pub(crate) fn assert_no_dangling_expr_ids(&self, limit: u32) {
        let Self {
            pool,
            lists,
            stats: _,
            failed,
            ule_found,
            members,
            template_id_refs,
            template_id_numbers,
            nondep_ics,
            udc_depth: _,
            adl_single,
            single_specs,
            binding_get,
            resolved_member,
            conv_types: _,
            builtin_memo: _,
            ambiguous_member_template,
        } = self;
        for s in pool.iter().chain(failed.iter()) {
            for a in &s.args {
                if let Some(e) = a.expr {
                    assert!(
                        e.index() <= limit,
                        "dangling ExprId {e:?} in OverloadCandidateSet::args"
                    );
                }
            }
            if let Some(e) = s.object.as_ref().and_then(|o| o.expr) {
                assert!(
                    e.index() <= limit,
                    "dangling ExprId {e:?} in OverloadCandidateSet::object"
                );
            }
        }
        for l in lists {
            l.assert_no_dangling_expr_ids(limit);
        }
        for &e in ule_found.keys() {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in OverloadScratch::ule_found");
        }
        for (&e, m) in members {
            assert!(
                e.index() <= limit && m.base.index() <= limit,
                "dangling ExprId ({e:?}, {:?}) in OverloadScratch::members",
                m.base
            );
        }
        for (&k, &v) in template_id_refs {
            assert!(
                k.index() <= limit && v.index() <= limit,
                "dangling ExprId ({k:?}, {v:?}) in OverloadScratch::template_id_refs"
            );
        }
        for &e in template_id_numbers.keys() {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} in OverloadScratch::template_id_numbers"
            );
        }
        for &(e, _) in nondep_ics {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in OverloadScratch::nondep_ics");
        }
        for s in single_specs {
            assert!(
                s.callee.index() <= limit && s.set.index() <= limit,
                "dangling ExprId ({:?}, {:?}) in OverloadScratch::single_specs",
                s.callee,
                s.set
            );
        }
        for (name, opt) in [
            ("adl_single", *adl_single),
            ("binding_get", *binding_get),
            ("resolved_member", *resolved_member),
            ("ambiguous_member_template", *ambiguous_member_template),
        ] {
            if let Some(e) = opt {
                assert!(e.index() <= limit, "dangling ExprId {e:?} in OverloadScratch::{name}");
            }
        }
    }
}

/// An overloaded member access `b.f` / `b->f` / implicit `this->f`
/// (spec/sema-overload.md §2.3).
#[derive(Clone, Debug, kiln_snap::Snap)]
pub(crate) struct OvlMember {
    /// The member name (an identifier, operator-function-id,
    /// conversion-function-id, ..., [expr.ref]/1).
    pub name: kiln_ast::names::DeclName,
    /// The member functions (and member function templates), in
    /// declaration order.
    pub decls: Vec<DeclId>,
    /// Parallel to `decls`: the declaration lookup found.
    pub found: Vec<DeclId>,
    /// The naming class ([class.access.base]/5).
    pub naming: DeclId,
    /// The object expression's class type (the pointee for `->`).
    pub obj_ty: QualType,
    /// The object's complete class.
    pub def: DeclId,
    /// The object expression (a pointer for `arrow`).
    pub base: kiln_ast::ExprId,
    /// `->` (or an implicit `this->`).
    pub arrow: bool,
    /// The nested-name-specifier of a qualified-id (`C::f(…)`: no virtual
    /// dispatch).
    pub nns: Option<kiln_ast::NnsId>,
    /// The object is an implicit `this` (a static winner is then named
    /// by a `DeclRefExpr`, as clang does).
    pub implicit: bool,
    /// The explicit template arguments of a member template-id
    /// (`this->f<int>(…)`, [temp.arg.explicit]).
    pub targs: Option<kiln_ast::ids::ArgListId>,
}

/// The lookup details of an `UnresolvedLookupExpr` its decl list does not
/// record.
#[derive(Clone, Debug, Default, kiln_snap::Snap)]
pub(crate) struct UleFound {
    /// Parallel to the ULE's decls: the declaration lookup found (clang's
    /// `FoundDecl`).
    pub found: Vec<DeclId>,
    /// The naming class ([class.access.base]/5) of a class member lookup.
    pub naming: Option<DeclId>,
}

impl OverloadScratch {
    /// The heap bytes the pool holds (spec/sema-overload.md §1.4).
    pub(crate) fn heap_size(&self) -> usize {
        let one = |s: &OverloadCandidateSet| {
            s.args.capacity() * size_of::<ArgInfo>()
                + s.cands.capacity() * size_of::<Candidate>()
                + s.ics.capacity() * size_of::<Ics>()
                + s.found.capacity() * size_of::<DeclId>()
                + s.params.capacity() * size_of::<QualType>()
                + s.deferred.capacity() * size_of::<defer::Deferred>()
        };
        self.pool.capacity() * size_of::<OverloadCandidateSet>()
            + self.pool.iter().map(one).sum::<usize>()
            + self.failed.as_ref().map_or(0, one)
            + self.ule_found.capacity() * size_of::<(kiln_ast::ExprId, UleFound)>()
            + self
                .ule_found
                .values()
                .map(|u| u.found.capacity() * size_of::<DeclId>())
                .sum::<usize>()
            + self.members.capacity() * size_of::<(kiln_ast::ExprId, OvlMember)>()
            + self
                .members
                .values()
                .map(|m| (m.decls.capacity() + m.found.capacity()) * size_of::<DeclId>())
                .sum::<usize>()
            + self.builtin_memo.capacity() * size_of::<((u8, QualType, u8), Ics)>()
    }

    /// The heap bytes of the conversion-target cache.
    pub(crate) fn conv_types_size(&self) -> usize {
        self.conv_types.capacity() * size_of::<(DeclId, builtin::ConvTargets)>()
            + self
                .conv_types
                .values()
                .map(|c| c.targets.capacity() * size_of::<(QualType, bool)>())
                .sum::<usize>()
    }
}

impl Sema<'_, '_> {
    /// A cleared candidate set of kind `kind` at `loc` (from the pool).
    pub(crate) fn begin_set(&mut self, kind: SetKind, loc: Loc) -> OverloadCandidateSet {
        let mut s = self.ovl.pool.pop().unwrap_or_default();
        s.clear();
        s.kind = kind;
        s.loc = loc;
        self.ovl.stats.sets += 1;
        s
    }

    /// Returns `set` to the pool.
    pub(crate) fn end_set(&mut self, set: OverloadCandidateSet) {
        let n = set.cands.len() as u64;
        if n > self.ovl.stats.max_set {
            self.ovl.stats.max_set = n;
        }
        self.ovl.pool.push(set);
    }

    /// The overload-resolution counters so far.
    pub fn overload_stats(&self) -> OverloadStats {
        self.ovl.stats
    }

    /// The memory sema holds outside the AST (spec/sema-overload.md §1.4,
    /// `-fkiln-memory-report`): [`Sema::overload_memory`]'s rows. The AST's
    /// own rows, `instantiation.retained` among them, are
    /// [`kiln_ast::Ast::memory`]'s.
    pub fn memory(&self) -> kiln_ast::mem::MemReport {
        let mut r = self.overload_memory();
        if let Some(row) = self.ref_mark_notes_row() {
            r.push(row);
        }
        r
    }

    /// The memory overload resolution holds (spec/sema-overload.md §1.4):
    /// the row `sema.ovl.pool`, whose count is the pooled candidate sets
    /// (the deepest nesting so far) and whose bytes are the pool's heap;
    /// `sema.ovl.conv_types`; and (WP-661) `sema.redecl_index` (count:
    /// keyed positions) and `sema.explicit_memo` (count: slots in use;
    /// bytes: the whole table once allocated).
    pub fn overload_memory(&self) -> kiln_ast::mem::MemReport {
        let bytes = self.ovl.heap_size() as u64;
        let mut r = kiln_ast::mem::MemReport::new();
        r.push(kiln_ast::mem::MemRow::new(
            "sema.ovl.pool",
            self.ovl.pool.len() as u64,
            bytes,
            bytes,
        ));
        let bytes = self.ovl.conv_types_size() as u64;
        r.push(kiln_ast::mem::MemRow::new(
            "sema.ovl.conv_types",
            self.ovl.conv_types.len() as u64,
            bytes,
            bytes,
        ));
        // WP-661: the redeclaration index (keyed positions; its journals
        // are `Ast::memory`'s `journal.*` rows) and the explicit-argument memo.
        let bytes = self.redecl_index.heap_bytes();
        r.push(kiln_ast::mem::MemRow::new(
            "sema.redecl_index",
            self.redecl_index.entries() as u64,
            bytes,
            bytes,
        ));
        let bytes = self.explicit_memo.heap_bytes() as u64;
        r.push(kiln_ast::mem::MemRow::new(
            "sema.explicit_memo",
            self.explicit_memo.len() as u64,
            bytes,
            bytes,
        ));
        r
    }

    /// The parameter types of function `f` (its declared type's), into
    /// `out`; and whether it is variadic.
    pub(crate) fn fn_param_types(&self, f: DeclId, out: &mut Vec<QualType>) -> bool {
        out.clear();
        let ty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        match self.ast.types.proto(ty) {
            Some(p) => {
                let v = p.info().variadic();
                out.extend_from_slice(self.ast.types.params(p));
                v
            }
            None => false,
        }
    }

    /// The minimum argument count of `f` ([dcl.fct.default]): parameters
    /// up to the last without a default argument.
    pub(crate) fn fn_min_args(&self, f: DeclId) -> usize {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("fn_min_args");
        #[cfg(feature = "op-stats")]
        crate::templ::deduce_stats::distinct("fn_min_args", u64::from(f.index()));
        // Recorded with the parameter list (WP-663).
        if let Some(m) = self.ast.decls.min_args(f) {
            debug_assert_eq!(m, self.count_min_args(f), "recorded min args of {f:?}");
            return m;
        }
        #[cfg(feature = "op-stats")]
        crate::templ::deduce_stats::distinct("fn_min_args counted", u64::from(f.index()));
        self.count_min_args(f)
    }

    /// [`Sema::fn_min_args`], counted from the parameters.
    fn count_min_args(&self, f: DeclId) -> usize {
        let Some(fd) = self.ast.decls.function(f) else { return 0 };
        let n = self.ast.lists.get(fd.params).len();
        // clang's getMinRequiredArguments: a parameter pack is not
        // counted, wherever it is.
        let mut min = 0;
        let mut so_far = 0;
        for i in 0..n {
            let Some(p) = self.ast.lists.at::<DeclId>(fd.params, i) else { break };
            // A function parameter pack may be empty (WP-072).
            let pack = self
                .ast
                .decls
                .param(p)
                .is_some_and(|x| x.flags & kiln_ast::decl::ParamData::PACK != 0);
            if pack {
                continue;
            }
            so_far += 1;
            if !self.param_has_default(p) {
                min = so_far;
            }
        }
        min
    }

    /// The object binding of method `m`: its cv-qualifiers and
    /// ref-qualifier (a GNU `__restrict` method qualifier qualifies
    /// `this`, not the object).
    pub(crate) fn method_object_quals(&self, m: DeclId) -> (kiln_ast::types::Quals, RefQual) {
        let ty = self.ast.decls.get(m).ty().unwrap_or(QualType::ERROR);
        let info =
            self.ast.types.proto(ty).map(kiln_ast::types::FuncProto::info).unwrap_or_default();
        (info.this_quals() - kiln_ast::types::Quals::RESTRICT, info.ref_qual())
    }

    /// Whether `m` is a member function with an explicit object
    /// parameter ([dcl.fct]/6).
    pub(crate) fn has_explicit_object(&self, m: DeclId) -> bool {
        self.ast.decls.function(m).is_some_and(|f| f.spec.has_explicit_object())
    }

    /// The type of explicit object member function `m`'s explicit object
    /// parameter; `None` for any other function.
    pub(crate) fn explicit_object_param_type(&self, m: DeclId) -> Option<QualType> {
        if !self.has_explicit_object(m) {
            return None;
        }
        let ty = self.ast.decls.get(m).ty()?;
        let p = *self.ast.types.proto(ty)?;
        self.ast.types.params(&p).first().copied()
    }

    /// Whether `f` is deleted, explicitly or as a defaulted special
    /// member ([dcl.fct.def.delete], [class.default.ctor]/2, ...).
    pub(crate) fn ovl_deleted(&self, f: DeclId) -> bool {
        self.is_deleted_fn(f) || self.fn_spec(f).is_deleted()
    }

    /// A rejected redefinition by `= delete` can still be the declaration
    /// lookup finds for a deleted overload.
    pub(crate) fn is_recovered_deleted_redeclaration(&self, f: DeclId) -> bool {
        self.ast.decls.get(f).has(DeclFlags::INVALID)
            && f != self.ast.first(f)
            && self.is_deleted_fn(f)
    }

    /// The declaration a note on the deleted function `f` points at, and
    /// whether the candidate note calls it "implicitly" deleted. For an
    /// explicit specialization of a function template, or of a member of
    /// a class template specialization, that is its latest declaration,
    /// and "implicitly". clang's candidate is the
    /// specialization's most recent declaration. Its
    /// `isDeletedAsWritten` is false: the deletion is recorded on the
    /// first declaration, which deduction formed. Otherwise `f` itself.
    pub(crate) fn deleted_note_decl(&self, f: DeclId) -> (DeclId, bool) {
        use kiln_ast::templates::SpecKind;
        let spec = self.ast.decls.function(f).is_some()
            && (self
                .ast
                .spec_info(f)
                .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization)
                || self
                    .ast
                    .member_spec_info(f)
                    .is_some_and(|(_, m)| m.kind == SpecKind::ExplicitSpecialization));
        if spec {
            (self.latest_non_directive(f), true)
        } else {
            (f, self.is_recovered_deleted_redeclaration(f))
        }
    }
}

/// The identity binding of a static member's object slot
/// ([over.match.funcs]/4): never compared.
pub(crate) fn ignored_object(ty: QualType) -> Ics {
    Ics::Standard(StandardConversion::identity(ty, ty, RefBinding::IGNORED))
}

/// `#[snap(with)]` for a `Range<u32>` field: its two ends.
mod range_u32 {
    use std::ops::Range;

    use kiln_snap::{Reader, Snap, SnapError, Writer};

    pub(super) fn put(v: &Range<u32>, w: &mut Writer) {
        v.start.put(w);
        v.end.put(w);
    }

    pub(super) fn get(r: &mut Reader<'_>) -> Result<Range<u32>, SnapError> {
        let start = u32::get(r)?;
        let end = u32::get(r)?;
        Ok(start..end)
    }
}
