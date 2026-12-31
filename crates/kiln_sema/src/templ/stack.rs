//! The instantiation stack (spec/sema-templates.md §10): frames with
//! their points of instantiation, the depth limit, the clang-worded
//! context notes with backtrace elision, and the SFINAE context flag.

use std::cell::Cell;
use std::hash::{Hash, Hasher};
use std::time::Instant;

use kiln_ast::DeclId;
use kiln_ast::decl::DeclKind;
use kiln_ast::ids::ArgListId;
use kiln_diag::{Diag, DiagId};
use kiln_source::Loc;
use kiln_source::fx::FxHasher;

use crate::Sema;

/// What a frame instantiates (§10.1). The "while …" kinds are not
/// instantiations: they print a note but do not count toward the depth
/// limit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, kiln_snap::Snap)]
pub enum FrameKind {
    /// The definition of a class template specialization.
    ClassInstantiation,
    /// The definition of a member class of a specialization.
    MemberClass,
    /// The definition of a member function of a specialization.
    MemberFunction,
    /// The *noexcept-specifier* of a member of a specialization,
    /// instantiated when needed ([temp.inst]/14, WP-112).
    ExceptionSpec,
    /// The annotations of a function of a specialization, substituted
    /// when needed ([dcl.attr.annotation]/4; spec/annotations.md).
    Annotation,
    /// The definition of a function template specialization (WP-071).
    FunctionSpec,
    /// The initializer of a static data member of a specialization.
    StaticDataMember,
    /// An alias template specialization's type.
    AliasTemplate,
    /// The definition of a member enumeration.
    Enum,
    /// A default member initializer.
    Nsdmi,
    /// A default template argument.
    DefaultTemplateArg,
    /// A default function argument.
    DefaultFunctionArg,
    /// Checking a default template argument (not an instantiation).
    DefaultArgChecking,
    /// Deducing the arguments of a class template partial
    /// specialization while matching it ([temp.spec.partial.match]; not
    /// an instantiation). The frame's `args` are the deduced arguments.
    PartialSpecDeduction,
    /// The declaration of a variable template specialization
    /// ([temp.inst]/7).
    VarTemplateInstantiation,
    /// The initializer of a variable template specialization (charged
    /// to the specialization's report row without counting it again).
    VarTemplateInit,
    /// Substituting deduced arguments into a function template's
    /// signature ([temp.deduct.general]/5; a SFINAE context). The frame's
    /// `args` are the deduced arguments.
    DeducedArgSubstitution,
    /// Substituting explicitly-specified arguments into a function
    /// template's signature ([temp.arg.explicit]; a SFINAE context).
    ExplicitArgSubstitution,
    /// Checking the satisfaction of a template's associated constraints
    /// or a concept-id ([temp.constr.sat]; WP-073). Not an instantiation.
    ConstraintsCheck,
    /// Checking the satisfaction of a concept-id ([temp.names]/9).
    ConceptCheck,
    /// Substituting into an atomic constraint or a requirement
    /// ([temp.constr.atomic]/3, [expr.prim.req]; a SFINAE context).
    ConstraintSubstitution,
    /// Substituting into a simple, compound or type requirement of a
    /// requires-expression ([expr.prim.req]; a SFINAE context; clang
    /// `RequirementInstantiation`, "in instantiation of requirement
    /// here" at the requirement). Otherwise as `ConstraintSubstitution`.
    RequirementInstantiation,
    /// Building a tuple-like structured binding's initializer
    /// ([dcl.struct.bind]/4; clang `InitializingStructuredBinding`). Not
    /// an instantiation; the entity is the binding.
    BindingInit,
    /// Substituting the prior arguments into a non-type parameter's type
    /// while checking its argument ([temp.arg.general]; clang
    /// `PriorTemplateArgumentSubstitution`). The entity is the
    /// parameter; the frame's `args` are the prior arguments.
    PriorArgSubstitution,
    /// Building a class template's implicit deduction guides
    /// ([over.match.class.deduct]/1; clang `BuildingDeductionGuides`).
    /// Not an instantiation; the point is the template name of the
    /// placeholder that first needed them.
    BuildingDeductionGuides,
    /// Matching a template template argument against its parameter
    /// under clang 22's rules ([temp.arg.template]/3-4; clang
    /// `PartialOrderingTTP`). Not an instantiation; the entity is the
    /// template template parameter, the point the argument. Prints two
    /// notes: the mismatch at the argument and the parameter.
    PartialOrderingTtp,
    /// Substituting into a lambda-expression's body while instantiating
    /// its enclosing template (clang `LambdaExpressionSubstitution`). Not
    /// an instantiation; the entity is the new call operator, the point
    /// the body's `{`. Ends a SFINAE context: the body is never in the
    /// immediate context (CWG2672, [temp.deduct.general]/9).
    LambdaSubstitution,
    /// Forming a template-id for `std::meta::substitute` or
    /// `std::meta::can_substitute` ([meta.reflection.substitute]; a
    /// SFINAE context). Not an instantiation; the entity and template are
    /// the substituted template.
    MetaSubstitution,
}

impl FrameKind {
    /// Whether the frame counts toward the depth limit.
    pub const fn is_instantiation(self) -> bool {
        !matches!(
            self,
            FrameKind::DefaultArgChecking
                | FrameKind::PartialSpecDeduction
                | FrameKind::ConstraintsCheck
                | FrameKind::ConceptCheck
                | FrameKind::ConstraintSubstitution
                | FrameKind::RequirementInstantiation
                | FrameKind::BindingInit
                | FrameKind::PriorArgSubstitution
                | FrameKind::BuildingDeductionGuides
                | FrameKind::PartialOrderingTtp
                | FrameKind::LambdaSubstitution
                | FrameKind::MetaSubstitution
        )
    }

    /// An instantiation whose result outlives it: it defines a
    /// specialization or a member of one, or forms part of its signature
    /// or definition. Begun inside a quiet window of a recording table it
    /// is counted (spec/ast.md §18.19). Argument substitution and deduction
    /// frames compute inputs. The resulting specialization, if formed,
    /// has its own frame.
    pub const fn keeps_a_specialization(self) -> bool {
        matches!(
            self,
            FrameKind::ClassInstantiation
                | FrameKind::MemberClass
                | FrameKind::MemberFunction
                | FrameKind::ExceptionSpec
                | FrameKind::Annotation
                | FrameKind::FunctionSpec
                | FrameKind::StaticDataMember
                | FrameKind::Enum
                | FrameKind::Nsdmi
                | FrameKind::DefaultFunctionArg
                | FrameKind::VarTemplateInstantiation
                | FrameKind::VarTemplateInit
        )
    }

    /// Substitution into a constraint or a requirement, inside a
    /// satisfaction check.
    pub const fn is_constraint_substitution(self) -> bool {
        matches!(self, FrameKind::ConstraintSubstitution | FrameKind::RequirementInstantiation)
    }

    /// A constraint-satisfaction check of a template or concept-id
    /// (clang `ConstraintsCheck`, an instantiation record).
    pub const fn is_satisfaction_check(self) -> bool {
        matches!(self, FrameKind::ConstraintsCheck | FrameKind::ConceptCheck)
    }

    /// The context note clang prints for the frame.
    pub const fn note(self) -> DiagId {
        match self {
            FrameKind::ClassInstantiation => DiagId::note_template_class_instantiation_here,
            FrameKind::MemberClass => DiagId::note_template_member_class_here,
            FrameKind::MemberFunction => DiagId::note_template_member_function_here,
            FrameKind::ExceptionSpec => DiagId::note_template_exception_spec_here,
            FrameKind::Annotation => DiagId::note_template_annotation_here,
            FrameKind::FunctionSpec => DiagId::note_function_template_spec_here,
            FrameKind::StaticDataMember => DiagId::note_template_static_data_member_def_here,
            FrameKind::AliasTemplate => DiagId::note_template_type_alias_instantiation_here,
            FrameKind::Enum => DiagId::note_template_enum_def_here,
            FrameKind::Nsdmi => DiagId::note_template_nsdmi_here,
            FrameKind::DefaultTemplateArg => DiagId::note_default_arg_instantiation_here,
            FrameKind::DefaultFunctionArg => DiagId::note_default_function_arg_instantiation_here,
            FrameKind::DefaultArgChecking => DiagId::note_template_default_arg_checking,
            FrameKind::PriorArgSubstitution => DiagId::note_prior_template_arg_substitution,
            FrameKind::PartialSpecDeduction => DiagId::note_partial_spec_deduct_here,
            FrameKind::VarTemplateInstantiation | FrameKind::VarTemplateInit => {
                DiagId::note_var_template_spec_here
            }
            FrameKind::DeducedArgSubstitution => {
                DiagId::note_function_template_deduction_instantiation_here
            }
            FrameKind::ExplicitArgSubstitution => {
                DiagId::note_explicit_template_arg_substitution_here
            }
            FrameKind::ConstraintsCheck => DiagId::note_checking_constraints_here,
            FrameKind::ConceptCheck => DiagId::note_checking_concept_here,
            FrameKind::ConstraintSubstitution => DiagId::note_constraint_substitution_here,
            FrameKind::RequirementInstantiation => {
                DiagId::note_template_requirement_instantiation_here
            }
            FrameKind::BindingInit => DiagId::note_in_binding_decl_init,
            FrameKind::BuildingDeductionGuides => DiagId::note_building_deduction_guide_here,
            FrameKind::PartialOrderingTtp => DiagId::note_template_arg_template_params_mismatch,
            FrameKind::LambdaSubstitution => DiagId::note_lambda_substitution_here,
            FrameKind::MetaSubstitution => DiagId::note_meta_substitution_here,
        }
    }

    /// The kind's name in the instantiation report (§11.3).
    pub const fn report_name(self) -> &'static str {
        match self {
            FrameKind::ClassInstantiation => "class",
            FrameKind::MemberClass => "member-class",
            FrameKind::MemberFunction => "member-function",
            FrameKind::ExceptionSpec => "exception-spec",
            FrameKind::Annotation => "annotation",
            FrameKind::FunctionSpec => "function",
            FrameKind::StaticDataMember => "static-data-member",
            FrameKind::AliasTemplate => "alias",
            FrameKind::Enum => "enum",
            FrameKind::Nsdmi => "nsdmi",
            FrameKind::DefaultTemplateArg => "default-template-arg",
            FrameKind::DefaultFunctionArg => "default-arg",
            FrameKind::DefaultArgChecking => "checking",
            FrameKind::PriorArgSubstitution => "prior-arg-substitution",
            FrameKind::PartialSpecDeduction => "partial-deduction",
            FrameKind::VarTemplateInstantiation => "var",
            FrameKind::VarTemplateInit => "var-init",
            FrameKind::DeducedArgSubstitution => "deduction",
            FrameKind::ExplicitArgSubstitution => "explicit-args",
            FrameKind::ConstraintsCheck => "constraints",
            FrameKind::ConceptCheck => "concept",
            FrameKind::ConstraintSubstitution => "constraint-subst",
            FrameKind::RequirementInstantiation => "requirement",
            FrameKind::BindingInit => "binding-init",
            FrameKind::BuildingDeductionGuides => "deduction-guides",
            FrameKind::PartialOrderingTtp => "ttp-matching",
            FrameKind::LambdaSubstitution => "lambda",
            FrameKind::MetaSubstitution => "meta-substitute",
        }
    }
}

/// One frame (§10.1) with its report meter (§11.3).
#[derive(Clone, Debug)]
pub struct InstFrame {
    /// What is instantiated.
    pub kind: FrameKind,
    /// The entity (specialization, member, alias template).
    pub entity: DeclId,
    /// The template whose report row the frame charges.
    pub template: DeclId,
    /// Where the instantiation was required.
    pub poi: Loc,
    /// The place the frame's note shows when `poi` is unknown
    /// (`CandScratch::completing`).
    pub(crate) operand: Loc,
    /// `Some(true)` for a SFINAE context, `Some(false)` for a frame that
    /// ends one (a definition instantiated from inside SFINAE), `None`
    /// to inherit.
    pub sfinae: Option<bool>,
    /// The arguments converted so far, for a default-argument frame
    /// (its note names `D<void>`).
    pub args: Option<ArgListId>,
    /// Set only when the report is on (timing is opt-in, §11.3).
    pub(crate) start: Option<Instant>,
    pub(crate) start_bytes: u64,
    pub(crate) start_nodes: u64,
    pub(crate) child_ns: u64,
    /// The frame's `-ftime-trace` span (`InstantiateClass` /
    /// `InstantiateFunction`; spec/driver.md "Time trace").
    pub(crate) trace: Option<kiln_source::trace::Span>,
    /// The key scope the frame owns or borrows, as its index + 1
    /// (0: none; spec/ast.md §18.14.3).
    pub(crate) key_scope: u32,
    /// Local declarations instantiated so far while this frame's function
    /// body is being substituted (read by `Substituter::map_enclosing_locals`
    /// before the body is attached to the declaration; WP-3953).
    pub(crate) subst_locals: Vec<DeclId>,
    /// A nested availability check made the alias result context-dependent.
    pub(crate) availability_checked: bool,
    /// Active instantiation-dependent, non-dependent CWG 1558 constructs
    /// (`alignas`, `base-specifier`) whose substitution is rejected per
    /// CWG 1558 while clang prematurely folds and accepts them (WP-4191).
    pub(crate) cwg1558_clang_notes: Vec<(&'static str, Loc)>,
    /// What a diagnostic's record says about the frame (WP-5447).
    pub(crate) attr: FrameAttr,
    /// True for a local SFINAE probe (`push_constraint_trial`, analogous to
    /// clang's `SFINAETrap`): suppresses diagnostics in immediate context
    /// without printing a constraint-substitution context note when an
    /// enclosed hard error escapes.
    pub(crate) local_trial: bool,
}

/// The value of an origin link ([`InstantiationStack::origins`]): no
/// requesting chain is known (a queue entry restored from a snapshot, or
/// one queued without [`InstantiationStack::chains`]).
pub(crate) const ORIGIN_UNKNOWN: u32 = 0;
/// The value of an origin link: nothing lies beyond (the outermost use is
/// in the parse, outside every instantiation).
pub(crate) const ORIGIN_NONE: u32 = u32::MAX;

/// A frame's attribution data (spec/diag.md §10.6, WP-5447): the origin
/// node made for it, and what it computed. Whether it was entered in the
/// end-of-unit drain and what lies below it are not stored per frame: they
/// follow from its position ([`InstantiationStack::drain_phase`],
/// [`InstantiationStack::drain_origin`]), so entering a frame costs
/// nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct FrameAttr {
    /// The origin node made for this frame (index + 1; 0: none yet).
    node: Cell<u32>,
    /// What it computed, for the mark of the static-initialization facts
    /// (`Needs::made`, index + 1; 0: nothing yet).
    pub(crate) made: Cell<u32>,
}

/// A frame that was live when a pending instantiation was queued: the
/// chain that requested it (spec/diag.md §10.6, WP-5447).
#[derive(Clone, Copy, Debug)]
pub(crate) struct OriginNode {
    note: DiagId,
    poi: Loc,
    entity: DeclId,
    drain: bool,
    /// The origin link below it.
    parent: u32,
}

impl InstFrame {
    /// Where the frame's note points: the point of instantiation, or the
    /// operand whose conversion completed the class.
    fn noted_at(&self) -> Loc {
        if self.poi.is_valid() { self.poi } else { self.operand }
    }

    /// A frame that is pushed only to be shown in a diagnostic's
    /// backtrace: no arguments, meter, trace or key scope.
    fn shown(
        kind: FrameKind,
        entity: DeclId,
        template: DeclId,
        poi: Loc,
        sfinae: Option<bool>,
    ) -> Self {
        InstFrame {
            kind,
            entity,
            template,
            poi,
            operand: Loc::INVALID,
            sfinae,
            args: None,
            start: None,
            start_bytes: 0,
            start_nodes: 0,
            child_ns: 0,
            trace: None,
            key_scope: 0,
            subst_locals: Vec::new(),
            availability_checked: false,
            cwg1558_clang_notes: Vec::new(),
            attr: FrameAttr::default(),
            local_trial: false,
        }
    }
}

/// The depth and backtrace limits (`-ftemplate-depth=`,
/// `-ftemplate-backtrace-limit=`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub struct InstLimits {
    /// Maximum instantiation depth (clang's default 1024).
    pub depth: u32,
    /// Frames printed before eliding (default 10; 0 = unlimited).
    pub backtrace: u32,
}

impl Default for InstLimits {
    fn default() -> Self {
        InstLimits { depth: 1024, backtrace: 10 }
    }
}

/// What a diagnostic needs from a caller, without active substitution,
/// SFINAE state or a running meter. Survives a preamble snapshot.
#[derive(Debug, kiln_snap::Snap)]
struct RequestFrame {
    kind: FrameKind,
    entity: DeclId,
    template: DeclId,
    at: Loc,
    args: Option<ArgListId>,
}

impl RequestFrame {
    fn shown(&self) -> InstFrame {
        let mut frame = InstFrame::shown(self.kind, self.entity, self.template, self.at, None);
        frame.args = self.args;
        frame
    }
}

/// A held completeness assertion and the definitions referring to it.
/// A request outside a definition, or one too many distinct referrers,
/// requires the ordinary end-of-unit instantiation.
#[derive(Debug, kiln_snap::Snap)]
pub(super) struct Held {
    pub(super) at: Loc,
    callers: Vec<RequestFrame>,
    pub(super) referrers: Vec<DeclId>,
    pub(super) unconditional: bool,
}

/// The frames, innermost last (§10.1).
#[derive(Debug, Default, kiln_snap::Snap)]
pub struct InstantiationStack {
    /// First reference and its callers for each deferred completeness check.
    held_constexpr: kiln_source::fx::FxHashMap<DeclId, Held>,
    /// Not in a snapshot: transient, empty at a snapshot point (`Sema::snapshot_ready`).
    #[snap(skip)]
    pub(crate) frames: Vec<InstFrame>,
    /// Frames that are not instantiations.
    pub(crate) non_inst: u32,
    /// The `ConstraintsCheck` / `ConceptCheck` frames: clang counts them
    /// toward the depth limit (`isInstantiationRecord`), [`Self::depth`]
    /// does not ([`Self::record_depth`]). Transient, as `frames`.
    #[snap(skip)]
    pub(crate) checks: u32,
    /// The stack depth at which the context was last printed; 0 = never
    /// (clang's `LastEmittedCodeSynthesisContextDepth`).
    pub(crate) last_emitted: Cell<u32>,
    /// The pattern member a class instantiation is substituting now
    /// (`DeclId::index`, 0 = none), mixed into [`Self::context_key`]: clang
    /// substitutes each declarator of `typedef typename T::type g, (*h)(...)`
    /// on its own and reports a shared decl-specifier error once per
    /// declarator ([temp.inst]/3; spec/sema-templates.md §10.2).
    pub(crate) member_salt: u32,
    /// The position of the braced-init-list element being initialized,
    /// hashed with the enclosing lists' (0 = none), mixed into
    /// [`Self::context_key`]: the elements of an expanded pack
    /// `{a[I]...}` share one location, and clang reports each one
    /// ([temp.variadic]/8; spec/sema.md §9).
    pub(crate) element_salt: u64,
    /// The end-of-unit drain is running (WP-5447): every frame on the
    /// stack was entered in it (the stack is empty when it starts).
    #[snap(skip)]
    pub(crate) drain_phase: bool,
    /// In the drain, the origin link below the bottom frame, and of an
    /// instantiation queued on an empty stack: the requesting chain of
    /// the pending instantiation being drained on an empty stack (until
    /// the drain leaves its scope), or of the vtable use being marked on
    /// one ([`Self::enter_drained`]).
    #[snap(skip)]
    pub(crate) drain_origin: u32,
    /// In the drain, the height of the frames kept below the item being
    /// drained (the definitions whose scopes enclose it): the item's own
    /// frames are the ones above it, and what lies below them is
    /// [`Self::drain_origin`], the chain recorded for the item, which
    /// holds the kept frames when it is known ([`Self::enter_drained`]).
    #[snap(skip)]
    pub(crate) drain_base: u32,
    /// Record the chain that requests each pending instantiation
    /// (`ParseOptions::drain_inst_chains`, WP-5447).
    #[snap(skip)]
    pub(crate) chains: bool,
    /// The origin nodes of queued instantiations.
    #[snap(skip)]
    pub(crate) origins: Vec<OriginNode>,
}

impl InstantiationStack {
    pub(super) fn hold_constexpr(&mut self, f: DeclId, loc: Loc, referrer: Option<DeclId>) {
        let callers = self
            .frames
            .iter()
            .filter(|fr| !fr.local_trial)
            .map(|fr| RequestFrame {
                kind: fr.kind,
                entity: fr.entity,
                template: fr.template,
                at: fr.noted_at(),
                args: fr.args,
            })
            .collect();
        self.held_constexpr
            .insert(f, Held { at: loc, callers, referrers: Vec::new(), unconditional: false });
        self.note_held_reference(f, referrer);
    }

    pub(super) fn note_held_reference(&mut self, f: DeclId, referrer: Option<DeclId>) {
        let Some(h) = self.held_constexpr.get_mut(&f) else { return };
        match referrer {
            Some(r) if h.referrers.contains(&r) => {}
            Some(r) if h.referrers.len() < 8 => h.referrers.push(r),
            _ => h.unconditional = true,
        }
    }

    pub(super) fn held(&self, f: DeclId) -> Option<&Held> {
        self.held_constexpr.get(&f)
    }

    pub(super) fn held_request(&self, f: DeclId) -> Option<Loc> {
        self.held(f).map(|r| r.at)
    }

    /// A pending instantiation or a vtable use requested by the chain
    /// `origin` is processed now in the drain: on an empty stack its
    /// frames start a new chain, which continues through `origin`
    /// (spec/diag.md §10.6). Once per drained item, never per frame.
    ///
    /// Under the frames kept for the definitions that required it (a
    /// nested scope of the drain), its frames continue through `origin`
    /// too, not through the kept frames: the chain recorded for it holds
    /// what was live between them and it (an `auto` function instantiated
    /// in the kept definition's body, which queued it), and an unknown
    /// one reads [`FrameChain::Partial`](kiln_diag::FrameChain). Returns
    /// the state to restore once the item is done.
    pub(crate) fn enter_drained(&mut self, origin: u32) -> (u32, u32) {
        let prev = (self.drain_origin, self.drain_base);
        if self.drain_phase {
            self.drain_origin = origin;
            self.drain_base = u32::try_from(self.frames.len()).unwrap_or(u32::MAX);
        }
        prev
    }

    /// Restores the drain state [`Self::enter_drained`] returned.
    pub(crate) fn leave_drained(&mut self, (origin, base): (u32, u32)) {
        self.drain_origin = origin;
        self.drain_base = base;
    }

    /// The origin link below the frames of the item being processed: in
    /// the drain, the chain that requested it; in the main parse, nothing.
    fn beyond_bottom(&self) -> u32 {
        if self.drain_phase { self.drain_origin } else { ORIGIN_NONE }
    }

    /// The frames of the item being processed, outermost first: in the
    /// drain, the ones above the kept frames ([`Self::drain_base`]).
    pub(crate) fn own_frames(&self) -> &[InstFrame] {
        let base = if self.drain_phase { self.drain_base as usize } else { 0 };
        self.frames.get(base..).unwrap_or(&[])
    }

    /// The origin link of an instantiation queued now: the live frames,
    /// as origin nodes, over what lies below them ([`ORIGIN_UNKNOWN`]
    /// under a frame unless [`Self::chains`]).
    /// One queued from the parse outside every instantiation needs no
    /// node, so it is known whatever [`Self::chains`] says.
    ///
    /// Without [`Self::chains`], one queued in the drain directly by the
    /// definition or vtable member being drained (its only frame) still
    /// gets that frame's node: once per such frame, never per frame
    /// entered, and the chain below it is the item's own.
    pub(crate) fn origin_here(&mut self) -> u32 {
        let own = self.own_frames().len();
        if own == 0 {
            return self.beyond_bottom();
        }
        // The drained item's one own frame is known without the switch.
        let known = self.chains || (self.drain_phase && own == 1);
        if !known {
            return ORIGIN_UNKNOWN;
        }
        self.origin_nodes(self.beyond_bottom())
    }

    /// The live frames as origin nodes over `beyond`, made once per frame
    /// ([`Self::origin_here`] under [`Self::chains`]).
    #[cold]
    #[inline(never)]
    fn origin_nodes(&mut self, beyond: u32) -> u32 {
        let mut link = beyond;
        let base = if self.drain_phase { self.drain_base as usize } else { 0 };
        for f in self.frames.get(base..).unwrap_or(&[]) {
            if f.local_trial {
                continue;
            }
            let n = f.attr.node.get();
            if n != 0 {
                link = n;
                continue;
            }
            self.origins.push(OriginNode {
                note: f.kind.note(),
                poi: f.noted_at(),
                entity: f.entity,
                drain: self.drain_phase,
                parent: link,
            });
            link = u32::try_from(self.origins.len()).unwrap_or(ORIGIN_UNKNOWN);
            f.attr.node.set(link);
        }
        link
    }

    /// The frames a diagnostic emitted now is under, innermost first,
    /// every one, then the requesting chain of a drained instantiation;
    /// and whether they reach the outermost use (spec/diag.md §10.6).
    pub(crate) fn frame_specs(&self) -> (Vec<kiln_diag::FrameSpec>, kiln_diag::FrameChain) {
        use kiln_diag::{FrameChain, FrameSpec, InstPhase};
        let phase =
            |drain: bool| if drain { InstPhase::EndOfUnitDrain } else { InstPhase::MainParse };
        let entity = |d: DeclId| std::num::NonZeroU32::new(d.index());
        let mut out: Vec<FrameSpec> = self
            .own_frames()
            .iter()
            .rev()
            .filter(|f| !f.local_trial)
            .map(|f| FrameSpec {
                note: f.kind.note(),
                poi: f.noted_at(),
                entity: entity(f.entity),
                phase: phase(self.drain_phase),
            })
            .collect();
        let mut link = self.beyond_bottom();
        // A bound on the walk: links only point to earlier nodes.
        for _ in 0..=self.origins.len() {
            match link {
                ORIGIN_NONE => return (out, FrameChain::Complete),
                ORIGIN_UNKNOWN => return (out, FrameChain::Partial),
                n => {
                    let Some(o) = self.origins.get(n as usize - 1) else { break };
                    out.push(FrameSpec {
                        note: o.note,
                        poi: o.poi,
                        entity: entity(o.entity),
                        phase: phase(o.drain),
                    });
                    link = o.parent;
                }
            }
        }
        (out, FrameChain::Partial)
    }

    /// Where the outermost instantiation being done was required from.
    pub(crate) fn outermost_poi(&self) -> Option<Loc> {
        self.frames.first().map(|f| f.poi).filter(|l| l.is_valid())
    }

    /// Number of frames.
    pub fn len(&self) -> usize {
        self.frames.len()
    }

    /// Whether the stack is empty.
    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// The instantiation depth (frames that count toward the limit).
    pub fn depth(&self) -> u32 {
        self.frames.len() as u32 - self.non_inst
    }

    /// clang's instantiation depth (`CodeSynthesisContexts` less its
    /// `NonInstantiationEntries`): [`Self::depth`] plus the
    /// constraint-satisfaction checks, so a satisfaction that recurses
    /// through ever new specializations stops at the limit
    /// ([temp.inst]/16; WP-1456).
    pub fn record_depth(&self) -> u32 {
        self.depth() + self.checks
    }

    /// clang's `inTemplateInstantiation`: a frame that is an
    /// instantiation, or a constraint-satisfaction check of a template or
    /// concept-id (clang's `ConstraintsCheck` is an instantiation record
    /// although kiln's [`Self::depth`] does not count it).
    pub fn in_instantiation_record(&self) -> bool {
        self.depth() > 0
            || self
                .frames
                .iter()
                .any(|f| matches!(f.kind, FrameKind::ConstraintsCheck | FrameKind::ConceptCheck))
    }

    /// Whether an active template instantiation frame other than
    /// [`FrameKind::AliasTemplate`] is on the stack (clang's
    /// `inTemplateInstantiation()` for lambda mangling: clang's
    /// `CheckTemplateIdType` pushes a `Memoization` record for an alias
    /// template rather than an instantiation record, so an alias template
    /// used directly in a non-inline function or non-templated scope is not
    /// numbered unless an enclosing instantiation is active).
    pub fn in_non_alias_instantiation(&self) -> bool {
        self.frames.iter().any(|f| f.kind.is_instantiation() && f.kind != FrameKind::AliasTemplate)
    }

    /// Whether every frame above the first `depth` is a checking frame
    /// that neither instantiates (its result is not cached) nor sets the
    /// SFINAE context: a diagnostic emitted there belongs to the step
    /// that began at `depth` (the empty-pack length sweep's capture).
    pub(crate) fn only_checks_above(&self, depth: usize) -> bool {
        self.frames
            .get(depth..)
            .is_some_and(|fs| fs.iter().all(|f| !f.kind.is_instantiation() && f.sfinae.is_none()))
    }

    /// The index of the innermost frame that says diagnostics are in a
    /// SFINAE context, when it says they are.
    pub(crate) fn innermost_sfinae_frame(&self) -> Option<usize> {
        let i = self.frames.iter().rposition(|f| f.sfinae.is_some())?;
        (self.frames[i].sfinae == Some(true)).then_some(i)
    }

    /// Whether diagnostics are currently in a SFINAE context (the
    /// innermost frame that says).
    pub fn is_sfinae(&self) -> bool {
        self.frames.iter().rev().find_map(|f| f.sfinae).unwrap_or(false)
    }

    /// Whether `entity` is being instantiated as `kind` (a cycle).
    pub fn contains(&self, kind: FrameKind, entity: DeclId) -> bool {
        self.frames.iter().any(|f| f.kind == kind && f.entity == entity)
    }

    /// The diagnostic deduplication context for the current stack
    /// (spec/diag.md §7.4): a hash of every frame's kind, entity,
    /// arguments and point of instantiation; 0 when the stack is empty.
    /// Two instantiations of one pattern hash differently, so an error in
    /// the pattern prints once per instantiation.
    pub(crate) fn context_key(&self) -> u64 {
        if self.frames.is_empty() {
            return 0;
        }
        let mut h = FxHasher::default();
        for f in &self.frames {
            (f.kind, f.entity, f.args, f.poi).hash(&mut h);
        }
        if self.member_salt != 0 {
            self.member_salt.hash(&mut h);
        }
        if self.element_salt != 0 {
            self.element_salt.hash(&mut h);
        }
        // 0 means "no context"; keep it reserved.
        h.finish().max(1)
    }

    pub(crate) fn push(&mut self, f: InstFrame) {
        if !f.kind.is_instantiation() {
            self.non_inst += 1;
        }
        if f.kind.is_satisfaction_check() {
            self.checks += 1;
        }
        self.frames.push(f);
    }

    pub(crate) fn pop(&mut self) -> Option<InstFrame> {
        let f = self.frames.pop()?;
        if !f.kind.is_instantiation() {
            self.non_inst -= 1;
        }
        if f.kind.is_satisfaction_check() {
            self.checks -= 1;
        }
        // Popping the frame where the context was printed: the next
        // diagnostic prints it again (clang's `popCodeSynthesisContext`).
        if self.last_emitted.get() as usize > self.frames.len() {
            self.last_emitted.set(0);
        }
        Some(f)
    }

    /// The context notes for a diagnostic emitted now, or none when this
    /// depth was already printed (§10.2). `name` renders an entity;
    /// `note` picks the frame's note; `extra` gives the notes that follow
    /// it and go with it when `limit` elides it; `keep` gives the notes
    /// that follow it and stay when it is elided, after the "(skipping N
    /// contexts in backtrace)" note (the call frames of an evaluation the
    /// frame was required from, WP-1258).
    pub(crate) fn context_notes(
        &self,
        limit: u32,
        name: &dyn Fn(&InstFrame) -> Option<String>,
        note: &dyn Fn(&InstFrame) -> DiagId,
        extra: &dyn Fn(&InstFrame) -> Vec<Diag>,
        keep: &dyn Fn(&InstFrame) -> Vec<Diag>,
    ) -> Vec<Diag> {
        let n = self.frames.len() as u32;
        if n == 0 || self.last_emitted.get() == n {
            return Vec::new();
        }
        self.last_emitted.set(n);
        let mut out = Vec::new();
        // Innermost first, as clang prints them; skip local SFINAE probe frames.
        let mut order: Vec<&InstFrame> =
            self.frames.iter().rev().filter(|f| !f.local_trial).collect();
        // A deferred body ran under the drain instead of its original
        // callers. Substitute those callers for display only, before
        // applying the backtrace limit. Never push them on the live stack.
        let saved;
        if self.drain_phase
            && let Some((i, callers)) = order.iter().enumerate().find_map(|(i, f)| {
                if !matches!(f.kind, FrameKind::FunctionSpec | FrameKind::MemberFunction) {
                    return None;
                }
                let held = self.held(f.entity)?;
                (held.at == f.poi).then_some((i, &held.callers))
            })
        {
            order.truncate(i + 1);
            saved = callers.iter().rev().map(RequestFrame::shown).collect::<Vec<_>>();
            order.extend(&saved);
        }
        let shown = order.len() as u32;
        if shown == 0 {
            return Vec::new();
        }
        let (skip_lo, skip_hi) = if limit != 0 && shown > limit {
            let head = limit.div_ceil(2);
            let tail = limit / 2;
            (head, shown - tail)
        } else {
            (shown, shown)
        };
        for (i, f) in order.iter().enumerate() {
            let i = i as u32;
            if i == skip_lo && skip_hi > skip_lo {
                let k = skip_hi - skip_lo;
                out.push(
                    Diag::new(
                        DiagId::note_instantiation_contexts_suppressed,
                        kiln_source::Span::empty(f.noted_at()),
                    )
                    .arg(k)
                    .arg(if k == 1 { "" } else { "s" }),
                );
            }
            if i >= skip_lo && i < skip_hi {
                out.extend(keep(f));
                continue;
            }
            let id = note(f);
            let mut d = Diag::new(id, kiln_source::Span::empty(f.noted_at()));
            if id.arg_count() == 1 {
                d = d.arg(name(f).unwrap_or_default());
            }
            out.push(d);
            out.extend(extra(f));
            out.extend(keep(f));
        }
        out
    }
}

impl Sema<'_, '_> {
    /// Records the requesting chain of each instantiation queued for the
    /// end of the unit (`ParseOptions::drain_inst_chains`, spec/diag.md
    /// §10.6, WP-5447).
    pub fn set_drain_inst_chains(&mut self, on: bool) {
        self.inst.stack.chains = on;
    }

    /// Whether instantiation has stopped for the rest of the translation
    /// unit: a fatal error was emitted, by the depth limit or by anything
    /// else (the error limit's "too many errors emitted", a missing
    /// `#include`, `-Wfatal-errors`). clang's `InstantiatingTemplate`
    /// constructor makes every instantiation invalid once
    /// `Diags.hasFatalErrorOccurred() && hasUncompilableErrorOccurred()`
    /// (a fatal error is uncompilable): every later diagnostic is dropped,
    /// so the work could not be seen (spec/sema.md "Error recovery",
    /// WP-826).
    pub(crate) fn instantiation_stopped(&mut self) -> bool {
        if !self.inst.fatal && self.diags.has_fatal() {
            self.inst.fatal = true;
        }
        self.inst.fatal
    }

    /// Whether instantiation has stopped for the rest of the unit
    /// ([`Sema::instantiation_stopped`]), without marking it.
    pub fn instantiation_has_stopped(&self) -> bool {
        self.inst.fatal || self.diags.has_fatal()
    }

    /// The end of the unit's check (spec/driver.md "Front-end library
    /// entry", WP-5444): instantiation never stops without a fatal error
    /// on the engine. The depth limit and the stack guard emit theirs
    /// past every hold, so this is a bug; in a release build the stop is
    /// reported here, without a location, so that the unit does not read
    /// as complete.
    pub fn report_unreported_instantiation_stop(&self) {
        if !self.inst.fatal || self.diags.has_fatal() {
            return;
        }
        debug_assert!(false, "instantiation stopped with no fatal error on the engine");
        let d = if self.stack_exhausted() {
            Diag::new(DiagId::sema_stack_exhausted, kiln_source::Span::INVALID)
                .arg(crate::stack_guard::StackPhase::Instantiation as u32)
        } else {
            Diag::new(DiagId::sema_template_recursion_depth, kiln_source::Span::INVALID)
                .arg(self.inst.limits.depth)
        };
        d.emit(self.diags);
    }

    /// Pushes an instantiation frame ([temp.inst]/16): false, after the
    /// fatal depth diagnostic (once per translation unit), when the
    /// depth limit is reached or a fatal error already stopped
    /// instantiation.
    pub(crate) fn push_inst_frame(
        &mut self,
        kind: FrameKind,
        entity: DeclId,
        template: DeclId,
        poi: Loc,
    ) -> bool {
        self.push_inst_frame_with_owner(kind, entity, template, poi, false)
    }

    /// A local overload or conversion probe owns no template. Any actual
    /// instantiation started by the probe enters its own frame.
    pub(super) fn push_constraint_trial(&mut self, poi: Loc) -> bool {
        let tu = self.ast.tu;
        self.push_inst_frame_with_owner(FrameKind::ConstraintSubstitution, tu, tu, poi, true)
    }

    /// [`InstFrame::operand`] of a frame without a point of instantiation:
    /// the class being completed, or a match of its partial specializations.
    fn completion_operand(&self, kind: FrameKind, entity: DeclId) -> Loc {
        match self.cand_scratch.completing {
            Some((class, at))
                if class == entity
                    || (kind == FrameKind::PartialSpecDeduction
                        && self.inst.selecting.last() == Some(&class)) =>
            {
                at
            }
            _ => Loc::INVALID,
        }
    }

    fn push_inst_frame_with_owner(
        &mut self,
        kind: FrameKind,
        entity: DeclId,
        template: DeclId,
        poi: Loc,
        local_trial: bool,
    ) -> bool {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("push_inst_frame");
        if self.instantiation_stopped() {
            self.ast.written_refs.note_instantiation_gap();
            return false;
        }
        if self.stack_exhausted() || self.stack_low() {
            // P4 (c): the frame that would not fit is part of the
            // backtrace, as for the depth limit.
            self.inst.stack.push(InstFrame::shown(kind, entity, template, poi, None));
            let _ = self.stack_ok(crate::stack_guard::StackPhase::Instantiation, poi);
            let _ = self.inst.stack.pop();
            self.inst.fatal = true;
            self.ast.written_refs.note_instantiation_gap();
            return false;
        }
        let sfinae = match kind {
            FrameKind::ClassInstantiation
            | FrameKind::MemberClass
            | FrameKind::MemberFunction
            | FrameKind::ExceptionSpec
            | FrameKind::Annotation
            | FrameKind::FunctionSpec
            | FrameKind::StaticDataMember
            | FrameKind::VarTemplateInstantiation
            | FrameKind::VarTemplateInit
            | FrameKind::Enum
            | FrameKind::Nsdmi
            | FrameKind::DefaultFunctionArg
            | FrameKind::LambdaSubstitution => Some(false),
            FrameKind::DeducedArgSubstitution
            | FrameKind::ExplicitArgSubstitution
            | FrameKind::MetaSubstitution => Some(true),
            _ => None,
        };
        let over = if kind.is_satisfaction_check() {
            self.inst.stack.record_depth() >= self.inst.limits.depth
        } else {
            kind.is_instantiation() && self.inst.stack.depth() >= self.inst.limits.depth
        };
        if over {
            // As clang, the frame that exceeds the limit is part of the
            // backtrace (`R<1024>` with the default depth).
            self.inst.stack.push(InstFrame::shown(kind, entity, template, poi, sfinae));
            let note = self.diag(DiagId::note_template_recursion_depth, poi);
            let d = self
                .diag(DiagId::sema_template_recursion_depth, poi)
                .arg(self.inst.limits.depth)
                .with_note(note);
            // Instantiation stops here whatever happens to the error, so
            // nothing may hold it back (WP-5444).
            self.emit_stopping_fatal(d);
            let _ = self.inst.stack.pop();
            self.inst.fatal = true;
            self.ast.written_refs.note_instantiation_gap();
            return false;
        }
        self.bmi.started = self.bmi.started.wrapping_add(1);
        self.record_instantiation_frame(kind, entity, template, local_trial);
        if kind.is_instantiation() {
            self.inst.report.open();
        }
        let start_bytes = self.ast.node_live_bytes();
        let start_nodes = self.ast.node_count();
        self.ast.begin_instantiation();
        crate::designator::note_designator_expansion(kind);
        let operand =
            if poi.is_valid() { Loc::INVALID } else { self.completion_operand(kind, entity) };
        self.inst.stack.push(InstFrame {
            kind,
            entity,
            template,
            poi,
            operand,
            sfinae,
            args: None,
            start: self.inst.report.timed().then(Instant::now),
            start_bytes,
            start_nodes,
            child_ns: 0,
            key_scope: 0,
            subst_locals: Vec::new(),
            availability_checked: false,
            cwg1558_clang_notes: Vec::new(),
            attr: FrameAttr::default(),
            local_trial,
            trace: match kind {
                FrameKind::ClassInstantiation | FrameKind::MemberClass => {
                    kiln_source::trace::begin("InstantiateClass")
                }
                FrameKind::MemberFunction | FrameKind::FunctionSpec => {
                    kiln_source::trace::begin("InstantiateFunction")
                }
                _ => None,
            },
        });
        if is_explicit_read_owner_frame(kind) {
            self.push_explicit_reader(entity);
        }
        self.dm_frame_pushed(kind, entity);
        if kind.keeps_a_specialization() {
            self.note_quiet_specialization(template);
        }
        true
    }

    /// Attributes an admitted frame before it becomes the active frame.
    /// A TU sentinel borrows attribution from the nearest enclosing frame.
    fn record_instantiation_frame(
        &mut self,
        kind: FrameKind,
        entity: DeclId,
        template: DeclId,
        local_trial: bool,
    ) {
        if kind == FrameKind::MetaSubstitution {
            self.ast.written_refs.note_instantiation_gap();
        } else if entity != self.ast.tu && template != self.ast.tu {
            self.ast.written_refs.note_instantiation_touch(entity, template);
        } else if let Some(owner) = [entity, template]
            .into_iter()
            .chain(self.inst.stack.frames.iter().rev().flat_map(|f| [f.entity, f.template]))
            .find(|&d| d != self.ast.tu)
        {
            self.ast.written_refs.note_instantiation_touch(owner, owner);
        } else if !local_trial && !self.ast.written_refs.in_quiet_window() {
            self.ast.written_refs.note_instantiation_gap();
        }
    }

    /// Counts work that could be reused after recording resumes (§18.19).
    /// A closure allocated by a canonical-root replay is reachable only
    /// through tooling's copy of the root. Its own template and its memo
    /// entries cannot be the ones used by the ordinary substitution.
    pub(crate) fn note_quiet_specialization(&mut self, pattern: DeclId) {
        if let Some(before) = self.key_scopes.replaying_alias_root
            && let Some(closure) = self.ast.decls.get(pattern).ctx()
            && closure.index() > before
            && self.ast.decls.record(closure).is_some_and(|r| r.lambda.is_some())
        {
            return;
        }
        self.ast.written_refs.note_quiet_fill();
    }

    /// Seals evidence only after the end-of-TU instantiation drain completed.
    pub fn finish_instantiation_verdict(&mut self) {
        let complete = self.inst.at_end_of_tu
            && !self.instantiation_stopped()
            && self.inst.pending.is_empty()
            && self.inst.stack.is_empty()
            && self.vtable_uses.is_empty()
            && self.special.pending_tid_uses.is_empty()
            && !self.has_errors();
        self.ast.seal_instantiation_record(complete);
    }

    /// Pops the innermost frame, charging its meter to its template's
    /// report row (§11.3).
    pub(crate) fn pop_inst_frame(&mut self) {
        #[cfg(feature = "op-stats")]
        let _t = crate::templ::deduce_stats::timer("pop_inst_frame");
        let Some(f) = self.inst.stack.pop() else { return };
        self.dm_frame_popped();
        self.written_walk_prov.call_lookups.leave(self.inst.stack.len());
        if let Some(part) = Self::on_demand_part_for_frame(f.kind) {
            // Not a read of the body being parsed: the evaluation that
            // reached the part accounts for it (spec/ast.md §18.14.11).
            self.with_body_extents_hidden(|this| this.reach_part(part, f.entity));
        }
        self.check_dangling_expr_attempts_on_home_exit();
        if crate::templ::anon_window::is_anon_unit_frame(f.kind)
            && !self.inst.anon_window.open_windows.is_empty()
        {
            self.truncate_anon_windows_for(f.entity);
        }
        if is_explicit_read_owner_frame(f.kind) {
            self.pop_explicit_reader();
        }
        if let Some(span) = f.trace {
            self.end_inst_trace(span, &f);
        }
        if let Some((depth, slot)) = &mut self.inst.drain_capture
            && *depth == self.inst.stack.len()
        {
            *slot = Some(f.clone());
        }
        self.ast.end_instantiation();
        let incl = f.start.map_or(0, |t| u64::try_from(t.elapsed().as_nanos()).unwrap_or(u64::MAX));
        let bytes = self.ast.node_live_bytes().saturating_sub(f.start_bytes);
        let nodes = self.ast.node_count().saturating_sub(f.start_nodes);
        if let Some(parent) = self.inst.stack.frames.last_mut() {
            parent.child_ns = parent.child_ns.saturating_add(incl);
        }
        if f.kind.is_instantiation() {
            self.inst.report.charge(f.kind, f.template, nodes, bytes, incl, f.child_ns);
        }
        self.complete_inst_frame(f.entity, f.kind);
    }

    /// The context notes the next diagnostic carries (§10.2).
    pub(crate) fn inst_context_notes(&self) -> Vec<Diag> {
        self.inst.stack.context_notes(
            self.inst.limits.backtrace,
            &|f| Some(self.frame_name(f)),
            &|f| self.frame_note(f),
            &|f| self.frame_extra_note(f).into_iter().collect(),
            &|f| self.meta_call_notes(f),
        )
    }

    /// After the outermost frame a reflection intrinsic call required
    /// (`f`): the call frames of the evaluation paused in that call,
    /// innermost first, in the Oven's "in call to 'f(args)'" wording and
    /// elision, so the context reaches the outermost evaluation (the
    /// `static_assert`) as GCC's "in 'constexpr' expansion of" lines do
    /// (spec/sema-templates.md §10.2, WP-1248). Every paused call whose
    /// frame `f` is counts, innermost first, a nested evaluation's
    /// (one the call's work started) as the outermost one's (WP-1258).
    /// None for a call the Oven held does not hold paused, nor for a
    /// never-constant check's evaluation (its frames are its own).
    fn meta_call_notes(&self, f: &InstFrame) -> Vec<Diag> {
        let Some(oven) = self.oven.as_deref() else { return Vec::new() };
        let mut out = Vec::new();
        for &(depth, mark) in self.inst.meta_calls.iter().rev() {
            if !self.inst.stack.frames.get(depth).is_some_and(|g| std::ptr::eq(g, f)) {
                continue;
            }
            out.extend(
                oven.paused_call_notes(mark, &self.ast, Some(self.diags.sm()))
                    .into_iter()
                    .map(|n| Diag::text_note(n.msg, kiln_source::Span::empty(n.loc))),
            );
        }
        out
    }

    /// The second note of a frame that prints two: a template template
    /// argument's matching names the parameter (clang
    /// `note_template_prev_declaration`).
    fn frame_extra_note(&self, f: &InstFrame) -> Option<Diag> {
        (f.kind == FrameKind::PartialOrderingTtp).then(|| {
            Diag::new(
                DiagId::note_template_prev_declaration,
                kiln_source::Span::empty(self.ast.decls.get(f.entity).loc()),
            )
            .arg(1u8)
        })
    }

    /// The note a frame prints: its kind's, except that a variable
    /// template specialization that is a class member is a static data
    /// member (clang `PrintInstantiationStack`: `VD->isStaticDataMember()`
    /// picks `note_template_static_data_member_def_here`).
    fn frame_note(&self, f: &InstFrame) -> DiagId {
        match f.kind {
            FrameKind::VarTemplateInstantiation | FrameKind::VarTemplateInit
                if self
                    .ast
                    .decls
                    .get(f.entity)
                    .ctx()
                    .is_some_and(|c| self.kind_of(c) == DeclKind::CXXRecord) =>
            {
                DiagId::note_template_static_data_member_def_here
            }
            FrameKind::ConstraintsCheck if self.constrains_plain_function(f) => {
                DiagId::note_checking_constraints_for_function_here
            }
            k => k.note(),
        }
    }

    /// Whether constraints frame `f` checks a function that is not a
    /// template (a member of a class template specialization): clang
    /// `PrintInstantiationStack` names a `FunctionDecl` entity by its
    /// unqualified name in `note_checking_constraints_for_function_here`.
    fn constrains_plain_function(&self, f: &InstFrame) -> bool {
        self.kind_of(f.entity).is_function() && self.ast.template_info(f.entity).is_none()
    }

    /// Whether the note of variable template specialization frame `f`
    /// names the pattern (`'v'`, `'u<T *>'`) rather than the
    /// specialization: clang's `BuildVarTemplateInstantiation` charges
    /// the declaration's instantiation (and the initializer that deduces
    /// an undeduced type there, a deduced class type's too) to the
    /// pattern, except for a member
    /// template of a class template specialization.
    fn var_frame_names_pattern(&self, f: &InstFrame) -> bool {
        if self.inst_template(f.template) != f.template {
            return false;
        }
        f.kind == FrameKind::VarTemplateInstantiation
            || self
                .ast
                .decls
                .get(f.entity)
                .ty()
                .is_some_and(|t| self.contains_undeduced_auto(t) || self.is_ctad_placeholder(t))
    }

    /// Ends a frame's `-ftime-trace` span: the detail is the frame's note
    /// name (`Box<int>`, `Box<int>::get`); `-ftime-trace-verbose` adds
    /// clang's `file` / `line` args, the entity's position.
    #[inline(never)]
    fn end_inst_trace(&self, span: kiln_source::trace::Span, f: &InstFrame) {
        use kiln_source::trace::{self, Arg};
        trace::end_args(
            span,
            || self.frame_name(f),
            || {
                if !trace::verbose() {
                    return Vec::new();
                }
                let loc = self.ast.decls.get(f.entity).loc();
                #[expect(clippy::disallowed_methods, reason = "position: time-trace metadata")]
                let Some(p) = self.diags.sm().presumed_line_col(loc) else { return Vec::new() };
                vec![
                    ("file".into(), Arg::Str(p.file_name.to_owned())),
                    ("line".into(), Arg::Int(i64::from(p.line))),
                ]
            },
        );
    }

    /// How a frame's entity prints in its note: a class by its type
    /// (`A<int>`), anything else by its qualified name.
    fn frame_name(&self, f: &InstFrame) -> String {
        match f.kind {
            FrameKind::ClassInstantiation => {
                // clang: `Context.getTypeDeclType(Record)`, scoped.
                let t = self.ast.decls.get(f.entity).ty().unwrap_or(kiln_ast::QualType::ERROR);
                self.decl_ty_str(t)
            }
            FrameKind::DefaultTemplateArg if f.args.is_some() => {
                let mut s = self.qualified_decl_name(f.template);
                if let Some(l) = f.args {
                    let names = crate::names::sema_names(self);
                    kiln_ast::types::write_arg_list(&self.ast.types, &names, l, &mut s);
                }
                s
            }
            // Clang streams the TypeAliasTemplateDecl's unqualified name.
            FrameKind::AliasTemplate => self.decl_name(f.template),
            FrameKind::PartialSpecDeduction => self.partial_spec_desc(f.entity, f.args),
            FrameKind::PriorArgSubstitution => {
                // clang: `%select{non-type|template}0 template
                // parameter%1 %2`, the name as ` 'V'` when there is one.
                let name = self.decl_name(f.entity);
                let name = if name.is_empty() { String::new() } else { format!(" '{name}'") };
                let with = f.args.map(|l| self.template_args_desc(f.template, l));
                format!("non-type template parameter{name} {}", with.unwrap_or_default())
            }
            FrameKind::ConstraintsCheck if self.constrains_plain_function(f) => {
                self.decl_name(f.entity)
            }
            FrameKind::ConstraintsCheck | FrameKind::ConceptCheck => match f.args {
                Some(l) => self.spec_name(f.template, l),
                None => self.qualified_decl_name(f.template),
            },
            // clang streams the `FunctionTemplateDecl` itself: unqualified.
            // clang shows the explicit substitution's (still empty)
            // deduced-argument list: nothing after the name but a space.
            FrameKind::ExplicitArgSubstitution => format!("'{}' ", self.decl_name(f.template)),
            FrameKind::MetaSubstitution => format!("'{}'", self.qualified_decl_name(f.template)),
            FrameKind::DeducedArgSubstitution => {
                let name = self.decl_name(f.template);
                match f.args {
                    Some(l) => format!("'{name}' {}", self.deduced_frame_args_desc(f.template, l)),
                    None => format!("'{name}'"),
                }
            }
            FrameKind::FunctionSpec => match self.ast.spec_info(f.entity) {
                Some((_, i)) => self.function_spec_name(f.entity, i.template, i.args),
                None => self.qualified_decl_name(f.entity),
            },
            FrameKind::VarTemplateInstantiation | FrameKind::VarTemplateInit => {
                match self.ast.spec_info(f.entity) {
                    Some((_, i)) if self.var_frame_names_pattern(f) => {
                        match self.ast.partial_spec_info(i.from) {
                            Some((_, p)) => self.spec_name(p.template, p.args),
                            None => self.qualified_decl_name(i.from),
                        }
                    }
                    Some((_, i)) => self.spec_decl_name(i.template, i.print_args),
                    None => self.qualified_decl_name(f.entity),
                }
            }
            // clang: the unqualified name, then the innermost template
            // arguments (`f<B>` for a member of `A<B>`; an exception
            // specification's frame has them only for a function template
            // specialization).
            FrameKind::DefaultFunctionArg | FrameKind::ExceptionSpec | FrameKind::Annotation => {
                let mut s = self.decl_name(f.entity);
                if let Some(l) = f.args {
                    let names = crate::names::sema_names(self);
                    kiln_ast::types::write_arg_list(&self.ast.types, &names, l, &mut s);
                }
                s
            }
            // clang names the function unqualified here.
            FrameKind::BindingInit => self.decl_name(f.entity),
            FrameKind::StaticDataMember => match self.ast.spec_info(f.entity) {
                Some((_, i)) => self.spec_decl_name(i.template, i.print_args),
                None => self.qualified_decl_name(f.entity),
            },
            // A local class (or a class nested in one) is named as a
            // declaration, through its function (`f()::L::N`).
            FrameKind::MemberClass => crate::names::sema_names(self)
                .local_class_decl_name(f.entity)
                .unwrap_or_else(|| self.qualified_decl_name(f.entity)),
            _ => self.qualified_decl_name(f.entity),
        }
    }

    /// The number of errors the innermost SFINAE context has captured so
    /// far (0 outside one). A substitution that returns `Ok` while this
    /// count grew failed all the same (a narrowing conversion diagnosed
    /// inside a `decltype`): its result must not be memoized as valid.
    pub(crate) fn sfinae_errors(&self) -> u32 {
        self.inst.sfinae.borrow().last().map_or(0, |s| s.errors)
    }

    /// The number of warnings the innermost SFINAE context holds back.
    pub(crate) fn sfinae_warnings(&self) -> usize {
        self.inst.sfinae.borrow().last().map_or(0, |s| s.warnings.len())
    }

    /// The warnings the innermost SFINAE context held back after the
    /// first `from`, taken out of it.
    pub(crate) fn take_sfinae_warnings(&self, from: usize) -> Vec<Diag> {
        let mut st = self.inst.sfinae.borrow_mut();
        match st.last_mut() {
            Some(s) if s.warnings.len() > from => s.warnings.split_off(from),
            _ => Vec::new(),
        }
    }

    /// Reports the warnings held back while function template
    /// specialization `d`'s signature was substituted, at its first use
    /// (clang `DiagnoseUseOfDecl`; §5.7).
    pub(crate) fn emit_suppressed_diags(&mut self, d: DeclId, loc: Loc) {
        if self.templ.suppressed_diags.is_empty() {
            return;
        }
        let ds = self.take_suppressed_diags(d, loc);
        if !ds.is_empty() {
            let _ = self.templ.deduction_diags.remove(&d);
            self.emit_held_warnings(ds);
        }
    }

    /// The warnings specialization `d` holds back for its first use, at
    /// `loc`, taken. The entry stays, empty: a later deduction forming
    /// the same specialization adds nothing to it (clang keeps it too).
    /// Warnings an earlier use that found no match handed back have their
    /// context notes moved from that use to `loc` from clang 22 on (clang
    /// stores only a successful deduction's, made here; WP-424).
    pub(crate) fn take_suppressed_diags(&mut self, d: DeclId, loc: Loc) -> Vec<Diag> {
        let mut ds =
            self.templ.suppressed_diags.get_mut(&d).map(std::mem::take).unwrap_or_default();
        if let Some(from) = self.special.dropped_tid_warnings.remove(&d)
            && self.clang_compat >= 22
        {
            for x in &mut ds {
                x.relocate_notes(from, loc);
            }
        }
        ds
    }

    /// Reports the held-back substitution warnings `ds`
    /// ([`Sema::emit_suppressed_diags`]).
    pub(crate) fn emit_held_warnings(&mut self, ds: Vec<Diag>) {
        for x in ds {
            // From clang 22 on they carry their own context notes and
            // take none of the use's.
            if self.clang_compat >= 22 && !self.inst.stack.is_sfinae() {
                x.emit(self.diags);
            } else {
                self.emit(x);
            }
        }
    }

    /// Keeps the warnings `held` back by the phases of a deduction that
    /// formed `spec` before its signature was substituted (the explicit
    /// arguments', the defaults'), ahead of the signature's own (clang
    /// `FinishTemplateArgumentDeduction`: the deduction's diagnostics are
    /// stored only when `spec` has no entry yet; `fresh`, this deduction
    /// formed it, and made that entry). How many lead the entry is
    /// recorded: a use that finds no match hands back only the rest
    /// ([`Sema::drop_template_id_warnings`]).
    pub(crate) fn keep_deduction_warnings(&mut self, spec: DeclId, fresh: bool, held: Vec<Diag>) {
        if held.is_empty() {
            return;
        }
        // An entry a use that found no match handed back holds only the
        // signature's, waiting, like clang's empty slot, for a deduction
        // that succeeds: this one's go ahead of them.
        let fresh = fresh || self.special.dropped_tid_warnings.contains_key(&spec);
        let n = held.len();
        match self.templ.suppressed_diags.entry(spec) {
            std::collections::hash_map::Entry::Vacant(v) => {
                let _ = v.insert(held);
            }
            std::collections::hash_map::Entry::Occupied(mut o) if fresh => {
                let own = std::mem::replace(o.get_mut(), held);
                o.get_mut().extend(own);
            }
            std::collections::hash_map::Entry::Occupied(_) => return,
        }
        let _ = self.templ.deduction_diags.insert(spec, n);
    }

    /// Records the arguments converted so far on the innermost frame.
    pub(crate) fn set_frame_args(&mut self, args: ArgListId) {
        if let Some(f) = self.inst.stack.frames.last_mut() {
            f.args = Some(args);
        }
    }
}

/// How errors are handled (§5.7): reported, or captured by an enclosing
/// SFINAE context.
#[derive(Debug, Default)]
pub struct SfinaeState {
    /// The first error captured (the deduction-failure note's text).
    pub first: Option<Diag>,
    /// Number of errors captured.
    pub errors: u32,
    /// The warnings held back, each with its context notes from clang 22
    /// on (§5.7): a specialization that is formed keeps them for its
    /// first use ([`Sema::emit_suppressed_diags`]).
    pub warnings: Vec<Diag>,
    /// A constant evaluation in this context failed at a host call the
    /// handler failed or that was refused (spec/host-calls.md §4,
    /// WP-2501): the next error emitted in it is no substitution failure
    /// but a hard error (clang's `SFINAE_Report`); the context's end
    /// drops an unspent mark.
    pub host_failure: bool,
    /// The declarations made invalid in this context, confirmed as silent
    /// failures at its end when nothing printed (`subst_failed.rs`).
    pub(crate) pending: Vec<crate::subst_failed::Pending>,
    /// The number of errors printed when it began.
    pub(crate) printed: u32,
}

fn is_explicit_read_owner_frame(kind: FrameKind) -> bool {
    matches!(
        kind,
        FrameKind::ClassInstantiation
            | FrameKind::MemberClass
            | FrameKind::MemberFunction
            | FrameKind::FunctionSpec
            | FrameKind::StaticDataMember
            | FrameKind::VarTemplateInstantiation
            | FrameKind::VarTemplateInit
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A fresh Sema over an empty unit, its depth limit `depth`, and the
    /// records its engine delivered.
    fn with_depth(depth: u32, f: impl FnOnce(&mut Sema<'_, '_>, &kiln_diag::DiagEngine<'_>)) {
        use std::sync::Arc;
        let sm = kiln_source::SourceManager::new();
        let sink = kiln_diag::MemorySink::new();
        let engine =
            kiln_diag::DiagEngine::new(&sm, &kiln_diag::DiagOptions::default(), sink.clone());
        let target = kiln_ast::types::TargetTypes::default();
        let ast = kiln_ast::Ast::new(
            Arc::new(kiln_source::symbol::Interner::new()),
            kiln_ast::types::TypeContext::new(target.clone()),
        );
        let mut s = Sema::new(ast, &engine, target);
        s.inst.limits.depth = depth;
        f(&mut s, &engine);
        let ids: Vec<_> = sink.take().iter().map(|d| d.id).collect();
        assert_eq!(ids, [Some(DiagId::sema_template_recursion_depth)], "one fatal record");
    }

    /// WP-5444: the depth limit's fatal error reaches the engine past a
    /// capture that holds it (a checks capture with only satisfaction
    /// checks above it, whose held diagnostics may never be emitted), so
    /// instantiation never stops without a fatal error.
    #[test]
    fn depth_fatal_passes_a_holding_capture() {
        with_depth(0, |s, engine| {
            let capture = s.open_capture(true);
            let tu = s.ast.tu;
            assert!(!s.push_inst_frame(FrameKind::ConceptCheck, tu, tu, Loc::INVALID));
            let held = s.close_capture(capture);
            assert!(held.diags.is_empty(), "the capture held nothing");
            assert!(engine.has_fatal());
            assert!(s.instantiation_has_stopped());
            s.report_unreported_instantiation_stop();
        });
    }

    /// WP-5444: the same past a suppressed next error.
    #[test]
    fn depth_fatal_passes_a_suppressed_next_error() {
        with_depth(0, |s, engine| {
            s.inst.suppress_next_error.set(true);
            let tu = s.ast.tu;
            assert!(!s.push_inst_frame(FrameKind::ConceptCheck, tu, tu, Loc::INVALID));
            assert!(engine.has_fatal());
        });
    }

    /// WP-5444: an instantiation stop with no fatal error on the engine is
    /// a bug the end of the unit reports: a debug assertion, and in a
    /// release build the fatal error, without a location.
    #[test]
    #[cfg_attr(debug_assertions, should_panic(expected = "instantiation stopped with no fatal"))]
    fn unreported_instantiation_stop_is_reported() {
        with_depth(4, |s, engine| {
            s.inst.fatal = true;
            assert!(!engine.has_fatal());
            s.report_unreported_instantiation_stop();
            assert!(engine.has_fatal());
        });
    }

    fn frame(kind: FrameKind, poi: u32) -> InstFrame {
        InstFrame {
            kind,
            entity: DeclId::new(1),
            template: DeclId::new(1),
            poi: Loc::from_raw(poi),
            operand: Loc::INVALID,
            sfinae: None,
            args: None,
            start: None,
            start_bytes: 0,
            start_nodes: 0,
            child_ns: 0,
            trace: None,
            key_scope: 0,
            subst_locals: Vec::new(),
            availability_checked: false,
            cwg1558_clang_notes: Vec::new(),
            attr: FrameAttr::default(),
            local_trial: false,
        }
    }

    #[test]
    fn notes_print_once_per_depth() {
        let mut s = InstantiationStack::default();
        s.push(frame(FrameKind::ClassInstantiation, 1));
        assert_eq!(
            s.context_notes(
                10,
                &|_| Some("A<int>".into()),
                &|f| f.kind.note(),
                &|_| Vec::new(),
                &|_| Vec::new()
            )
            .len(),
            1
        );
        assert!(
            s.context_notes(10, &|_| None, &|f| f.kind.note(), &|_| Vec::new(), &|_| Vec::new())
                .is_empty()
        );
        s.push(frame(FrameKind::MemberFunction, 2));
        assert_eq!(
            s.context_notes(10, &|_| None, &|f| f.kind.note(), &|_| Vec::new(), &|_| Vec::new())
                .len(),
            2
        );
        let _ = s.pop();
        // Popped below the printed depth: prints again.
        assert_eq!(
            s.context_notes(10, &|_| None, &|f| f.kind.note(), &|_| Vec::new(), &|_| Vec::new())
                .len(),
            1
        );
    }

    #[test]
    fn elision_keeps_head_and_tail() {
        let mut s = InstantiationStack::default();
        for i in 0..15 {
            s.push(frame(FrameKind::ClassInstantiation, i + 1));
        }
        // 5 + skip note + 5.
        assert_eq!(
            s.context_notes(10, &|_| None, &|f| f.kind.note(), &|_| Vec::new(), &|_| Vec::new())
                .len(),
            11
        );
        s.last_emitted.set(0);
        assert_eq!(
            s.context_notes(0, &|_| None, &|f| f.kind.note(), &|_| Vec::new(), &|_| Vec::new())
                .len(),
            15
        );
    }

    #[test]
    fn elided_frames_keep_their_kept_notes() {
        let mut s = InstantiationStack::default();
        for i in 0..15 {
            s.push(frame(FrameKind::ClassInstantiation, i + 1));
        }
        // Frame 3 (the third outermost, elided under a limit of 4) keeps
        // its call note after the skip note; frame 10's extra note goes
        // with it.
        let tagged = |f: &InstFrame, at: u32| f.poi == Loc::from_raw(at);
        let keep = |f: &InstFrame| {
            if tagged(f, 3) {
                vec![Diag::text_note("kept", kiln_source::Span::empty(f.poi))]
            } else {
                Vec::new()
            }
        };
        let extra = |f: &InstFrame| {
            if tagged(f, 10) {
                vec![Diag::text_note("extra", kiln_source::Span::empty(f.poi))]
            } else {
                Vec::new()
            }
        };
        let v = s.context_notes(4, &|_| None, &|f| f.kind.note(), &extra, &keep);
        // 2 + skip note + kept + 2.
        assert_eq!(v.len(), 6);
        assert_eq!(v[2].id(), Some(DiagId::note_instantiation_contexts_suppressed));
        assert!(v[3].message().contains("kept"));
    }

    #[test]
    fn checking_frames_do_not_count() {
        let mut s = InstantiationStack::default();
        s.push(frame(FrameKind::ClassInstantiation, 1));
        s.push(frame(FrameKind::DefaultArgChecking, 2));
        assert_eq!(s.depth(), 1);
        let _ = s.pop();
        assert_eq!(s.depth(), 1);
    }
}
