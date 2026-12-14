//! Lambda expressions ([expr.prim.lambda]; WP-075, spec/sema-lambda.md).
//!
//! The parser drives a lambda through four entry points, in order:
//! [`Sema::act_on_lambda_start`] at the *lambda-introducer* creates the
//! closure class ([expr.prim.lambda.closure]/1) and starts its
//! definition; [`Sema::act_on_lambda_declarator`] after the
//! *lambda-declarator* creates the function call operator and opens its
//! body; [`Sema::act_on_lambda_end`] at the `}` closes the body, adds the
//! capture fields and the conversion to function pointer, completes the
//! closure and returns the `LambdaExpr`. [`Sema::act_on_lambda_error`]
//! abandons a lambda whose body could not be parsed.

use kiln_ast::decl::{
    Access, ConstexprKind, DeclFlags, DeclKind, EnumData, FnSpec, FnStorage, ParamData,
};
use kiln_ast::ids::{AttrId, ExprId, LambdaId, StmtId};
use kiln_ast::lambda::{CaptureDefault, CaptureKind, ClosureThunk, LambdaData};
use kiln_ast::names::{DeclName, OverloadedOperator};
use kiln_ast::types::{AutoKeyword, ExcSpec, FuncInfo, Quals, RefQual, TypeView};
use kiln_ast::{DeclHead, DeclId, QualType};
use kiln_diag::DiagId;
use kiln_source::Loc;
use kiln_source::symbol::Symbol;

use crate::Sema;
use crate::decl::MergedDefault;
use crate::declspec::{Chunk, Declarator, DefaultArg, ParamInfo};
use crate::scope::{Scope, ScopeKind};

mod capture;
mod generic;
mod owner;

/// One *capture* of a *lambda-capture* as written ([expr.prim.lambda.capture]/1).
#[derive(Clone, Debug)]
pub struct LambdaCaptureSpec {
    /// What is captured and how.
    pub kind: CaptureKind,
    /// The identifier of a simple or init capture.
    pub name: Option<(Symbol, Loc)>,
    /// Where the capture begins (`&`, `this`, `*` or the identifier).
    pub loc: Loc,
    /// The capture's last token (clang's `ExplicitCaptureRanges` end, for
    /// the `-Wunused-lambda-capture` fix-it); `Loc::INVALID` when rebuilt
    /// by template instantiation.
    pub end: Loc,
    /// The `,` immediately after this capture, or `Loc::INVALID` (WP-3703).
    pub comma: Loc,
    /// The `...` of a pack capture.
    pub ellipsis: Option<Loc>,
    /// The initializer of an init-capture, with its syntax as for a
    /// variable's ([`kiln_ast::decl::InitStyle`]): `= e` and `= {...}`
    /// are [`InitStyle::C`](kiln_ast::decl::InitStyle::C), `(e, ...)` is
    /// `Call`, `{...}` is `List` ([expr.prim.lambda.capture]/6).
    pub init: Option<(kiln_ast::decl::InitStyle, crate::init::Initializer)>,
    /// The variable a simple capture names, already resolved (a lambda
    /// rebuilt by template instantiation); `None` looks the name up.
    pub var: Option<DeclId>,
}

/// A *lambda-introducer* ([expr.prim.lambda.general]/1).
#[derive(Clone, Debug, Default)]
pub struct LambdaIntroducer {
    /// The `[`.
    pub lbracket: Loc,
    /// The `]`.
    pub rbracket: Loc,
    /// The *capture-default*.
    pub default: CaptureDefault,
    /// Where the *capture-default* is written.
    pub default_loc: Loc,
    /// The `,` immediately after the *capture-default*, or `Loc::INVALID` (WP-3703).
    pub default_comma: Loc,
    /// The explicit captures, in order.
    pub captures: Vec<LambdaCaptureSpec>,
}

/// The *lambda-specifier-seq* and what else the parser collected from
/// the *lambda-declarator* ([expr.prim.lambda.general]/1).
#[derive(Clone, Debug, Default)]
pub struct LambdaSpecifiers {
    /// `mutable`.
    pub mutable: Option<Loc>,
    /// `constexpr`.
    pub constexpr: Option<Loc>,
    /// `consteval`.
    pub consteval: Option<Loc>,
    /// `static`.
    pub static_: Option<Loc>,
    /// A parenthesized parameter list was written.
    pub explicit_params: bool,
    /// The attributes appertaining to the function call operator or its
    /// type.
    pub attrs: Vec<AttrId>,
}

/// One entry recorded by [`ManglingState::begin_probe`]: the numbering key
/// `(context, <lambda-sig>)` and whether the closure was created while
/// substituting a default template argument ([`ManglingState::template_default`]).
#[derive(Debug, Clone)]
pub(crate) struct ProbeEntry {
    pub(crate) key: (DeclId, String),
    pub(crate) template_default: bool,
}

/// What decides a closure type's mangling number (clang
/// `getCurrentMangleNumberContext`, `ItaniumNumberingContext`).
#[derive(Debug, Default, kiln_snap::Snap)]
pub(crate) struct ManglingState {
    /// The variable whose initializer may be being parsed (set when it is
    /// declared, cleared at its initializer's end).
    pub(crate) var: Option<DeclId>,
    /// The parameter whose delayed default argument is being parsed.
    pub(crate) default_arg: Option<DeclId>,
    /// A default template argument is being parsed or substituted: a
    /// lambda in it at namespace or class scope is numbered in that
    /// scope (clang 19 and 22: `template<class T = decltype([]{})>` is
    /// `UlvE_`, not `$_0`; WP-1062).
    pub(crate) template_default: bool,
    /// The mangling the next closure numbered takes as is: a default
    /// template argument's lambda substituted at a use (clang gives each
    /// use a new closure type that mangles as the default's).
    pub(crate) inherited: Option<kiln_ast::lambda::LambdaMangling>,
    /// The function whose template's specialization is being deduced and
    /// its signature substituted: the template's pattern (clang
    /// `DeduceTemplateArguments` runs under `ContextRAII(getTemplatedDecl())`).
    /// A lambda created there at namespace or class level (in a return,
    /// parameter or non-type template parameter type) is numbered in
    /// that function and mangles as its local entity (`_ZZ3retT_EUlvE_`;
    /// WP-1077).
    /// With the template's semantic context, where those closures are
    /// created.
    pub(crate) signature: Option<(DeclId, DeclId)>,
    /// The trailing return types, as parsed, that hold a
    /// lambda-expression ([`Sema::act_on_trailing_return_type`]): a
    /// call with explicit template arguments substitutes such a return
    /// type with them too, so its closures take numbers twice
    /// (spec/sema-lambda.md §3.5, WP-1086).
    pub(crate) trailing_lambdas: kiln_source::fx::FxHashSet<QualType>,
    /// The last number given per numbering context (a function, or the
    /// variable, data member or parameter whose initializer holds the
    /// lambda) and <lambda-sig> (the explicit template parameters, the
    /// template-head's requires-clause and the parameter types).
    numbers: kiln_source::fx::FxHashMap<(DeclId, String), u32>,
    /// The numbers given while a pack expansion's pattern is probed for
    /// its packs (`templ::pack`) or a template-id is probed in
    /// `resolve_single_template_id`: the probe's lambdas are discarded when
    /// it found a pack or deferred, and their numbers with them, as clang
    /// never creates them. Transient: always `None` at snapshot boundaries.
    #[snap(skip)]
    journal: Option<Vec<ProbeEntry>>,
}

impl ManglingState {
    /// Whether a probe journal is currently open (always `false` at
    /// snapshot boundaries).
    pub(crate) fn has_open_probe(&self) -> bool {
        self.journal.is_some()
    }

    /// Starts journaling the numbers given; returns the enclosing
    /// journal for [`Self::end_probe`].
    pub(crate) fn begin_probe(&mut self) -> Option<Vec<ProbeEntry>> {
        self.journal.replace(Vec::new())
    }

    /// Ends a probe begun by [`Self::begin_probe`]: with `discard`, the
    /// numbers it gave are taken back; otherwise they stay and join the
    /// enclosing journal.
    pub(crate) fn end_probe(&mut self, outer: Option<Vec<ProbeEntry>>, discard: bool) {
        let mine = std::mem::replace(&mut self.journal, outer).unwrap_or_default();
        if discard {
            for e in mine {
                if let Some(n) = self.numbers.get_mut(&e.key) {
                    *n = n.saturating_sub(1);
                }
            }
        } else if let Some(j) = self.journal.as_mut() {
            j.extend(mine);
        }
    }

    /// Ends a probe begun by [`Self::begin_probe`], keeping its numbers:
    /// returns the entries it numbered (one entry per number given). Only
    /// an outermost probe returns them; inside another probe they join
    /// that one's journal and nothing is returned, so a caller never
    /// takes back numbers an enclosing probe may discard too.
    pub(crate) fn end_probe_keys(&mut self, outer: Option<Vec<ProbeEntry>>) -> Vec<ProbeEntry> {
        let mine = std::mem::replace(&mut self.journal, outer).unwrap_or_default();
        if let Some(j) = self.journal.as_mut() {
            j.extend(mine);
            return Vec::new();
        }
        mine
    }

    /// The last number given in numbering context and <lambda-sig> `key`.
    pub(crate) fn number_of(&self, key: &(DeclId, String)) -> u32 {
        self.numbers.get(key).copied().unwrap_or(0)
    }

    /// Sets the last number given in `key`: the next closure numbered
    /// there takes `n + 1` (spec/sema-lambda.md §3.5, the re-resolution
    /// of a function template-id, WP-1170).
    pub(crate) fn set_number(&mut self, key: &(DeclId, String), n: u32) {
        if let Some(x) = self.numbers.get_mut(key) {
            *x = n;
        } else if n > 0 {
            let _ = self.numbers.insert(key.clone(), n);
        }
    }
}

/// The [`ManglingState`] numbering sites a function template
/// specialization's signature replaced ([`Sema::begin_signature_mangling`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct SignatureSite {
    var: Option<DeclId>,
    default_arg: Option<DeclId>,
    template_default: bool,
    signature: Option<(DeclId, DeclId)>,
}

/// A lambda whose body is being analysed: what [`Sema`] saved on entry.
#[derive(Debug)]
#[allow(clippy::struct_excessive_bools, reason = "independent per-lambda flags")]
pub(crate) struct LambdaScope {
    pub(crate) id: LambdaId,
    pub(crate) closure: DeclId,
    pub(crate) call_op: Option<DeclId>,
    /// `scopes.len()` before the body's function scope: the scopes below
    /// belong to the enclosing context.
    pub(crate) depth: usize,
    pub(crate) saved_ctx: DeclId,
    /// Where a re-entered qualified declarator was written, until the
    /// lambda can be reached through its written owner.
    declarator_lexical_ctx: Option<DeclId>,
    saved_pending_odr: Vec<ExprId>,
    saved_pending_tid_uses: Vec<crate::class::PendingTidUse>,
    saved_potential_caps: Vec<ExprId>,
    saved_cleanup: crate::class::CleanupState,
    saved_unevaluated: u32,
    saved_decltype_calls: Vec<(u32, Vec<crate::deduce::DeferredCall>)>,
    saved_immediate: u32,
    saved_imm: crate::consteval::SavedImm,
    saved_extend: Option<Vec<ExprId>>,
    saved_ctor_entity: Option<(crate::class::InitEntity, kiln_ast::expr::ConstructionKind)>,
    /// The enclosing [`ManglingState`] numbering site: `var`,
    /// `default_arg`, `template_default`.
    saved_mangle_site: (Option<DeclId>, Option<DeclId>, bool),
    pub(crate) body_open: bool,
    /// The closure type's declaration extent, open from the introducer
    /// through the lambda-declarator and, for a deduced return type, the
    /// body (spec/ast.md §18.14.11, WP-5062).
    head_extent: Option<crate::written_keys::MemberExtent>,
    /// The extent holding the body's reads, watched for the body's own
    /// miss ([`Sema::hold_lambda_body`], WP-5089); under a written return
    /// type, a namespace-scope declaration's extent holds the body out of
    /// the declaration.
    body_hold: Option<crate::written_keys::LambdaBodyHold>,
    /// The body names a parameter pack of an enclosing template that it
    /// does not expand: the lambda-expression contains an unexpanded
    /// pack ([temp.variadic]/5; clang's
    /// `LambdaScopeInfo::ContainsUnexpandedParameterPack`).
    has_packs: bool,
    /// The packs behind `has_packs`: declared outside this lambda
    /// (clang's `LambdaScopeInfo::LocalPacks` are the complement, which
    /// are diagnosed in the body; [`Sema::lambda_unexpanded`]).
    packs: Vec<DeclId>,
    /// `constexpr` or `consteval` was written (the static invoker is then
    /// constexpr or consteval too; the body gets the constexpr rules).
    explicit_constexpr: bool,
    /// `templ.heads.len()` at the introducer: a deeper head after the
    /// parameters is a generic lambda's invented one.
    pub(crate) heads: usize,
    /// `templ.invented` at the introducer: the invented parameters of an
    /// enclosing abbreviated function template whose declarator holds
    /// this lambda (a trailing *requires-clause* or a default argument,
    /// `void f(auto p) requires requires { [](int) {}(p); }`), restored
    /// when the lambda ends ([dcl.fct]/22).
    saved_invented: u16,
    /// `scopes.len()` at the introducer: a template parameter scope above
    /// it is the lambda's *template-parameter-list*.
    scope_base: usize,
    /// The call operator's template decl (a generic lambda).
    call_template: Option<DeclId>,
    /// The type of the member of each capture so far, in order.
    pub(crate) cap_tys: Vec<QualType>,
    /// The init-captures whose variables the body declares.
    init_caps: Vec<capture::InitCapture>,
    /// The init-capture variables by name, in scope from the
    /// introducer on (P2036: in the *lambda-declarator* too; the body
    /// declares them in its own scope).
    pub(crate) init_cap_vars: Vec<(Symbol, DeclId)>,
    /// The local entities (`None`: `*this`) this lambda captured
    /// implicitly whose every reference so far is in one of its contract
    /// assertions, with the first such reference
    /// ([expr.prim.lambda.closure]/10; [`Sema::note_contract_capture_use`]).
    pub(crate) contract_caps: Vec<(Option<DeclId>, Loc)>,
    /// Per capture, in order: bit 0 odr-used, bit 1 named without an
    /// odr-use (clang `Capture::markUsed`), for `-Wunused-lambda-capture`.
    pub(crate) cap_use: Vec<u8>,
    /// Per explicit capture, in order: its written range (begin, last
    /// token); empty when an explicit capture was rejected, which turns
    /// the warning off as clang's `ExprError` does.
    pub(crate) cap_ranges: Vec<(Loc, Loc)>,
    /// Declarations in the body that shadow a local entity or a field,
    /// with it, for a lambda with a capture-default: diagnosed once the
    /// captures are known (clang `LambdaScopeInfo::ShadowingDecls`).
    pub(crate) shadowing: Vec<(DeclId, DeclId)>,
    /// A never-dependent closure ([`Sema::substituted_lambda_never_dependent`])
    /// is built outside any template: the dependent depth at its
    /// introducer, restored at its end.
    saved_dependent_depth: Option<u32>,
    /// A capture of this lambda failed (clang `Capture::isInvalid`): the
    /// lambda-expression is invalid (`BuildLambdaExpr`), so no warning
    /// about it follows.
    pub(crate) capture_failed: bool,
    /// Variable length array bounds evaluated outside this lambda that
    /// its body uses other than through a captured variable's type
    /// (`sizeof(A)` of a block-scope `typedef int A[n];`, `typeof(a)`):
    /// captured with the captured variables' at the `}`
    /// ([`CaptureKind::VlaBound`], `Sema::note_vla_type_use`).
    pub(crate) vla_bounds: Vec<ExprId>,
    /// The number of expressions when the lambda started: an expression
    /// with a higher index (a variable length array bound written in the
    /// body) was built inside it ([`Sema::note_vla_type_use`]).
    pub(crate) first_expr: usize,
    /// True once the *parameter-declaration-clause* of this lambda has been
    /// parsed (before `noexcept`, trailing return type, and trailing
    /// `requires`-clause, where clang already enters the call operator's
    /// `DeclContext`; WP-3953).
    pub(crate) post_params: bool,
    /// The call operator is not declared yet while its exception
    /// specification is parsed or substituted. Lambdas formed there
    /// provisionally take numbers in the closure's context.
    exception_spec_open: bool,
    exception_lambdas: Vec<LambdaId>,
}

impl LambdaScope {
    #[cfg(debug_assertions)]
    pub(crate) fn assert_no_dangling_expr_ids(&self, limit: u32) {
        let Self {
            id: _,
            closure: _,
            call_op: _,
            depth: _,
            saved_ctx: _,
            declarator_lexical_ctx: _,
            saved_pending_odr,
            saved_pending_tid_uses,
            saved_potential_caps,
            saved_cleanup: _,
            saved_unevaluated: _,
            saved_decltype_calls: _,
            saved_immediate: _,
            saved_imm: _,
            saved_extend,
            saved_ctor_entity: _,
            saved_mangle_site: _,
            body_open: _,
            head_extent: _,
            body_hold: _,
            has_packs: _,
            packs: _,
            explicit_constexpr: _,
            heads: _,
            saved_invented: _,
            scope_base: _,
            call_template: _,
            cap_tys: _,
            init_caps: _,
            init_cap_vars: _,
            contract_caps: _,
            cap_use: _,
            cap_ranges: _,
            shadowing: _,
            saved_dependent_depth: _,
            capture_failed: _,
            vla_bounds,
            first_expr: _,
            post_params: _,
            exception_spec_open: _,
            exception_lambdas: _,
        } = self;
        for &e in saved_pending_odr {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in LambdaScope::saved_pending_odr");
        }
        for u in saved_pending_tid_uses {
            assert!(
                u.ule.index() <= limit && u.at.index() <= limit,
                "dangling ExprId ({:?}, {:?}) in LambdaScope::saved_pending_tid_uses",
                u.ule,
                u.at
            );
        }
        for &e in saved_potential_caps {
            assert!(
                e.index() <= limit,
                "dangling ExprId {e:?} in LambdaScope::saved_potential_caps"
            );
        }
        if let Some(ext) = saved_extend {
            for &e in ext {
                assert!(e.index() <= limit, "dangling ExprId {e:?} in LambdaScope::saved_extend");
            }
        }
        for &e in vla_bounds {
            assert!(e.index() <= limit, "dangling ExprId {e:?} in LambdaScope::vla_bounds");
        }
    }
}

impl Sema<'_, '_> {
    /// The *lambda-introducer* `intro`: creates the closure type, an
    /// unnamed class in the innermost enclosing context
    /// ([expr.prim.lambda.closure]/1-2), and starts its definition.
    pub fn act_on_lambda_start(&mut self, intro: &LambdaIntroducer) -> LambdaId {
        self.check_non_local_capture_default(intro);
        let lexical = self
            .declarator_records
            .last()
            .filter(|scope| scope.ctx == self.ctx && self.kind_of(scope.ctx) == DeclKind::CXXRecord)
            .map(|scope| scope.saved_ctx);
        let id = self.act_on_lambda_start_in(intro, false, false, None);
        self.lambdas.last_mut().expect("open lambda").declarator_lexical_ctx = lexical;
        id
    }

    /// The next lexical context for a block directive inside a closure.
    /// A class-qualified declarator's lambda uses the saved lexical context
    /// while it is being parsed. A namespace-qualified declarator enters
    /// the namespace, which the closure keeps after parsing and across PCH
    /// or BMI. A lambda in a function body reaches the written namespace
    /// through its owner.
    pub(crate) fn block_using_closure_parent(&self, closure: DeclId) -> Option<DeclId> {
        let owner = self.ast.closure_owner(closure)?;
        self.lambdas
            .iter()
            .rev()
            .find(|l| l.closure == closure)
            .and_then(|l| l.declarator_lexical_ctx)
            .or_else(|| {
                if self.ast.decls.get(closure).has(DeclFlags::HAS_LEXICAL_CTX) {
                    self.ast.decls.lexical_ctx(closure)
                } else {
                    self.ast
                        .decls
                        .get(closure)
                        .ctx()
                        .filter(|&ctx| self.kind_of(ctx) == DeclKind::Namespace)
                        .or(Some(owner))
                }
            })
    }

    /// Marks the innermost open lambda as past its parameter-declaration-clause
    /// (entering its `noexcept`, trailing return type, and trailing
    /// `requires`-clause, which clang parses inside the call operator's
    /// `DeclContext`; WP-3953).
    pub fn act_on_lambda_post_params(&mut self) {
        if let Some(l) = self.lambdas.last_mut()
            && !l.body_open
        {
            l.post_params = true;
        }
    }

    /// Whether the innermost lambda is processing its exception spec.
    pub fn set_lambda_exception_spec_open(&mut self, open: bool) {
        if let Some(l) = self.lambdas.last_mut() {
            debug_assert!(!l.body_open);
            l.exception_spec_open = open;
        }
    }

    /// [expr.prim.lambda.capture]/3: a *capture-default* only in a
    /// lambda-expression whose innermost enclosing scope is a block
    /// scope, or in a default member initializer (CWG1632: where `this`
    /// could be captured). Clang's `ActOnLambdaExpressionAfterIntroducer`
    /// test: the closure's parent is not a function and `this` is not
    /// capturable here. Checked once, at the definition (a simple-capture
    /// there fails as a capture of a non-automatic variable). A statement
    /// expression's block in a local class's default argument is a block
    /// scope ([`Sema::block_decl_ctx`]; WP-2474).
    ///
    /// In a lambda's post-parameter declarator clauses (`noexcept`, `->`,
    /// trailing `requires`), clang has already entered the call operator's
    /// `DeclContext`. Inside a `requires`-expression (`RequiresExprBody`),
    /// clang 19 unwraps `RequiresExprBody` to its enclosing function, whereas
    /// clang 22 treats `RequiresExprBody` itself as non-function scope so a
    /// capture-default is allowed only when `this` is capturable (WP-3953).
    fn check_non_local_capture_default(&mut self, intro: &LambdaIntroducer) {
        if intro.default == CaptureDefault::None {
            return;
        }
        let mut dc = self.block_decl_ctx();
        let in_req_body = self.kind_of(dc) == DeclKind::RequiresExprBody;
        if in_req_body && self.clang_compat < 22 {
            while self.kind_of(dc) == DeclKind::RequiresExprBody {
                let Some(p) = self.ast.decls.get(dc).ctx() else { break };
                dc = p;
            }
        }
        let in_post_params = (!in_req_body || self.clang_compat < 22)
            && self
                .lambdas
                .get(self.lambda_base..)
                .unwrap_or_default()
                .last()
                .is_some_and(|l| !l.body_open && l.post_params && l.saved_ctx == dc);
        if !is_function(self.kind_of(dc)) && !in_post_params && !self.this_capturable() {
            self.error(DiagId::sema_lambda_capture_default_non_local, intro.default_loc);
        }
    }

    /// [`Sema::act_on_lambda_start`]; `never_dependent` for a lambda
    /// substituted where its closure type is not dependent
    /// ([`Sema::substituted_lambda_never_dependent`]), `always_dependent`
    /// for one substituted where it is
    /// ([`Sema::substituted_lambda_always_dependent`]).
    pub(crate) fn act_on_lambda_start_in(
        &mut self,
        intro: &LambdaIntroducer,
        never_dependent: bool,
        always_dependent: bool,
        lexical_ctx: Option<DeclId>,
    ) -> LambdaId {
        // A never-dependent closure type is not a declaration in a
        // dependent context, nor are its members (clang: its
        // `DeclContext` is not dependent). An always-dependent one is,
        // with its members, as in a template definition (WP-3860).
        let saved_dependent_depth = if never_dependent {
            Some(std::mem::take(&mut self.ast.templates.dependent_depth))
        } else if always_dependent {
            let d = self.ast.templates.dependent_depth;
            self.ast.templates.dependent_depth = d + 1;
            Some(d)
        } else {
            None
        };
        // Clang 22 uses the scoped member enum as the closure's context
        // outside functions. A local class keeps its closure context even
        // when its enclosing function was instantiated.
        let mut ctx = self.ctx;
        while self.kind_of(ctx) == DeclKind::Enum {
            let Some(parent) = self.ast.decls.get(ctx).ctx() else { break };
            if self.clang_compat >= 22
                && self.kind_of(parent) == DeclKind::CXXRecord
                && self.ast.decls.enumeration(ctx).is_some_and(EnumData::is_scoped)
                && self.enclosing_function(parent).is_none()
                && (self.is_dependent_decl_context(parent)
                    || self.inst.stack.in_non_alias_instantiation())
            {
                break;
            }
            ctx = parent;
        }
        let h = DeclHead::new(ctx, DeclName::EMPTY, intro.lbracket).flags(DeclFlags::IMPLICIT);
        let h = lexical_ctx.map_or(h, |ctx| h.lexical(ctx));
        let closure = self.builder().closure_record(h, never_dependent);
        let _ = self.builder().begin_record_definition(closure);
        let mut data = LambdaData::new(closure, intro.lbracket);
        data.default = intro.default;
        data.default_loc = intro.default_loc;
        data.rbracket = intro.rbracket;
        let id = self.ast.exprs.lambdas.push(data);
        self.ast.decls.set_closure(closure, id);
        self.note_closure_owner(closure);
        // clang describes every closure type in full under limited `-g`
        // (even one only named by `decltype`): the lambda-expression
        // creates its object.
        self.ast.decls.set_complete_definition_required(closure);
        // The closure's declarations (its call operator's signature) are
        // read from here (spec/ast.md §18.14.11, WP-5062).
        let head_extent = self.begin_class_extent(closure);
        self.lambdas.push(LambdaScope {
            id,
            closure,
            call_op: None,
            depth: self.scopes.len(),
            saved_ctx: self.ctx,
            declarator_lexical_ctx: None,
            saved_pending_odr: Vec::new(),
            saved_pending_tid_uses: Vec::new(),
            saved_potential_caps: Vec::new(),
            saved_cleanup: crate::class::CleanupState::default(),
            saved_unevaluated: 0,
            saved_decltype_calls: Vec::new(),
            saved_immediate: 0,
            saved_imm: crate::consteval::SavedImm::default(),
            saved_extend: None,
            saved_ctor_entity: None,
            saved_mangle_site: (None, None, false),
            body_open: false,
            head_extent,
            body_hold: None,
            has_packs: false,
            packs: Vec::new(),
            explicit_constexpr: false,
            heads: self.templ.heads.len(),
            saved_invented: self.templ.invented,
            scope_base: self.scopes.len(),
            call_template: None,
            cap_tys: Vec::new(),
            init_caps: Vec::new(),
            init_cap_vars: Vec::new(),
            contract_caps: Vec::new(),
            cap_use: Vec::new(),
            cap_ranges: Vec::new(),
            shadowing: Vec::new(),
            saved_dependent_depth,
            capture_failed: false,
            vla_bounds: Vec::new(),
            first_expr: self.ast.exprs.len(),
            post_params: false,
            exception_spec_open: false,
            exception_lambdas: Vec::new(),
        });
        self.act_on_explicit_captures(id, intro);
        self.create_init_capture_vars(id);
        id
    }

    /// Whether a lambda-expression substituted here gets a dependent
    /// closure type whatever its context: directly under an alias
    /// template frame that substitutes dependent arguments or names its
    /// template through a dependent name (`TemplState::dependent_subst_frame`;
    /// clang `TemplateInstantiator::ComputeLambdaDependency`'s
    /// `LDK_AlwaysDependent`; WP-3860). `AT<T>` in a template definition
    /// is still a pattern ([temp.dep.type]/9, [expr.prim.lambda.closure]/2):
    /// the lambda's call is value-dependent there ([temp.dep.constexpr]/2)
    /// and is evaluated once the arguments are known.
    pub(crate) fn substituted_lambda_always_dependent(&self) -> bool {
        self.templ.dependent_subst_frame == Some(self.inst.stack.len())
    }

    /// Marks the innermost instantiation frame (an alias template's) as
    /// substituting dependent arguments when `dependent` ([`Sema::substituted_lambda_always_dependent`]);
    /// returns the previous mark, which the caller restores before it
    /// pops the frame.
    pub(crate) fn enter_dependent_subst_frame(&mut self, dependent: bool) -> Option<usize> {
        let mark = dependent.then_some(self.inst.stack.len());
        std::mem::replace(&mut self.templ.dependent_subst_frame, mark)
    }

    /// Whether a lambda-expression substituted here gets a closure type
    /// that is never dependent (clang `TransformLambdaExpr`'s
    /// `LDK_NeverDependent`; spec/sema-lambda.md §9): in an unevaluated
    /// operand or a constant-evaluated context, in a namespace or a
    /// context whose parent is not dependent. Instantiating `S<int>`
    /// substitutes the signature of its member template
    /// `template<class U> auto f(U) -> decltype([]{})` in `S<int>`, so
    /// that closure type is not dependent although `U` is open, and
    /// `decltype` of it is the closure type ([temp.dep.expr]/3,
    /// [expr.prim.lambda.closure]/2). Clang 22 also excludes a context
    /// in a generic lambda's closure. A lambda that is always dependent
    /// ([`Sema::substituted_lambda_always_dependent`]) is not one.
    pub(crate) fn substituted_lambda_never_dependent(&self) -> bool {
        if self.unevaluated == 0
            && (self.templ.member_head_default || !self.in_constant_evaluated())
        {
            return false;
        }
        if self.substituted_lambda_always_dependent() {
            return false;
        }
        // A requires-expression's body does not count.
        let mut dc = self.ctx;
        while self.ast.decls.get(dc).kind() == DeclKind::RequiresExprBody {
            match self.ast.decls.get(dc).ctx() {
                Some(p) => dc = p,
                None => return false,
            }
        }
        if matches!(
            self.ast.decls.get(dc).kind(),
            DeclKind::TranslationUnit
                | DeclKind::Namespace
                | DeclKind::LinkageSpec
                | DeclKind::Export
        ) {
            return true;
        }
        let Some(parent) = self.ast.decls.get(dc).ctx() else { return true };
        if self.clang_compat >= 22
            && self
                .ast
                .closure_lambda(parent)
                .and_then(|l| self.ast.exprs.lambdas.get(l).call_op)
                .is_some_and(|op| self.ast.described_template(op).is_some())
        {
            return false;
        }
        !self.is_dependent_decl_context(parent)
    }

    /// Whether declaration context `d` is dependent (clang
    /// `DeclContext::isDependentContext`): a template's pattern, a
    /// declaration in one, or a dependent closure type.
    pub(crate) fn is_dependent_decl_context(&self, d: DeclId) -> bool {
        let decl = self.ast.decls.get(d);
        if self.ast.closure_lambda(d).is_some() {
            return decl.ty().is_some_and(|t| self.is_dependent_type(t));
        }
        decl.has(DeclFlags::DEPENDENT_CTX)
            || self.ast.described_template(d).is_some()
            || decl.kind() == DeclKind::ClassTemplatePartialSpecialization
            || self.ast.partial_spec_info(d).is_some()
    }

    /// The number of template heads outside the innermost lambda whose
    /// body is open (0 outside lambda bodies): a declaration in the body
    /// cannot be headed by them ([`Sema::take_template_head`]). The
    /// lambdas around a point of instantiation do not count
    /// ([`Sema::lambda_base`]).
    pub(crate) fn lambda_head_floor(&self) -> usize {
        let inner = self.lambdas.get(self.lambda_base..).unwrap_or_default();
        inner.iter().rev().find(|l| l.body_open).map_or(0, |l| l.heads)
    }

    /// Whether the innermost lambda's declarator is being parsed and
    /// the lambda has no template head of its own yet: an `auto`
    /// parameter there starts the lambda's invented head
    /// ([expr.prim.lambda.general]/6), even where the enclosing head is
    /// still open (a concept's constraint-expression, a requires-clause;
    /// [`Sema::act_on_invented_template_param`]).
    pub(crate) fn in_headless_lambda_declarator(&self) -> bool {
        let inner = self.lambdas.get(self.lambda_base..).unwrap_or_default();
        inner.last().is_some_and(|l| !l.body_open && l.heads == self.templ.heads.len())
    }

    /// `<` after the *lambda-introducer*: opens the lambda's
    /// *template-parameter-list* ([expr.prim.lambda.general]/1), a head
    /// one level deeper than the enclosing ones. Closed with the lambda.
    pub fn act_on_lambda_template_params_start(&mut self, l_angle: Loc) {
        let depth = self.template_depth();
        self.templ.heads.push(crate::templ::HeadBuild::explicit(l_angle, depth));
        self.scopes.push(Scope::new(ScopeKind::TemplateParams, None));
        self.ast.templates.dependent_depth += 1;
    }

    /// Pops the template heads (and the parameter scope of a written
    /// *template-parameter-list*) a generic lambda pushed, and restores
    /// the enclosing declarator's count of invented parameters.
    fn pop_lambda_heads(&mut self, heads: usize, scope_base: usize, invented: u16) {
        while self.templ.heads.len() > heads {
            self.templ.heads.pop();
            self.ast.templates.dependent_depth =
                self.ast.templates.dependent_depth.saturating_sub(1);
        }
        self.templ.invented = invented;
        while self.scopes.len() > scope_base
            && self.scopes.last().is_some_and(|s| s.kind == ScopeKind::TemplateParams)
        {
            self.scopes.pop();
        }
    }

    /// The default arguments of lambda parameters `params`, checking
    /// that every parameter after one with a default argument has one
    /// too ([dcl.fct.default]/4).
    fn lambda_default_args(&mut self, params: &[ParamInfo]) -> Vec<MergedDefault> {
        if let Some(first) = params.iter().position(|p| p.default_arg != DefaultArg::None) {
            for p in params.iter().skip(first + 1) {
                if p.default_arg != DefaultArg::None
                    || p.invalid
                    || self.ast.types.kind(p.ty.ty()) == kiln_ast::types::TypeKind::PackExpansion
                {
                    continue;
                }
                let msg = match p.name {
                    Some((n, _)) => self
                        .diag(DiagId::sema_missing_default_arg, p.loc)
                        .arg(self.ast.symbols().as_str(n).to_string()),
                    None => self.diag(DiagId::sema_missing_default_arg_unnamed, p.loc),
                };
                self.emit(msg);
            }
        }
        params
            .iter()
            .map(|p| match p.default_arg {
                DefaultArg::Parsed(e) => MergedDefault::Parsed(e),
                _ => MergedDefault::None,
            })
            .collect()
    }

    /// The call operator's type `ty` as written, adjusted: clang
    /// `getDummyLambdaType` makes it `auto () const -> R` with no
    /// parameter-declaration-clause, and a GNU `noreturn` makes it a
    /// `noreturn` function type, and so the conversion function's
    /// pointer (spec/types.md §5.4).
    fn adjust_lambda_call_type(
        &mut self,
        mut ty: QualType,
        specs: &LambdaSpecifiers,
        d: &Declarator,
    ) -> QualType {
        if !specs.explicit_params
            && let TypeView::Function(p) = self.ast.types.view(ty.ty())
            && !p.info().trailing_return()
        {
            let params = self.ast.types.params(&p).to_vec();
            let exc = self.ast.types.exc_spec(&p);
            let info = p.info().with_trailing_return(true);
            ty = self.ast.types.function(p.ret(), &params, info, exc);
        }
        let mut written: Vec<AttrId> = specs.attrs.iter().chain(&d.attrs).copied().collect();
        let ty = self.apply_noreturn_attrs(ty, &written);
        self.apply_cc_attrs(ty, &mut written, true)
    }

    /// The *lambda-declarator* `d` (a member declarator whose single
    /// function chunk holds the parameters, the *noexcept-specifier* and
    /// the trailing return type) with specifiers `specs`: declares the
    /// function call operator ([expr.prim.lambda.closure]/4-5) and opens
    /// its body.
    pub fn act_on_lambda_declarator(
        &mut self,
        id: LambdaId,
        mut d: Declarator,
        specs: &LambdaSpecifiers,
    ) {
        let Some(top) = self.lambdas.last() else { return };
        debug_assert_eq!(top.id, id);
        let closure = top.closure;
        // [expr.prim.lambda.general]/6: a *template-parameter-list* or an
        // `auto` parameter makes the call operator a member template.
        let base_heads = top.heads;
        let generic = self.templ.heads.len() > base_heads;
        let lbracket = self.ast.exprs.lambdas.get(id).lbracket;
        if generic {
            self.check_capture_shadows_template_param(id, base_heads);
            self.finish_invented_head();
            self.take_innermost_head();
        }
        let is_static = specs.static_.is_some();
        let params: Vec<ParamInfo> =
            d.function_params().map(<[ParamInfo]>::to_vec).unwrap_or_default();
        let explicit_obj = self.lambda_explicit_object(&params, specs);
        self.check_param_shadows_capture(id, &params);
        // [expr.prim.lambda.closure]/5: `const` unless `mutable`,
        // `static` or with an explicit object parameter.
        let quals = if specs.mutable.is_some() || is_static || explicit_obj {
            Quals::NONE
        } else {
            Quals::CONST
        };
        for c in &mut d.chunks {
            if let Chunk::Function { quals: q, .. } = c {
                *q = quals;
            }
        }
        let base = self.ast.types.auto_type(AutoKeyword::Auto, None, None, None, false);
        // A trailing return type's checks (array or function return,
        // volatile return) point at the lambda declarator's '(' as clang
        // (there is no `auto` type-specifier to point at).
        let lparen = d
            .chunks
            .iter()
            .find_map(|c| match c {
                Chunk::Function { loc, .. } => Some(*loc),
                _ => None,
            })
            .unwrap_or(lbracket);
        let ty = self.type_for_declarator_at(base, lparen, &d);
        // [temp.variadic]/5: a parameter or return type naming a pack it
        // does not expand (`[](Ts a) {}`, also after the varargs `...` of
        // `[](Ts a...)`) makes the lambda-expression contain an
        // unexpanded pack (clang `ActOnStartOfLambdaDefinition`).
        if self.has_unexpanded_pack(ty)
            && let Some(top) = self.lambdas.last_mut()
        {
            top.has_packs = true;
        }
        let ty = self.adjust_lambda_call_type(ty, specs, &d);
        // [dcl.constexpr]/1: `consteval` makes the call operator an
        // immediate function; otherwise it is constexpr if it can be
        // ([expr.prim.lambda.closure]/5), from C++17 (P0170R1): before,
        // only when `constexpr` was written (a C++17 extension; clang
        // `ActOnStartOfLambdaDefinition`). WP-1666.
        let kind = if specs.consteval.is_some() {
            ConstexprKind::Consteval
        } else if self.std >= kiln_lex::Std::Cxx17 || specs.constexpr.is_some() {
            ConstexprKind::Constexpr
        } else {
            ConstexprKind::None
        };
        let mut spec = FnSpec::new().with_inline(true).with_constexpr_kind(kind);
        if is_static {
            spec = spec.with_storage(FnStorage::Static);
        }
        if explicit_obj {
            spec = spec.with_explicit_object(true);
        }
        let h = DeclHead::new(closure, DeclName::operator(OverloadedOperator::Call), lbracket)
            .access(Access::Public);
        if generic {
            self.mark_pattern_next();
        }
        let f = self.builder().function(h, DeclKind::CXXMethod, ty, spec, None);
        if d.trailing_constraint.is_valid() {
            let loc = d.trailing_constraint;
            self.inst.concepts.placeholder_locs.insert(f, (loc, loc));
        }
        let call_template = self.finish_template_pattern(f);
        if let Some(t) = call_template {
            self.note_function_template_region(t, None, &d);
            self.ast.decls.set_access(t, Access::Public);
        }
        if let Some(top) = self.lambdas.last_mut() {
            top.call_template = call_template;
        }
        let defaults = self.lambda_default_args(&params);
        self.create_params(f, &params, &defaults);
        let attrs: Vec<AttrId> = specs.attrs.iter().chain(&d.attrs).copied().collect();
        self.act_on_call_operator_attrs(f, attrs);
        if let Some(r) = d.trailing_requires {
            self.act_on_trailing_requires(f, r);
        }
        let explicit_result = self.note_lambda_trailing_arrow(f, &d);
        {
            let l = self.ast.exprs.lambdas.get_mut(id);
            l.call_op = Some(f);
            l.explicit_params = specs.explicit_params;
            l.mutable = specs.mutable.is_some();
            l.explicit_result = explicit_result;
        }
        self.check_explicit_sve_captures(id, f);
        // A non-template call operator's object parameter type is checked
        // here, once, at the parameter (clang); a specialization's at
        // each call.
        if explicit_obj
            && call_template.is_none()
            && let Some(p) = params.first()
        {
            let at = p.name.map_or(p.loc, |(_, l)| l);
            self.check_lambda_explicit_object_type(f, at);
        }
        self.number_lambda(id, closure, f);
        self.begin_lambda_body(f, specs.constexpr.is_some() || specs.consteval.is_some());
    }

    /// Records the `->` location of a lambda's dependent trailing return
    /// type (§5.8, so substitution finds its written names after `->`
    /// rather than earlier in the template-head), returning whether an
    /// explicit trailing return type was written.
    fn note_lambda_trailing_arrow(&mut self, f: DeclId, d: &Declarator) -> bool {
        let Some((t, arrow)) = d.chunks.iter().find_map(|c| match c {
            Chunk::Function { trailing: Some(t), .. } => Some(*t),
            _ => None,
        }) else {
            return false;
        };
        if self.is_instantiation_dependent_type(t) {
            let _ = self.templ.trailing_arrow.insert(f, arrow);
        }
        true
    }

    /// The attributes of call operator `f` (its lambda's specifier seq
    /// and declarator attributes, `attrs`), checked and attached.
    fn act_on_call_operator_attrs(&mut self, f: DeclId, mut attrs: Vec<AttrId>) {
        // The function type attributes (calling conventions, the SME
        // keywords) went into the call operator's type.
        attrs.retain(|&a| !self.ast.attrs.get(a).kind.is_fn_type_attr());
        // clang `ActOnStartOfLambdaDefinition` -> `ProcessDeclAttributes`:
        // the call operator takes the pushed `#pragma clang attribute`
        // attributes (a pushed `target` applies to it, not inherited from
        // the enclosing function).
        self.add_pragma_attrs(f, &mut attrs);
        if !attrs.is_empty() {
            // [expr.prim.lambda.closure]/7: the attribute-specifier-seq
            // before the lambda-declarator appertains to the call operator
            // (or operator template), a function whose host and target
            // scope are the closure class: its annotations are the call
            // operator's ([dcl.attr.annotation]/1; WP-1660). The seq after
            // the declarator's noexcept-specifier appertains to its type
            // and lost its annotations in `act_on_type_position_attrs`.
            // The rest are checked against the call operator as any
            // member function's (`check_decl_attrs`, which also takes
            // the annotations).
            self.check_decl_attrs(f, &mut attrs);
            self.check_optnone_conflicts(f, &mut attrs);
            self.check_naked_conflicts(f, &mut attrs);
        }
        if !attrs.is_empty() {
            let _ = self.builder().attach_attrs(f, &attrs);
        }
        self.add_range_based_optnone(f);
    }

    /// Whether the call operator of a lambda with parameters `params` and
    /// specifiers `specs` is an explicit object member function
    /// ([expr.prim.lambda.closure]/5, P0847): its first parameter is an
    /// explicit object parameter. Diagnoses one anywhere else, in a
    /// `static` or `mutable` lambda, with a default argument or as a pack
    /// (clang `CheckExplicitObjectLambda`, `ActOnLambdaClosureParameters`).
    fn lambda_explicit_object(&mut self, params: &[ParamInfo], specs: &LambdaSpecifiers) -> bool {
        for p in params.iter().skip(1) {
            if p.explicit_object.is_some() {
                let m = self.diag(DiagId::sema_explicit_object_param_not_first, p.loc).arg(1u8);
                self.emit(m);
            }
        }
        let Some(first) = params.first() else { return false };
        let Some(this_loc) = first.explicit_object else { return false };
        if specs.static_.is_some() {
            let m =
                self.diag(DiagId::sema_explicit_object_param_nonmember, this_loc).arg(0u8).arg(1u8);
            self.emit(m);
            return false;
        }
        if specs.mutable.is_some() {
            self.error(DiagId::sema_explicit_object_lambda_mutable, this_loc);
        }
        match first.default_arg {
            DefaultArg::None => {}
            DefaultArg::Unparsed(l, _) => self.error(DiagId::sema_explicit_object_param_default, l),
            DefaultArg::Parsed(e) => {
                let l = if first.default_loc.is_valid() { first.default_loc } else { self.eloc(e) };
                self.error(DiagId::sema_explicit_object_param_default, l);
            }
        }
        if matches!(self.ast.types.view(first.ty.ty()), TypeView::PackExpansion { .. }) {
            self.error(DiagId::sema_explicit_object_param_pack, this_loc);
        }
        true
    }

    /// Before the delayed default argument of parameter `p` is parsed: a
    /// lambda in it is numbered in the argument's own context (Itanium
    /// ABI §5.1.8, "default arguments appearing in class definitions").
    /// Its FP pragma state is recorded too (the state at the end of the
    /// class, which is the declaration's: a pragma cannot appear in a
    /// member specification; WP-1919).
    pub fn act_on_start_delayed_default_arg(&mut self, p: DeclId) {
        self.note_init_fp(p);
        self.lambda_mangle.default_arg = Some(p);
    }

    /// After a delayed default argument: one naming a TU-local entity
    /// exposes its member function
    /// ([`Self::module_check_delayed_default_arg`]).
    pub fn act_on_end_delayed_default_arg(&mut self) {
        if let Some(p) = self.lambda_mangle.default_arg.take() {
            self.module_check_delayed_default_arg(p);
        }
    }

    /// Before the default argument of a template parameter is parsed
    /// ([temp.param]/10): a lambda in it is numbered in the template's
    /// scope ([`ManglingState::template_default`]). Returns the previous
    /// state for [`Self::act_on_end_template_param_default`].
    pub fn act_on_start_template_param_default(&mut self) -> bool {
        std::mem::replace(&mut self.lambda_mangle.template_default, true)
    }

    /// After the default argument of a template parameter.
    pub fn act_on_end_template_param_default(&mut self, saved: bool) {
        self.lambda_mangle.template_default = saved;
    }

    /// Before the signature of a specialization of function template
    /// `tmpl`, whose pattern is `pattern`, is deduced or substituted: the
    /// enclosing numbering sites (a variable or default argument being
    /// parsed) do not apply to the closures created there
    /// ([`ManglingState::signature`]). Returns them for
    /// [`Self::end_signature_mangling`].
    pub(crate) fn begin_signature_mangling(
        &mut self,
        tmpl: DeclId,
        pattern: DeclId,
    ) -> SignatureSite {
        let ctx = self.ast.decls.get(tmpl).ctx().unwrap_or(self.ast.tu);
        let m = &mut self.lambda_mangle;
        SignatureSite {
            var: m.var.take(),
            default_arg: m.default_arg.take(),
            template_default: std::mem::take(&mut m.template_default),
            signature: m.signature.replace((pattern, ctx)),
        }
    }

    /// The number of lambda-expressions built so far: the parser's mark
    /// before a trailing return type, for
    /// [`Self::act_on_trailing_return_type`].
    #[must_use]
    pub fn lambda_mark(&self) -> usize {
        self.ast.exprs.lambdas.len()
    }

    /// After trailing return type `ty`, parsed when
    /// [`Self::lambda_mark`] was `mark`: a type that holds a
    /// lambda-expression is remembered, so that deduction with explicit
    /// template arguments substitutes it in that step too (clang
    /// `SubstituteExplicitTemplateArguments`), numbering its closures
    /// as clang does ([`ManglingState::trailing_lambdas`], WP-1086).
    pub fn act_on_trailing_return_type(&mut self, ty: QualType, mark: usize) {
        if self.ast.exprs.lambdas.len() > mark {
            self.lambda_mangle.trailing_lambdas.insert(ty);
        }
    }

    /// True if trailing return type `ty` holds a lambda-expression
    /// ([`Self::act_on_trailing_return_type`]).
    pub(crate) fn trailing_return_has_lambda(&self, ty: QualType) -> bool {
        !self.lambda_mangle.trailing_lambdas.is_empty()
            && self.lambda_mangle.trailing_lambdas.contains(&ty)
    }

    /// After a signature begun by [`Self::begin_signature_mangling`].
    pub(crate) fn end_signature_mangling(&mut self, saved: SignatureSite) {
        let m = &mut self.lambda_mangle;
        m.var = saved.var;
        m.default_arg = saved.default_arg;
        m.template_default = saved.template_default;
        m.signature = saved.signature;
    }

    /// Gives closure type `closure` of lambda `id` with call operator `f`
    /// its mangling number and context (clang `handleLambdaNumbering`):
    /// lambdas in the body of an inline or templated function (one in a
    /// template definition or being instantiated), in a default argument
    /// in a class definition or instantiated in an inline function, in a
    /// default member initializer or in the initializer of an inline
    /// variable are numbered per context and
    /// <lambda-sig>; any other has internal linkage and
    /// no number.
    fn number_lambda(&mut self, id: LambdaId, closure: DeclId, f: DeclId) {
        self.bind_lambda_exception_numbers(closure, f);
        if let Some(m) = self.lambda_mangle.inherited.take() {
            self.ast.exprs.lambdas.get_mut(id).mangling = m;
            return;
        }
        // A requirement checked in a deferred noexcept-specifier has
        // its own lexical body (WP-4478). Clang 22 leaves its closures
        // unnumbered, so they consume no slot in the semantic parent's
        // stream (WP-4503).
        if self.clang_compat >= 22
            && self.ast.decls.get(closure).has(DeclFlags::HAS_LEXICAL_CTX)
            && self
                .ast
                .decls
                .lexical_ctx(closure)
                .is_some_and(|ctx| self.kind_of(ctx) == DeclKind::RequiresExprBody)
        {
            return;
        }
        let n = self.lambdas.len();
        if n >= self.lambda_base + 2 {
            let outer = &mut self.lambdas[n - 2];
            if outer.exception_spec_open
                && self.ast.decls.get(closure).ctx() == Some(outer.saved_ctx)
            {
                let ctx = outer.closure;
                outer.exception_lambdas.push(id);
                self.record_lambda_number(id, closure, f, ctx, None);
                return;
            }
        }
        let Some(ctx) = self.ast.decls.get(closure).ctx() else { return };
        let numbering = if self.kind_of(ctx) == DeclKind::Enum {
            Some((ctx, None))
        } else {
            self.lambda_numbering_context(ctx)
        };
        if let Some((key, context)) = numbering {
            self.record_lambda_number(id, closure, f, key, context);
        }
    }

    fn record_lambda_number(
        &mut self,
        id: LambdaId,
        closure: DeclId,
        f: DeclId,
        key: DeclId,
        context: Option<DeclId>,
    ) {
        // clang `ItaniumNumberingContext::getManglingNumber` keys on the
        // mangled <lambda-sig>. For non-anonymous namespace-scope closures in
        // C++20 modules, separate streams by module attachment so closures
        // with distinct module prefixes (`W<mod>` vs global module) do not
        // shift one another's numbers across reopened namespaces.
        let sig = self.lambda_mangle_sig(closure, f, key, context);
        if let Some(j) = self.lambda_mangle.journal.as_mut() {
            j.push(ProbeEntry {
                key: (key, sig.clone()),
                template_default: self.lambda_mangle.template_default,
            });
        }
        let n = self.lambda_mangle.numbers.entry((key, sig)).or_insert(0);
        *n += 1;
        let number = *n;
        let m = &mut self.ast.exprs.lambdas.get_mut(id).mangling;
        m.number = number;
        m.context = context;
    }

    fn lambda_mangle_sig(
        &self,
        closure: DeclId,
        f: DeclId,
        key: DeclId,
        context: Option<DeclId>,
    ) -> String {
        let sig = kiln_abi::mangle::lambda_sig(&self.ast, f);
        if context.is_none()
            && self.ast.modules.active
            && self.kind_of(key) == DeclKind::Namespace
            && !self.in_anon_namespace(key)
            && let Some(m) = self.ast.module_attachment(closure)
        {
            format!("W{m}\0{sig}")
        } else {
            sig
        }
    }

    fn in_anon_namespace(&self, mut ctx: DeclId) -> bool {
        loop {
            let n = self.ast.decls.get(ctx);
            if n.kind() == DeclKind::Namespace && n.name() == DeclName::EMPTY {
                return true;
            }
            let Some(p) = n.ctx() else { return false };
            ctx = p;
        }
    }

    /// Seeds `lambda_mangle.numbers` from an imported BMI closure so later
    /// closures numbered in the same namespace (or translation unit) and
    /// module attachment advance past already-imported mangling numbers.
    pub(crate) fn seed_imported_lambda_number(&mut self, closure: DeclId, op: DeclId) {
        let Some(l) = self.ast.decls.record(closure).and_then(|r| r.lambda) else { return };
        let m = self.ast.exprs.lambdas.get(l).mangling;
        if m.number == 0 || m.context.is_some() {
            return;
        }
        let Some(parent) = self.ast.decls.get(closure).ctx() else { return };
        let key = self.unwrap_transparent_ctx(parent);
        if !matches!(self.kind_of(key), DeclKind::Namespace | DeclKind::TranslationUnit) {
            return;
        }
        let sig = self.lambda_mangle_sig(closure, op, key, None);
        let n = self.lambda_mangle.numbers.entry((key, sig)).or_insert(0);
        *n = (*n).max(m.number);
    }

    /// The call operator's declarator and body share a numbering stream.
    /// Transfer the provisional stream, including any active pack-probe
    /// journal, before entering the body.
    fn bind_lambda_exception_numbers(&mut self, closure: DeclId, f: DeclId) {
        let Some(l) = self.lambdas.last_mut() else { return };
        let children = std::mem::take(&mut l.exception_lambdas);
        if children.is_empty() {
            return;
        }
        let m = &mut self.lambda_mangle;
        for id in children {
            let Some(op) = self.ast.exprs.lambdas.get(id).call_op else { continue };
            let sig = kiln_abi::mangle::lambda_sig(&self.ast, op);
            self.ast.exprs.lambdas.get_mut(id).mangling.context = Some(f);
            let mut key = (closure, sig);
            if let Some(n) = m.numbers.remove(&key) {
                key.0 = f;
                m.numbers.insert(key, n);
            }
        }
        if let Some(journal) = &mut m.journal {
            for entry in journal {
                if entry.key.0 == closure {
                    entry.key.0 = f;
                }
            }
        }
    }

    /// The numbering context of a closure type created in context `ctx`
    /// (its parent) and its context declaration, if it has one.
    fn lambda_numbering_context(&self, ctx: DeclId) -> Option<(DeclId, Option<DeclId>)> {
        let kind = self.kind_of(ctx);
        if self.in_lambda_declarator() {
            // In an enclosing lambda's parameter-declaration-clause or
            // template head (a parameter's type or default argument), before
            // its body: clang numbers it with no context declaration (its
            // `Normal` kind), so no enclosing variable, data member or
            // default argument numbers it (`inline auto f = [](int x = []
            // { return 1; }()) {...};` is `$_0`): only an inline or templated
            // enclosing function does (clang 19 and 22).
            let templated = self.inst.stack.in_non_alias_instantiation()
                || self.is_dependent_decl_context(ctx)
                || self.lambdas.last().is_some_and(|t| t.heads > 0);
            return (is_function(kind) && (templated || self.in_inline_function(ctx)))
                .then(|| (self.ast.first(ctx), None));
        }
        let no_context_decl = self.unevaluated > 0 && !self.decltype_calls.is_empty();
        if !no_context_decl
            && is_function(kind)
            && let Some(p) = self.lambda_mangle.default_arg
            && self.ast.decls.get(p).ctx() == Some(ctx)
        {
            // An instantiated default argument of `ctx`'s parameter `p`
            // (clang `getCurrentMangleNumberContext`, `DefaultArgument`):
            // The in-class case uses a separate stream per parameter.
            let (formation, explicit) = self.default_arg_formation(ctx);
            if self
                .ast
                .decls
                .lexical_ctx(formation)
                .is_some_and(|l| self.kind_of(l) == DeclKind::CXXRecord)
            {
                return Some((p, Some(p)));
            }
            // An early use of an explicit specialization cannot reserve
            // names for its yet-unparsed body. Keep its default local so it
            // cannot replace the body closure emitted by a definition-first
            // translation unit.
            let first = self.ast.first(ctx);
            if explicit
                && self.ast.definition(first).is_none()
                && !self
                    .func
                    .iter()
                    .chain(self.fn_saved.iter().filter_map(|f| f.func.as_ref()))
                    .any(|f| self.ast.first(f.decl) == first)
            {
                return None;
            }
            // Clang's Normal case suppresses numbering based solely on
            // instantiation for a ParmVarDecl context. Inline functions
            // (including constexpr functions) share a stream with the body,
            // even if a different redeclaration provides the definition.
            return (self.in_inline_function(ctx) || self.spec_formed_inline(ctx))
                .then_some((first, None));
        }
        if is_function(kind) {
            // clang `getCurrentMangleNumberContext`: `inTemplateInstantiation()
            // || CurContext->isDependentContext()` numbers it too; a
            // template parameter list open at the introducer is the latter.
            let templated = self.inst.stack.in_non_alias_instantiation()
                || self.is_dependent_decl_context(ctx)
                || self.lambdas.last().is_some_and(|t| t.heads > 0);
            return (templated || self.in_inline_function(ctx))
                .then(|| (self.ast.first(ctx), None));
        }
        if !no_context_decl && kind == DeclKind::CXXRecord {
            if let Some(p) = self.lambda_mangle.default_arg {
                return Some((p, Some(p)));
            }
            if let Some(&(field, _)) = self.nsdmi_this.last()
                && self.ast.decls.get(field).ctx() == Some(ctx)
            {
                // An instantiated default member initializer is numbered
                // in its class with no context declaration (clang
                // `InstantiateInClassInitializer` sets no mangling context
                // declaration, so `Normal` with `inTemplateInstantiation()`
                // applies; clang 19 and 22: `_ZNK2TCIiEUlvE_clEv`, not
                // `…TCIiE1mMUlvE_…`; WP-3942).
                if self.inst.stack.in_non_alias_instantiation() {
                    return Some((ctx, None));
                }
                return Some((field, Some(field)));
            }
        }
        let sem_ctx = self.unwrap_transparent_ctx(ctx);
        let sem_kind = self.kind_of(sem_ctx);
        // A default template argument at namespace or class scope
        // (clang numbers it in the template's context; the closure's
        // linkage is its namespace's or class's, none at file scope).
        if self.lambda_mangle.template_default
            && matches!(
                sem_kind,
                DeclKind::TranslationUnit | DeclKind::Namespace | DeclKind::CXXRecord
            )
        {
            return Some((sem_ctx, None));
        }
        // A function template specialization's signature: numbered in
        // the template's pattern, its context declaration.
        if let Some((p, c)) = self.lambda_mangle.signature
            && c == ctx
            && (no_context_decl || self.lambda_mangle.var.is_none())
        {
            return Some((p, Some(p)));
        }
        // Inside `decltype(...)` or `noexcept(...)`, clang clears
        // `LambdaContextDecl` (no enclosing variable, field or default-arg
        // mangling context; WP-3956): the lambda falls back to `ctx`, which
        // is numbered only in a template instantiation or dependent context.
        if no_context_decl {
            return (matches!(
                sem_kind,
                DeclKind::TranslationUnit | DeclKind::Namespace | DeclKind::CXXRecord
            ) && (self.inst.stack.in_non_alias_instantiation()
                || self.is_dependent_decl_context(sem_ctx)))
            .then_some((sem_ctx, None));
        }
        // A member's signature, requires-clause, static_assert or
        // variable-template declared type in a dependent context or while a
        // non-alias instantiation is active (clang
        // `getCurrentMangleNumberContext`, `Normal` with
        // `inTemplateInstantiation() || CurContext->isDependentContext()`:
        // numbered in the class, namespace, or translation unit; WP-1077,
        // WP-3956, WP-4350, WP-4383). A variable whose initializer triggered
        // the instantiation is not the closure's context
        // (`void *g = S<int>::f()();`); a variable in the same `ctx` is.
        if matches!(sem_kind, DeclKind::TranslationUnit | DeclKind::Namespace | DeclKind::CXXRecord)
            && self.lambda_mangle.var.is_none_or(|v| {
                self.ast.decls.get(v).ctx().map(|c| self.unwrap_transparent_ctx(c)) != Some(sem_ctx)
            })
            && (self.inst.stack.in_non_alias_instantiation()
                || self.is_dependent_decl_context(sem_ctx))
        {
            return Some((sem_ctx, None));
        }
        self.lambda_var_numbering_context()
    }

    fn unwrap_transparent_ctx(&self, mut ctx: DeclId) -> DeclId {
        while matches!(self.kind_of(ctx), DeclKind::LinkageSpec | DeclKind::Export) {
            let Some(p) = self.ast.decls.get(ctx).ctx() else { break };
            ctx = p;
        }
        if self.kind_of(ctx) == DeclKind::Namespace {
            ctx = self.ast.first(ctx);
        }
        ctx
    }

    fn lambda_var_numbering_context(&self) -> Option<(DeclId, Option<DeclId>)> {
        let v = self.lambda_mangle.var?;
        let inline = self
            .ast
            .redecls_of(v)
            .any(|r| self.ast.decls.var(r).is_some_and(|x| x.spec.is_inline()));
        // clang `TemplatedVariable`: a variable template's pattern or an
        // implicit specialization of one, or a static data member defined
        // in a templated class (`template<class T> int TC<T>::c = …;`, its
        // class's pattern or a partial specialization being parsed, or one
        // being instantiated: `Var->getDeclContext()->isRecord() &&
        // IsInNonspecializedTemplate`; `_ZNK2TCIiE1cMUlvE_clEv`, WP-3942).
        let templated = self.ast.described_template(v).is_some()
            || self.ast.spec_info(v).is_some_and(|(_, i)| {
                i.kind != kiln_ast::templates::SpecKind::ExplicitSpecialization
            })
            || self.ast.decls.get(v).ctx().is_some_and(|c| {
                self.kind_of(c) == DeclKind::CXXRecord
                    && (self.inst.stack.depth() > 0 || self.in_templated_class(Some(c)))
            });
        // In a C++20 named module unit (clang 20+; WP-4117), a non-inline
        // variable with external or module linkage still numbers its
        // initializer's lambdas so importers agree on the closure type's
        // mangling (`_ZNKW1m1vMUlvE_clEv`, not `$_0`).
        let module_visible = self.decl_in_named_module_for_lambda(v)
            && !kiln_abi::mangle::is_internal_symbol(&self.ast, v);
        (inline || templated || module_visible).then_some((v, Some(v)))
    }

    /// The declaration used to classify the default arguments of `f`,
    /// and whether `f` is an explicit specialization.
    /// Clang uses the declaration the function was formed from:
    /// - an explicit specialization (of a function template, or of a
    ///   member of a class template specialization) is its own latest
    ///   declaration (`template<> int G::f<int>(int);` gives
    ///   `_ZZN1G1fIiEEiiENK3$_0clEv`, as does `template<> int
    ///   C<int>::f(int);`, `_ZZN1CIiE1fEiENK3$_0clEv`);
    /// - an implicit specialization is formed from the template's latest
    ///   declaration, whose lexical context Clang keeps
    ///   (`TemplateDeclInstantiator::VisitCXXMethodDecl`): `DM::f<int>()`
    ///   after `template<class T> int DM::f(int) {…}` gives
    ///   `_ZZN2DM1fIiEEiiENK3$_0clEv`, one before it `…Ed_NKUlvE_…`.
    ///   A friend function template's declaration can be lexical in a
    ///   class even though kiln builds the specialization in the namespace.
    ///
    /// Declarations are numbered in creation order, so the latest one
    /// before `f` is the one it was formed from. clang 19 and 22; WP-3942.
    fn default_arg_formation(&self, f: DeclId) -> (DeclId, bool) {
        use kiln_ast::templates::SpecKind;
        let first = self.ast.first(f);
        let explicit = self
            .ast
            .member_spec_info(first)
            .is_some_and(|(_, info)| info.kind == SpecKind::ExplicitSpecialization)
            || self
                .ast
                .spec_info(first)
                .is_some_and(|(_, info)| info.kind == SpecKind::ExplicitSpecialization);
        let formed_from = if explicit {
            self.ast.redecls_of(first).max()
        } else {
            self.ast.spec_info(first).and_then(|(_, info)| {
                self.ast.redecls_of(info.template).filter(|&r| r < first).max()
            })
        };
        (formed_from.unwrap_or(f), explicit)
    }

    /// The function-template redeclarations present when `f` was formed
    /// can add `inline` to its original pattern. An explicit specialization
    /// gets its specifiers from its own declaration ([temp.expl.spec]/12).
    fn spec_formed_inline(&self, f: DeclId) -> bool {
        let first = self.ast.first(f);
        self.ast.spec_info(first).is_some_and(|(_, info)| {
            info.kind != kiln_ast::templates::SpecKind::ExplicitSpecialization
                && self.ast.redecls_of(info.from).any(|r| r < first && self.fn_spec(r).is_inline())
        })
    }

    /// Whether the innermost lambda (the one being numbered) is written in
    /// the *lambda-declarator* or template head of the lambda enclosing it,
    /// before that lambda's body opened, within the current instantiation
    /// frame ([`Sema::lambda_base`]; WP-4354).
    fn in_lambda_declarator(&self) -> bool {
        let active = self.lambdas.get(self.lambda_base..).unwrap_or_default();
        active.len() >= 2 && active.get(active.len() - 2).is_some_and(|l| !l.body_open)
    }

    /// clang `isInLineFunction`: `dc` or a lexically enclosing function
    /// (up to the namespace) is inline, or (clang 20+ in a C++20 named
    /// module unit, WP-4117) externally visible (external or module linkage).
    /// Delayed exception specs run before the body opens and marks its
    /// function implicitly inline.
    fn in_inline_function(&self, dc: DeclId) -> bool {
        let mut c = Some(dc);
        while let Some(d) = c {
            let k = self.kind_of(d);
            if matches!(k, DeclKind::TranslationUnit | DeclKind::Namespace) {
                return false;
            }
            if is_function(k)
                && (self.ast.redecls_of(d).any(|r| {
                    self.ast.decls.function(r).is_some_and(|x| {
                        x.spec.is_inline()
                            || x.spec.implicit_inline()
                            || x.spec.constexpr_kind() != ConstexprKind::None
                    }) || (self.delayed_bodies.contains(&r)
                        && self.ast.decls.lexical_ctx(r).is_some_and(|lexical| {
                            self.implicit_inline_member_definition(r, lexical)
                        }))
                }) || (self.decl_in_named_module_for_lambda(d)
                    && !kiln_abi::mangle::is_internal_symbol(&self.ast, d)))
            {
                return true;
            }
            c = self.ast.decls.lexical_ctx(d);
        }
        false
    }

    /// Opens the body of call operator `f`: the enclosing function's
    /// state and the current full-expression's are saved, the
    /// parameters enter a new function scope.
    fn begin_lambda_body(&mut self, f: DeclId, explicit_constexpr: bool) {
        self.end_closure_head_extent_at_body(f);
        let outer_this = self.current_this();
        let id = self.lambdas.last().map(|t| t.id);
        let this_ty = match id {
            Some(id) => self.lambda_body_this(id, outer_this),
            None => outer_this,
        };
        let fty = self.ast.decls.get(f).ty().unwrap_or(QualType::ERROR);
        // The return type as written (matching `act_on_start_function_def`,
        // WP-4146): canonicalizing via `types.proto` strips the written
        // arguments of a constrained placeholder (`-> C<typename T::X> auto`),
        // losing the dependent name's pattern node for `dependent_auto`.
        let ret = self.sugared_proto(fty).map_or(QualType::ERROR, |p| p.ret());
        let depth = self.scopes.len();
        let saved_ctx = self.ctx;
        let pending = std::mem::take(&mut self.pending_odr);
        let pending_tid_uses = std::mem::take(&mut self.special.pending_tid_uses);
        let potential = std::mem::take(&mut self.potential_caps);
        let cleanup = std::mem::take(&mut self.cleanup);
        let unevaluated = std::mem::take(&mut self.unevaluated);
        let decltype_calls = std::mem::take(&mut self.decltype_calls);
        let immediate = std::mem::take(&mut self.immediate);
        let imm = self.take_immediate_state(true);
        let extend = self.extend_collector.take();
        let entity = self.ctor_entity.take();
        let mangle_var = self.lambda_mangle.var.take();
        let default_arg = self.lambda_mangle.default_arg.take();
        let template_default = std::mem::take(&mut self.lambda_mangle.template_default);
        if let Some(top) = self.lambdas.last_mut() {
            top.saved_mangle_site = (mangle_var, default_arg, template_default);
            top.call_op = Some(f);
            top.depth = depth;
            top.saved_ctx = saved_ctx;
            top.saved_pending_odr = pending;
            top.saved_pending_tid_uses = pending_tid_uses;
            top.saved_potential_caps = potential;
            top.saved_cleanup = cleanup;
            top.saved_unevaluated = unevaluated;
            top.saved_decltype_calls = decltype_calls;
            top.saved_immediate = immediate;
            top.saved_imm = imm;
            top.saved_extend = extend;
            top.saved_ctor_entity = entity;
            top.body_open = true;
            top.explicit_constexpr = explicit_constexpr;
        }
        self.fn_saved.push(crate::class::SavedFn {
            func: self.func.take(),
            pushed: 0,
            nsdmi_this: Vec::new(),
            this_watch: crate::class::ThisWatch::Off,
            contract_ctx: Vec::new(),
        });
        let mut fs = Scope::new(ScopeKind::Function, Some(f));
        fs.errors = self.diags.unrecoverable_error_count();
        self.scopes.push(fs);
        self.ctx = f;
        let params: Vec<DeclId> = self
            .ast
            .decls
            .function(f)
            .map(|x| self.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        // clang checks the init-captures for shadowing first, then the
        // parameters (`ActOnLambdaExpressionAfterIntroducer`,
        // `ActOnStartOfLambdaDefinition`).
        if let Some(id) = id
            && self.diags.is_enabled(DiagId::sema_decl_shadow)
        {
            // Out of scope while checked: each is found by lookup from
            // its introducer on.
            let vars = self
                .lambdas
                .iter_mut()
                .rev()
                .find(|s| s.id == id)
                .map(|s| std::mem::take(&mut s.init_cap_vars))
                .unwrap_or_default();
            for &(name, v) in &vars {
                self.check_shadow(v, name);
            }
            if let Some(s) = self.lambdas.iter_mut().rev().find(|s| s.id == id) {
                s.init_cap_vars = vars;
            }
        }
        for p in params {
            if let Some(sym) = self.ast.decls.get(p).name().as_ident() {
                self.check_shadow(p, sym);
                self.push_local(sym, p);
            }
            let pty = self.ast.decls.get(p).ty().unwrap_or(QualType::ERROR);
            let ploc = self.ast.decls.get(p).loc();
            let place = self.decl_type_performer(p);
            if !self.with_selection_place(Some(place), |s| s.require_complete(pty, ploc))
                && !self.ast.types.is_reference(pty)
                && !self.is_error_type(pty)
            {
                let msg = self.diag(DiagId::sema_typecheck_decl_incomplete_type, ploc);
                self.emit(self.incomplete_note(msg.arg(self.ty_arg(pty)), pty));
            }
        }
        if let Some(id) = id {
            self.declare_init_captures(id, f);
        }
        self.begin_function_body(f, ret);
        // clang `CheckConstexprFunctionDefinition` for a call operator
        // declared `constexpr` or `consteval` (not an implicitly
        // constexpr one).
        if let Some(state) = self.func.as_mut() {
            state.this_ty = this_ty;
            state.constexpr_rules = explicit_constexpr;
        }
    }

    /// Closes the body of the innermost lambda (if open) and restores the
    /// enclosing state.
    fn end_lambda_body(&mut self, body: Option<(StmtId, Loc)>) -> Option<LambdaScope> {
        let top = self.lambdas.pop()?;
        if top.body_open {
            if let Some((b, rbrace)) = body {
                let b = self.end_function_body(b, rbrace);
                if let Some(f) = top.call_op {
                    // clang `ActOnFinishFunctionBody` -> `checkTypeSupport`
                    // (the deduced return type included), run after the
                    // call operator's context is popped: against the
                    // enclosing function's features when the lambda is in
                    // one, else the call operator's.
                    if let Some(fty) = self.ast.decls.get(f).ty() {
                        let outer = top.saved_ctx;
                        let by =
                            if self.ast.decls.get(outer).kind().is_function() { outer } else { f };
                        self.check_sve_support_in(Some(by), fty, self.ast.decls.get(f).loc());
                        self.check_long_double(fty, self.ast.decls.get(f).loc(), Some(f));
                    }
                    let _ = self.builder().set_body(f, b);
                    // [dcl.constexpr]/3 before C++23 (constexpr_body.rs).
                    if top.explicit_constexpr {
                        self.check_constexpr_lambda_body_vars(f, b);
                    } else {
                        self.implicit_constexpr_lambda_body_vars(f, b);
                    }
                }
            } else {
                self.func = None;
            }
            self.pop_scope();
            while self.scopes.len() > top.depth {
                self.pop_scope();
            }
            if let Some(saved) = self.fn_saved.pop() {
                self.func = saved.func;
            }
        }
        self.ctx = top.saved_ctx;
        if top.body_open {
            (
                self.lambda_mangle.var,
                self.lambda_mangle.default_arg,
                self.lambda_mangle.template_default,
            ) = top.saved_mangle_site;
        }
        Some(top)
    }

    /// The `}` of the innermost lambda's compound statement `body`:
    /// completes the closure type and returns the `LambdaExpr`
    /// ([expr.prim.lambda.general]/2: a prvalue of the closure type).
    pub fn act_on_lambda_end(&mut self, id: LambdaId, body: StmtId, rbrace: Loc) -> ExprId {
        let Some(mut top) = self.end_lambda_body(Some((body, rbrace))) else {
            return self.act_on_error_expr(&[], rbrace);
        };
        debug_assert_eq!(top.id, id);
        self.pending_odr = std::mem::take(&mut top.saved_pending_odr);
        let inner = std::mem::replace(
            &mut self.special.pending_tid_uses,
            std::mem::take(&mut top.saved_pending_tid_uses),
        );
        self.special.pending_tid_uses.extend(inner);
        self.potential_caps = std::mem::take(&mut top.saved_potential_caps);
        self.cleanup = top.saved_cleanup;
        self.unevaluated = top.saved_unevaluated;
        self.decltype_calls = std::mem::take(&mut top.saved_decltype_calls);
        self.restore_immediate_state(std::mem::take(&mut top.saved_imm));
        self.immediate = top.saved_immediate;
        self.extend_collector = top.saved_extend.take();
        self.ctor_entity = top.saved_ctor_entity.take();
        self.pop_lambda_heads(top.heads, top.scope_base, top.saved_invented);
        self.ast.exprs.lambdas.get_mut(id).body = Some(body);
        let closure = top.closure;
        self.diagnose_unused_lambda_captures(id, &top);
        if !top.shadowing.is_empty() {
            self.diagnose_shadowing_lambda_decls(id, &top.shadowing);
        }
        self.finish_captures(id, closure, &top.cap_tys, &top.vla_bounds);
        self.check_contract_only_captures(&top.contract_caps);
        if let Some(f) = top.call_op {
            self.add_function_pointer_conversion(id, closure, f, top.explicit_constexpr);
        }
        self.finish_closure(closure);
        // A body under a deduced return type is the closure's declaration:
        // its watch ends before the closure's extent does.
        if let Some(hold) = top.body_hold.filter(|h| !h.is_ns()) {
            self.release_lambda_body(hold, top.call_op, true);
        }
        self.end_closure_head_extent(&mut top);
        let ty = self.tag_type(closure);
        let lbracket = self.ast.exprs.lambdas.get(id).lbracket;
        let e = self.builder().lambda_expr(id, ty, top.has_packs, lbracket, rbrace);
        if let Some(hold) = top.body_hold.filter(|h| h.is_ns()) {
            self.release_ns_lambda_body(hold, closure, top.call_op, Some(e));
        }
        if !top.packs.is_empty() {
            self.lambda_packs.insert(id, top.packs);
        }
        // clang `MaybeBindToTemporary` marks even a trivial destructor
        // referenced, outside a decltype operand.
        let in_decltype = self.decltype_calls.last().is_some_and(|x| x.0 == self.unevaluated);
        if !in_decltype
            && let crate::class::Selected::Found(dtor) = self.select_special(
                closure,
                crate::class::SpecialKind::Dtor,
                Quals::NONE,
                Quals::NONE,
            )
        {
            self.mark_function_referenced(dtor, lbracket);
        }
        if let Some(depth) = top.saved_dependent_depth {
            self.ast.templates.dependent_depth = depth;
        }
        // Before C++20 a lambda-expression shall not appear in an
        // unevaluated operand (C++11-17 [expr.prim.lambda]/2) or, from
        // C++17, in a template-argument; before C++17 it is never a core
        // constant expression (C++14 [expr.const]/2.6). clang reports one
        // written directly in such a context (`PopExpressionEvaluationContext`:
        // not in a lambda body or nested context inside it) outside a
        // dependent context (a template's default argument is not in
        // one; a template is checked as instantiated), at its `[`,
        // whatever the evaluation would do (`([]{}, true)`). The
        // initializer of a constexpr variable is not a constant-evaluated
        // context, nor a default template argument a template-argument.
        // WP-1666, WP-1671.
        if self.std < kiln_lex::Std::Cxx20 && !self.is_dependent_decl_context(self.ctx) {
            if self.unevaluated > 0 {
                self.error(DiagId::sema_lambda_unevaluated_operand, lbracket);
            } else if self.std < kiln_lex::Std::Cxx17 && self.in_constant_evaluated() {
                self.error(DiagId::sema_lambda_in_constant_expression, lbracket);
            } else if self.std == kiln_lex::Std::Cxx17 && self.in_template_argument() {
                self.error(DiagId::sema_lambda_in_invalid_context, lbracket);
            }
        }
        if top.capture_failed {
            return self.act_on_error_expr(&[], lbracket);
        }
        self.maybe_bind_temporary(e)
    }

    /// A full-expression or declaration in the innermost lambda's body
    /// that contains an unexpanded parameter pack: a pack declared
    /// outside the lambda is expanded by an expansion enclosing it
    /// (`[] { return sizeof(T); }()...`; clang
    /// `DiagnoseUnexpandedParameterPacks` inside a lambda). The lambda's
    /// own packs are left to the site's diagnostic.
    pub(crate) fn note_unexpanded_in_lambda(&mut self, op: crate::templ::pack::PackOperand) {
        let _ = self.lambda_unexpanded(op);
    }

    /// [temp.variadic]/12 at the end of full-expression `e` in a lambda
    /// body (clang's `ActOnFinishFullExpr`, `DiagnoseUnexpandedParameterPack`
    /// with `UPPC_Expression` at the expression's begin): an enclosing
    /// scope's packs are recorded on the lambda; the lambda's own make
    /// the expression erroneous. `Some(recovery)` after the diagnostic.
    /// A substituted expression is not checked (§7.2).
    pub(crate) fn diagnose_unexpanded_full_expr(&mut self, e: ExprId) -> Option<ExprId> {
        let local = self.lambda_unexpanded(crate::templ::pack::PackOperand::Expr(e));
        if local.is_empty() || !self.inst.stack.is_empty() || self.discarding_init {
            return None;
        }
        let at = self.begin_loc(e);
        self.report_unexpanded_packs(&local, "expression", at);
        Some(self.recover_err(&[], at))
    }

    /// [temp.variadic]/12 in the innermost lambda's body ([temp.variadic]/5,
    /// clang `DiagnoseUnexpandedParameterPacks` with `LocalPacks`): of the
    /// packs `op` names outside an expansion, those declared in an
    /// enclosing scope make the lambda-expression contain an unexpanded
    /// pack (recorded); those declared by the lambda itself (an
    /// init-capture pack, a parameter pack, a template parameter pack of
    /// a generic lambda) are returned, for the caller to diagnose. Empty
    /// outside a lambda body.
    pub(crate) fn lambda_unexpanded(&mut self, op: crate::templ::pack::PackOperand) -> Vec<DeclId> {
        if !self.lambdas.last().is_some_and(|top| top.body_open) {
            return Vec::new();
        }
        self.split_lambda_packs(op)
    }

    /// [`Sema::lambda_unexpanded`] also in the innermost lambda's
    /// declarator (before its body opens): a default argument of its
    /// parameters, its requires-clauses. The lambda's own packs there are
    /// those of its *template-parameter-list* and its parameters.
    pub(crate) fn split_lambda_packs(
        &mut self,
        op: crate::templ::pack::PackOperand,
    ) -> Vec<DeclId> {
        let Some(top) = self.lambdas.last() else { return Vec::new() };
        let base = top.scope_base;
        let packs = self.unexpanded_packs(op);
        // Its scopes, and its parameter-declaration-clause while the
        // declarator (a trailing requires-clause) is parsed.
        let own = |s: &Self, d: DeclId| {
            s.scopes
                .get(base..)
                .is_some_and(|sc| sc.iter().any(|x| x.locals.iter().any(|&(_, l, _)| l == d)))
                || s.prototype_params
                    .iter()
                    .any(|f| f.depth >= base && f.params.iter().any(|&(_, p)| p == d))
        };
        let (local, outer): (Vec<DeclId>, Vec<DeclId>) =
            packs.iter().copied().partition(|&d| own(self, d));
        let flagged = packs.is_empty() && self.operand_has_packs(op);
        let Some(top) = self.lambdas.last_mut() else { return Vec::new() };
        if flagged || !outer.is_empty() {
            top.has_packs = true;
        }
        for d in outer {
            if !top.packs.contains(&d) {
                top.packs.push(d);
            }
        }
        local
    }

    /// Abandons the innermost lambda (its body failed to parse): the
    /// closure is completed and marked invalid.
    pub fn act_on_lambda_error(&mut self, id: LambdaId) {
        let Some(mut top) = self.end_lambda_body(None) else { return };
        debug_assert_eq!(top.id, id);
        if top.body_open {
            self.pending_odr = std::mem::take(&mut top.saved_pending_odr);
            let inner = std::mem::replace(
                &mut self.special.pending_tid_uses,
                std::mem::take(&mut top.saved_pending_tid_uses),
            );
            self.special.pending_tid_uses.extend(inner);
            self.potential_caps = std::mem::take(&mut top.saved_potential_caps);
            self.cleanup = top.saved_cleanup;
            self.unevaluated = top.saved_unevaluated;
            self.restore_immediate_state(std::mem::take(&mut top.saved_imm));
            self.immediate = top.saved_immediate;
            self.extend_collector = top.saved_extend.take();
            self.ctor_entity = top.saved_ctor_entity.take();
        }
        self.pop_lambda_heads(top.heads, top.scope_base, top.saved_invented);
        self.invalidate(top.closure);
        self.finish_closure(top.closure);
        if let Some(hold) = top.body_hold.filter(|h| !h.is_ns()) {
            self.release_lambda_body(hold, top.call_op, false);
        }
        self.end_closure_head_extent(&mut top);
        if let Some(hold) = top.body_hold.filter(|h| h.is_ns()) {
            self.release_ns_lambda_body(hold, top.closure, top.call_op, None);
        }
        if let Some(depth) = top.saved_dependent_depth {
            self.ast.templates.dependent_depth = depth;
        }
    }

    /// Ends the closure's declaration extent opened at the introducer, if
    /// still open: a miss puts the closure in `extent_miss` (spec/ast.md
    /// §18.14.11, WP-5062).
    fn end_closure_head_extent(&mut self, top: &mut LambdaScope) {
        let me = top.head_extent.take();
        self.end_class_extent(me, top.closure);
    }

    /// At the body of the lambda whose call operator is `f`: a body is not
    /// part of the closure's declarations unless it deduces the call
    /// operator's return type, and then it is held out of the enclosing
    /// namespace-scope declaration's extent too (spec/ast.md §18.14.11,
    /// WP-5062). Either way the extent holding the body's reads is watched
    /// for the body's own miss, the call operator's pattern bit (WP-5089).
    fn end_closure_head_extent_at_body(&mut self, f: DeclId) {
        let Some(mut top) = self.lambdas.pop() else { return };
        if !self.declared_with_placeholder_return(f) {
            self.end_closure_head_extent(&mut top);
        }
        top.body_hold = self.hold_lambda_body();
        self.lambdas.push(top);
    }

    /// Completes the closure class's definition at the lambda's `}`.
    fn finish_closure(&mut self, closure: DeclId) {
        let ctx = self.ctx;
        self.scopes.push(Scope::new(ScopeKind::Record, Some(closure)));
        self.ctx = closure;
        self.act_on_finish_record_definition(closure, false);
        self.ctx = ctx;
    }

    /// [expr.prim.lambda.closure]/8-11: the closure type of a
    /// non-generic lambda with no *lambda-capture* has a conversion
    /// function to pointer to function with the call operator's
    /// parameters and return type (clang `addFunctionPointerConversion`),
    /// and, unless the call operator is static, the static member
    /// `__invoke` the pointer designates.
    fn add_function_pointer_conversion(
        &mut self,
        id: LambdaId,
        closure: DeclId,
        call_op: DeclId,
        explicit_constexpr: bool,
    ) {
        let l = self.ast.exprs.lambdas.get(id);
        if l.default != CaptureDefault::None || !l.captures.is_empty() {
            return;
        }
        let lbracket = l.lbracket;
        let Some(fty) = self.ast.decls.get(call_op).ty() else { return };
        // Through a written default convention's sugar (WP-1858).
        let fty = self.ast.types.desugar_top(fty);
        let TypeView::Function(p) = self.ast.types.view(fty.ty()) else { return };
        let params = self.ast.types.params(&p).to_vec();
        let exc = self.ast.types.exc_spec(&p);
        let info = p.info().with_this_quals(Quals::NONE).with_ref_qual(RefQual::None);
        let invoker = self.ast.types.function(p.ret(), &params, info, exc);
        let ptr = self.ast.types.pointer_to(invoker);
        let conv_ty = self.ast.types.function(
            ptr,
            &[],
            FuncInfo::new().with_this_quals(Quals::CONST),
            ExcSpec::BasicNoexcept,
        );
        let canon = self.ast.types.canonical(ptr);
        let name = self.ast.names.conversion(canon);
        // [expr.prim.lambda.closure]/10-11: the conversion and the
        // invoker are immediate functions if the call operator is.
        let consteval = self
            .ast
            .decls
            .function(call_op)
            .is_some_and(|x| x.spec.constexpr_kind() == ConstexprKind::Consteval);
        // [expr.prim.lambda.closure]/8: constexpr from C++17 (P0170R1);
        // before, never, even after a written `constexpr` (clang
        // `addFunctionPointerConversion`). WP-1666.
        let kind = if consteval {
            ConstexprKind::Consteval
        } else if self.std >= kiln_lex::Std::Cxx17 {
            ConstexprKind::Constexpr
        } else {
            ConstexprKind::None
        };
        // P2564 / [expr.prim.lambda.closure]/10: an escalated call
        // operator makes the conversion immediate too (clang 19 marks only
        // the invoker and rejects every use of the conversion instead).
        let escalated = self.ast.decls.function(call_op).is_some_and(|x| x.spec.escalated());
        let spec =
            FnSpec::new().with_inline(true).with_constexpr_kind(kind).with_escalated(escalated);
        let h = DeclHead::new(closure, name, lbracket)
            .flags(DeclFlags::IMPLICIT)
            .access(Access::Public);
        // A generic lambda's are templates with the call operator's
        // template parameters ([expr.prim.lambda.closure]/9).
        let list = self
            .ast
            .described_template(call_op)
            .and_then(|t| self.ast.template_info(t))
            .map(|i| i.params);
        self.ast.templates.pattern_next = list.is_some();
        let conv = self.builder().function(h, DeclKind::CXXConversion, conv_ty, spec, None);
        let conv_tmpl = self.wrap_thunk_template(conv, list, Access::Public);
        self.share_call_constraints(call_op, conv, conv_tmpl);
        // The conversion of a static or explicit object call operator
        // returns its address ([expr.prim.lambda.closure]/8, /11).
        if self.is_static_method(call_op) || self.has_explicit_object(call_op) {
            return;
        }
        let mut spec = FnSpec::new().with_inline(true).with_storage(FnStorage::Static);
        if consteval {
            spec = spec.with_constexpr_kind(ConstexprKind::Consteval);
        } else if explicit_constexpr {
            spec = spec.with_constexpr_kind(ConstexprKind::Constexpr);
        }
        // P2564: and the invoker.
        if escalated {
            spec = spec.with_escalated(true);
        }
        // clang `addFunctionPointerConversion` makes the invoker private
        // (only the conversion names it); debug info reads it so: no
        // `DIFlagPublic` on its declaration.
        let sym = self.ast.symbols().intern("__invoke");
        let h = DeclHead::new(closure, DeclName::ident(sym), lbracket)
            .flags(DeclFlags::IMPLICIT)
            .access(Access::Private);
        self.ast.templates.pattern_next = list.is_some();
        let inv = self.builder().function(h, DeclKind::CXXMethod, invoker, spec, None);
        let _ = self.wrap_thunk_template(inv, list, Access::Private);
        let src: Vec<DeclId> = self
            .ast
            .decls
            .function(call_op)
            .map(|x| self.ast.lists.iter::<DeclId>(x.params).collect())
            .unwrap_or_default();
        let ps: Vec<DeclId> = src
            .iter()
            .enumerate()
            .map(|(i, &s)| {
                let n = self.ast.decls.get(s);
                let (name, loc) = (n.name(), n.loc());
                let t = n.ty().unwrap_or(QualType::ERROR);
                let i = u16::try_from(i).unwrap_or(u16::MAX);
                // A function parameter pack stays one.
                let flags = self.ast.decls.param(s).map_or(0, |x| x.flags & ParamData::PACK);
                self.builder().param(inv, name, loc, t, i, flags)
            })
            .collect();
        if !ps.is_empty() {
            let _ = self.builder().set_params(inv, &ps);
        }
    }

    /// A lambda's conversion function (or conversion function template)
    /// has the call operator's associated constraints
    /// ([expr.prim.lambda.closure]/9; clang `addFunctionPointerConversion`,
    /// GH63181), checked with the same levels as the call operator's
    /// (`ConceptState::member_constraints`): a closure whose call
    /// operator's constraints are not satisfied converts to no function
    /// pointer, and yields no surrogate call ([over.call.object]/2).
    /// The static invoker `__invoke` is left unconstrained, matching clang.
    fn share_call_constraints(
        &mut self,
        call_op: DeclId,
        thunk: DeclId,
        thunk_tmpl: Option<DeclId>,
    ) {
        if let Some(&r) = self.ast.templates.trailing_requires.get(call_op) {
            let _ = self.ast.templates.trailing_requires.insert(thunk, r);
        }
        if let Some(tt) = thunk_tmpl {
            if let Some(ct) = self.ast.described_template(call_op) {
                if let Some(m) = self.inst.concepts.member_constraints.get(&ct).cloned() {
                    self.inst.concepts.member_constraints.insert(tt, m);
                }
                if let Some(ls) = self.open_fn_constraint_locals(ct) {
                    self.insert_open_fn_constraint_locals(tt, ls);
                }
            }
        } else {
            if let Some(m) = self.inst.concepts.member_constraints.get(&call_op).cloned() {
                self.inst.concepts.member_constraints.insert(thunk, m);
            }
            if let Some(ls) = self.open_fn_constraint_locals(call_op) {
                self.insert_open_fn_constraint_locals(thunk, ls);
            }
            if self.inst.concepts.untemplated_requires.contains(&call_op) {
                let _ = self.inst.concepts.untemplated_requires.insert(thunk);
            }
        }
    }

    /// Wraps the conversion or invoker pattern `f` of a generic lambda in
    /// a function template over the call operator's parameter list.
    fn wrap_thunk_template(
        &mut self,
        f: DeclId,
        list: Option<kiln_ast::TemplateParamListId>,
        access: Access,
    ) -> Option<DeclId> {
        let list = list?;
        let t = self.builder().template_decl(DeclKind::FunctionTemplate, f, list, None);
        self.ast.decls.set_access(t, access);
        Some(t)
    }

    /// clang `DefineImplicitLambdaToFunctionPointerConversion`: on the
    /// first odr-use of the conversion function `conv` of a closure type,
    /// gives it the body `{ return target; }` (the static invoker, or the
    /// static call operator) and marks the invoker defined with an empty
    /// body (code generation and the Oven synthesize what it does).
    pub(crate) fn define_lambda_conversion(&mut self, conv: DeclId, loc: Loc) {
        let Some(ClosureThunk::Conversion { target }) = self.ast.closure_thunk(conv) else {
            return;
        };
        if self.ast.definition(conv).is_some() {
            return;
        }
        let at = self.ast.decls.get(conv).loc();
        // clang marks the call operator referenced: the invoker forwards
        // to it. Of a generic lambda, that is the call operator's
        // specialization for the invoker's arguments, not its pattern
        // (clang `DefineImplicitLambdaToFunctionPointerConversion`).
        let call_op = match self.ast.closure_thunk(target) {
            Some(ClosureThunk::Invoker { call_op }) => Some(call_op),
            _ => self
                .ast
                .decls
                .get(conv)
                .ctx()
                .and_then(|c| self.ast.decls.record(c).and_then(|r| r.lambda))
                .and_then(|id| self.ast.exprs.lambdas.get(id).call_op),
        };
        if let Some(op) = call_op
            && op != target
        {
            self.mark_function_referenced(op, loc);
        }
        let Some(tq) = self.ast.decls.get(target).ty() else { return };
        let ptr = self.ast.types.pointer_to(tq);
        let r = self.builder().decl_ref(
            target,
            tq,
            at,
            None,
            kiln_ast::expr::NonOdrUse::None,
            kiln_ast::expr::ExprFlags::NONE,
        );
        let c = self.builder().implicit_cast(
            kiln_ast::expr::CastKind::FunctionToPointerDecay,
            r,
            ptr,
            kiln_ast::expr::ValueCategory::PRValue,
        );
        let ret = self.builder().return_stmt(Some(c), None, at);
        let body = self.builder().compound(&[ret], at, at);
        let _ = self.builder().set_body(conv, body);
        if matches!(self.ast.closure_thunk(target), Some(ClosureThunk::Invoker { .. }))
            && self.ast.definition(target).is_none()
        {
            let body = self.builder().compound(&[], at, at);
            let _ = self.builder().set_body(target, body);
        }
        self.mark_function_referenced(target, loc);
    }

    /// True if the body of call operator `f` is open and its lambda was
    /// declared `constexpr` or `consteval` explicitly.
    pub(crate) fn lambda_explicitly_constexpr(&self, f: DeclId) -> bool {
        self.lambdas.iter().rev().any(|t| t.call_op == Some(f) && t.explicit_constexpr)
    }

    /// True if `f` is the function call operator (or its template
    /// pattern) of a closure type.
    pub(crate) fn is_lambda_call_op(&self, f: DeclId) -> bool {
        self.ast.decls.get(f).name().as_operator() == Some(OverloadedOperator::Call)
            && self
                .ast
                .decls
                .get(f)
                .ctx()
                .is_some_and(|c| self.ast.decls.record(c).is_some_and(|r| r.lambda.is_some()))
    }

    /// True if the closure type `r` has a defaulted default constructor
    /// and copy assignment operator ([expr.prim.lambda.closure]/13: its
    /// lambda has no *lambda-capture*, from C++20 only).
    pub(crate) fn closure_default_constructible(&self, r: DeclId) -> bool {
        let Some(id) = self.ast.decls.record(r).and_then(|x| x.lambda) else { return true };
        let l = self.ast.exprs.lambdas.get(id);
        self.std >= kiln_lex::Std::Cxx20
            && l.default == CaptureDefault::None
            && l.captures.is_empty()
    }
}

/// A function declaration kind.
fn is_function(k: DeclKind) -> bool {
    matches!(
        k,
        DeclKind::Function
            | DeclKind::CXXMethod
            | DeclKind::CXXConstructor
            | DeclKind::CXXDestructor
            | DeclKind::CXXConversion
    )
}
