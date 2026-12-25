//! The substituter (spec/sema-templates.md §5): rebuilds types,
//! expressions, statements and declarations of a template pattern with
//! the template arguments of a [`MultiLevelArgs`] substituted for its
//! parameters. Types go through the type context's constructors;
//! expressions and statements are rebuilt through the same Sema actions
//! the parser calls, so every semantic check runs again on the
//! instantiation ([temp.res.general]/6).
//!
//! A failure is reported (or, in a SFINAE context, captured, §5.7) where
//! it happens and returned as [`SubstFail`].

mod anon;
mod contracts;
mod decls;
mod exprs;
mod friend_defaults;
mod lambda;
mod local;
mod shared;
mod stmts;
mod types;

pub(crate) use local::{LocalLate, LocalMethod};

use kiln_ast::DeclId;
use kiln_ast::decl::{DeclFlags, DeclKind, EnumData};
use kiln_ast::ids::{ArgListId, ListId, NnsId, QualType, TemplateNameId};
use kiln_ast::types::{ArgView, Nns, TemplateArg, TemplateName, TypeFlags};
use kiln_ast::written_refs::PatternNode;
use kiln_ast::written_refs::SkipReason;
use kiln_source::Loc;
use kiln_source::fx::{FxHashMap, FxHashSet};
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::templ::args::{ArgLookup, MultiLevelArgs};
use crate::templ::written::WrittenKey;

/// A substitution failure, already diagnosed (or captured, §5.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SubstFail;

/// The result of a substitution step.
pub type SubstResult<T> = Result<T, SubstFail>;

/// What a local declaration of the pattern became (§5.6): one
/// declaration, or the expansion of a function parameter pack (WP-072).
#[derive(Clone, Copy, Debug, PartialEq, Eq, kiln_snap::Snap)]
pub enum DeclOrPack {
    /// The instantiated declaration.
    Decl(DeclId),
    /// The expanded parameters (a list of `DeclId`).
    Pack(ListId),
}

#[derive(Clone, Copy)]
struct WrittenCursor {
    at: Loc,
    /// The next index in the leading type's recorded occurrences.
    next: usize,
}

#[derive(Clone, Default)]
pub(crate) struct WrittenState {
    used: FxHashMap<WrittenKey, WrittenCursor>,
    /// Occurrences inside a completed nested expression are behind this index.
    leading_floor: usize,
    /// Token ranges `(lo, hi, hi_incl)` of nested expressions/scopes excluded
    /// from an enclosing `WrittenSide::Extent` scope (WP-4477).
    holes: Vec<(Loc, Loc, bool)>,
    /// Whether `note_spec_type` recorded at least one specialization row in
    /// this scope (I5 backstop sweep, WP-4477).
    rowed: bool,
}

struct LeadingOccurrences {
    function: DeclId,
    positions: FxHashMap<Loc, usize>,
}

/// The part of a function declaration's own type
/// ([`Substituter::own_fn_decl`]) whose substitution failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OwnFnPart {
    /// The return type, leading or trailing.
    Return,
    /// A parameter type, or the parameters' checks.
    Params,
    /// The exception specification.
    ExcSpec,
}

/// One substitution (clang's `TemplateInstantiator`, §5.2).
#[allow(clippy::struct_excessive_bools)]
pub struct Substituter<'s, 'a, 'sm> {
    /// The semantic analyzer the rebuilt nodes go through.
    pub sema: &'s mut Sema<'a, 'sm>,
    /// The arguments, by depth.
    pub args: &'s MultiLevelArgs,
    /// Local declarations of the pattern and what they became.
    pub locals: FxHashMap<DeclId, DeclOrPack>,
    /// The element of the pack being expanded (WP-072).
    pub pack_index: Option<u32>,
    /// The innermost expansion's state (§7.2).
    pub pack: crate::templ::pack::PackState,
    /// The specialization (or member) being instantiated.
    pub entity: Option<DeclId>,
    /// Pattern contexts and their instantiations (the pattern class and
    /// its specialization), innermost last.
    pub(crate) pairs: Vec<(DeclId, DeclId)>,
    /// The name of the declaration whose type is being substituted
    /// (clang's diagnostics name it: "'a' declared as an array with a
    /// negative size").
    pub(crate) declarator_name: Option<(Symbol, Loc)>,
    /// The pattern type of the variable being declared when it is a
    /// typename-specifier, which may then name a class template as a
    /// placeholder for a deduced class type ([dcl.type.class.deduct]/1;
    /// clang's `DeducedTSTContext`).
    pub(crate) ctad_typename: Option<QualType>,
    /// The start of the declarator's type (the declaration's
    /// decl-specifiers, clang's `FunctionTypeLoc` begin): where a
    /// substituted function type returning an array or function is
    /// diagnosed ([dcl.fct]/11). Cleared inside function parameters.
    pub(crate) type_begin: Option<Loc>,
    /// The written outermost `&`/`&&` of the declarator whose type is
    /// substituted ([`crate::Sema::ref_locs`]): the first reference
    /// rebuilt takes it (clang's `ReferenceTypeLoc`).
    pub(crate) ref_loc: Option<Loc>,
    /// The written innermost `*`/`[` of the declarator whose type is
    /// substituted ([`crate::Sema::inner_chunk_locs`]): the first pointer
    /// or array rebuilt takes it (clang's `TypeLoc` sigil).
    pub(crate) chunk_loc: Option<Loc>,
    /// A type parameter becomes its (sugared) argument with no
    /// `SubstTemplateTypeParmType` around it (clang's `Final`
    /// substitution of a non-type parameter's type by
    /// `CheckTemplateArgument`).
    pub(crate) final_subst: bool,
    /// How many lambda bodies are being rebuilt (a shared expression in
    /// one still captures `this`).
    pub(crate) lambda_bodies: u32,
    /// How many declaration initializers are being substituted: a
    /// subexpression shared with the pattern gets copies of the
    /// temporaries the pattern's declaration extended
    /// ([`Substituter::unsharing_temporaries`], WP-3271).
    pub(crate) extending_init: u32,
    /// A statement of the body failed to substitute after an error
    /// (clang's `TransformCompoundStmt` `SubStmtInvalid`: the body, and
    /// so the function template specialization, is invalid; WP-145).
    pub(crate) stmt_failed: bool,
    /// The source ranges of the discarded branches of constexpr `if`
    /// statements this substitution skipped ([stmt.if]/2): template
    /// arguments named there are not odr-used
    /// (`Sema::drop_template_arg_uses`).
    pub(crate) discarded: Vec<(Loc, Loc)>,
    /// A `return` of the lambda body being rebuilt failed in a call
    /// operator with a placeholder return type: the lambda-expression
    /// fails (clang marks the call operator invalid; WP-434).
    pub(crate) lambda_return_failed: bool,
    /// Variable initializers that failed to substitute (the variable is
    /// invalid, its declaration statement is not: clang keeps it).
    pub(crate) init_failures: u32,
    /// The instantiated variables whose initializer failed to substitute
    /// with an error of this instantiation.
    pub(crate) failed_inits: Vec<DeclId>,
    /// A statement outside a lambda body named one of `failed_inits`
    /// (clang 22: a constexpr specialization doing so is invalid).
    pub(crate) failed_init_use: bool,
    /// The pattern's value expression of the innermost statement
    /// expression being rebuilt: its expression statement ends the
    /// statement expression (`act_on_stmt_expr_result`).
    pub(crate) stmt_expr_result: Option<kiln_ast::ExprId>,
    /// The pattern call whose rebuilt call failed last where clang builds
    /// a `RecoveryExpr` ([`Sema::note_call_recovery`]).
    pub(crate) recovered_call: Option<kiln_ast::ExprId>,
    /// Block-scope declarations of the pattern whose instantiation
    /// failed (diagnosed, or silent under SFINAE), with the rest of their
    /// declaration statement: their uses are invalid without another
    /// diagnostic (clang keeps the invalid declaration in the
    /// instantiation's scope: an invalid `VarDecl`, `TypedefNameDecl`,
    /// `UsingDecl`, ...).
    pub(crate) failed_locals: Vec<DeclId>,
    /// Set when a declaration statement failed because its pattern
    /// declaration is invalid: the enclosing compound statement stops
    /// there (clang's `TransformCompoundStmt`).
    pub(crate) invalid_decl_stmt: bool,
    /// The explicitly specified pack deduction may still extend
    /// ([temp.arg.explicit]/9; clang's partially substituted pack), by
    /// (depth, index): its length is a lower bound, checked against the
    /// other packs of an expansion.
    pub(crate) partial_pack: Option<(u16, u16)>,
    /// Diagnostics on a dependent name point at where it was written
    /// nearest to the given location (§5.8); off for an alias template,
    /// whose substitution clang reports at the alias declaration.
    pub(crate) written_locs: bool,
    /// The function type about to be substituted is a function
    /// declaration's own, whose parameters are checked one by one (the
    /// deduction's `Sema::subst_explicit_param_types`): its written
    /// parameters are not checked again as a nested function type's
    /// (WP-1823). Taken by that function type.
    pub(crate) own_fn_type: bool,
    /// The pattern function whose own type `own_fn_type` substitutes,
    /// when its return and parameter types take their written
    /// occurrences by its declaration's rules (§5.8).
    pub(crate) own_fn_decl: Option<DeclId>,
    /// The part of the [`Self::own_fn_decl`] function type whose
    /// substitution failed, set only when it fails (§18.14.12 of
    /// spec/ast.md, WP-5001: the region a failed `Deduce` step records).
    pub(crate) own_fn_failed: Option<OwnFnPart>,
    /// The function parameter [`Self::param_infos`] is at (its position).
    pub(crate) at_param: Option<u16>,
    /// The Swift parameter ABIs of substituted function types are not
    /// checked (`checkExtParameterInfos`): clang 22 compares a
    /// declaration's or an address's deduced function type with the
    /// target before the specialization's parameters are checked
    /// (`Sema::abi_mismatch_first`, WP-1857).
    pub(crate) skip_param_abis: bool,
    /// The `DependentScopeDeclRefExpr` about to be substituted is a
    /// call's callee: a template-id there is not resolved to its one
    /// specialization (the call deduces). Taken by that node.
    pub(crate) as_callee: bool,
    /// The pattern `UnresolvedLookupExpr` and its rebuild that
    /// [`Substituter::callee`] has just noted as a per-specialization row
    /// (spec/ast.md §18.9.4), when `Substituter::expr` reached it as an
    /// uncalled name (`&f<T>`, `&f`) and it stayed an overload set: the
    /// enclosing `expr` does not note the same rebuild again, which would
    /// count a second reach of the entry that the set's one resolution
    /// credits once (WP-5126). Scoped to one `expr` call.
    pub(crate) callee_noted: Option<(kiln_ast::ExprId, kiln_ast::ExprId)>,
    /// The expression whose operands are being substituted
    /// (`shared_place`).
    parent_expr: Option<kiln_ast::ExprId>,
    /// The type about to be substituted is the destroyed type
    /// `S::template Q<args>` of `p->S::F::~Q<args>()`, written without
    /// `template`: a non-template `Q` is clang's "'Q' does not refer to a
    /// template" (WP-1192). Taken by `member_template_named`.
    pub(crate) dtor_template_name: bool,
    /// The occurrence rule of the declaration whose type is being
    /// substituted (§5.8; [`Substituter::with_written_scope`]).
    pub(crate) written_scope: Option<crate::templ::written::WrittenScope>,
    /// Substituting the source arguments of a partial specialization.
    in_partial_head: bool,
    /// The next occurrence of a repeated type follows the one last used
    /// in the current written scope (§5.8).
    written_used: std::cell::RefCell<WrittenState>,
    /// The active leading type's locations indexed by parser order.
    leading_occurrences: Option<LeadingOccurrences>,
    /// The occurrences whose latest choice was by distance alone among
    /// several of the same dependent type (no written scope applied): a
    /// pattern node resolved at one of them notes a miss instead of a
    /// row, since it may stand for another occurrence (spec/ast.md
    /// §18.9.4 "Misses"). A later choice by a written scope removes it.
    written_guessed: std::cell::RefCell<FxHashSet<Loc>>,
    /// The elements of the enclosing expansion statements being expanded
    /// ([stmt.expand], P1306R5), innermost last: what their
    /// `CXXExpansionSelectExpr`s become.
    pub(crate) expansions: Vec<crate::expansion::ExpansionElem>,
    /// While the members of an outermost local class (and of its member
    /// classes) are declared: their complete-class contexts, default
    /// arguments, *noexcept-specifiers* and default member initializers,
    /// substituted once the outermost class is complete, as the parser
    /// replays them (spec/sema-templates.md §4.4, WP-905).
    pub(crate) local_late: Option<Vec<LocalLate>>,
    /// Rebuilding in the current instantiation, not substituting
    /// (clang's `CurrentInstantiationRebuilder`, spec/sema-class.md
    /// "out-of-line declarator scope"): with no argument levels, the
    /// operands of a type written before the declarator-id of an
    /// out-of-line member of the class template whose pattern is this
    /// declaration are rebuilt. Types go through
    /// [`Sema::rebuild_ci_type`] and a `C<X>::m` naming a member of the
    /// current instantiation is resolved ([temp.dep.type]/1, /6;
    /// WP-1154), with its template arguments when it is a template-id;
    /// `typeof` operands and pack indexes are rebuilt too (WP-1169).
    pub(crate) ci_rebuild: Option<DeclId>,
    /// `(pattern, from)`: the parameters of pattern function `pattern`
    /// are substituted with the attributes of the corresponding
    /// parameters of its redeclaration `from`: a function template
    /// specialization's are those of the template's latest declaration
    /// (spec/sema.md §4.5 "Parameter attributes" rule 5, WP-3407). Read
    /// by [`Substituter::param_infos`] for `pattern` only.
    pub(crate) param_attrs_from: Option<(DeclId, DeclId)>,
    /// Unconverted substituted operands of the operator expression just
    /// rebuilt by `expr_node`, paired with its pattern expression, so
    /// `note_written_spec_oper` computes ADL on the unconverted operands
    /// (spec/ast.md §18.13.7, WP-3789).
    pub(crate) oper_operands: Option<(kiln_ast::ExprId, [kiln_ast::ExprId; 2], u8)>,
    /// `(lo, hi)`: template parameter levels `lo <= depth < hi` are kept
    /// unsubstituted (retained at a non-colliding depth) while substituting a
    /// friend class template's constraints for equivalence comparison against
    /// a member class template whose semantic context owns only levels `< lo`
    /// (`check_friend_class_head`; WP-3782).
    pub(crate) unsubst_range: Option<(u16, u16)>,
    /// Enclosing `(pattern_fn, inst_fn, target_child)` triples recorded by
    /// [`Substituter::seed_enclosing_params`] so enclosing function-body locals
    /// are mapped lazily on first local lookup (WP-3953).
    pub(crate) enclosing_fns: Vec<(DeclId, DeclId, DeclId)>,
    /// Whether [`Self::enclosing_fns`] have already been expanded into
    /// [`Self::locals`].
    pub(crate) enclosing_locals_seeded: bool,
    /// Deepest failing dependent nested-name-specifier component encountered
    /// during the current `nns()` call so the enclosing type or expression can
    /// record bound prefix rows (and, when `mark_unresolved` is true, attribute
    /// an `(unresolved)` keyed row to that component rather than dropping it or
    /// blaming the terminal name; WP-4254).
    pub(crate) failed_nns: Option<FailedNns>,
    /// The type name `S::Q` of a destructor call that is looked up now in the
    /// `S` that the class of the object supplied: if it fails, its key names
    /// `S` too (WP-6274).
    pub(crate) relooked_name: Option<QualType>,
    /// Substituted nested-name-specifier for the expression `e` currently being
    /// rebuilt, so `note_written_spec_expr` still records bound prefix rows
    /// when lookup of the terminal name fails and returns a qualifier-less
    /// recovery expression (WP-4254).
    pub(crate) subst_expr_nns: Option<(kiln_ast::ExprId, NnsId)>,
    /// Pattern `WrittenRefId` of the current nested-name-specifier component
    /// being substituted, walked leftward through `RefQualifier` so multi-level
    /// dependent qualifiers attach completion attempts to their exact NNS entry.
    pub(crate) nns_qual_entry: Option<kiln_ast::written_refs::WrittenRefId>,
}

/// Bound qualifier state captured on a SFINAE failure inside `nns()` /
/// `member_nns()` (WP-4254).
#[derive(Clone, Copy, Debug)]
pub(crate) struct FailedNns {
    pub(crate) stop_loc: Option<Loc>,
    pub(crate) prefix: Option<NnsId>,
    pub(crate) mark_unresolved: bool,
    pub(crate) found: Option<DeclId>,
}

impl std::fmt::Debug for Substituter<'_, '_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Substituter")
            .field("entity", &self.entity)
            .field("pack_index", &self.pack_index)
            .field("pairs", &self.pairs)
            .finish_non_exhaustive()
    }
}

impl<'s, 'a, 'sm> Substituter<'s, 'a, 'sm> {
    /// `e`, noting first that `part` of the function declaration's own
    /// type failed when `own` ([`Self::own_fn_failed`]).
    #[cold]
    pub(crate) fn own_failed(&mut self, own: bool, part: OwnFnPart, e: SubstFail) -> SubstFail {
        if own {
            self.own_fn_failed = Some(part);
        }
        e
    }

    /// A substituter for `args`.
    pub fn new(sema: &'s mut Sema<'a, 'sm>, args: &'s MultiLevelArgs) -> Self {
        Substituter {
            sema,
            args,
            locals: FxHashMap::default(),
            pack_index: None,
            pack: crate::templ::pack::PackState::default(),
            entity: None,
            pairs: Vec::new(),
            declarator_name: None,
            ctad_typename: None,
            type_begin: None,
            ref_loc: None,
            chunk_loc: None,
            final_subst: false,
            lambda_bodies: 0,
            extending_init: 0,
            stmt_failed: false,
            discarded: Vec::new(),
            lambda_return_failed: false,
            init_failures: 0,
            failed_inits: Vec::new(),
            failed_init_use: false,
            stmt_expr_result: None,
            recovered_call: None,
            failed_locals: Vec::new(),
            invalid_decl_stmt: false,
            partial_pack: None,
            written_locs: true,
            own_fn_type: false,
            own_fn_decl: None,
            own_fn_failed: None,
            at_param: None,
            skip_param_abis: false,
            as_callee: false,
            callee_noted: None,
            parent_expr: None,
            dtor_template_name: false,
            written_scope: None,
            in_partial_head: false,
            written_used: std::cell::RefCell::default(),
            leading_occurrences: None,
            written_guessed: std::cell::RefCell::default(),
            expansions: Vec::new(),
            local_late: None,
            ci_rebuild: None,
            param_attrs_from: None,
            oper_operands: None,
            unsubst_range: None,
            enclosing_fns: Vec::new(),
            enclosing_locals_seeded: false,
            failed_nns: None,
            relooked_name: None,
            subst_expr_nns: None,
            nns_qual_entry: None,
        }
    }

    /// Runs `f` with `nns_qual_entry` seeded from `PatternNode::Type(q, loc)`
    /// (without advancing the written-occurrence cursor) when no outer NNS
    /// entry is active.
    pub(crate) fn with_type_nns_entry<R>(
        &mut self,
        q: QualType,
        loc: Loc,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        if self.nns_qual_entry.is_some() || !self.sema.ast.written_refs.subst_keys_on() {
            return f(self);
        }
        let peek_loc = self.written_at(WrittenKey::Type(q), loc, false);
        let entry = self
            .sema
            .ast
            .written_refs
            .pattern_entry(PatternNode::Type(q.without_quals(), peek_loc))
            .or_else(|| {
                self.sema.ast.written_refs.pattern_entry(PatternNode::Type(q.without_quals(), loc))
            })
            .map(|w| match self.sema.ast.written_refs.get(w).qualifier.link() {
                kiln_ast::written_refs::QualLink::Entry(e) => e,
                _ => w,
            });
        let saved = std::mem::replace(&mut self.nns_qual_entry, entry);
        let r = f(self);
        self.nns_qual_entry = saved;
        r
    }

    /// Returns the AST-recorded token head of the final component of nested-name
    /// specifier `nns` given its already-resolved `WrittenKey::Nns(nns)` location
    /// `nns_loc` (unshifting `nns_start` recorded under clang 22 compat).
    pub(crate) fn nns_component_head(&self, nns: NnsId, nns_loc: Loc) -> Loc {
        self.sema.templ.nns_component_locs.get(&(nns, nns_loc)).copied().unwrap_or(nns_loc)
    }

    /// Runs `f` with `nns_qual_entry` seeded to the qualifier entry of `node`
    /// so nested `Nns::Identifier` completions in `self.nns()` carry exact
    /// per-component places (WP-4790).
    pub(crate) fn with_nns_entry<R>(
        &mut self,
        node: PatternNode,
        f: impl FnOnce(&mut Self) -> R,
    ) -> R {
        let entry = self.sema.ast.written_refs.pattern_entry(node).and_then(|w| {
            match self.sema.ast.written_refs.get(w).qualifier.link() {
                kiln_ast::written_refs::QualLink::Entry(q) => Some(q),
                _ => None,
            }
        });
        let saved = std::mem::replace(&mut self.nns_qual_entry, entry);
        let r = f(self);
        self.nns_qual_entry = saved;
        r
    }

    fn prev_nns_entry(&self) -> Option<kiln_ast::written_refs::WrittenRefId> {
        let cur = self.nns_qual_entry?;
        match self.sema.ast.written_refs.get(cur).qualifier.link() {
            kiln_ast::written_refs::QualLink::Entry(q) => Some(q),
            _ => None,
        }
    }

    /// Records a failing middle nested-name-specifier component at `fail_loc`
    /// with bound `prefix` to its left, marking that component `(unresolved)`
    /// (WP-4254).
    #[inline]
    pub(crate) fn note_failed_nns(&mut self, fail_loc: Loc, prefix: Option<NnsId>) {
        self.record_failed_nns(Some(fail_loc), prefix, true, None);
    }

    /// [`Self::note_failed_nns`] carrying the declaration `found` when lookup
    /// reached a declaration that could not be used as a nested-name-specifier.
    #[inline]
    pub(crate) fn note_failed_nns_found(
        &mut self,
        fail_loc: Loc,
        prefix: Option<NnsId>,
        found: Option<DeclId>,
    ) {
        self.record_failed_nns(Some(fail_loc), prefix, true, found);
    }

    /// Records bound `prefix` to the left of the component at `stop_loc`
    /// without marking that component `(unresolved)` (e.g. when its template
    /// arguments failed before the template name was reached; WP-4254).
    #[inline]
    pub(crate) fn note_failed_nns_prefix(&mut self, stop_loc: Loc, prefix: Option<NnsId>) {
        self.record_failed_nns(Some(stop_loc), prefix, false, None);
    }

    /// Records a failure on the terminal entry after its full qualifier `nns`
    /// bound (e.g. `nns_context` failed in `member_nns`; WP-4254).
    #[inline]
    pub(crate) fn note_failed_nns_terminal(&mut self, nns: Option<NnsId>) {
        self.record_failed_nns(None, nns, true, None);
    }

    #[inline]
    fn record_failed_nns(
        &mut self,
        stop_loc: Option<Loc>,
        prefix: Option<NnsId>,
        mark_unresolved: bool,
        found: Option<DeclId>,
    ) {
        if self.failed_nns.is_none()
            && self.pack.found.is_none()
            && self.sema.inst.stack.is_sfinae()
            && self.sema.ast.written_refs.has_pattern_nodes()
        {
            self.failed_nns = Some(FailedNns { stop_loc, prefix, mark_unresolved, found });
        }
    }

    /// Saves and clears `failed_nns` only when pattern nodes are recorded (L3).
    #[inline]
    pub(crate) fn take_failed_nns(&mut self) -> Option<FailedNns> {
        if self.sema.ast.written_refs.has_pattern_nodes() { self.failed_nns.take() } else { None }
    }

    /// Flushes any captured `failed_nns` against `node` and restores `saved`.
    #[inline]
    pub(crate) fn flush_failed_nns(&mut self, node: PatternNode, saved: Option<FailedNns>) {
        if let Some(f) = self.failed_nns.take()
            && self.pack.found.is_none()
        {
            self.sema.note_written_spec_nns_failed(
                node,
                f.stop_loc,
                f.prefix,
                f.mark_unresolved,
                f.found,
            );
        }
        self.failed_nns = saved;
    }

    /// Poisons the active recording key scope when evaluating a requirement
    /// of a `requires`-expression or a failed attempt (WP-4254 / WP-4670),
    /// skipped during pack-probing sweeps (`pack.found.is_some()`).
    #[inline]
    pub(crate) fn poison_req_key(&mut self) {
        if self.pack.found.is_none() {
            self.sema.poison_requirement_key_scope();
        }
    }

    /// Poisons the active recording key scope only when evaluating a
    /// requirement of a `requires`-expression (WP-4254), skipped during
    /// pack-probing sweeps (`pack.found.is_some()`), for sites whose failed
    /// attempts already record their lookups and qualifier prefixes (WP-4704).
    #[inline]
    pub(crate) fn poison_req_only_key(&mut self) {
        if self.pack.found.is_none() {
            self.sema.poison_requirement_only_key_scope();
        }
    }

    /// The lookup of the name written at `at`, which has no entry, failed:
    /// a miss of the active attempt, with substitution keys on and off. The
    /// key of a failed attempt outside a requirement counts it; inside a
    /// requirement the key is poisoned ([`Self::poison_req_only_key`]), which
    /// counts one too. Skipped during pack-probing sweeps, like
    /// [`Self::poison_req_key`]. No program shows this: a sweep that found a
    /// pack is rolled back with its misses, and the element substituted next
    /// reaches the same name. It keeps a discarded sweep from counting
    /// whatever the rollback covers.
    pub(crate) fn miss_attempt_key(&mut self, at: Loc) {
        if self.pack.found.is_some() {
            return;
        }
        if self.sema.in_failed_attempt_scope() {
            self.sema.note_failed_sfinae_lookup_miss(at);
        } else if self.sema.records_written_refs() {
            self.sema.note_attempted_written_miss(at);
        }
    }

    /// Remembers the unconverted substituted operands of the pattern
    /// operator expression `pattern` just rebuilt, for
    /// [`Sema::note_written_spec_oper`] (one branch when recording is off).
    #[inline]
    pub(crate) fn note_oper_operands(
        &mut self,
        pattern: kiln_ast::ExprId,
        ops: &[kiln_ast::ExprId],
    ) {
        if self.sema.ast.written_refs.has_pattern_nodes() {
            let mut buf = [pattern; 2];
            let n = ops.len().min(2);
            buf[..n].copy_from_slice(&ops[..n]);
            self.oper_operands = Some((pattern, buf, n as u8));
        }
    }

    /// Substitutes one partial specialization's written argument list.
    pub(crate) fn with_partial_written_scope<T>(
        &mut self,
        scope: crate::templ::written::WrittenScope,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        let was_in_head = std::mem::replace(&mut self.in_partial_head, true);
        let result = self.with_written_scope(scope, f);
        self.in_partial_head = was_in_head;
        result
    }

    /// Runs `f` with `scope` as the declaration-level occurrence rule
    /// (§5.8), restoring the previous one.
    pub(crate) fn with_written_scope<T>(
        &mut self,
        scope: crate::templ::written::WrittenScope,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        use crate::templ::written::WrittenSide;
        let saved = self.written_scope.replace(scope);
        let mut used = self.written_used.take();
        let leading = self.leading_occurrences.take();
        if let WrittenSide::Leading(function) = scope.side {
            let locs = &self.sema.templ.leading_type_locs[&function];
            let positions = locs.iter().enumerate().map(|(i, &at)| (at, i)).collect();
            self.leading_occurrences = Some(LeadingOccurrences { function, positions });
        }
        let sweep_gate = if let WrittenSide::Extent { decl, .. } = scope.side {
            self.push_decl_attr_holes(scope, decl);
            Some((self.sema.diags.error_count(), self.sema.sfinae_errors()))
        } else {
            None
        };
        let r = f(self);
        if let Some((errs_before, sfinae_before)) = sweep_gate
            && self.written_used.borrow().rowed
            && self.sema.ast.written_refs.has_pattern_nodes()
            && self.sema.diags.error_count() == errs_before
            && self.sema.sfinae_errors() == sfinae_before
        {
            self.sweep_unclaimed_extent(scope);
        }
        // A nested expression (such as sizeof) consumes its own type
        // occurrences. Those proven to belong to the enclosing partial
        // head must also advance that head's cursor.
        let cmp = |a, b| crate::templ::written::token_cmp(self.sema.diags.sm(), a, b);
        // Likewise an expression (its own bounded `Expansion` scope) nested in
        // an enclosing `Expansion` scope, such as `VT<typename T::X>` in
        // `Q<VT<typename T::X>, typename T::X>`: the occurrences it consumed
        // come before the next one the enclosing scope substitutes.
        let nested_expr = !self.in_partial_head
            && matches!(scope.side, WrittenSide::Expansion { .. })
            && scope.limit.is_valid()
            && saved.is_some_and(|outer| {
                matches!(outer.side, WrittenSide::Expansion { .. })
                    && !cmp(outer.bound, scope.bound).is_gt()
                    && (!outer.limit.is_valid() || !cmp(scope.limit, outer.limit).is_gt())
            });
        if nested_expr
            || self.in_partial_head
                && matches!(
                    scope.side,
                    WrittenSide::After | WrittenSide::Expansion { .. } | WrittenSide::Extent { .. }
                )
                && scope.limit.is_valid()
                && saved.is_some_and(|outer| {
                    matches!(outer.side, WrittenSide::Expansion { .. })
                        && outer.limit.is_valid()
                        && !cmp(outer.bound, scope.bound).is_gt()
                        && !cmp(scope.limit, outer.limit).is_gt()
                })
        {
            for (&key, &cursor) in &self.written_used.borrow().used {
                let at = cursor.at;
                if let WrittenKey::Type(q) = key
                    && !cmp(scope.bound, at).is_gt()
                    && !cmp(at, scope.limit).is_gt()
                    && self
                        .sema
                        .ast
                        .written_refs
                        .pattern_entry(PatternNode::Type(q.without_quals(), at))
                        .is_some()
                {
                    let prev = used.used.entry(key).or_insert(cursor);
                    if cmp(at, prev.at).is_gt() {
                        *prev = cursor;
                    }
                }
            }
        }
        if let Some(outer) = saved
            && matches!(outer.side, WrittenSide::Extent { .. })
            && scope.limit.is_valid()
        {
            let hi_incl = match scope.side {
                WrittenSide::Extent { .. } => false,
                WrittenSide::Expansion { include_end, .. } => include_end,
                _ => true,
            };
            Self::push_extent_hole_into(
                self.sema.diags.sm(),
                outer,
                &mut used.holes,
                scope.bound,
                scope.limit,
                hi_incl,
            );
        }
        self.written_scope = saved;
        self.leading_occurrences = leading;
        let _ = self.written_used.replace(used);
        r
    }

    /// Runs `f` with `scope` when `Some`, else under the current scope.
    pub(crate) fn with_opt_written_scope<T>(
        &mut self,
        scope: Option<crate::templ::written::WrittenScope>,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        match scope {
            Some(scope) => self.with_written_scope(scope, f),
            None => f(self),
        }
    }

    /// A construct nested in an expression of the leading type uses its
    /// own anchor for diagnostics and shares the occurrence cursor.
    pub(crate) fn with_written_expr_scope<T>(
        &mut self,
        scope: crate::templ::written::WrittenScope,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        use crate::templ::written::WrittenSide;
        if self.leading_occurrences.is_none() {
            let scope = if self.in_partial_head
                && scope.side == WrittenSide::After
                && scope.limit.is_valid()
            {
                crate::templ::written::WrittenScope {
                    side: WrittenSide::Expansion { include_end: true, or_nearest: false },
                    ..scope
                }
            } else {
                scope
            };
            return self.with_written_scope(scope, f);
        }
        let saved = self.written_scope.replace(scope);
        let result = f(self);
        self.written_scope = saved;
        result
    }

    /// Reanchors substitutions that have no independent occurrence scope.
    pub(crate) fn with_leading_anchor<T>(
        &mut self,
        anchor: Loc,
        f: impl FnOnce(&mut Self) -> T,
    ) -> T {
        if self.leading_occurrences.is_some()
            && let Some(scope) = self.written_scope
        {
            return self.with_written_expr_scope(
                crate::templ::written::WrittenScope { anchor, ..scope },
                f,
            );
        }
        f(self)
    }

    /// Pre-registers expression `expr`'s token range `[begin_loc(expr), end_loc(expr)]`
    /// as a hole in an active `WrittenSide::Extent` scope so sibling types
    /// substituted before `expr` skip occurrences inside `expr` (§5.8, WP-4477).
    pub(crate) fn written_hole_expr(&self, expr: kiln_ast::ExprId) {
        if let Some(sc) = self.written_scope
            && matches!(sc.side, crate::templ::written::WrittenSide::Extent { .. })
        {
            let begin = self.sema.begin_loc(expr);
            let end = self.sema.ast.end_loc(expr);
            self.push_extent_hole(sc, begin, end, true);
        }
    }

    /// Pre-registers operand expressions of declaration `decl`'s attributes and
    /// annotations as holes in an active `WrittenSide::Extent` scope so outer
    /// type substitution skips occurrences inside declarator attributes
    /// (e.g., `typename T::X a [[gnu::aligned(alignof(typename T::X))]];`)
    /// (§5.8, WP-4477).
    fn push_decl_attr_holes(&self, sc: crate::templ::written::WrittenScope, decl: DeclId) {
        let ast = &self.sema.ast;
        let has_attrs = ast.decls.get(decl).has(DeclFlags::HAS_ATTRS);
        let annots = ast.annots.of_decl(decl);
        let align_expr = ast.decls.cold.alignment.get(decl).copied();
        if !has_attrs && annots == ListId::EMPTY && align_expr.is_none() {
            return;
        }
        let mut exprs = Vec::new();
        if has_attrs {
            for a in ast.lists.iter::<kiln_ast::AttrId>(ast.attrs.of_decl(decl)) {
                ast.attr_written_exprs(a, &mut exprs);
            }
        }
        for a in ast.lists.iter::<kiln_ast::annot::AnnId>(annots) {
            exprs.push(ast.annots.get(a).expr);
        }
        if let Some(e) = align_expr {
            exprs.push(e);
        }
        for e in exprs {
            let begin = self.sema.begin_loc(e);
            let end = self.sema.ast.end_loc(e);
            self.push_extent_hole(sc, begin, end, true);
        }
    }

    fn push_extent_hole(
        &self,
        sc: crate::templ::written::WrittenScope,
        lo: Loc,
        hi: Loc,
        hi_incl: bool,
    ) {
        let mut state = self.written_used.borrow_mut();
        Self::push_extent_hole_into(self.sema.diags.sm(), sc, &mut state.holes, lo, hi, hi_incl);
    }

    fn push_extent_hole_into(
        sm: &kiln_source::SourceManager,
        sc: crate::templ::written::WrittenScope,
        holes: &mut Vec<(Loc, Loc, bool)>,
        lo: Loc,
        hi: Loc,
        hi_incl: bool,
    ) {
        use crate::templ::written::token_cmp;
        if !lo.is_valid() || !hi.is_valid() || !sc.limit.is_valid() {
            return;
        }
        if token_cmp(sm, hi, lo).is_lt() {
            return;
        }
        if token_cmp(sm, hi, sc.bound).is_lt() || !token_cmp(sm, lo, sc.limit).is_lt() {
            return;
        }
        let hole = (lo, hi, hi_incl);
        if !holes.contains(&hole) {
            holes.push(hole);
        }
    }

    /// Move past an expression that can leave some of its occurrences
    /// untouched, such as a failed requirement or a deferred lambda.
    pub(crate) fn finish_leading_expr(&mut self, begin: Loc, end: Loc) {
        use crate::templ::written::token_cmp;
        if let Some(sc) = self.written_scope
            && matches!(sc.side, crate::templ::written::WrittenSide::Extent { .. })
        {
            self.push_extent_hole(sc, begin, end, true);
        }
        let Some(leading) = &self.leading_occurrences else { return };
        let sm = self.sema.diags.sm();
        let locs = &self.sema.templ.leading_type_locs[&leading.function];
        let mut state = self.written_used.borrow_mut();
        for (i, &at) in locs.iter().enumerate().skip(state.leading_floor) {
            if token_cmp(sm, at, end).is_gt() {
                break;
            }
            if !token_cmp(sm, at, begin).is_lt() {
                state.leading_floor = i + 1;
            }
        }
    }

    /// The written occurrence of the dependent type `q` that `loc` (its
    /// §5.8 location, or the anchor where those are off: an alias
    /// template's aliased type) stands for: the key of its pattern node
    /// in the written-reference table (spec/ast.md §18.9.4).
    pub(crate) fn pattern_loc(&self, q: QualType, loc: Loc) -> Loc {
        if self.written_locs { loc } else { self.occurrence(WrittenKey::Type(q), loc, true) }
    }

    /// The dependent type `q`, written at `loc`, named `entity` (found
    /// as `found`) after the substituted qualifier `nns`: its
    /// per-specialization entry (spec/ast.md §18.9.4; one branch while
    /// nothing is recorded).
    #[inline]
    pub(crate) fn note_spec_type(
        &mut self,
        q: QualType,
        loc: Loc,
        entity: Option<DeclId>,
        found: Option<DeclId>,
        nns: Option<NnsId>,
        naming: Option<DeclId>,
    ) {
        if self.sema.ast.written_refs.has_pattern_nodes()
            || self.leading_occurrences.is_some()
                && self.sema.ast.written_refs.records_pattern_nodes()
        {
            let at = self.pattern_loc(q, loc);
            // An occurrence chosen by distance may be another one than
            // the one substituted: a miss, never a row there.
            if self.guessed(at) {
                if entity.is_some() || !self.sema.inst.stack.is_sfinae() {
                    self.sema.note_written_spec_miss(at, entity.is_some());
                } else {
                    self.sema.note_failed_sfinae_lookup_miss(at);
                }
                return;
            }
            self.written_used.borrow_mut().rowed = true;
            let node = PatternNode::Type(q.without_quals(), at);
            let relooked = self.relooked_name == Some(q.without_quals());
            self.sema.note_written_spec_node(node, entity, found, nns, naming, relooked);
        }
    }

    /// Records a post-lookup failure position (such as an access error) on the
    /// active failed-attempt key scope for the dependent type `q` at `loc`.
    #[inline]
    pub(crate) fn note_spec_type_failure(&mut self, q: QualType, loc: Loc) {
        if self.pack.found.is_none() && self.sema.ast.written_refs.has_pattern_nodes() {
            let at = self.pattern_loc(q, loc);
            if !self.guessed(at)
                && let Some(w) = self
                    .sema
                    .ast
                    .written_refs
                    .pattern_entry(PatternNode::Type(q.without_quals(), at))
            {
                self.sema.note_written_attempt_failure(w);
            }
        }
    }

    /// The written occurrence of the dependent template name `n` that
    /// anchor `loc` stands for ([`Self::pattern_loc`]'s for a template
    /// name).
    pub(crate) fn template_name_loc(&self, n: TemplateNameId, loc: Loc) -> Loc {
        let key = WrittenKey::Template(n);
        if self.written_locs { self.written(key, loc) } else { self.occurrence(key, loc, false) }
    }

    /// The dependent template name `n` (`nns::template name`, a template
    /// template argument), substituted at anchor `loc`, names the member
    /// template `d` (found as `found`) of the class `naming` after the
    /// substituted qualifier `nns`: its per-specialization entry
    /// (spec/ast.md §18.9.4, WP-3919). Only a name written as such (its
    /// written locations recorded) has an entry: one the substituter made
    /// up (a member template of the current instantiation) has none, and
    /// is no miss.
    pub(crate) fn note_spec_template_name(
        &mut self,
        n: TemplateNameId,
        loc: Loc,
        d: DeclId,
        found: Option<DeclId>,
        (nns, naming): (NnsId, DeclId),
    ) {
        if self.sema.ast.written_refs.has_pattern_nodes()
            && self.sema.templ.written_locs.contains_key(&WrittenKey::Template(n))
        {
            let at = self.template_name_loc(n, loc);
            // Chosen by distance: a miss, never a row there.
            if self.guessed(at) {
                self.sema.note_written_spec_miss(at, true);
                return;
            }
            let node = PatternNode::Template(n, at);
            self.sema.note_written_spec_node(node, Some(d), found, Some(nns), Some(naming), false);
        }
    }

    /// Records a post-lookup failure position (such as an access error) on the
    /// active failed-attempt key scope for dependent template name `n` at `loc`.
    #[inline]
    pub(crate) fn note_spec_template_name_failure(&mut self, n: TemplateNameId, loc: Loc) {
        if self.pack.found.is_none()
            && self.sema.ast.written_refs.has_pattern_nodes()
            && self.sema.templ.written_locs.contains_key(&WrittenKey::Template(n))
        {
            let at = self.template_name_loc(n, loc);
            if !self.guessed(at)
                && let Some(w) =
                    self.sema.ast.written_refs.pattern_entry(PatternNode::Template(n, at))
            {
                self.sema.note_written_attempt_failure(w);
            }
        }
    }

    /// The dependent template name `n`, substituted at anchor `loc`, was
    /// rebuilt as `r`, still dependent (a member template's template
    /// template parameter default substituted with its class's
    /// arguments): `r` is written where `n` was and its node stands for
    /// `n`'s entry ([`Self::rebuilt_still_dependent`]'s for a template
    /// name).
    fn rebuilt_template_name(
        &mut self,
        n: TemplateNameId,
        loc: Loc,
        r: TemplateNameId,
        nns: NnsId,
        carry_mark: crate::written_specs::CarryLookupMark,
    ) {
        if !self.sema.templ.written_locs.contains_key(&WrittenKey::Template(n)) {
            return;
        }
        if r == n && !self.sema.ast.written_refs.has_pattern_nodes() {
            return;
        }
        let at = self.template_name_loc(n, loc);
        if r != n {
            let v = self.sema.templ.written_locs.entry(WrittenKey::Template(r)).or_default();
            let i = v.partition_point(|&l| l < at);
            if v.get(i) != Some(&at) {
                v.insert(i, at);
            }
        }
        // A guessed occurrence stands for no entry: the instantiation that
        // resolves it then finds no node, a miss.
        if self.guessed(at) {
            return;
        }
        let old = PatternNode::Template(n, at);
        let Some(w) = self.sema.ast.written_refs.pattern_entry(old) else {
            return;
        };
        let new = PatternNode::Template(r, at);
        if r != n {
            self.sema.ast.written_refs.note_pattern_node(new, w);
        }
        let key = if self.sema.ast.written_refs.subst_keys_on() {
            let key = self.sema.written_row_keys_still_dependent(w, Some(old)).key;
            self.sema.note_keyed_still_dependent(w, key, old, new);
            key
        } else {
            None
        };
        self.sema.note_written_spec_still_dependent_nns(w, key, Some(nns));
        let kept = self.sema.finish_still_dependent_carry(w, carry_mark);
        self.sema.finish_carry_node(carry_mark, kept);
    }

    /// Whether the dependent type `q` substituted at anchor `loc` has a
    /// pattern node (spec/ast.md §18.9.4).
    pub(crate) fn has_spec_type_node(&self, q: QualType, loc: Loc) -> bool {
        self.sema.ast.written_refs.has_pattern_nodes() && {
            let at = self.pattern_loc(q, loc);
            self.sema
                .ast
                .written_refs
                .pattern_entry(PatternNode::Type(q.without_quals(), at))
                .is_some()
        }
    }

    /// The pattern node of the dependent type `q` substituted at anchor `loc`.
    /// The occurrence stays the next one: the substitution of `q` takes it.
    pub(crate) fn pattern_type_node(&self, q: QualType, loc: Loc) -> PatternNode {
        let at = self.occurrence(WrittenKey::Type(q), loc, false);
        PatternNode::Type(q.without_quals(), if self.guessed(at) { Loc::INVALID } else { at })
    }

    /// Copies `q`'s pattern node and written location onto an immediately
    /// substituted replacement type `r` (such as a member-rooted dependent
    /// type after resolving its leading qualifier) without emitting a
    /// still-dependent row.
    pub(crate) fn alias_pattern_type(&mut self, q: QualType, loc: Loc, r: QualType) {
        if r == q {
            return;
        }
        let key = WrittenKey::Type(q);
        let at = self.pattern_loc(q, self.written(key, loc));
        if self.guessed(at) {
            return;
        }
        if self.sema.templ.written_locs.contains_key(&key) {
            let v = self.sema.templ.written_locs.entry(WrittenKey::Type(r)).or_default();
            let i = v.partition_point(|&l| l < at);
            if v.get(i) != Some(&at) {
                v.insert(i, at);
            }
        }
        let refs = &mut self.sema.ast.written_refs;
        if let Some(w) = refs.pattern_entry(PatternNode::Type(q.without_quals(), at)) {
            refs.note_pattern_node(PatternNode::Type(r.without_quals(), at), w);
        }
    }

    /// The dependent type `q`, substituted at anchor `loc`, was rebuilt
    /// as `r`, still dependent (a member template's declaration
    /// substituted with its class's arguments, a generic lambda's body
    /// rebuilt by the enclosing instantiation): `r` is written where `q`
    /// was (§5.8; a rebuilt type has no occurrence of its own, and the
    /// instantiation that resolves it substitutes it with an anchor of its
    /// own, the use or the default argument), and stands for `q`'s
    /// pattern node ([`Self::note_spec_still_dependent`]).
    pub(crate) fn rebuilt_still_dependent(
        &mut self,
        q: QualType,
        loc: Loc,
        r: QualType,
        carry_mark: crate::written_specs::CarryLookupMark,
    ) {
        use crate::templ::written::WrittenSide;
        let key = WrittenKey::Type(q);
        let scoped_at = self
            .written_scope
            .filter(|s| s.anchor == loc && !matches!(s.side, WrittenSide::Before))
            .map(|_| self.occurrence(key, loc, true));
        if scoped_at.is_some_and(|at| self.written_guessed.borrow().contains(&at)) {
            return;
        }
        if r != q && self.sema.templ.written_locs.contains_key(&WrittenKey::Type(q)) {
            let at = scoped_at.unwrap_or_else(|| self.written_peek(key, loc));
            let v = self.sema.templ.written_locs.entry(WrittenKey::Type(r)).or_default();
            let i = v.partition_point(|&l| l < at);
            if v.get(i) != Some(&at) {
                v.insert(i, at);
            }
        }
        self.note_spec_still_dependent(q, loc, r, scoped_at, carry_mark);
    }

    /// The dependent type `q`, substituted at anchor `loc`, was rebuilt
    /// as `r`, still dependent (a generic lambda's body rebuilt by the
    /// enclosing template's instantiation): `r`'s node stands for `q`'s
    /// entry in the instantiation that resolves it, which substitutes `r`
    /// at the same anchor (spec/ast.md §18.9.4; one branch while nothing
    /// is recorded).
    #[inline]
    fn note_spec_still_dependent(
        &mut self,
        q: QualType,
        loc: Loc,
        r: QualType,
        scoped_at: Option<Loc>,
        carry_mark: crate::written_specs::CarryLookupMark,
    ) {
        if !self.sema.ast.written_refs.has_pattern_nodes() {
            return;
        }
        let at = scoped_at
            .unwrap_or_else(|| self.pattern_loc(q, self.written_peek(WrittenKey::Type(q), loc)));
        // A guessed occurrence stands for no entry (as a template name's).
        if self.guessed(at) {
            return;
        }
        let old = PatternNode::Type(q.without_quals(), at);
        let Some(w) = self.sema.ast.written_refs.pattern_entry(old) else {
            return;
        };
        let at = scoped_at
            .unwrap_or_else(|| self.pattern_loc(r, self.written_peek(WrittenKey::Type(r), loc)));
        let new = PatternNode::Type(r.without_quals(), at);
        self.sema.ast.written_refs.note_pattern_node(new, w);
        // Its keyed row and expanded mark (spec/ast.md §18.14.2), plus any
        // bound qualifier components resolved during this step (WP-4670 PR 5 F6).
        let key = if self.sema.ast.written_refs.subst_keys_on() {
            let key = self.sema.written_row_keys_still_dependent(w, Some(old)).key;
            self.sema.note_keyed_still_dependent(w, key, old, new);
            key
        } else {
            None
        };
        self.sema.note_written_spec_still_dependent_qualifiers(w, key, r);
        let kept = self.sema.finish_still_dependent_carry(w, carry_mark);
        self.sema.finish_carry_node(carry_mark, kept);
    }

    /// Remembers occurrence `r` of `key`, found for anchor `loc`, when it
    /// was chosen by distance: among several with no written scope
    /// applied to `loc`, or, whatever their number, outside the scope
    /// that applied (its side of its bound has none, so `written_loc_in`
    /// fell back to the nearest one, which another declaration wrote).
    fn note_guess(&self, key: WrittenKey, loc: Loc, r: Loc) {
        use crate::templ::written::WrittenSide;
        let guess = match self.written_scope.filter(|sc| sc.anchor == loc) {
            Some(sc) => {
                r != loc
                    && match sc.side {
                        WrittenSide::Before | WrittenSide::Leading(_) => {
                            if r.is_macro() || sc.bound.is_macro() {
                                crate::templ::written::token_cmp(self.sema.diags.sm(), r, sc.bound)
                                    .is_gt()
                            } else {
                                r > sc.bound
                            }
                        }
                        WrittenSide::After => r < sc.bound,
                        WrittenSide::Expansion { or_nearest, .. } => {
                            or_nearest
                                && crate::templ::written::token_cmp(
                                    self.sema.diags.sm(),
                                    r,
                                    sc.bound,
                                )
                                .is_lt()
                        }
                        WrittenSide::Extent { .. } => !self.in_extent_minus_holes(r, sc),
                    }
            }
            None => self.sema.templ.written_locs.get(&key).is_some_and(|v| v.len() > 1),
        };
        if guess {
            self.written_guessed.borrow_mut().insert(r);
        } else {
            self.unguess(r);
        }
    }

    fn in_extent_minus_holes(&self, at: Loc, sc: crate::templ::written::WrittenScope) -> bool {
        use crate::templ::written::{WrittenSide, token_cmp};
        use std::cmp::Ordering;
        let WrittenSide::Extent { spec_end, begin, .. } = sc.side else { return false };
        let sm = self.sema.diags.sm();
        let in_seg1 = !token_cmp(sm, at, sc.bound).is_lt() && token_cmp(sm, at, spec_end).is_lt();
        let in_seg2 = !token_cmp(sm, at, begin).is_lt() && token_cmp(sm, at, sc.limit).is_lt();
        if !in_seg1 && !in_seg2 {
            return false;
        }
        let state = self.written_used.borrow();
        !state.holes.iter().any(|&(h_lo, h_hi, h_incl)| {
            !token_cmp(sm, at, h_lo).is_lt()
                && match token_cmp(sm, at, h_hi) {
                    Ordering::Less => true,
                    Ordering::Equal => h_incl,
                    Ordering::Greater => false,
                }
        })
    }

    fn extent_next_in_seg(
        &self,
        key: WrittenKey,
        seg_from: Loc,
        seg_from_incl: bool,
        seg_to: Loc,
        holes: &[(Loc, Loc, bool)],
    ) -> Option<Loc> {
        use crate::templ::written::token_cmp;
        use std::cmp::Ordering;
        let sm = self.sema.diags.sm();
        if !token_cmp(sm, seg_from, seg_to).is_lt() {
            return None;
        }
        let mut from = seg_from;
        let mut from_incl = seg_from_incl;
        while let Some(cand) = self.sema.next_written_in(key, from, from_incl, seg_to, false) {
            let mut jump: Option<(Loc, bool)> = None;
            for &(h_lo, h_hi, h_incl) in holes {
                if !token_cmp(sm, cand, h_lo).is_lt() {
                    let inside = match token_cmp(sm, cand, h_hi) {
                        Ordering::Less => true,
                        Ordering::Equal => h_incl,
                        Ordering::Greater => false,
                    };
                    if inside {
                        let better = match jump {
                            None => true,
                            Some((j_hi, j_incl)) => match token_cmp(sm, h_hi, j_hi) {
                                Ordering::Greater => true,
                                Ordering::Equal => h_incl && !j_incl,
                                Ordering::Less => false,
                            },
                        };
                        if better {
                            jump = Some((h_hi, h_incl));
                        }
                    }
                }
            }
            let Some((h_hi, h_incl)) = jump else {
                return Some(cand);
            };
            if !token_cmp(sm, h_hi, seg_to).is_lt() {
                break;
            }
            from = h_hi;
            from_incl = !h_incl;
        }
        None
    }

    /// Next occurrence of `key` after `prev` (or from `sc.bound`) in
    /// `Sigma(D) \ H` = `([bound, spec_end) U [begin, limit)) \ holes` (WP-4477).
    fn extent_next(
        &self,
        key: WrittenKey,
        sc: crate::templ::written::WrittenScope,
        prev: Option<Loc>,
    ) -> Option<Loc> {
        use crate::templ::written::{WrittenSide, token_cmp};
        let WrittenSide::Extent { spec_end, begin, .. } = sc.side else { return None };
        let sm = self.sema.diags.sm();
        let state = self.written_used.borrow();
        let holes = &state.holes;
        match prev {
            None => self
                .extent_next_in_seg(key, sc.bound, true, spec_end, holes)
                .or_else(|| self.extent_next_in_seg(key, begin, true, sc.limit, holes)),
            Some(p) => {
                if token_cmp(sm, p, sc.bound).is_lt() || !token_cmp(sm, p, sc.limit).is_lt() {
                    return None;
                }
                if token_cmp(sm, p, spec_end).is_lt() {
                    self.extent_next_in_seg(key, p, false, spec_end, holes)
                        .or_else(|| self.extent_next_in_seg(key, begin, true, sc.limit, holes))
                } else if !token_cmp(sm, p, begin).is_lt() {
                    self.extent_next_in_seg(key, p, false, sc.limit, holes)
                } else {
                    None
                }
            }
        }
    }

    /// Occurrence `r` was chosen by a written scope: no longer a guess.
    fn unguess(&self, r: Loc) {
        let mut g = self.written_guessed.borrow_mut();
        if !g.is_empty() {
            g.remove(&r);
        }
    }

    /// Whether occurrence `at` was chosen by distance among several
    /// (`written_guessed`); the record is consumed.
    pub(crate) fn guessed(&self, at: Loc) -> bool {
        let g = &self.written_guessed;
        !g.borrow().is_empty() && g.borrow_mut().remove(&at)
    }

    /// I5 backstop: at successful exit of an `Extent` scope that pushed at
    /// least one specialization row, every remaining occurrence of a touched
    /// key in `Sigma(D) \ H` that has a `PatternNode::Type` entry gets a
    /// fail-closed spec-miss (spec/sema-templates.md §5.8, WP-4477).
    fn sweep_unclaimed_extent(&mut self, scope: crate::templ::written::WrittenScope) {
        let mut touched: Vec<(WrittenKey, QualType, Loc)> = self
            .written_used
            .borrow()
            .used
            .iter()
            .filter_map(|(&key, &cursor)| match key {
                WrittenKey::Type(q) => Some((key, q, cursor.at)),
                _ => None,
            })
            .collect();
        touched.sort_unstable_by_key(|&(_, _, at)| at);
        for (key, q, mut cur) in touched {
            let base = q.without_quals();
            while let Some(at) = self.extent_next(key, scope, Some(cur)) {
                cur = at;
                if self.sema.ast.written_refs.pattern_entry(PatternNode::Type(base, at)).is_some() {
                    self.sema.note_written_spec_miss(at, true);
                }
            }
        }
    }

    /// The occurrences the current *after* scope has used, when it has
    /// used any: a pack expansion substitutes its pattern once per
    /// element, and each element starts from the same occurrences
    /// ([`Self::written_restore`]).
    pub(crate) fn written_snapshot(&self) -> Option<WrittenState> {
        let used = self.written_used.borrow();
        (!used.used.is_empty() || used.leading_floor != 0 || !used.holes.is_empty() || used.rowed)
            .then(|| used.clone())
    }

    /// Restores the occurrences [`Self::written_snapshot`] saved.
    pub(crate) fn written_restore(&self, saved: Option<&WrittenState>) {
        let mut used = self.written_used.borrow_mut();
        let was_rowed = used.rowed;
        if let Some(s) = saved {
            s.clone_into(&mut used);
            used.rowed |= was_rowed;
        } else {
            used.used.clear();
            used.leading_floor = 0;
            used.holes.clear();
            used.rowed = was_rowed;
        }
    }

    /// The last occurrence the current *after* scope has used, if any
    /// ([`Self::written_used`]): where the next written construct's
    /// occurrences begin.
    pub(crate) fn written_mark(&self) -> Option<Loc> {
        self.written_used.borrow().used.values().map(|cursor| cursor.at).max()
    }

    /// [`Self::written`] without remembering the occurrence it returns.
    fn written_peek(&self, key: WrittenKey, loc: Loc) -> Loc {
        self.written_at(key, loc, false)
    }

    /// Where the dependent entity `key` was written nearest to `loc`
    /// ([`Substituter::written_locs`]). Under an *after* scope, each
    /// substitution of the same dependent type takes the next occurrence
    /// (types are substituted in written order: a leading return type,
    /// then the parameters). Only types advance: a nested-name-specifier
    /// is looked up more than once per occurrence.
    pub(crate) fn written(&self, key: WrittenKey, loc: Loc) -> Loc {
        self.written_at(key, loc, true)
    }

    fn written_at(&self, key: WrittenKey, loc: Loc, remember: bool) -> Loc {
        if !self.written_locs {
            return loc;
        }
        self.occurrence(key, loc, remember)
    }

    /// The written occurrence of `key` that a substitution at anchor
    /// `loc` stands for: by the written scope when it applies (§5.8),
    /// else the nearest one. Unlike [`Self::written`] it is found when
    /// diagnostics do not use written locations (an alias template's
    /// aliased type), for the per-specialization table (spec/ast.md
    /// §18.9.4).
    fn occurrence(&self, key: WrittenKey, loc: Loc, remember: bool) -> Loc {
        use crate::templ::written::WrittenSide;
        if self.written_scope.is_some_and(|scope| {
            // Expansion and Extent scopes compare positions independently of raw locations.
            !matches!(scope.side, WrittenSide::Expansion { .. } | WrittenSide::Extent { .. })
                && scope.anchor == loc
                && scope.limit.is_valid()
                && scope.bound > scope.limit
        }) {
            self.written_guessed.borrow_mut().insert(loc);
            return loc;
        }
        if let Some(leading) = &self.leading_occurrences
            && self.written_scope.is_some_and(|scope| scope.anchor == loc)
            && let WrittenKey::Type(ty) = key
        {
            return self.leading_occurrence(
                leading,
                WrittenKey::Type(ty.without_quals()),
                loc,
                remember,
            );
        }
        if let Some(sc) = self
            .written_scope
            .filter(|sc| matches!(sc.side, WrittenSide::Extent { .. }) && sc.anchor == loc)
        {
            return self.extent_occurrence(key, loc, sc, remember);
        }
        let Some(sc) = self.written_scope.filter(|sc| {
            matches!(sc.side, WrittenSide::After | WrittenSide::Expansion { .. })
                && sc.anchor == loc
                && matches!(key, WrittenKey::Type(_))
        }) else {
            let r = self.sema.written_loc_in(key, loc, self.written_scope);
            if matches!(key, WrittenKey::Type(_) | WrittenKey::Template(_))
                && self.sema.ast.written_refs.has_pattern_nodes()
            {
                self.note_guess(key, loc, r);
            }
            return r;
        };
        let prev = self.written_used.borrow().used.get(&key).map(|cursor| cursor.at);
        let found = if let Some(p) = prev {
            let l = if matches!(sc.side, WrittenSide::Expansion { .. }) {
                let l = self.sema.written_loc_in_expansion(key, sc, Some(p));
                if self.in_partial_head && sc.limit.is_valid() && remember && l == loc {
                    self.written_guessed.borrow_mut().insert(loc);
                    return loc;
                }
                l
            } else {
                let next = crate::templ::written::WrittenScope { bound: p.with_offset(1), ..sc };
                let l = self.sema.written_loc_in(key, loc, Some(next));
                if self.in_partial_head
                    && sc.limit.is_valid()
                    && remember
                    && (l < next.bound || l > sc.limit)
                {
                    self.written_guessed.borrow_mut().insert(loc);
                    return loc;
                }
                l
            };
            // None after the previous one: it stays.
            let advances =
                if matches!(sc.side, WrittenSide::Expansion { .. }) { l != loc } else { l > p };
            let l = if advances { l } else { p };
            self.unguess(l);
            l
        } else {
            let r = self.sema.written_loc_in(key, loc, Some(sc));
            if self.sema.ast.written_refs.has_pattern_nodes() {
                self.note_guess(key, loc, r);
            }
            r
        };
        if remember {
            self.written_used.borrow_mut().used.insert(key, WrittenCursor { at: found, next: 0 });
        }
        found
    }

    fn extent_occurrence(
        &self,
        key: WrittenKey,
        loc: Loc,
        sc: crate::templ::written::WrittenScope,
        remember: bool,
    ) -> Loc {
        use crate::templ::written::WrittenSide;
        if matches!(key, WrittenKey::Type(_)) {
            let prev = self.written_used.borrow().used.get(&key).map(|cursor| cursor.at);
            if let Some(at) = self.extent_next(key, sc, prev) {
                self.unguess(at);
                if remember {
                    self.written_used.borrow_mut().used.insert(key, WrittenCursor { at, next: 0 });
                }
                return at;
            }
            let fallback = crate::templ::written::WrittenScope {
                side: WrittenSide::After,
                limit: Loc::INVALID,
                ..sc
            };
            let found = if let Some(p) = prev {
                let next =
                    crate::templ::written::WrittenScope { bound: p.with_offset(1), ..fallback };
                let l = self.sema.written_loc_in(key, loc, Some(next));
                if l > p { l } else { p }
            } else {
                self.sema.written_loc_in(key, loc, Some(fallback))
            };
            if remember {
                self.written_used
                    .borrow_mut()
                    .used
                    .insert(key, WrittenCursor { at: found, next: 0 });
            }
            if self.in_extent_minus_holes(found, sc) {
                self.unguess(found);
            } else {
                self.written_guessed.borrow_mut().insert(found);
            }
            return found;
        }
        if let Some(at) = self.extent_next(key, sc, None) {
            self.unguess(at);
            return at;
        }
        let fallback = crate::templ::written::WrittenScope {
            side: WrittenSide::After,
            limit: Loc::INVALID,
            ..sc
        };
        let r = self.sema.written_loc_in(key, loc, Some(fallback));
        if matches!(key, WrittenKey::Template(_)) && self.sema.ast.written_refs.has_pattern_nodes()
        {
            if self.in_extent_minus_holes(r, sc) {
                self.unguess(r);
            } else {
                self.written_guessed.borrow_mut().insert(r);
            }
        }
        r
    }

    fn leading_occurrence(
        &self,
        leading: &LeadingOccurrences,
        key: WrittenKey,
        anchor: Loc,
        remember: bool,
    ) -> Loc {
        let scoped = &self.sema.templ.leading_type_locs[&leading.function];
        let start = {
            let state = self.written_used.borrow();
            state.used.get(&key).map_or(state.leading_floor, |c| c.next.max(state.leading_floor))
        };
        let next = self.sema.templ.written_locs.get(&key).and_then(|locs| {
            let split = start + locs.len().min(scoped.len() - start);
            if let Some(offset) =
                scoped[start..split].iter().position(|at| locs.binary_search(at).is_ok())
            {
                return Some(start + offset);
            }
            // The nearest candidate is usually nearby with repeated
            // types. Otherwise search the type's locations if shorter.
            if split == scoped.len() {
                return None;
            }
            locs.iter()
                .filter_map(|at| leading.positions.get(at))
                .copied()
                .filter(|&index| index >= split)
                .min()
        });
        if let Some(index) = next {
            let at = scoped[index];
            if remember {
                self.written_used
                    .borrow_mut()
                    .used
                    .insert(key, WrittenCursor { at, next: index + 1 });
            }
            self.unguess(at);
            return at;
        }
        // A location outside this specifier can supply a diagnostic
        // position, but cannot stand for a written lookup in it.
        self.written_guessed.borrow_mut().insert(anchor);
        anchor
    }

    /// Records that the pattern context `pattern` is instantiated as
    /// `inst` (member lookups through it go to `inst`'s member map).
    pub fn map_context(&mut self, pattern: DeclId, inst: DeclId) {
        self.pairs.push((pattern, inst));
    }

    /// Records pattern contexts and their instantiations, innermost first
    /// (as [`Sema::inst_context_pairs`] lists them); a pattern's first
    /// declaration maps too.
    pub(crate) fn map_contexts(&mut self, pairs: &[(DeclId, DeclId)]) {
        for &(p, x) in pairs.iter().rev() {
            self.map_context(p, x);
            let first = self.sema.ast.first(p);
            if first != p {
                self.map_context(first, x);
            }
        }
    }

    /// Reports `feature` as not yet implemented and fails.
    /// The stack guard's check at a substitution step (P4 (c)): a
    /// failure, after the fatal error, when the stack is nearly
    /// exhausted. `loc` is computed only then.
    #[inline]
    pub(crate) fn check_stack(&self, loc: impl FnOnce(&Self) -> Loc) -> SubstResult<()> {
        if !self.sema.stack_exhausted() && !self.sema.stack_low() {
            return Ok(());
        }
        let _ = self.sema.stack_ok(crate::stack_guard::StackPhase::Instantiation, loc(self));
        Err(SubstFail)
    }

    /// What template parameter `(depth, index)` becomes.
    pub(crate) fn lookup(&self, depth: u16, index: u16) -> ArgLookup {
        if let Some((lo, hi)) = self.unsubst_range
            && depth >= lo
            && depth < hi
        {
            return ArgLookup::Retain(0x7fffu16.saturating_sub(hi - depth));
        }
        let types = &self.sema.ast.types;
        self.args.lookup(depth, index, |l, i| types.args(l).get(i).copied())
    }

    /// The associated declaration of level `depth` (the
    /// `SubstTemplateTypeParmType` sugar records it).
    pub(crate) fn assoc(&self, depth: u16) -> Option<DeclId> {
        self.args.level(depth).map(|l| l.assoc)
    }

    /// The element of a pack argument for the current pack index (§7.2);
    /// `a` itself when it is not a pack. `parm` names the parameter in
    /// the length-mismatch diagnostic.
    pub(crate) fn element(
        &mut self,
        a: TemplateArg,
        parm: Option<DeclId>,
        loc: Loc,
    ) -> SubstResult<TemplateArg> {
        self.pack_element(a, |s| s.parm_pack_name(parm), loc)
    }

    /// Template parameter pack `parm` as the length-mismatch diagnostic
    /// names it.
    pub(crate) fn parm_pack_name(&self, parm: Option<DeclId>) -> crate::templ::pack::PackName {
        use crate::templ::pack::PackName;
        match parm {
            Some(d) => PackName {
                name: self.sema.decl_name(d),
                depth: self.sema.ast.template_parm(d).map(|i| i.depth),
                outer: false,
                partial: self.partial_pack.is_some()
                    && self.sema.ast.template_parm(d).map(|i| (i.depth, i.index))
                        == self.partial_pack,
            },
            None => PackName::default(),
        }
    }

    /// Substitutes into one template argument (§5.3).
    pub fn template_arg(&mut self, a: TemplateArg, loc: Loc) -> SubstResult<TemplateArg> {
        let flags = self.sema.ast.types.arg_flags(a);
        if !flags.intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK) {
            // An expression naming a template-local declaration
            // (`ExprDeps::LOCAL`) is not dependent, but it names the
            // specialization's own declaration: rebuilt, as in a body.
            match a.view() {
                ArgView::Expr { expr, .. } if self.needs_rebuild(expr) => {
                    return self.expr_template_arg(expr);
                }
                ArgView::Profile(p) => {
                    if let Some(e) = self.sema.ast.types.profile_expr(p)
                        && self.needs_rebuild(e)
                    {
                        return self.expr_template_arg(e);
                    }
                }
                _ => {}
            }
            // A kept expression argument still odr-uses what it names in
            // the instantiation (`s.template f<&C::g>()` in a generic
            // lambda converted `&C::g` in a dependent context; clang's
            // `TransformDeclRefExpr` marks a kept node referenced).
            // Template arguments are manifestly constant-evaluated, so
            // marking them must not queue pending immediate-function refs
            // outside an enclosing full-expression.
            if let ArgView::Expr { expr, .. } = a.view() {
                self.sema.enter_constant_evaluated();
                self.sema.mark_shared_expr_referenced(expr);
                self.sema.exit_constant_evaluated(None);
            }
            // A canonical non-dependent expression argument (the `2` of a
            // dependent `Arr<T, 2>` in a conversion-function-id's
            // canonical type, [temp.dep.expr]/3): its first expression
            // stands for it, to be converted against the parameter when
            // the specialization is formed again (WP-1126).
            if let ArgView::Profile(p) = a.view()
                && let Some(e) = self.sema.ast.types.profile_expr(p)
            {
                self.sema.enter_constant_evaluated();
                self.sema.mark_shared_expr_referenced(e);
                self.sema.exit_constant_evaluated(None);
                return Ok(self.sema.ast.builder().template_arg_expr(e));
            }
            return Ok(a);
        }
        match a.view() {
            ArgView::Type(t) => Ok(TemplateArg::ty(self.ty(t, loc)?)),
            ArgView::Expr { expr, .. } => self.expr_template_arg(expr),
            ArgView::Template(n) => Ok(TemplateArg::template(self.template_name(n, loc)?)),
            // A converted argument pack (a partial specialization's
            // `<U>` against `class... Up` is the pack `{U}`): its
            // elements, expansions expanded (§7.2).
            ArgView::Pack(l) => Ok(TemplateArg::pack(self.args(l, loc)?)),
            // A canonical value-dependent argument: its first expression
            // stands for it (an implicit deduction guide's, WP-134); one
            // naming a pack is rebuilt as `expr` rebuilds an expansion.
            ArgView::Profile(p) => {
                let e = self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?;
                let e = self.constant_operand(e)?;
                Ok(self.sema.ast.builder().template_arg_expr(e))
            }
            // `TT...` met outside an argument list being expanded
            // (`args` expands it in place): the pattern is substituted
            // with its substituted packs kept and the expansion rebuilt,
            // to be expanded by the list it ends up in (clang's
            // `TransformTemplateArgument` of a `TemplateExpansion`).
            ArgView::TemplateExpansion { name, num_expansions } => {
                let n = self.kept_pack_pattern(|s| s.template_name(name, loc))?;
                Ok(TemplateArg::template_expansion(n, num_expansions))
            }
            ArgView::Null | ArgView::Value { .. } => Ok(a),
        }
    }

    /// Substitutes into the expression template argument `expr` (§5.3).
    fn expr_template_arg(&mut self, expr: kiln_ast::ExprId) -> SubstResult<TemplateArg> {
        // A constant-expression ([temp.arg.nontype]/1), a
        // full-expression of its own converted later: its
        // temporaries end with it, and the enclosing
        // full-expression's cleanups stay pending
        // (spec/sema-class.md §5.3).
        // Manifestly constant-evaluated as where it was written
        // ([expr.const]/22, [temp.arg.nontype]/1): an immediate
        // invocation in it is part of the one constant
        // expression, not one of its own (`use<parameters_of(
        // ^^f<N>)[0]>()`: the vector is not a result of it).
        // Evaluated even inside an unevaluated operand
        // (`sizeof(f<(T(), 0)>())`, [expr.context]/1; clang's
        // `ConstantEvaluated` context). A template-argument for
        // the lambda rules (WP-1671).
        let saved = self.sema.enter_template_argument();
        let e = self.constant_operand(expr);
        self.sema.exit_template_argument(saved);
        Ok(self.sema.ast.builder().template_arg_expr(e?))
    }

    /// Substitutes into constant-expression `expr`: manifestly
    /// constant-evaluated and potentially evaluated
    /// (`Sema::enter_constant_expression`), a full-expression of its own
    /// whose temporaries end with it.
    pub(crate) fn constant_operand(
        &mut self,
        expr: kiln_ast::ExprId,
    ) -> SubstResult<kiln_ast::ExprId> {
        let unevaluated = self.sema.enter_constant_expression();
        let e = self.expr(expr);
        self.sema.exit_constant_expression(e.as_ref().ok().copied(), unevaluated);
        e
    }

    /// Substitutes and expands pack expressions in a manifestly
    /// constant-evaluated context (`alignas(expr...)`, priority attributes).
    pub(crate) fn constant_expand_exprs(
        &mut self,
        exprs: &[kiln_ast::ExprId],
    ) -> SubstResult<Vec<kiln_ast::ExprId>> {
        let unevaluated = self.sema.enter_constant_expression();
        let es = self.expand_exprs(exprs);
        self.sema.exit_constant_expression(None, unevaluated);
        es
    }

    /// Substitutes into an argument list, expanding pack expansions
    /// (§7.2).
    pub fn args(&mut self, l: ArgListId, loc: Loc) -> SubstResult<ArgListId> {
        // The list is read in place (the arena only grows) and copied only
        // from its first changed argument on (WP-657).
        let n = self.sema.ast.types.args(l).len();
        let mut out: Option<Vec<TemplateArg>> = None;
        for i in 0..n {
            let a = self.sema.ast.types.args(l)[i];
            let prefix = |s: &Self| {
                let mut v = Vec::with_capacity(n);
                v.extend_from_slice(&s.sema.ast.types.args(l)[..i]);
                v
            };
            if let Some(x) = self.expand_arg(a, loc)? {
                out.get_or_insert_with(|| prefix(self)).extend(x);
                continue;
            }
            // A written non-dependent overload set resolved against a
            // dependent parameter's type, or named through a templated
            // class, is formed again (WP-5109); a template parameter's
            // default is not (its entry is patched by its first use,
            // spec/ast.md §18.16.1).
            let b = match a.view() {
                ArgView::Expr { expr, .. } if self.rebuilds_shared_overload_set(expr) => {
                    self.expr_template_arg(expr)?
                }
                _ => self.template_arg(a, loc)?,
            };
            if let Some(o) = out.as_mut() {
                o.push(b);
            } else if b != a {
                let mut v = prefix(self);
                v.push(b);
                out = Some(v);
            }
        }
        Ok(match out {
            Some(v) => self.sema.ast.types.arg_list(&v),
            None => l,
        })
    }

    /// Expands template argument `a` when it is a pack expansion (`T...`,
    /// `v...`, `TT...`): its elements, or the expansion rebuilt when it
    /// cannot be expanded yet. `None` when `a` is not an expansion.
    pub(crate) fn expand_arg(
        &mut self,
        a: TemplateArg,
        loc: Loc,
    ) -> SubstResult<Option<Vec<TemplateArg>>> {
        use crate::templ::pack::{Expansion, expr_pattern, type_pattern};
        // A canonical argument that is an expansion (`I...` in an implicit
        // deduction guide's canonical signature): its first expression
        // stands for it, as in `template_arg`.
        let a = match a.view() {
            ArgView::Profile(p) => match self.sema.ast.types.profile_expr(p) {
                Some(e) if expr_pattern(self.sema, e).is_some() => {
                    self.sema.ast.builder().template_arg_expr(e)
                }
                _ => return Ok(None),
            },
            _ => a,
        };
        let r = match a.view() {
            ArgView::Type(q) => {
                let Some(p) = type_pattern(self.sema, q) else { return Ok(None) };
                self.pack.cut_reason = SkipReason::PackElement;
                match self.expand_type_pattern(p, loc, None, true, |s| s.element_ty(p, loc))? {
                    Expansion::Elements(v) => {
                        let rw = self.take_rewrap();
                        v.into_iter()
                            .enumerate()
                            .map(|(k, t)| {
                                TemplateArg::ty(if rw.get(k) == Some(&true) {
                                    self.sema.ast.types.pack_expansion(t, None)
                                } else {
                                    t
                                })
                            })
                            .collect()
                    }
                    Expansion::Unexpanded(t) => {
                        vec![TemplateArg::ty(self.sema.ast.types.pack_expansion(t, None))]
                    }
                }
            }
            ArgView::Expr { expr, .. } => {
                let Some(p) = expr_pattern(self.sema, expr) else { return Ok(None) };
                // `element_expr`: an element that still names a pack of a
                // level not substituted (`B<P<Ts, Us>::value...>` in a
                // member template, only `Ts` known) keeps the expansion
                // (§7.2).
                // Each element is a constant-expression, as in
                // `template_arg`.
                let saved = self.sema.enter_template_argument();
                let unevaluated = self.sema.enter_constant_expression();
                self.pack.cut_reason = SkipReason::PackElement;
                let r = self.expand_expr_pattern(p, None, true, |s| s.element_expr(p));
                self.sema.exit_constant_expression(None, unevaluated);
                self.sema.exit_template_argument(saved);
                match r? {
                    Expansion::Elements(v) => {
                        let rw = self.take_rewrap();
                        v.into_iter()
                            .enumerate()
                            .map(|(k, e)| {
                                let e = if rw.get(k) == Some(&true) {
                                    self.sema.act_pack_expansion(e, loc)
                                } else {
                                    e
                                };
                                self.sema.ast.builder().template_arg_expr(e)
                            })
                            .collect()
                    }
                    Expansion::Unexpanded(e) => {
                        let x = self.sema.act_pack_expansion(e, loc);
                        vec![self.sema.ast.builder().template_arg_expr(x)]
                    }
                }
            }
            ArgView::TemplateExpansion { name, .. } => {
                let pats = [crate::templ::pack_empty::PackPattern::TemplateName(name, loc)];
                match self.expand_patterns(&pats, None, true, |s| s.template_name(name, loc))? {
                    Expansion::Elements(v) => {
                        let rw = self.take_rewrap();
                        v.into_iter()
                            .enumerate()
                            .map(|(k, n)| {
                                if rw.get(k) == Some(&true) {
                                    TemplateArg::template_expansion(n, None)
                                } else {
                                    TemplateArg::template(n)
                                }
                            })
                            .collect()
                    }
                    Expansion::Unexpanded(n) => vec![TemplateArg::template_expansion(n, None)],
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(r))
    }

    /// The qualifier of the argument template template parameter name `n`
    /// is replaced by, when that argument is a qualified template name
    /// not written with `template` (`X<int>::apply` kept as first written
    /// on a specialization, clang 22): clang 22 prints the substituted
    /// template-id with it (`'X<int>::apply<int>'`).
    pub(crate) fn ttp_arg_qualifier(&mut self, n: TemplateNameId, loc: Loc) -> Option<NnsId> {
        let TemplateName::TemplateTemplateParm { depth, index, .. } =
            self.sema.ast.types.template_name_view(n)
        else {
            return None;
        };
        let ArgLookup::Arg(a) = self.lookup(depth as u16, index as u16) else { return None };
        // A pack kept by a partially substituted expansion (§7.2) has no
        // single argument yet.
        if self.pack_index.is_none() && matches!(a.view(), ArgView::Pack(_)) {
            return None;
        }
        let ArgView::Template(t) = self.element(a, None, loc).ok()?.view() else { return None };
        match self.sema.ast.types.template_name_view(t) {
            TemplateName::Qualified { nns, .. } => Some(nns),
            _ => None,
        }
    }

    /// A template template parameter pack argument `a` kept by a
    /// partially substituted expansion (§7.2): the template name
    /// `SubstTemplateTemplateParmPack` (WP-1359).
    fn kept_ttp_pack(
        &mut self,
        a: TemplateArg,
        decl: Option<DeclId>,
        depth: u16,
        index: u32,
        loc: Loc,
    ) -> SubstResult<TemplateNameId> {
        let ArgView::Pack(l) = a.view() else { return Err(SubstFail) };
        let len = self.sema.ast.types.args(l).len();
        self.sweep_kept(len, |s| s.parm_pack_name(decl), loc)?;
        let associated = self.assoc(depth).ok_or(SubstFail)?;
        Ok(self.sema.ast.types.template_name(TemplateName::SubstTemplateTemplateParmPack {
            associated,
            index,
            args: l,
        }))
    }

    /// Kept template template parameter pack `n` (pack `args`): its
    /// element for the current index; itself while another partial
    /// expansion is rebuilt.
    fn subst_ttp_pack_name(
        &mut self,
        n: TemplateNameId,
        args: ArgListId,
        loc: Loc,
    ) -> SubstResult<TemplateNameId> {
        let len = self.sema.ast.types.args(args).len();
        if self.pack.keep && self.pack_index.is_none() {
            self.sweep_kept(len, |_| crate::templ::pack::PackName::outer(), loc)?;
            return Ok(n);
        }
        let len = u32::try_from(len).unwrap_or(u32::MAX);
        let i = self.pack_reached(len, |_| crate::templ::pack::PackName::outer(), loc)?;
        match self.sema.ast.types.args(args)[i as usize].view() {
            ArgView::Template(t) => Ok(match self.sema.ast.types.template_name_view(t) {
                TemplateName::Qualified { underlying, .. } => underlying,
                _ => t,
            }),
            _ => Err(SubstFail),
        }
    }

    /// A template template parameter of a member template ([temp.mem])
    /// whose level is retained at depth `nd`: that of the redeclared head,
    /// one level shallower, redeclared now when this substitution keeps
    /// its head by depth only (a member friend's, [temp.friend]/5; see
    /// `nttp_ref`). The canonical form has no declaration: it moves to the
    /// new depth.
    fn retained_ttp_name(
        &mut self,
        n: TemplateNameId,
        nd: u16,
        loc: Loc,
    ) -> SubstResult<TemplateNameId> {
        match self.sema.ast.types.template_name_view(n) {
            TemplateName::TemplateTemplateParm { decl, .. } => {
                let mut np = self.find_instantiated_decl(decl, loc)?;
                if np == decl {
                    np = self.subst_template_parm(decl, nd, false)?;
                }
                Ok(self.sema.template_name_for(np))
            }
            TemplateName::CanonTemplateTemplateParm { index, pack, .. } => {
                Ok(self.sema.ast.types.template_name(TemplateName::CanonTemplateTemplateParm {
                    depth: u32::from(nd),
                    index,
                    pack,
                }))
            }
            _ => Err(SubstFail),
        }
    }

    /// Substitutes into a template name (a template template parameter
    /// becomes its argument's template).
    pub fn template_name(&mut self, n: TemplateNameId, loc: Loc) -> SubstResult<TemplateNameId> {
        match self.sema.ast.types.template_name_view(n) {
            TemplateName::TemplateTemplateParm { depth, index, .. }
            | TemplateName::CanonTemplateTemplateParm { depth, index, .. } => {
                let (d, i) = (depth as u16, index as u16);
                let decl = match self.sema.ast.types.template_name_view(n) {
                    TemplateName::TemplateTemplateParm { decl, .. } => Some(decl),
                    _ => None,
                };
                match self.lookup(d, i) {
                    // Rebuilding a partially substituted expansion
                    // (§7.2): a template template parameter pack of an
                    // outer level (`TTs<Us>...` in a member template of
                    // `S<template<class> class... TTs>`) is kept as its
                    // argument pack, expanded in lockstep with the inner
                    // packs later ([temp.variadic]/7).
                    ArgLookup::Arg(a)
                        if self.pack.keep
                            && self.pack_index.is_none()
                            && matches!(a.view(), ArgView::Pack(_)) =>
                    {
                        self.kept_ttp_pack(a, decl, d, index, loc)
                    }
                    ArgLookup::Arg(a) => match self.element(a, decl, loc)?.view() {
                        // clang prints a substituted template template
                        // parameter through its replacement's declaration
                        // (`apply<int>`, not `template apply<int>`): the
                        // qualifier as written belongs to the argument.
                        ArgView::Template(t) => {
                            Ok(match self.sema.ast.types.template_name_view(t) {
                                TemplateName::Qualified { underlying, .. } => underlying,
                                _ => t,
                            })
                        }
                        _ => Err(SubstFail),
                    },
                    ArgLookup::Retain(nd) if nd == d => Ok(n),
                    ArgLookup::Retain(nd) => self.retained_ttp_name(n, nd, loc),
                    ArgLookup::Missing => Err(SubstFail),
                }
            }
            // A substituted template template parameter pack of a
            // partially substituted expansion (§7.2): its element for the
            // current index; it stays while another partial expansion is
            // rebuilt.
            TemplateName::SubstTemplateTemplateParmPack { args, .. } => {
                self.subst_ttp_pack_name(n, args, loc)
            }
            // `[: r :]<args>` with a dependent `r` (P2996 [temp.names]/1):
            // the template the substituted operand designates.
            TemplateName::Splice { expr, .. } => {
                let e = self.constant_operand(expr)?;
                self.sema.splice_template_name(e, true).ok_or(SubstFail)
            }
            TemplateName::SpliceProfile(p) => {
                let e = self.sema.ast.types.profile_expr(p).ok_or(SubstFail)?;
                let e = self.constant_operand(e)?;
                self.sema.splice_template_name(e, true).ok_or(SubstFail)
            }
            TemplateName::DependentIdentifier { nns, name } => {
                self.dependent_template_name(n, nns, name, loc)
            }
            // A member template of a class template names the member of
            // the instantiated class ([temp.mem]).
            TemplateName::Template(d)
                if self.sema.ast.decls.get(d).flags().contains(DeclFlags::DEPENDENT_CTX) =>
            {
                if let Some((nns, name)) = self.dependent_member_nns(d, loc)? {
                    return Ok(self
                        .sema
                        .ast
                        .types
                        .template_name(TemplateName::DependentIdentifier { nns, name }));
                }
                let x = self.find_instantiated_decl(d, loc)?;
                if x == d {
                    return Ok(n);
                }
                Ok(self.sema.template_name_for(x))
            }
            TemplateName::Qualified { nns, template_kw, underlying } => {
                let u = self.template_name(underlying, loc)?;
                let q = self.nns(nns, loc)?;
                if u == underlying && q == nns {
                    return Ok(n);
                }
                Ok(self.sema.ast.types.template_name(TemplateName::Qualified {
                    nns: q,
                    template_kw,
                    underlying: u,
                }))
            }
            _ => Ok(n),
        }
    }

    /// Substitutes a dependent qualified template name `T::template M`.
    fn dependent_template_name(
        &mut self,
        n: TemplateNameId,
        nns: NnsId,
        name: Symbol,
        loc: Loc,
    ) -> SubstResult<TemplateNameId> {
        let carry_mark = self.sema.attempt_carry_mark();
        let saved_nns = self.take_failed_nns();
        let q = match self.nns(nns, loc) {
            Ok(q) => {
                self.failed_nns = saved_nns;
                q
            }
            Err(err) => {
                if self.failed_nns.is_some()
                    && self.pack.found.is_none()
                    && self.sema.ast.written_refs.has_pattern_nodes()
                    && self.sema.templ.written_locs.contains_key(&WrittenKey::Template(n))
                    && !self.sema.written_key_scope().is_some_and(|id| {
                        let s = &self.sema.key_scopes.scopes[id.0 as usize];
                        let k = kiln_ast::written_refs::ScopeRef {
                            index: id.0,
                            serial: s.serial,
                            flags: 0,
                        };
                        self.sema.in_requirement_for_scope(k)
                    })
                {
                    let at = self.template_name_loc(n, loc);
                    if self.guessed(at) {
                        self.failed_nns = saved_nns;
                        self.sema.poison_failed_lookup_prefix();
                    } else {
                        self.flush_failed_nns(PatternNode::Template(n, at), saved_nns);
                    }
                } else {
                    self.failed_nns = saved_nns;
                    self.poison_req_key();
                }
                return Err(err);
            }
        };
        // Still dependent (`decltype(u)::In::template Y` in a
        // generic lambda of the template being instantiated, any
        // dependent component, [temp.dep.type]/6): kept.
        if self.nns_still_dependent(q) {
            let r = self
                .sema
                .ast
                .types
                .template_name(TemplateName::DependentIdentifier { nns: q, name });
            self.rebuilt_template_name(n, loc, r, q, carry_mark);
            return Ok(r);
        }
        let trapped = self.sema.sfinae_errors();
        let d = match self.member_template_named(q, name, loc) {
            Ok(d) => d,
            Err(err) => {
                if self.pack.found.is_none()
                    && self.sema.inst.stack.is_sfinae()
                    && self.sema.ast.written_refs.has_pattern_nodes()
                    && self.sema.templ.written_locs.contains_key(&WrittenKey::Template(n))
                    && !self.sema.written_key_scope().is_some_and(|id| {
                        let s = &self.sema.key_scopes.scopes[id.0 as usize];
                        let k = kiln_ast::written_refs::ScopeRef {
                            index: id.0,
                            serial: s.serial,
                            flags: 0,
                        };
                        self.sema.in_requirement_for_scope(k)
                    })
                {
                    let at = self.template_name_loc(n, loc);
                    if self.guessed(at) {
                        self.sema.note_failed_sfinae_lookup_miss(at);
                    } else {
                        let naming = self.nns_context(q, loc).ok();
                        self.sema.note_written_spec_node(
                            PatternNode::Template(n, at),
                            None,
                            None,
                            Some(q),
                            naming,
                            false,
                        );
                    }
                } else {
                    self.poison_req_key();
                }
                return Err(err);
            }
        };
        let access_failed = self.sema.sfinae_errors() > trapped;
        // Its row (spec/ast.md §18.9.4, WP-3919).
        if self.sema.ast.written_refs.has_pattern_nodes()
            && let Ok(ctx) = self.nns_context(q, loc)
        {
            let shadow = self.sema.written_template_shadow(name, Some(ctx), d);
            self.note_spec_template_name(n, loc, d, shadow, (q, ctx));
            if access_failed {
                self.note_spec_template_name_failure(n, loc);
            }
        }
        self.sema.finish_carry_node(carry_mark, false);
        let underlying = self.sema.template_name_for(d);
        Ok(self.sema.ast.types.template_name(TemplateName::Qualified {
            nns: q,
            template_kw: true,
            underlying,
        }))
    }

    /// Substitutes into a nested-name-specifier (§5.3): the result
    /// names the instantiated context.
    #[allow(
        clippy::too_many_lines,
        reason = "substitutes nested-name-specifier with carried qualifier places"
    )]
    pub fn nns(&mut self, n: NnsId, loc: Loc) -> SubstResult<NnsId> {
        if let Some(qual) = self.ci_rebuild {
            return match self.sema.rebuild_ci_nns_info(n, qual, loc, true, 0) {
                Some(crate::decl::CiNns::Lookup(_, r) | crate::decl::CiNns::Dependent(r)) => Ok(r),
                Some(crate::decl::CiNns::Error) => Err(SubstFail),
                None => Ok(n),
            };
        }
        let flags = self.sema.ast.types.nns_flags(n);
        if !flags.intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK) {
            // `A::y` in the pattern of `A` names the specialization being
            // instantiated: `A<int>::` (clang's `TransformNestedNameSpecifierLoc`
            // over the injected-class-name; printed).
            if let Nns::Type { prefix, ty, template_kw } = self.sema.ast.types.nns_view(n)
                && let Some(pattern) = match self.sema.ast.types.view(ty.ty()) {
                    kiln_ast::types::TypeView::InjectedClassName { pattern, .. }
                    | kiln_ast::types::TypeView::Record(pattern) => Some(pattern),
                    _ => self.sema.ast.types.as_record(ty),
                }
                && let Some(&(_, i)) = self.pairs.iter().rev().find(|p| p.0 == pattern)
            {
                let ty = self.sema.tag_type(i);
                return Ok(self.sema.ast.types.nns(Nns::Type { prefix, ty, template_kw }));
            }
            return Ok(n);
        }
        let v = self.sema.ast.types.nns_view(n);
        let r = match v {
            Nns::Type { prefix, ty, template_kw } => {
                let prefix_entry = self.prev_nns_entry();
                let saved_entry = std::mem::replace(&mut self.nns_qual_entry, prefix_entry);
                let rebuilt_prefix = if let Some(p) = prefix {
                    let res = self.nns(p, loc);
                    self.nns_qual_entry = saved_entry;
                    Some(res?)
                } else {
                    self.nns_qual_entry = saved_entry;
                    None
                };
                if !template_kw
                    && let (Some(orig_p), Some(p)) = (prefix, rebuilt_prefix)
                    && self.sema.nns_is_non_template_type_step(ty)
                    && let Some(step_name) = self.sema.nns_step_ident(n)
                    && !self.nns_still_dependent(p)
                    && {
                        let dn = kiln_ast::names::DeclName::ident(step_name);
                        let orig_p_loc = self.written(WrittenKey::Nns(orig_p), loc);
                        let orig_p_head = self.nns_component_head(orig_p, orig_p_loc);
                        let prefix_place = prefix_entry.and_then(|e| {
                            self.sema.performer_for_pattern_entry(
                                e,
                                orig_p_head,
                                crate::performer::SiteKind::SpecReplay,
                            )
                        });
                        self.sema.nns_traverses_dependent_base_inherited(orig_p, dn)
                            || self
                                .nns_context_with_place(p, orig_p_loc, prefix_place)
                                .ok()
                                .is_some_and(|ctx| {
                                    self.dep_base_inherited_final_class_for(orig_p, dn, ctx)
                                        .is_some()
                                })
                    }
                {
                    // `Small::Sub::` where `Sub` was inherited from a
                    // non-dependent base of a class with a dependent base:
                    // look `Sub` up again in the instantiated class so
                    // non-virtual base ambiguities and `[temp.dep.type]/6`
                    // definition/instantiation lookup changes (including
                    // virtual-base dominance) are diagnosed as ambiguous
                    // (WP-4801).
                    return self.nns_lookup_step(n, orig_p, p, prefix_entry, step_name, loc, true);
                }
                let ty = match self.nns_type_component(n, prefix, ty, rebuilt_prefix, loc) {
                    Ok(t) => t,
                    Err(err) => {
                        if let Some(p) = rebuilt_prefix {
                            self.note_failed_nns_prefix(
                                self.written(WrittenKey::Nns(n), loc),
                                Some(p),
                            );
                        }
                        return Err(err);
                    }
                };
                Nns::Type { prefix: rebuilt_prefix, ty, template_kw }
            }
            Nns::Identifier { prefix, name } => {
                // A member access's leading `name::` (no prefix: found in
                // the object's class, [basic.lookup.qual.general]/2) is
                // resolved by the access against its substituted object
                // (`member_nns`, `member_rooted_type`), which keeps it
                // while the object is dependent: unchanged here.
                let Some(orig) = prefix else { return Ok(n) };
                let prefix_entry = self.prev_nns_entry();
                let saved_entry = std::mem::replace(&mut self.nns_qual_entry, prefix_entry);
                let p_res = self.nns(orig, loc);
                self.nns_qual_entry = saved_entry;
                let p = p_res?;
                if self.nns_still_dependent(p) {
                    // Substituted with dependent arguments: `X::name::`
                    // stays dependent ([temp.dep.type]/6), rebuilt on
                    // the substituted prefix (WP-121).
                    let rebuilt =
                        self.sema.ast.types.nns(Nns::Identifier { prefix: Some(p), name });
                    return Ok(self.rebuilt_still_dependent_nns(n, loc, rebuilt));
                }
                return self.nns_lookup_step(n, orig, p, prefix_entry, name, loc, false);
            }
            // `[: r :]::` (spec/reflection.md §5): the scope the
            // substituted operand designates.
            Nns::Splice(e) => {
                let e = self.constant_operand(e)?;
                let nl = self.written(WrittenKey::Nns(n), loc);
                let (_, m) = self.sema.act_on_nested_name_splice(e, nl, true).ok_or(SubstFail)?;
                return Ok(self.rebuilt_still_dependent_nns(n, loc, m));
            }
            Nns::Namespace { prefix: Some(p), ns } => {
                Nns::Namespace { prefix: Some(self.nns(p, loc)?), ns }
            }
            Nns::NamespaceAlias { prefix: Some(p), alias, ns } => {
                Nns::NamespaceAlias { prefix: Some(self.nns(p, loc)?), alias, ns }
            }
            other => other,
        };
        let rebuilt = self.sema.ast.types.nns(r);
        Ok(self.rebuilt_still_dependent_nns(n, loc, rebuilt))
    }

    /// Substitutes the type component of `Nns::Type` `n`. A member class of a
    /// pattern (`B<T>::In::`) or an `UnresolvedUsingTypename` qualifier (`In::`)
    /// is diagnosed at its own component (§5.8); for `UnresolvedUsing`, resolve
    /// the member directly here so `TypeView::UnresolvedUsing` does not consume
    /// standalone `WrittenKey::Type` locations.
    fn nns_type_component(
        &mut self,
        n: NnsId,
        prefix: Option<NnsId>,
        ty: QualType,
        rebuilt_prefix: Option<NnsId>,
        loc: Loc,
    ) -> SubstResult<QualType> {
        let inner_ty = match self.sema.ast.types.view(ty.ty()) {
            kiln_ast::types::TypeView::Elaborated { nns: None, named, .. } => named,
            _ => ty,
        };
        match self.sema.ast.types.view(inner_ty.ty()) {
            kiln_ast::types::TypeView::Record(_) => {
                self.ty(ty, self.written(WrittenKey::Nns(n), loc))
            }
            kiln_ast::types::TypeView::UnresolvedUsing(d) => {
                let nl = self.written(WrittenKey::Nns(n), loc);
                let i = self.find_instantiated_decl(d, nl)?;
                if i != d {
                    Ok(self.decl_type(i))
                } else if self.sema.kind_of(i) == DeclKind::UnresolvedUsingTypename {
                    // Still dependent: `d`'s enclosing template level is
                    // retained (a member template's default template argument
                    // `In::k` substituted for an in-class use in the enclosing
                    // template; WP-4842), as in `TypeView::UnresolvedUsing`.
                    Ok(ty)
                } else {
                    Err(SubstFail)
                }
            }
            kiln_ast::types::TypeView::DependentTemplateSpecialization { nns, .. } => {
                let shared_prefix = rebuilt_prefix.filter(|_| prefix == Some(nns));
                self.nns_template_ty(ty, loc, shared_prefix)
            }
            _ => self.nns_ty(ty, loc),
        }
    }

    /// Resolves a nested-name-specifier component `name` inside substituted
    /// concrete prefix `p` (whose pattern prefix was `orig_p`), recording
    /// written-ref failure provenance on lookup error. Completion attempts of
    /// the prefix context attach to the place of `prefix_entry`, the prefix's
    /// own written entry (WP-4790).
    #[allow(clippy::too_many_arguments)]
    fn nns_lookup_step(
        &mut self,
        n: NnsId,
        orig_p: NnsId,
        p: NnsId,
        prefix_entry: Option<kiln_ast::written_refs::WrittenRefId>,
        name: Symbol,
        loc: Loc,
        check_def_diff: bool,
    ) -> SubstResult<NnsId> {
        let nl = self.written(WrittenKey::Nns(n), loc);
        let pat_nl =
            if self.written_locs { nl } else { self.occurrence(WrittenKey::Nns(n), loc, false) };
        let orig_p_loc = self.written(WrittenKey::Nns(orig_p), loc);
        let orig_p_head = self.nns_component_head(orig_p, orig_p_loc);
        let prefix_place = prefix_entry.and_then(|e| {
            self.sema.performer_for_pattern_entry(
                e,
                orig_p_head,
                crate::performer::SiteKind::SpecReplay,
            )
        });
        let Ok(ctx) = self.nns_context_with_place(p, orig_p_loc, prefix_place) else {
            self.note_failed_nns(pat_nl, Some(p));
            return Err(SubstFail);
        };
        if check_def_diff {
            let dn = kiln_ast::names::DeclName::ident(name);
            if let Some(pat_class) = self.dep_base_inherited_final_class_for(orig_p, dn, ctx)
                && self.diagnose_dep_base_lookup_changed(pat_class, dn, ctx, dn, nl)
            {
                self.note_failed_nns(pat_nl, Some(p));
                return Err(SubstFail);
            }
        }
        self.sema.key_scopes.last_failed_nns_found = None;
        let trapped = self.sema.sfinae_errors();
        let Some((c, spelled)) = self.sema.act_on_nested_name_spelled(Some(ctx), name, nl) else {
            let found_decl = self.sema.key_scopes.last_failed_nns_found.take();
            self.note_failed_nns_found(pat_nl, Some(p), found_decl);
            return Err(SubstFail);
        };
        if self.sema.sfinae_errors() > trapped && !self.guessed(pat_nl) {
            self.sema.note_written_attempt_failure_at_loc(pat_nl);
        }
        Ok(self.sema.nns_component(Some(p), c, spelled))
    }

    /// Returns the pattern class that `c` was instantiated from, if any
    /// (covering class template specializations, member classes, and local
    /// classes of function templates).
    pub(super) fn pattern_of_inst_class(&self, c: DeclId) -> Option<DeclId> {
        let ast = &self.sema.ast;
        ast.instantiated_from(c)
            .or_else(|| ast.definition(c).and_then(|d| ast.instantiated_from(d)))
            .or_else(|| {
                ast.spec_info(c).and_then(|(_, s)| self.sema.pattern_of(s.from).or(Some(s.from)))
            })
    }

    /// True iff `inst_ctx` was instantiated from `pat` AND `inst_ctx` (or a
    /// class instantiated from `pat`) is `self.sema.ctx` or encloses it
    /// (`[temp.dep.type]/1`: `pat` was the current instantiation at definition
    /// time, excluding local classes named from their enclosing function
    /// template and nested classes named from outside their definition).
    fn is_enclosing_inst_pattern(&self, pat: DeclId, inst_ctx: DeclId) -> bool {
        let pat_first = self.sema.ast.first(pat);
        let inst_first = self.sema.ast.first(inst_ctx);
        let inst_matches = inst_first == pat_first
            || self
                .pattern_of_inst_class(inst_ctx)
                .is_some_and(|p| self.sema.ast.first(p) == pat_first);
        if !inst_matches {
            return false;
        }
        let mut cur = Some(self.sema.ctx);
        for _ in 0..64 {
            let Some(c) = cur else { break };
            if self.sema.kind_of(c) == DeclKind::CXXRecord
                && (self.sema.ast.first(c) == inst_first
                    || self.sema.ast.first(c) == pat_first
                    || self
                        .pattern_of_inst_class(c)
                        .is_some_and(|p| self.sema.ast.first(p) == pat_first))
            {
                return true;
            }
            cur = self
                .sema
                .ast
                .decls
                .cold
                .closure_owner
                .get(c)
                .copied()
                .or_else(|| self.sema.ast.decls.get(c).ctx());
        }
        false
    }

    /// Pattern class that `ty` (the un-substituted qualifier or object type
    /// from the template definition) denoted as the current instantiation of
    /// `inst_ctx`, handling `InjectedClassName` (`Small::`), nested/local
    /// `Record` (`N::`, `L::`), and explicit `TemplateSpecialization`
    /// (`Small<T>::`, `Partial<T*>::`) once instantiation has left the
    /// template's lexical scope (WP-4801).
    fn dep_base_pattern_class(&self, ty: QualType, inst_ctx: DeclId) -> Option<DeclId> {
        self.dep_base_pattern_class_of(ty)
            .filter(|&pattern| self.is_enclosing_inst_pattern(pattern, inst_ctx))
    }

    /// The pattern class `ty` names, before the current-instantiation check
    /// of [`Self::dep_base_pattern_class`].
    fn dep_base_pattern_class_of(&self, ty: QualType) -> Option<DeclId> {
        let mut q = ty;
        for _ in 0..16 {
            match self.sema.ast.types.view(q.ty()) {
                kiln_ast::types::TypeView::InjectedClassName { pattern, .. } => {
                    return Some(pattern);
                }
                kiln_ast::types::TypeView::Record(r) => {
                    return Some(r);
                }
                kiln_ast::types::TypeView::TemplateSpecialization {
                    name,
                    args,
                    alias: false,
                    ..
                } => {
                    let tmpl = self.sema.ast.types.template_decl(name)?;
                    if self.sema.kind_of(tmpl) != DeclKind::ClassTemplate {
                        return None;
                    }
                    let pat = if self.sema.names_own_args(tmpl, args) {
                        self.sema.pattern_of(tmpl)?
                    } else {
                        let canonical = self.sema.ast.types.canonical_args(args);
                        let i = self
                            .sema
                            .ast
                            .templates
                            .find_partial(self.sema.ast.first(tmpl), canonical)?;
                        self.sema.ast.templates.partial(i)?.partial
                    };
                    return Some(pat);
                }
                _ => {}
            }
            let n = self.sema.ast.types.desugar_once(q);
            if n == q {
                return None;
            }
            q = n;
        }
        None
    }

    /// Resolves the final step of pattern `nns` to its pattern class if that
    /// class has a dependent base and does not directly declare `final_name`
    /// (WP-4801).
    pub(super) fn dep_base_inherited_final_class_for(
        &self,
        nns: NnsId,
        final_name: kiln_ast::names::DeclName,
        inst_ctx: DeclId,
    ) -> Option<DeclId> {
        let Nns::Type { ty, .. } = self.sema.ast.types.nns_view(nns) else { return None };
        let class = self.dep_base_pattern_class(ty, inst_ctx)?;
        (self.sema.has_dependent_bases(class)
            && !self.sema.class_has_direct_member(class, final_name))
        .then_some(class)
    }

    /// Whether pattern `nns` can name a class with a dependent base that does
    /// not directly declare `final_name` at all: the context-free part of
    /// [`Self::dep_base_inherited_final_class_for`], checked before the
    /// qualifier's context is resolved so a qualifier that is no current
    /// instantiation is not completed (and its failure reported) twice.
    pub(super) fn dep_base_inherited_final_candidate(
        &self,
        nns: NnsId,
        final_name: kiln_ast::names::DeclName,
    ) -> bool {
        let Nns::Type { ty, .. } = self.sema.ast.types.nns_view(nns) else { return false };
        self.dep_base_pattern_class_of(ty).is_some_and(|class| {
            self.sema.has_dependent_bases(class)
                && !self.sema.class_has_direct_member(class, final_name)
        })
    }

    /// `[temp.dep.type]/6` (WP-4801): when a qualified-id or class member
    /// access naming a member inherited from a non-dependent base of a current
    /// instantiation (`pat_class`) found a non-empty declaration set at
    /// template definition time, and instantiation-time lookup in the concrete
    /// instantiated class (`inst_ctx`) unambiguously finds a different
    /// declaration set (such as virtual-base dominance selecting a member in
    /// the dependent base), diagnose the lookup as ambiguous.
    #[inline(never)]
    pub(super) fn diagnose_dep_base_lookup_changed(
        &mut self,
        pat_class: DeclId,
        orig_name: kiln_ast::names::DeclName,
        inst_ctx: DeclId,
        inst_name: kiln_ast::names::DeclName,
        loc: Loc,
    ) -> bool {
        use crate::lookup::{Found, LookupKind, MemberAmbiguity};
        if self.sema.kind_of(pat_class) != DeclKind::CXXRecord
            || self.sema.kind_of(inst_ctx) != DeclKind::CXXRecord
            || self.sema.has_dependent_bases(inst_ctx)
        {
            return false;
        }
        let def_found = self.sema.lookup_qualified_dn(pat_class, orig_name, LookupKind::Ordinary);
        if def_found.decls.is_empty()
            || def_found.ambiguity.is_some()
            || self.sema.finds_member_dependent_using(&def_found)
        {
            return false;
        }
        let inst_found = self.sema.lookup_qualified_dn(inst_ctx, inst_name, LookupKind::Ordinary);
        if inst_found.decls.is_empty() || inst_found.ambiguity.is_some() {
            return false;
        }
        let mut def_keys: Vec<Result<QualType, DeclId>> = Vec::with_capacity(def_found.decls.len());
        let mut mapped_def: Vec<DeclId> = Vec::with_capacity(def_found.decls.len());
        for &d in &def_found.decls {
            let stripped = self.sema.ast.strip_shadow(d);
            let mapped = self.find_instantiated_decl(stripped, loc).unwrap_or(stripped);
            mapped_def.push(mapped);
            let k = self.sema.designated_type(mapped).ok_or_else(|| self.sema.ast.first(mapped));
            if !def_keys.contains(&k) {
                def_keys.push(k);
            }
        }
        let mut inst_keys: Vec<Result<QualType, DeclId>> =
            Vec::with_capacity(inst_found.decls.len());
        for &d in &inst_found.decls {
            let stripped = self.sema.ast.strip_shadow(d);
            let k =
                self.sema.designated_type(stripped).ok_or_else(|| self.sema.ast.first(stripped));
            if !inst_keys.contains(&k) {
                inst_keys.push(k);
            }
        }
        if def_keys.len() == inst_keys.len() && def_keys.iter().all(|k| inst_keys.contains(k)) {
            return false;
        }
        let mut amb_decls: Vec<DeclId> = Vec::new();
        for &d in mapped_def.iter().chain(inst_found.decls.iter()) {
            let stripped = self.sema.ast.strip_shadow(d);
            let first = self.sema.ast.first(stripped);
            if !amb_decls.iter().any(|&x| self.sema.ast.first(x) == first) {
                amb_decls.push(stripped);
            }
        }
        let amb = Found {
            decls: amb_decls.clone(),
            found: amb_decls.clone(),
            naming: Some(inst_ctx),
            ambiguity: Some(MemberAmbiguity::Types(amb_decls)),
        };
        self.sema.diagnose_member_ambiguity(&amb, inst_name, loc)
    }

    /// `[temp.dep.type]/6` check for an explicit class member access
    /// (`this->m`, `this->Small::m`, `o.m`) whose pattern object or qualifier
    /// is a current instantiation with a dependent base. Implicit `this`
    /// accesses (unqualified member names) are excluded.
    #[inline(never)]
    pub(super) fn check_member_access_dep_base_lookup_changed(
        &mut self,
        (orig_base, orig_q, orig_name): (
            kiln_ast::ExprId,
            Option<NnsId>,
            kiln_ast::names::DeclName,
        ),
        (base, qual, inst_name): (
            kiln_ast::ExprId,
            Option<crate::using::Qualifier>,
            kiln_ast::names::DeclName,
        ),
        arrow: bool,
        loc: Loc,
    ) -> bool {
        use kiln_ast::expr::ExprKind;
        if orig_name == kiln_ast::names::DeclName::EMPTY
            || self.sema.is_dependent_conversion_name(orig_name)
        {
            return false;
        }
        if let Some(oq) = orig_q {
            let Some(inst_q) = qual else { return false };
            let Some(pat_class) =
                self.dep_base_inherited_final_class_for(oq, orig_name, inst_q.ctx)
            else {
                return false;
            };
            return self.diagnose_dep_base_lookup_changed(
                pat_class, orig_name, inst_q.ctx, inst_name, loc,
            );
        }
        let mut unadj = orig_base;
        while self.sema.ast.exprs.get(unadj).kind() == ExprKind::ImplicitCastExpr {
            unadj = self.sema.ast.exprs.operand(unadj);
        }
        if self.sema.ast.exprs.get(unadj).kind() == ExprKind::CXXThisExpr
            && self.sema.ast.exprs.this_is_implicit(unadj)
        {
            return false;
        }
        let orig_ty = self.sema.ety(unadj);
        let Some(orig_obj_ty) =
            (if arrow { self.sema.pointee_sugared(orig_ty) } else { Some(orig_ty) })
        else {
            return false;
        };
        let inst_ty = self.sema.ety(base);
        let Some(inst_obj_ty) =
            (if arrow { self.sema.pointee_sugared(inst_ty) } else { Some(inst_ty) })
        else {
            return false;
        };
        let Some(inst_class) = self.sema.ast.types.as_record(inst_obj_ty) else {
            return false;
        };
        let Some(pat_class) = self.dep_base_pattern_class(orig_obj_ty, inst_class) else {
            return false;
        };
        if !self.sema.has_dependent_bases(pat_class)
            || self.sema.class_has_direct_member(pat_class, orig_name)
        {
            return false;
        }
        self.diagnose_dep_base_lookup_changed(pat_class, orig_name, inst_class, inst_name, loc)
    }

    /// Carries the written location of dependent specifier `orig` onto its
    /// still-dependent rebuilt specifier `rebuilt` so a later instantiation
    /// (such as a local class of a generic lambda) finds the same qualifier
    /// start (§5.8).
    fn rebuilt_still_dependent_nns(&mut self, orig: NnsId, loc: Loc, rebuilt: NnsId) -> NnsId {
        if rebuilt == orig
            || !self.nns_still_dependent(rebuilt)
            || !self.sema.templ.written_locs.contains_key(&WrittenKey::Nns(orig))
        {
            return rebuilt;
        }
        let at = self.occurrence(WrittenKey::Nns(orig), loc, false);
        let v = self.sema.templ.written_locs.entry(WrittenKey::Nns(rebuilt)).or_default();
        let i = v.partition_point(|&l| l < at);
        if v.get(i) != Some(&at) {
            v.insert(i, at);
        }
        if let Some(&head) = self.sema.templ.nns_component_locs.get(&(orig, at)) {
            self.sema.templ.nns_component_locs.insert((rebuilt, at), head);
        }
        rebuilt
    }

    /// Where the pattern's dependent qualifier `n` begins (§5.8): the
    /// written location of its first dependent component (`T` in
    /// `T::B::`). When `decl_begin` (this using-declarator's own qualifier
    /// start, or the preceding declarator bound in a block-scope
    /// using-declaration) precedes `loc` in expansion order, picks the
    /// first occurrence in `[decl_begin, loc)` so an inner reappearance of
    /// the leading component inside template arguments (e.g.
    /// `using Base<...>::template X<typename Base<...>::inner>::g;`) cannot
    /// pull `qloc` forward onto the inner occurrence (WP-4687). Without
    /// `decl_begin`, falls back to the occurrence nearest `loc`.
    pub(crate) fn qualifier_begin_from(&self, n: NnsId, decl_begin: Option<Loc>, loc: Loc) -> Loc {
        use crate::templ::written::{WrittenScope, WrittenSide, token_cmp};
        if !self.written_locs {
            return loc;
        }
        let mut first = n;
        let mut cur = Some(n);
        while let Some(c) = cur {
            if self
                .sema
                .ast
                .types
                .nns_flags(c)
                .intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK)
            {
                first = c;
            }
            cur = self.sema.ast.types.nns_prefix(c);
        }
        if let Some(begin) = decl_begin
            && begin.is_valid()
            && loc.is_valid()
            && token_cmp(self.sema.diags.sm(), begin, loc).is_lt()
        {
            let scope = WrittenScope {
                anchor: begin,
                side: WrittenSide::Expansion { include_end: false, or_nearest: false },
                bound: begin,
                limit: loc,
            };
            return self.sema.written_loc_in_expansion(WrittenKey::Nns(first), scope, None);
        }
        self.written(WrittenKey::Nns(first), loc)
    }

    /// Occurrence scope for substituting a using-declaration's qualifier
    /// written from `decl_begin` up to its unqualified-id at `loc` (§5.8):
    /// anchored at `qloc` and bounded to `[decl_begin, loc)` in expansion
    /// order when `decl_begin` precedes `loc`, else `None` (fail-closed
    /// rather than matching another declaration's occurrence).
    pub(crate) fn qualifier_written_scope(
        &self,
        decl_begin: Option<Loc>,
        qloc: Loc,
        loc: Loc,
    ) -> Option<crate::templ::written::WrittenScope> {
        use crate::templ::written::{WrittenScope, WrittenSide, token_cmp};
        let begin = decl_begin?;
        (begin.is_valid() && loc.is_valid() && token_cmp(self.sema.diags.sm(), begin, loc).is_lt())
            .then_some(WrittenScope {
                anchor: qloc,
                side: WrittenSide::Expansion { include_end: false, or_nearest: false },
                bound: begin,
                limit: loc,
            })
    }

    /// True if the substituted specifier `n` is still dependent (its
    /// arguments were dependent: an alias or member template named in
    /// another template), so names after it are looked up later.
    pub(crate) fn nns_still_dependent(&self, n: NnsId) -> bool {
        self.sema.ast.types.nns_flags(n).intersects(TypeFlags::DEPENDENT_INSTANTIATION)
    }

    /// The context a substituted nested-name-specifier names (a class
    /// type is instantiated, [temp.inst]/2: a class member access).
    ///
    /// A specifier the substitution leaves dependent (an argument of a
    /// level it keeps: a generic lambda, a member template, a friend
    /// template's own parameter) names no context yet ([temp.dep.type]/6):
    /// every caller tests [`Self::nns_still_dependent`] first and keeps the
    /// dependent form (a dependent type, a dependent member access or
    /// qualified-id, a dependent using-declarator or friend), as the
    /// parser does. Such a specifier names the dependent-scope context here,
    /// in which nothing is found.
    pub(crate) fn nns_context(&mut self, n: NnsId, loc: Loc) -> SubstResult<DeclId> {
        let place = self
            .nns_qual_entry
            .map(|_| crate::performer::Performer::unswept(crate::performer::SiteKind::SpecReplay));
        self.nns_context_with_place(n, loc, place)
    }

    /// Like [`Self::nns_context`], attaching completion attempts of `Nns::Type`
    /// to `place` (only around `require_complete_nns`, never operand subst).
    pub(crate) fn nns_context_with_place(
        &mut self,
        n: NnsId,
        loc: Loc,
        place: Option<crate::performer::Performer>,
    ) -> SubstResult<DeclId> {
        let dependent = self.nns_still_dependent(n);
        debug_assert!(!dependent, "nns_context: callers keep a still-dependent specifier");
        if dependent {
            return Ok(self.sema.decltype_scope_marker());
        }
        match self.sema.ast.types.nns_view(n) {
            Nns::Global => Ok(self.sema.ast.tu),
            Nns::Namespace { ns, .. } | Nns::NamespaceAlias { ns, .. } => Ok(ns),
            Nns::Type { ty, .. } => {
                let t = &self.sema.ast.types;
                let Some(r) = t.as_record(ty).or_else(|| t.as_enum(ty)) else {
                    let d = self
                        .sema
                        .diag(kiln_diag::DiagId::sema_nested_name_spec_non_tag, loc)
                        .arg(self.sema.ty_arg(ty));
                    self.sema.emit(d);
                    return Err(SubstFail);
                };
                if !self.sema.with_selection_place(place, |s| s.require_complete_nns(ty, loc)) {
                    return Err(SubstFail);
                }
                Ok(self.sema.ast.definition(r).unwrap_or(r))
            }
            // Always dependent (`kiln_ast` flags them so), handled above.
            Nns::Identifier { .. } | Nns::Splice(_) => Ok(self.sema.decltype_scope_marker()),
        }
    }

    /// Whether member `d` of a class sits in a dependent class this
    /// substitution does not instantiate and whose levels it does not
    /// keep ([`Substituter::find_instantiated_decl`] has no member to
    /// find for it).
    pub(crate) fn class_not_instantiated(&mut self, d: DeclId, loc: Loc) -> SubstResult<bool> {
        let node = *self.sema.ast.decls.get(d);
        if !node.flags().contains(DeclFlags::DEPENDENT_CTX) || self.pairs.iter().any(|p| p.0 == d) {
            return Ok(false);
        }
        let Some(parent) = node.ctx() else { return Ok(false) };
        let inst_parent = self.find_instantiated_decl(parent, loc)?;
        Ok(inst_parent == parent && !self.levels_retained(self.sema.ctx_template_levels(parent)))
    }

    /// A parameter of a function type written inside the pattern
    /// (`void (*)(T a, decltype(a))`, never adopted by a function), named
    /// in a later part of that function type: a parameter with the
    /// substituted type, made once per substitution (clang
    /// `TransformFunctionTypeParams` instantiating the `ParmVarDecl`s).
    /// It keeps its index and function-scope depth for the mangling of
    /// a still-dependent reference.
    /// A function parameter pack (`void (*)(T... a, decltype(a)... b)`,
    /// [temp.variadic]/5) becomes one parameter per element of its
    /// type's expansion, the element named under the current pack index
    /// ([`Self::find_instantiated_decl`]); one whose expansion keeps a
    /// level not substituted stays a pack.
    pub(crate) fn nested_prototype_param(&mut self, d: DeclId, loc: Loc) -> SubstResult<DeclId> {
        let node = *self.sema.ast.decls.get(d);
        let Some(pd) = self.sema.ast.decls.param(d).copied() else { return Ok(d) };
        let t = pd.original_ty.unwrap_or_else(|| self.decl_ty(d));
        let ctx = self.sema.ctx;
        let flags = pd.flags & !kiln_ast::decl::ParamData::DEFAULT_ARG_PENDING;
        let pack = pd.flags & kiln_ast::decl::ParamData::PACK != 0;
        if pack && let Some(pat) = crate::templ::pack::type_pattern(self.sema, t) {
            self.pack.cut_reason = SkipReason::PackElement;
            let tys = match self
                .expand_type_pattern(pat, loc, None, false, |s| s.element_ty(pat, loc))?
            {
                crate::templ::pack::Expansion::Elements(v) => v,
                crate::templ::pack::Expansion::Unexpanded(x) => {
                    let ty = self.sema.ast.types.pack_expansion(x, None);
                    let np = self.sema.builder().prototype_param(
                        ctx,
                        node.name(),
                        node.loc(),
                        ty,
                        pd.index,
                        flags,
                    );
                    self.sema.unowned_params.insert(np);
                    self.locals.insert(d, DeclOrPack::Decl(np));
                    return Ok(np);
                }
            };
            let flags = flags & !kiln_ast::decl::ParamData::PACK;
            let ps: Vec<DeclId> = tys
                .into_iter()
                .map(|ty| {
                    let np = self.sema.builder().prototype_param(
                        ctx,
                        node.name(),
                        node.loc(),
                        ty,
                        pd.index,
                        flags,
                    );
                    self.sema.unowned_params.insert(np);
                    np
                })
                .collect();
            let l = self.sema.ast.lists.push(&ps);
            self.locals.insert(d, DeclOrPack::Pack(l));
            return self.find_instantiated_decl(d, loc);
        }
        let ty = self.ty(t, loc)?;
        let np =
            self.sema.builder().prototype_param(ctx, node.name(), node.loc(), ty, pd.index, flags);
        self.sema.unowned_params.insert(np);
        self.locals.insert(d, DeclOrPack::Decl(np));
        Ok(np)
    }

    /// The element of the expanded local pack `l` (from pattern `d`) for
    /// the pack expansion element being substituted.
    fn local_pack_element(&mut self, d: DeclId, l: ListId, loc: Loc) -> SubstResult<DeclId> {
        let n = u32::try_from(self.sema.ast.lists.len(l)).unwrap_or(u32::MAX);
        let i = self.pack_reached(
            n,
            |s| crate::templ::pack::PackName {
                name: s.sema.decl_name(d),
                depth: None,
                outer: false,
                partial: false,
            },
            loc,
        )?;
        self.sema.ast.lists.at::<DeclId>(l, i as usize).ok_or(SubstFail)
    }

    /// The declaration of the instantiation that pattern declaration `d`
    /// became (clang's `FindInstantiatedDecl`, §5.6): a local of the
    /// pattern, a member of an instantiated class, or `d` itself when it
    /// is not in a dependent context.
    pub fn find_instantiated_decl(&mut self, d: DeclId, loc: Loc) -> SubstResult<DeclId> {
        let x = self.find_instantiated_decl_inner(d, loc)?;
        // A member being instantiated reads the sibling it names
        // (spec/ast.md §18.14.11).
        if x != d {
            self.sema.note_sibling_named(x);
        }
        Ok(x)
    }

    #[allow(
        clippy::too_many_lines,
        reason = "resolves instantiated declarations across local, member, and enclosing scopes"
    )]
    fn find_instantiated_decl_inner(&mut self, d: DeclId, loc: Loc) -> SubstResult<DeclId> {
        let mapped = match self.locals.get(&d).copied() {
            Some(x) => Some(x),
            None if !self.enclosing_locals_seeded && !self.enclosing_fns.is_empty() => {
                self.maybe_seed_enclosing_locals(d);
                self.locals.get(&d).copied()
            }
            None => None,
        };
        if let Some(x) = mapped {
            return match x {
                DeclOrPack::Decl(x) => {
                    if self.lambda_bodies == 0 && self.failed_inits.contains(&x) {
                        self.failed_init_use = true;
                    }
                    Ok(x)
                }
                DeclOrPack::Pack(l) => self.local_pack_element(d, l, loc),
            };
        }
        // A local whose declaration statement failed: an invalid use,
        // already diagnosed ([temp.inst]/3; §5.6).
        if self.failed_locals.contains(&d) {
            return Err(SubstFail);
        }
        // An explicit specialization with concrete template arguments can
        // still be instantiated with its enclosing class (CWG 727).
        if let Some(&(_, i)) = self.pairs.iter().rev().find(|p| p.0 == d) {
            return Ok(i);
        }
        let node = *self.sema.ast.decls.get(d);
        if !node.flags().contains(DeclFlags::DEPENDENT_CTX) {
            return Ok(d);
        }
        if node.kind() == DeclKind::ParmVar
            && (self.sema.unowned_params.contains(&d)
                || node.ctx().is_some_and(|c| self.sema.kind_of(c) == DeclKind::Friend))
        {
            return self.nested_prototype_param(d, loc);
        }
        if matches!(
            node.kind(),
            DeclKind::TemplateTypeParm
                | DeclKind::NonTypeTemplateParm
                | DeclKind::TemplateTemplateParm
        ) {
            return Ok(d);
        }
        // An init-capture variable of a generic lambda whose closure this
        // substitution does not rebuild (rebuilt ones are in `locals`):
        // a specialization of its call operator, or of a lambda nested in
        // one, shares the closure and names the variable itself (clang
        // `addInstantiatedCapturesToScope`, [expr.prim.lambda.capture]/6).
        if self.sema.init_capture_owner(d).is_some() {
            return Ok(d);
        }
        // A member of a class: find the instantiated class, then its
        // member instantiated from `d`.
        let Some(parent) = node.ctx() else { return Ok(d) };
        // The pattern class of a class template is the specialization
        // being instantiated (its template is not itself a context).
        let mut inst_parent = self.find_instantiated_decl(parent, loc)?;
        if inst_parent == parent {
            // The parent depends only on levels this substitution keeps
            // (an alias or member template of a class template named
            // inside its pattern): the member stays (clang's
            // `FindInstantiatedDecl`, `ParentDependsOnArgs`).
            if self.levels_retained(self.sema.ctx_template_levels(parent)) {
                return Ok(d);
            }
            // A parameter of the pattern named in its own signature
            // (`decltype(t)`) while only the function type is substituted
            // (deduction against a target type, [temp.deduct.funcaddr]):
            // a substituted parameter, as clang's
            // `TransformFunctionTypeParams` makes.
            if node.kind() == DeclKind::ParmVar {
                return self.nested_prototype_param(d, loc);
            }
            // A local class or enumeration of a function pattern named
            // before its declaration statement is instantiated (`void
            // g(struct x1); struct x1 {};`, or the invalid forward
            // reference `enum V *pv;`): declared now, without diagnostics
            // (the pattern's were given), as clang's `FindInstantiatedDecl`
            // does (`NeedInstantiate`, `SubstDecl`). WP-1103.
            if matches!(node.kind(), DeclKind::CXXRecord | DeclKind::Enum)
                && self.sema.ast.decls.function(parent).is_some()
            {
                return self.local_tag_used_early(d);
            }
            // A member of a class template pattern this substitution does
            // not instantiate (named in the deduction guide of one of its
            // constructor templates, [over.match.class.deduct]/1.2, or of
            // an alias guide built from one, /3): the specialization the
            // substituted `X<P...>` names (clang's `FindInstantiatedDecl`
            // `ParentDC` lookup of the instantiated context).
            inst_parent = self.pattern_specialization(d, parent, loc)?;
        }
        if self.sema.kind_of(inst_parent) == DeclKind::CXXRecord {
            let ty = self.sema.tag_type(inst_parent);
            // clang's `RequireCompleteType` here marks the class required
            // (WP-1389); a class still being defined is not complete and
            // stays unmarked, as clang's `isBeingDefined` check skips it.
            let place = self.nns_qual_entry.map(|_| {
                crate::performer::Performer::unswept(crate::performer::SiteKind::SpecReplay)
            });
            // Finding the class's own member never enters its bases: a
            // lookup-only completion (rule B, spec/ast.md §18.14.11).
            let _ =
                self.sema.with_selection_place(place, |s| s.require_complete_own_member(ty, loc));
        } else {
            self.sema.require_member_enum(inst_parent, loc);
        }
        if let Some(m) = self.find_member_of(inst_parent, d) {
            return Ok(m);
        }
        // The pattern of a member class template (named in a deduction
        // guide of the template, `O<int>::I<V, 7>` through an alias,
        // [over.match.class.deduct]/3): the pattern of the member template
        // the instantiated class declares ([temp.mem]/1, [temp.inst]/3).
        if let Some(t) = self.sema.ast.described_template(d)
            && let Some(m) = self.find_member_of(inst_parent, t)
            && let Some(p) = self.sema.pattern_of(m)
        {
            return Ok(p);
        }
        // The members of an instantiated member class are recorded on the
        // redeclaration that was defined: a pattern class declared before
        // its definition (`struct In; struct In { ... };`) has two
        // instantiated declarations, and the one the pattern's definition
        // maps to (through the enclosing class's member map) is not the
        // one defined (WP-582; clang's `FindInstantiatedDecl` looks the
        // member up in the instantiated context's definition).
        if let Some(def) = self.sema.ast.definition(inst_parent).filter(|&x| x != inst_parent)
            && let Some(m) = self.find_member_of(def, d)
        {
            return Ok(m);
        }
        // A member of the pattern that an explicitly specialized member
        // ([temp.expl.spec]/7) does not have: clang looks the name up
        // again in the specialization.
        let first_parent = self.sema.ast.first(inst_parent);
        if self
            .sema
            .ast
            .member_spec_info(first_parent)
            .is_some_and(|(_, m)| m.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization)
        {
            return Err(self.no_member(node.name(), inst_parent, loc));
        }
        if !self.instantiated_from_parent(inst_parent, parent) {
            // A member of the primary template named in a deduction guide
            // built from its constructor, when the deduced specialization
            // is an explicit or partial one: the guide's constraint or
            // signature does not hold for it (clang's
            // `FindInstantiatedDecl`, `err_specialization_not_primary_template`;
            // a substitution failure in deduction, WP-1071).
            if self.in_guide_substitution() {
                return Err(self.not_primary_template(inst_parent, loc));
            }
            // An explicit or another partial specialization reached
            // through a qualifier `X<args>::M::` that kiln resolved to the
            // pattern only because it was parsed entering context (`class
            // B<T>::In::Deep`, `friend R B<T>::f(...)` in another
            // template). The name is a member of an unknown specialization
            // ([temp.dep.type]/6), looked up again in the class it names
            // (WP-1054, WP-1071; clang's dependent nested-name-specifier).
            return self.relookup_member(d, inst_parent, loc);
        }
        self.missing_instantiated_member(d, node.kind(), node.name(), inst_parent, loc);
        Err(SubstFail)
    }

    /// Diagnoses a pattern member `d` absent from `inst_parent`: a pack-expanded
    /// dependent `using typename Ts::In...;` (`[namespace.udecl]/1`,
    /// `[temp.variadic]/5`) instantiated with an empty pack reports
    /// `err_using_decl_empty_pack`; a member declared after the one being
    /// instantiated is "not yet instantiated"; any other silently missing
    /// member hits the §4.6 guard (`lookup_dropped`).
    fn missing_instantiated_member(
        &mut self,
        d: DeclId,
        kind: DeclKind,
        name: kiln_ast::names::DeclName,
        inst_parent: DeclId,
        loc: Loc,
    ) {
        if kind == DeclKind::UnresolvedUsingTypename
            && let Some(pnns) = self.sema.ast.using_qualifier(d)
            && self.sema.ast.types.nns_flags(pnns).contains(TypeFlags::UNEXPANDED_PACK)
            && matches!(
                self.precheck_patterns(&[crate::templ::pack_empty::PackPattern::Nns(pnns, loc)]),
                crate::templ::pack_empty::PackPrecheck::Empty
            )
        {
            let s = self.sema.decl_name_str(name);
            let diag =
                self.sema.diag(kiln_diag::DiagId::sema_using_decl_empty_pack, loc).arg(1u8).arg(s);
            self.sema.emit(diag);
            return;
        }
        if self.member_not_reached(d, inst_parent) {
            // clang `err_member_not_yet_instantiated`, given like the guard
            // only when no error explains the missing member.
            if self.sema.diags.error_count() == 0 {
                let name = self.sema.decl_name_str(name);
                let at = self.sema.ast.decls.get(d).loc();
                let note = self.sema.diag(kiln_diag::DiagId::note_non_instantiated_member_here, at);
                let diag = self
                    .sema
                    .diag(kiln_diag::DiagId::sema_member_not_yet_instantiated, loc)
                    .arg(name)
                    .arg(self.ctx_arg(inst_parent))
                    .with_note(note);
                self.sema.emit(diag);
            }
            return;
        }
        self.lookup_dropped(name, inst_parent, loc);
    }

    /// Whether class `inst` is still being instantiated and its
    /// instantiation has not reached pattern member `d` (WP-5944): the
    /// value of an out-of-class member enumeration, defined at its opaque
    /// declaration, names a member declared after that. The member whose
    /// own declaration is being instantiated has been reached, and so has
    /// each one before a recorded member.
    fn member_not_reached(&self, d: DeclId, inst: DeclId) -> bool {
        if self.sema.kind_of(inst) != DeclKind::CXXRecord
            || !self.sema.class_being_defined(inst)
            || self.sema.inst.stack.member_salt == d.index()
        {
            return false;
        }
        let Some(pattern) = self.sema.ast.decls.get(d).ctx() else { return false };
        self.sema
            .ast
            .decls
            .members(pattern)
            .skip_while(|&m| m != d)
            .all(|m| self.find_member_of(inst, m).is_none())
    }

    /// The guard on `find_instantiated_decl`'s last resort: a declaration
    /// named `name` that no instantiation of `inst_parent` provides, with
    /// no error in the TU to explain it, is a kiln bug reported as an
    /// internal error rather than a use silently dropped (§4.6, WP-600).
    fn lookup_dropped(&mut self, name: kiln_ast::names::DeclName, inst_parent: DeclId, loc: Loc) {
        if self.sema.diags.error_count() == 0 {
            let name = self.sema.decl_name_str(name);
            let d = self
                .sema
                .diag(kiln_diag::DiagId::sema_inst_member_dropped, loc)
                .arg(name)
                .arg(self.ctx_arg(inst_parent));
            self.sema.emit(d);
        }
    }

    /// Whether instantiated class or enumeration `inst` was instantiated
    /// from pattern `parent` (directly, or as a member of an
    /// instantiated class).
    fn instantiated_from_parent(&self, inst: DeclId, parent: DeclId) -> bool {
        let ast = &self.sema.ast;
        let parent = ast.first(parent);
        [inst, ast.first(inst)].into_iter().any(|i| {
            ast.instantiated_from(i).is_some_and(|f| ast.first(f) == parent)
                || ast
                    .definition(i)
                    .and_then(|d| ast.instantiated_from(d))
                    .is_some_and(|f| ast.first(f) == parent)
        })
    }

    /// Pattern member `d` named, through a qualifier, as a member of
    /// `inst`, which was not instantiated from its class: the member of
    /// `inst` its name designates there ([temp.dep.type]/6,
    /// [temp.res.general]/1: a member of an unknown specialization is
    /// looked up at instantiation).
    ///
    /// - A class or enumeration is named before `::` (`B<T>::In::Deep`):
    ///   the lookup is a nested-name-specifier's ([basic.lookup.qual]/1),
    ///   so a typedef, an alias or a using-declaration in `inst` names the
    ///   class it denotes ([namespace.udecl]/1), and nothing, an
    ///   ambiguity ([class.member.lookup]/6), a non-class type, or an
    ///   inaccessible member is diagnosed as for a written `inst::In::`.
    /// - A function (a friend `R B<T>::f(P)` that redeclares a member):
    ///   the member of the overload set the lookup finds, using-declarations
    ///   looked through ([namespace.udecl]/14 hides a base's corresponding
    ///   declaration, so at most one corresponds), whose type is `d`'s
    ///   substituted ([basic.scope.scope]/4).
    /// - Anything else: the one declaration of the same kind found.
    ///
    /// Otherwise `no member named 'x' in 'C'` (clang's diagnostic for the
    /// dependent name).
    fn relookup_member(&mut self, d: DeclId, inst: DeclId, loc: Loc) -> SubstResult<DeclId> {
        let name = self.sema.ast.decls.get(d).name();
        let Some(sym) = name.as_ident() else {
            return Err(self.no_member(name, inst, loc));
        };
        let kind = self.sema.kind_of(d);
        if matches!(kind, DeclKind::CXXRecord | DeclKind::Enum) {
            let (c, _) =
                self.sema.act_on_nested_name_spelled(Some(inst), sym, loc).ok_or(SubstFail)?;
            return Ok(c);
        }
        let found = self.sema.lookup_qualified(inst, sym, crate::lookup::LookupKind::Ordinary);
        if self.sema.diagnose_member_ambiguity(&found, name, loc) {
            return Err(SubstFail);
        }
        let pick = match (kind, found.decls.as_slice()) {
            (_, []) => None,
            (DeclKind::Function | DeclKind::CXXMethod, decls) => {
                let want = self.sema.ast.decls.get(d).ty().unwrap_or(QualType::ERROR);
                let want = self.ty(want, loc)?;
                let want = self.sema.ast.types.canonical(want);
                decls.iter().position(|&m| {
                    matches!(self.sema.kind_of(m), DeclKind::Function | DeclKind::CXXMethod)
                        && self
                            .sema
                            .ast
                            .decls
                            .get(m)
                            .ty()
                            .is_some_and(|t| self.sema.ast.types.canonical(t) == want)
                })
            }
            (_, &[m]) if self.sema.kind_of(m) == kind => Some(0),
            _ => None,
        };
        let Some(i) = pick else { return Err(self.no_member(name, inst, loc)) };
        let m = found.decls[i];
        let one = crate::lookup::Found {
            decls: vec![m],
            found: vec![found.found.get(i).copied().unwrap_or(m)],
            naming: found.naming,
            ambiguity: None,
        };
        self.sema.check_found_access(&one, loc);
        Ok(m)
    }

    /// `cannot reference member of primary template because deduced class
    /// template specialization 'X<...>' is an explicit specialization` (or
    /// one instantiated from a partial specialization); the failure it
    /// proves.
    fn not_primary_template(&mut self, inst: DeclId, loc: Loc) -> SubstFail {
        let first = self.sema.ast.first(inst);
        let explicit =
            self.sema.ast.spec_info(first).is_some_and(|(_, s)| {
                s.kind == kiln_ast::templates::SpecKind::ExplicitSpecialization
            });
        let e = self
            .sema
            .diag(kiln_diag::DiagId::sema_specialization_not_primary_template, loc)
            .arg(self.ctx_arg(inst))
            .arg(u8::from(explicit));
        self.sema.emit(e);
        SubstFail
    }

    /// Emits `no member named 'name' in 'inst'`; the failure it proves.
    fn no_member(&mut self, name: kiln_ast::names::DeclName, inst: DeclId, loc: Loc) -> SubstFail {
        let name = self.sema.decl_name_str(name);
        let e = self
            .sema
            .diag(kiln_diag::DiagId::sema_no_member, loc)
            .arg(name)
            .arg(self.ctx_arg(inst));
        self.sema.emit(e);
        SubstFail
    }
}

impl Substituter<'_, '_, '_> {
    /// The member of instantiated class or enumeration `parent`
    /// instantiated from pattern member `d`, or from its first
    /// declaration: an out-of-line redeclaration of the member
    /// (`T C<T>::z = ...;` found by lookup in a later out-of-line
    /// initializer) names the member instantiated from its first
    /// declaration.
    fn find_member_of(&self, parent: DeclId, d: DeclId) -> Option<DeclId> {
        let templates = &self.sema.ast.templates;
        templates.find_member(parent, d).or_else(|| {
            let first = self.sema.ast.first(d);
            if first == d { None } else { templates.find_member(parent, first) }
        })
    }

    /// Local class or enumeration `d` of the function pattern, declared
    /// in the instantiation ahead of its declaration statement (see
    /// [`Self::find_instantiated_decl`]); a definition later in the
    /// body redeclares it.
    fn local_tag_used_early(&mut self, d: DeclId) -> SubstResult<DeclId> {
        let held = self.sema.open_capture(false);
        let x = if let Some(data) = self.sema.ast.decls.enumeration(d).copied() {
            // Declared only: its definition statement defines it.
            let n = *self.sema.ast.decls.get(d);
            let fixed = data
                .int_type
                .filter(|_| data.is_fixed())
                .map(|t| self.ty(t, n.loc()).unwrap_or(QualType::INT));
            let scoped = data.flags & (EnumData::SCOPED | EnumData::SCOPED_STRUCT);
            let name = n.name().as_ident().filter(|_| !n.name().is_empty()).map(|s| (s, n.loc()));
            let (kw, use_) = (kiln_ast::types::TagKeyword::Enum, crate::decl::TagUse::Declaration);
            Ok(self.sema.act_on_tag(kw, name, None, use_, scoped, fixed, n.loc()))
        } else {
            Ok(self.local_class(d, None))
        };
        drop(self.sema.close_capture(held));
        let x = x?;
        self.locals.insert(d, DeclOrPack::Decl(x));
        Ok(x)
    }

    /// Whether the innermost instantiation frame substitutes into a
    /// deduction guide (its deduced arguments or its constraints,
    /// [over.match.class.deduct]/1): a member of the class template's
    /// pattern then names a member of the deduced specialization.
    fn in_guide_substitution(&self) -> bool {
        self.sema.inst.stack.frames.last().is_some_and(|f| {
            [f.entity, f.template].into_iter().any(|g| {
                let g = match self.sema.kind_of(g) {
                    DeclKind::FunctionTemplate => self.sema.pattern_of(g).unwrap_or(g),
                    _ => g,
                };
                self.sema.kind_of(g) == DeclKind::CXXDeductionGuide
            })
        })
    }

    /// The instantiation of the pattern of a class template or class
    /// template partial specialization `parent` that this substitution's
    /// arguments name, for its member `d`: `X<P...>` substituted, made
    /// complete. Fails (a substitution failure) when the substituted type
    /// names no class.
    ///
    /// - Still dependent (`B<T, 1>` in the guide of alias template `U<T> =
    ///   B<T, 1>`, [over.match.class.deduct]/3): `d` is a member of an
    ///   unknown specialization ([temp.dep.type]/6, /7), which the names
    ///   that can stay dependent rebuild as such before asking
    ///   ([`Self::dependent_member_ref`]: a type, a template name, an
    ///   id-expression). Any other use fails the substitution, so that
    ///   guide is not formed (clang 22 drops it too).
    /// - A member of a context other than a class pattern (a local of a
    ///   function template) is instantiated with its context and found
    ///   before this point: reaching here is a kiln bug, reported as an
    ///   internal error unless an error explains it (§4.6, WP-600).
    fn pattern_specialization(
        &mut self,
        d: DeclId,
        parent: DeclId,
        loc: Loc,
    ) -> SubstResult<DeclId> {
        if !self.is_class_pattern(parent) {
            self.lookup_dropped(self.sema.ast.decls.get(d).name(), parent, loc);
            return Err(SubstFail);
        }
        let injected = self.sema.this_class_type(parent);
        let t = self.ty(injected, loc)?;
        if self.sema.ast.types.is_dependent(t) {
            return Err(SubstFail);
        }
        match self.sema.ast.types.as_record(t) {
            Some(r) if r != parent => Ok(r),
            _ => Err(SubstFail),
        }
    }

    /// Whether `c` is the pattern of a class template or of a class
    /// template partial specialization.
    pub(crate) fn is_class_pattern(&self, c: DeclId) -> bool {
        let first = self.sema.ast.first(c);
        self.sema.kind_of(c) == DeclKind::CXXRecord
            && (self.sema.ast.described_template(first).is_some()
                || self.sema.ast.partial_spec_info(first).is_some())
    }

    /// For member `d` of a class template pattern this substitution
    /// does not instantiate, when the substituted `X<A...>` is still
    /// dependent (the guide of an alias template built from a
    /// constructor template's guide, [over.match.class.deduct]/3): the
    /// qualifier `X<A...>::` and `d`'s identifier, to name the member as
    /// a member of an unknown specialization ([temp.dep.type]/6), looked
    /// up again when the guide itself is substituted. `None` otherwise.
    pub(crate) fn dependent_member_nns(
        &mut self,
        d: DeclId,
        loc: Loc,
    ) -> SubstResult<Option<(NnsId, Symbol)>> {
        let node = *self.sema.ast.decls.get(d);
        if !node.flags().contains(DeclFlags::DEPENDENT_CTX)
            || self.locals.contains_key(&d)
            || self.pairs.iter().any(|p| p.0 == d)
        {
            return Ok(None);
        }
        let (Some(parent), Some(name)) = (node.ctx(), node.name().as_ident()) else {
            return Ok(None);
        };
        // The parent is not instantiated by this substitution: it maps to
        // itself, or (a member class template of an instantiated class,
        // `O<int>::I`) to the pattern of the instantiated member template.
        if !self.is_class_pattern(parent) {
            return Ok(None);
        }
        let ip = self.find_instantiated_decl(parent, loc)?;
        if (ip != parent && !self.is_class_pattern(ip))
            || self.levels_retained(self.sema.ctx_template_levels(parent))
        {
            return Ok(None);
        }
        let injected = self.sema.this_class_type(parent);
        let t = self.ty(injected, loc)?;
        if !self.sema.ast.types.is_dependent(t) {
            return Ok(None);
        }
        let nns = self.sema.ast.types.nns(Nns::Type { prefix: None, ty: t, template_kw: false });
        Ok(Some((nns, name)))
    }

    /// [`Self::dependent_member_nns`] for any member of such a class
    /// template pattern: of a member class or a scoped enumeration of it
    /// (`B<T, 1>::In::x`), or an enumerator of an unscoped enumeration
    /// of it (`B<T, 1>::X`, a member of the class, [class.mem.general]/3).
    pub(crate) fn dependent_member_ref(
        &mut self,
        d: DeclId,
        loc: Loc,
    ) -> SubstResult<Option<(NnsId, Symbol)>> {
        if let Some(r) = self.dependent_member_nns(d, loc)? {
            return Ok(Some(r));
        }
        let node = *self.sema.ast.decls.get(d);
        let (Some(parent), Some(name)) = (node.ctx(), node.name().as_ident()) else {
            return Ok(None);
        };
        if !node.flags().contains(DeclFlags::DEPENDENT_CTX) || self.locals.contains_key(&d) {
            return Ok(None);
        }
        let unscoped = self
            .sema
            .ast
            .decls
            .enumeration(parent)
            .is_some_and(|x| x.flags & (EnumData::SCOPED | EnumData::SCOPED_STRUCT) == 0);
        let class_member = match self.sema.kind_of(parent) {
            DeclKind::CXXRecord => !self.is_class_pattern(parent),
            DeclKind::Enum => true,
            _ => false,
        };
        if !class_member {
            return Ok(None);
        }
        let Some((pnns, pname)) = self.dependent_member_ref(parent, loc)? else {
            return Ok(None);
        };
        if unscoped {
            return Ok(Some((pnns, name)));
        }
        let nns = self.sema.ast.types.nns(Nns::Identifier { prefix: Some(pnns), name: pname });
        Ok(Some((nns, name)))
    }

    /// Whether `d` is (nested in) a member of a class template pattern
    /// whose substitution is still dependent ([`Self::dependent_member_nns`]
    /// applies to it or to an enclosing class).
    pub(crate) fn in_dependent_specialization(&mut self, d: DeclId, loc: Loc) -> SubstResult<bool> {
        let mut x = d;
        for _ in 0..64 {
            let Some(parent) = self.sema.ast.decls.get(x).ctx() else { return Ok(false) };
            // An enumerator's enumeration (`S::Y`, `B::X`) is a member too.
            if !matches!(self.sema.kind_of(parent), DeclKind::CXXRecord | DeclKind::Enum) {
                return Ok(false);
            }
            if self.is_class_pattern(parent) {
                return Ok(self.dependent_member_nns(x, loc)?.is_some());
            }
            x = parent;
        }
        Ok(false)
    }

    /// True if none of the outermost `n` levels is substituted (a level of
    /// undeduced arguments keeps its parameters, as a class template's
    /// does in the guide of a constructor template, WP-134).
    pub(crate) fn levels_retained(&self, n: u16) -> bool {
        (0..n).all(|k| {
            self.args.level(k).is_none_or(|l| {
                l.mode == crate::templ::args::LevelMode::Retain
                    || self
                        .sema
                        .ast
                        .types
                        .args(l.args)
                        .iter()
                        .all(|a| matches!(a.view(), ArgView::Null))
            })
        })
    }
}

impl Sema<'_, '_> {
    /// The number of template parameter levels context `c` is inside
    /// (its own, for a template pattern or partial specialization).
    pub(crate) fn ctx_template_levels(&self, c: DeclId) -> u16 {
        let mut cur = Some(c);
        let mut guard = 0;
        while let Some(d) = cur {
            if let Some(t) = self.ast.described_template(d) {
                return self.template_param_depth(t) + 1;
            }
            if let Some((_, p)) = self.ast.partial_spec_info(d) {
                return self.ast.templates.param_list(p.params).depth + 1;
            }
            guard += 1;
            if guard > 1024 {
                break;
            }
            cur = self.ast.decls.get(d).ctx();
        }
        0
    }

    /// Whether template-argument flags `f` make a node dependent.
    pub(crate) fn dependent_flags(f: TypeFlags) -> bool {
        f.intersects(TypeFlags::DEPENDENT_INSTANTIATION | TypeFlags::UNEXPANDED_PACK)
    }
}

#[cfg(test)]
mod tests {
    use super::{DeclId, MultiLevelArgs, Sema, Substituter};
    use kiln_ast::decl::{DeclKind, TagKind};
    use kiln_ast::names::DeclName;
    use kiln_ast::types::{TargetTypes, TypeContext};
    use kiln_ast::{Ast, DeclHead, QualType};
    use kiln_source::Loc;
    use kiln_source::symbol::Interner;
    use std::sync::Arc;

    /// A class with members `a`, `b`, `c`, and an instance of it that has
    /// no member yet; with whether each is "not reached".
    struct Members {
        inst: DeclId,
        m: [DeclId; 3],
    }

    impl Members {
        fn new(s: &mut Sema<'_, '_>) -> Self {
            let tu = s.ast.tu;
            let class = |s: &mut Sema<'_, '_>| {
                let r = s.builder().record(
                    DeclHead::new(tu, DeclName::EMPTY, Loc::INVALID),
                    TagKind::Struct,
                    None,
                );
                s.builder().begin_record_definition(r).expect("first definition");
                r
            };
            let (pattern, inst) = (class(s), class(s));
            let m = [(); 3].map(|()| {
                let h = DeclHead::new(pattern, DeclName::EMPTY, Loc::INVALID);
                s.builder().typedef(h, DeclKind::TypeAlias, QualType::INT, None)
            });
            Self { inst, m }
        }

        fn not_reached(&self, s: &mut Sema<'_, '_>) -> [bool; 3] {
            let args = MultiLevelArgs::default();
            let sub = Substituter::new(s, &args);
            self.m.map(|d| sub.member_not_reached(d, self.inst))
        }
    }

    fn with_members(f: impl FnOnce(&mut Sema<'_, '_>, Members)) {
        let sm = kiln_source::SourceManager::new();
        let sink = kiln_diag::MemorySink::new();
        let engine = kiln_diag::DiagEngine::new(&sm, &kiln_diag::DiagOptions::default(), sink);
        let target = TargetTypes::default();
        let ast = Ast::new(Arc::new(Interner::new()), TypeContext::new(target.clone()));
        let mut s = Sema::new(ast, &engine, target);
        let members = Members::new(&mut s);
        f(&mut s, members);
    }

    /// WP-5944: a member absent from a finished instance is dropped (an
    /// internal error), not "not yet instantiated".
    #[test]
    fn member_not_reached_only_while_the_class_is_defined() {
        with_members(|s, x| {
            assert_eq!(x.not_reached(s), [false; 3]);
            s.defining.push(x.inst);
            assert_eq!(x.not_reached(s), [true; 3]);
        });
    }

    /// WP-5944: the member whose own declaration is being instantiated has
    /// been reached.
    #[test]
    fn member_not_reached_excludes_the_member_in_progress() {
        with_members(|s, x| {
            s.defining.push(x.inst);
            s.inst.stack.member_salt = x.m[1].index();
            assert_eq!(x.not_reached(s), [true, false, true]);
        });
    }

    /// WP-5944: a member with a later member already instantiated has been
    /// reached; the ones after that have not.
    #[test]
    fn member_not_reached_excludes_members_before_a_recorded_one() {
        with_members(|s, x| {
            s.defining.push(x.inst);
            s.ast.templates.record_member(x.inst, x.m[1], x.m[1]);
            assert_eq!(x.not_reached(s), [false, false, true]);
        });
    }
}
