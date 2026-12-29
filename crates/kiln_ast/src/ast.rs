//! The [`Ast`]: every arena of a translation unit (spec/ast.md §2.2).

mod snap;
pub use snap::{set_field_timing, take_field_times};
pub(crate) use snap::{timed, timed_part};

use std::sync::Arc;

use kiln_source::symbol::Interner;

use crate::attr::{AttrArena, AttrNode};
use crate::class::{ClassCache, ClassVirtuals, CmpCategories, VTableLayout};
use crate::consts::ConstStore;
use crate::decl::{
    DeclArena, DeclFlags, DeclKind, DeclMisc, EnumData, NewDecl, Payload, Redecl, ScopeData,
};
use crate::expr::ExprArena;
use crate::expr::ExprKind;
use crate::ids::{ConstValueId, DeclId, ExprId};
use crate::lists::IdLists;
use crate::lookup::{LookupResult, LookupTables};
use crate::mem::{HeapSize, MemReport, MemRow};
use crate::names::{DeclName, NameTable};
use crate::redecl::RedeclTable;
use crate::reflect::ReflectionTable;
use crate::stmt::StmtArena;
use crate::strings::StringPool;
use crate::templates::TemplateTables;
use crate::types::{LayoutCache, TypeContext};

/// One shadow of a using-declaration as [`Ast::using_named`] reads it
/// (spec/ast.md §4.2, WP-3403).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UsingNamed {
    /// The `UsingShadow` (or `ConstructorUsingShadow`).
    pub shadow: DeclId,
    /// The declaration the shadow names ([`Ast::strip_shadow`]).
    pub target: DeclId,
    /// The member of the class that hides the shadow
    /// ([`Ast::shadow_hider`]), `None` when it is visible.
    pub hider: Option<DeclId>,
}

/// The typed AST of one translation unit.
///
/// Created by sema at TU start, owned by `kiln_sema::Sema` while parsing,
/// then moved to codegen. `Send + Sync`; one thread builds it
/// (spec/ast.md §13 Q8). Nodes are appended through
/// the [`AstBuilder`](crate::AstBuilder) and never removed.
#[derive(Debug)]
pub struct Ast {
    /// Types (spec/types.md).
    pub types: TypeContext,
    /// Declarations (§4).
    pub decls: DeclArena,
    /// Expressions (§5).
    pub exprs: ExprArena,
    /// Statements (§6).
    pub stmts: StmtArena,
    /// Attributes (§7).
    pub attrs: AttrArena,
    /// Annotations (P3394 `[[=e]]`; spec/annotations.md).
    pub annots: crate::annot::AnnotArena,
    /// Immutable id lists.
    pub lists: IdLists,
    /// String literal bytes.
    pub strings: StringPool,
    /// Interned special declaration names (§3 `names.special`).
    pub names: NameTable,
    /// Lookup tables (§4.3).
    pub lookup: LookupTables,
    /// Redeclaration groups (§4.4).
    pub redecls: RedeclTable,
    /// Template tables (§8, M3).
    pub templates: TemplateTables,
    /// Interned constant values (§9).
    pub consts: ConstStore,
    /// Where the classes are written that a declaration first declares inside
    /// it (§6.1 "Lexical lists", WP-5596).
    pub(crate) lexical_lists: crate::lexical_lists::LexicalLists,
    /// Interned reflections (§10, M6).
    pub reflections: ReflectionTable,
    /// Record layouts (spec/types.md §11).
    pub layouts: LayoutCache,
    /// Subobject graphs and final overriders of polymorphic classes
    /// (spec/sema-class.md §3.5; computed by sema, insert-only).
    pub virtuals: ClassCache<ClassVirtuals>,
    /// Itanium vtable layouts (computed by `kiln_abi::vtable`,
    /// insert-only).
    pub vtables: ClassCache<VTableLayout>,
    /// The validated `<compare>` comparison category classes (spec/sema-class.md
    /// §4.4; recorded by sema, read by the Oven and codegen).
    pub cmp_categories: CmpCategories,
    /// The `TranslationUnitDecl`.
    pub tu: DeclId,
    /// Module units and declaration ownership (spec/modules.md §5).
    pub modules: crate::modules::ModuleTable,
    /// The translation unit's contract evaluation semantic
    /// (`-fcontract-evaluation-semantic=`; spec/contracts.md §6): what a
    /// contract assertion whose semantic slot is 0 does.
    pub contract_semantic: crate::stmt::ContractSemantic,
    /// The translation unit is C, not C++ (`kiln -x c`; spec/sema.md
    /// §1.0): every entity has C language linkage, so names are not
    /// mangled ([C17 6.2.2], clang `shouldMangleCXXName`).
    pub lang_c: bool,
    /// The target's platform of clang's `availability` attribute
    /// (`android` for a `*-linux-android*` triple) and its version (the
    /// API level; empty when the triple names none), `None` when the
    /// target has no such platform (spec/sema.md "Availability"). Set
    /// from the options; transient in snapshots.
    pub availability_target: Option<(&'static str, crate::availability::Version)>,
    /// `-ffreestanding` ([intro.compliance.general]/7): no function is
    /// `main` ([basic.start.main]/1, clang `FunctionDecl::isMain`), so
    /// a global `main` is mangled and gets no implicit `return 0`.
    pub freestanding: bool,
    /// The `std::contracts::contract_violation` data of each contract
    /// assertion sema built outside a template pattern (spec/contracts.md
    /// §6.3): recorded by sema, read by codegen.
    pub contract_sites: crate::slot::ColdMap<crate::ids::StmtId, crate::stmt::ContractSite>,
    /// The written-reference table (§18): opt-in, off by default;
    /// transient in snapshots.
    pub written_refs: crate::written_refs::WrittenRefs,
    /// The declaration-extent table (§19): opt-in, off by default;
    /// written into snapshots.
    pub decl_extents: crate::decl_extents::DeclExtents,
    /// The parser's lexical options for source queries. Never carried.
    #[doc(hidden)]
    pub placement_lex_options: Option<kiln_lex::LexOptions>,
    /// File-spelled `)` tokens recorded by the parser as closing a construct
    /// after which an added leading `::` cannot glue (selection/iteration
    /// headers, placement-`new` argument lists, C-style cast type-ids,
    /// `requires`-clauses, `alignas(...)`, and GNU `__attribute__((...))`;
    /// WP-5204). Populated only when written-reference recording is active;
    /// transient in snapshots.
    #[doc(hidden)]
    pub non_gluing_rparens: kiln_source::fx::FxHashSet<kiln_source::Loc>,
    /// The finished unit's lazy placement index. Never carried.
    pub(crate) placement_index: std::sync::OnceLock<Box<crate::ns_placement::PlacementIndex>>,
    /// Poison state for a completed textual observer. Never carried.
    pub(crate) textual_observer: std::sync::OnceLock<
        kiln_source::fx::FxHashMap<kiln_source::symbol::Symbol, kiln_source::Loc>,
    >,
    /// The clause-extent table (§27, WP-3703): opt-in, off by default;
    /// written into snapshots and module images.
    pub clause_extents: crate::clause_extents::ClauseExtents,
    /// The function-name span table (§24): opt-in, off by default;
    /// transient in snapshots (stage B carries it).
    pub fn_names: crate::fn_names::FnNames,
    /// The `>` tokens the parser split off a `>>`, `>=`, `>>=` (or the
    /// `>>` of a `>>>`) to close a template argument list
    /// ([temp.names]/4), by location (§21.2, WP-2542): each is a
    /// one-character token for `kiln_lex::token_end_split` and sema's
    /// `token_end`, as clang measures it. Always recorded; written into
    /// snapshots and carried in module images.
    pub split_greaters: kiln_source::fx::FxHashSet<kiln_source::Loc>,
    /// The builtin-macro literal table (§22, WP-2821): which builtin
    /// macro each literal came from, filled by the parser only when the
    /// preprocessor keeps its table (`PpOptions::builtin_literals`);
    /// read with [`Ast::literal_builtin`]. Transient in snapshots.
    pub builtin_literals: crate::builtin_literals::BuiltinLiterals,
    /// Static-initialization facts are recorded (§25,
    /// `-fkiln-static-init-facts`): sema records one per variable of
    /// static or thread storage duration at the end of the unit, the dump
    /// shows them and codegen reads them. Off by default; a setting of
    /// the unit, transient in snapshots.
    pub static_init_facts: bool,
    /// The recorded facts and the values their evaluation gave (§25.3):
    /// beside the declarations, never in them. Transient in snapshots and
    /// in no module image.
    pub(crate) static_init_records: crate::static_init::StaticInitRecords,
    /// The per-entity odr-use records behind [`Ast::odr_use`] (spec/ast.md
    /// §29.6, WP-5133). Off by default; transient in snapshots (a
    /// consumer that records marks a restored prefix unrecorded).
    pub odr_uses: crate::odr_uses::OdrUses,
    /// Reliance flags (`kiln_oven::FoldFlags` 4-bit mask) recorded by sema
    /// for pre-evaluated constants (`VarDecl` initializers, `ConstantExpr`s,
    /// non-type template arguments) that succeeded only by relying on
    /// behaviour rejected at `-fclang-compat=22` (WP-3772). `None` in clean
    /// and compat-22 translation units.
    pub(crate) eval_rejected: Option<Box<EvalRejected>>,
    /// Libraries recorded by `#pragma comment(lib, "...")` (ELF
    /// `!llvm.dependent-libraries`; WP-4111), in source order.
    pub dependent_libraries: Vec<crate::ids::StringLitId>,
    /// Transient unique identity of this `Ast` instance (never serialized;
    /// used with `eval_rejected_gen` to key `Oven::type_rej_cache`; WP-3772).
    pub(crate) instance_id: u64,
    /// Transient generation counter bumped on every change to
    /// `eval_rejected.exprs` (never serialized; WP-3772).
    pub(crate) eval_rejected_gen: u64,
    /// Number of declarations restored from a PCH snapshot prefix (0 for a
    /// fresh source unit; never serialized; WP-4534).
    pub(crate) restored_decls: u32,
    /// How many definitions were recorded ([`Ast::definitions_recorded`];
    /// never serialized).
    definitions: u32,
    symbols: Arc<Interner>,
    inst: InstantiationMeter,
}

/// Lists the fields of [`Ast`]; one that is missing does not compile.
macro_rules! ast_fields {
    ($($field:ident)*) => {
        /// The names of the fields of [`Ast`], for a table that must say
        /// something of each.
        #[doc(hidden)]
        pub static AST_FIELDS: &[&str] = &[$(stringify!($field)),*];
        const _: fn(&Ast) = |ast| {
            let Ast { $($field: _),* } = ast;
        };
    };
}

ast_fields! {
    types decls exprs stmts attrs annots lists strings names lookup redecls templates consts
    lexical_lists reflections layouts virtuals vtables cmp_categories tu modules
    contract_semantic lang_c availability_target freestanding contract_sites written_refs
    decl_extents placement_lex_options non_gluing_rparens placement_index textual_observer
    clause_extents fn_names split_greaters builtin_literals static_init_facts
    static_init_records odr_uses eval_rejected dependent_libraries instance_id
    eval_rejected_gen restored_decls definitions symbols inst
}

const TYPE_EVAL_REJ_DEPTH_LIMIT: u32 = 64;
const TYPE_EVAL_REJ_HOP_LIMIT: u32 = 256;

pub(crate) fn next_ast_id() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Reliance flags recorded by sema for pre-evaluated constants (WP-3772).
#[derive(Clone, Debug, Default, PartialEq, Eq, kiln_snap::Snap)]
pub struct EvalRejected {
    /// Pre-evaluated `VarDecl`s (first declaration id) whose stored value
    /// relied on rejected behaviour.
    pub decls: kiln_source::fx::FxHashMap<DeclId, u8>,
    /// Pre-evaluated `ConstantExpr`s and non-type template argument
    /// expressions whose evaluation relied on rejected behaviour.
    pub exprs: kiln_source::fx::FxHashMap<ExprId, u8>,
}

// A finished AST may be shared by reference across threads, as a tooling
// client's host-call handler that reads another unit's tree does
// (spec/ast.md §2.2, WP-2321); a field that is not `Sync` fails here.
const _: fn() = || {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Ast>();
};

/// Bytes appended to the AST node arenas while instantiating (spec/ast.md
/// §13 Q6, §15): reported as the `instantiation.retained` row.
///
/// Public for tooling clients that name every type an [`Ast`] holds
/// (spec/ast.md §1, WP-2120); its fields are private.
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, kiln_snap::Snap)]
pub struct InstantiationMeter {
    depth: u32,
    start: u64,
    retained: u64,
    count: u64,
}

/// The walk length past which [`Ast::begin_loc_memo`] remembers its
/// answers: only a left-recursive chain is longer.
pub const BEGIN_SHALLOW: usize = 16;

impl Ast {
    /// The location of the last token of `e` (clang's `getEndLoc`): the
    /// stored closing token (`)`, `}`) when there is one, else the end of
    /// the last operand for a node that ends with one (a binary or prefix
    /// operator, a conditional, a C-style cast, an implicit node), else
    /// the node's own location (a name, a literal, a member name, a
    /// postfix operator).
    pub fn end_loc(&self, mut e: ExprId) -> kiln_source::Loc {
        loop {
            if let Some(l) = self.exprs.end_loc(e)
                && !self.exprs.is_braced_element(e)
            {
                // clang `UserDefinedLiteral::getEndLoc`: the literal's last
                // token, the last piece of a concatenated string.
                if self.is_udl_call(e) {
                    let mut arg = self.lists.at::<ExprId>(self.exprs.call_args(e), 0);
                    while let Some(a) =
                        arg.filter(|&a| self.exprs.get(a).kind() == ExprKind::ImplicitCastExpr)
                    {
                        arg = self.exprs.first_child(a, &self.lists);
                    }
                    let piece = arg
                        .filter(|&a| self.exprs.get(a).kind() == ExprKind::StringLiteral)
                        .and_then(|a| self.exprs.end_loc(a));
                    return piece.unwrap_or(l);
                }
                return l;
            }
            let n = self.exprs.get(e);
            let last = match n.kind() {
                ExprKind::ImplicitCastExpr
                | ExprKind::CStyleCastExpr
                | ExprKind::ConstantExpr
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::BinaryOperator
                | ExprKind::CompoundAssignOperator
                | ExprKind::ConditionalOperator
                | ExprKind::BinaryConditionalOperator => true,
                ExprKind::UnaryOperator => !self.exprs.unary_op(e).is_postfix(),
                ExprKind::CXXRewrittenBinaryOperator => {
                    e = self.exprs.rewritten_semantic(e);
                    continue;
                }
                // clang: the operand's end, when there is one.
                ExprKind::CXXThrowExpr => match self.exprs.throw_operand(e) {
                    Some(o) => {
                        e = o;
                        continue;
                    }
                    None => return n.loc(),
                },
                ExprKind::CoawaitExpr | ExprKind::CoyieldExpr => {
                    e = self.exprs.coawait_operand(e, &self.lists);
                    continue;
                }
                // clang `CXXConstructExpr::getEndLoc`: without parens or
                // braces, the last argument not defaulted.
                ExprKind::CXXConstructExpr => {
                    let args = self.lists.get(self.exprs.construct_args(e));
                    let last = args
                        .iter()
                        .rev()
                        .map(|&a| ExprId::new(a))
                        .find(|&a| self.exprs.get(a).kind() != ExprKind::CXXDefaultArgExpr);
                    match last {
                        Some(a) => {
                            e = a;
                            continue;
                        }
                        None => return n.loc(),
                    }
                }
                // clang: the base's range.
                ExprKind::DesignatedInitUpdateExpr => {
                    e = self.exprs.designated_init_update(e)[0];
                    continue;
                }
                ExprKind::CXXOperatorCallExpr => {
                    use crate::names::OverloadedOperator as O;
                    let op = self.exprs.operator_call_op(e);
                    let args = self.lists.get(self.exprs.call_args(e));
                    let postfix = matches!(op, O::PlusPlus | O::MinusMinus) && args.len() == 2;
                    if matches!(op, O::Call | O::Subscript | O::Arrow) || postfix {
                        return n.loc();
                    }
                    match args.last() {
                        Some(&a) => {
                            e = ExprId::new(a);
                            continue;
                        }
                        None => return n.loc(),
                    }
                }
                _ => false,
            };
            let kids = if last { self.exprs.children(e, &self.lists) } else { Vec::new() };
            match kids.last() {
                Some(&k) => e = k,
                None => return n.loc(),
            }
        }
    }

    /// clang's `CXXOperatorCallExpr::getExprLoc` of overloaded operator
    /// call `e`: the first token for `new`/`delete`, `->`, `()`, `[]`,
    /// `co_await` and `++`/`--`, else the operator token (kiln's node
    /// location).
    pub fn operator_call_loc(&self, e: ExprId) -> kiln_source::Loc {
        use crate::names::OverloadedOperator as O;
        let begin = matches!(
            self.exprs.operator_call_op(e),
            O::New
                | O::Delete
                | O::ArrayNew
                | O::ArrayDelete
                | O::Arrow
                | O::Call
                | O::Subscript
                | O::Coawait
                | O::PlusPlus
                | O::MinusMinus
        );
        if begin { self.begin_loc(e) } else { self.exprs.get(e).loc() }
    }

    /// The location of the first token of `e` (clang's `getBeginLoc`):
    /// a node whose own location is an operator or a name after its first
    /// operand begins where that operand does.
    ///
    /// The walk follows the first operand down, so it costs the depth of
    /// a left-recursive chain (`x.f().f()...`, `a[0][0]...`): a caller
    /// that asks for many nodes of one chain uses
    /// [`Ast::begin_loc_memo`] instead.
    pub fn begin_loc(&self, mut e: ExprId) -> kiln_source::Loc {
        loop {
            match self.begin_step(e) {
                Ok(next) => e = next,
                Err(loc) => return loc,
            }
        }
    }

    /// [`Ast::begin_loc`] given where the expressions of `known` begin:
    /// the walk stops at the first of them it passes. A node's begin is
    /// its first operand's, so a chain built one call at a time, whose
    /// sema asks for the begin of each call (or of its callee) when it
    /// builds it, finds the previous answer within a few steps: O(1) per
    /// call instead of O(N) (WP-2201).
    pub fn begin_loc_known(
        &self,
        mut e: ExprId,
        known: &[(ExprId, kiln_source::Loc)],
    ) -> kiln_source::Loc {
        loop {
            if let Some(&(_, l)) = known.iter().find(|k| k.0 == e) {
                return l;
            }
            match self.begin_step(e) {
                Ok(next) => e = next,
                Err(loc) => return loc,
            }
        }
    }

    /// [`Ast::begin_loc`] for a caller that asks for many nodes of one
    /// expression: a walk longer than [`BEGIN_SHALLOW`] steps (only a
    /// left-recursive chain is that deep) remembers, in `memo`, the answer
    /// for every node it passes (they all begin where `e` does), so asking
    /// for every node of a chain of depth N costs O(N) in all, not
    /// O(N^2). A shallow walk touches no memo.
    pub fn begin_loc_memo(
        &self,
        e: ExprId,
        memo: &mut kiln_source::fx::FxHashMap<ExprId, kiln_source::Loc>,
    ) -> kiln_source::Loc {
        let mut x = e;
        for _ in 0..BEGIN_SHALLOW {
            match self.begin_step(x) {
                Ok(next) => x = next,
                Err(loc) => return loc,
            }
        }
        let mut path = Vec::new();
        let mut x = e;
        let loc = loop {
            if let Some(&l) = memo.get(&x) {
                break l;
            }
            path.push(x);
            match self.begin_step(x) {
                Ok(next) => x = next,
                Err(l) => break l,
            }
        };
        memo.extend(path.into_iter().map(|p| (p, loc)));
        loc
    }

    /// Whether `e` is the call of a literal operator sema builds for a
    /// user-defined literal ([lex.ext], [over.literal]; clang
    /// `UserDefinedLiteral`): a `CallExpr` with no written parentheses
    /// (its stored closing token is its own location, the literal token's
    /// start) whose callee names a literal operator (`operator""_k`, a
    /// literal operator template's lookup).
    pub fn is_udl_call(&self, e: ExprId) -> bool {
        let node = self.exprs.get(e);
        if node.kind() != ExprKind::CallExpr {
            return false;
        }
        // The callee first: a few reads, where the stored closing token is
        // a cold-map lookup (`begin_loc` asks this of every call it
        // passes).
        let mut callee = self.exprs.callee(e);
        for _ in 0..8 {
            let literal_op = match self.exprs.get(callee).kind() {
                ExprKind::ImplicitCastExpr => match self.exprs.first_child(callee, &self.lists) {
                    Some(inner) => {
                        callee = inner;
                        continue;
                    }
                    None => false,
                },
                ExprKind::DeclRefExpr => {
                    self.decls.get(self.exprs.decl(callee)).name().kind()
                        == crate::names::DeclNameKind::LiteralOperator
                }
                ExprKind::UnresolvedLookupExpr => {
                    self.unresolved_name(callee).kind()
                        == crate::names::DeclNameKind::LiteralOperator
                }
                _ => false,
            };
            return literal_op && self.exprs.end_loc(e) == Some(node.loc());
        }
        false
    }

    /// Whether `expr` is an ordinary unqualified function call whose lookup
    /// (including argument-dependent lookup) is deferred to template
    /// instantiation (`[temp.dep]/2`, `[temp.dep.candidate]`, WP-4734).
    ///
    /// Pass the **template-definition (pattern) `CallExpr`** to evaluate a
    /// source spelling across all instantiations; an instantiated `CallExpr`
    /// has no dependent callee or arguments and returns `false`.
    ///
    /// Returns `true` only when all of the following hold:
    /// 1. `expr` is a `CallExpr` without [`crate::expr::ExprFlags::MEMBER_SYNTAX`]
    ///    and is not a user-defined literal call (`is_udl_call`).
    ///    Operator-syntax calls (`CXXOperatorCallExpr`, `BinaryOperator`,
    ///    `UnaryOperator`, `ArraySubscriptExpr`, etc.) and member calls
    ///    (`CXXMemberCallExpr`) are out of scope and return `false`.
    /// 2. The callee, after peeling only `ImplicitCastExpr` (never
    ///    `ParenExpr`, because parenthesizing `(h)(args)` suppresses ADL per
    ///    `[basic.lookup.argdep]/1`), is an unqualified name eligible for ADL
    ///    (`[basic.lookup.argdep]/3`):
    ///    - an `UnresolvedLookupExpr` with no nested-name-specifier whose
    ///      recorded ADL flag is set (`aux != 0`), or
    ///    - an unqualified `DeclRefExpr` naming a non-member, non-builtin,
    ///      non-block-scope function or function template (after stripping
    ///      using-shadows).
    /// 3. Either at least one written (non-`CXXDefaultArgExpr`) argument is
    ///    type-dependent (`ExprDeps::TYPE` — including pack expansions
    ///    `args...`, `*this` in a class template, and braced-init-list
    ///    arguments containing a type-dependent initializer, while excluding
    ///    value-dependent-only arguments such as a non-type template parameter
    ///    `N` of non-dependent type), or the unqualified
    ///    `UnresolvedLookupExpr` callee is itself type-dependent (e.g. a
    ///    function template-id `h<T>(x)` or `h<N>(x)` with a dependent
    ///    explicit template argument, whose overload resolution and ADL run at
    ///    instantiation).
    #[must_use]
    pub fn call_lookup_deferred_to_instantiation(&self, expr: ExprId) -> bool {
        let node = self.exprs.get(expr);
        if node.kind() != ExprKind::CallExpr
            || node.has(crate::expr::ExprFlags::MEMBER_SYNTAX)
            || self.is_udl_call(expr)
        {
            return false;
        }
        let mut callee = self.exprs.callee(expr);
        while self.exprs.get(callee).kind() == ExprKind::ImplicitCastExpr {
            callee = self.exprs.operand(callee);
        }
        let callee_node = self.exprs.get(callee);
        let any_type_dep_arg = self.lists.iter::<ExprId>(self.exprs.call_args(expr)).any(|arg| {
            let arg_node = self.exprs.get(arg);
            arg_node.kind() != ExprKind::CXXDefaultArgExpr
                && arg_node.deps().contains(crate::expr::ExprDeps::TYPE)
        });
        match callee_node.kind() {
            ExprKind::UnresolvedLookupExpr => {
                callee_node.aux() != 0
                    && !self.templates.expr_nns.contains(callee)
                    && (callee_node.deps().contains(crate::expr::ExprDeps::TYPE)
                        || any_type_dep_arg)
            }
            ExprKind::DeclRefExpr => {
                if self.exprs.decl_ref_extra(callee).is_some_and(|x| x.qualifier.is_some()) {
                    return false;
                }
                let target = self.strip_shadow(self.exprs.decl(callee));
                self.decl_allows_adl(target) && any_type_dep_arg
            }
            _ => false,
        }
    }

    /// Whether ordinary lookup finding `target` (after stripping using-shadows)
    /// permits argument-dependent lookup (`[basic.lookup.argdep]/3`): a
    /// non-member, non-builtin function or function template not declared at
    /// block scope.
    fn decl_allows_adl(&self, target: DeclId) -> bool {
        let n = self.decls.get(target);
        matches!(n.kind(), DeclKind::Function | DeclKind::FunctionTemplate)
            && self.decls.builtin_id(target).is_none()
            && !self
                .decls
                .lexical_ctx(target)
                .is_some_and(|l| self.decls.get(l).kind().is_function())
            && !n.ctx().is_some_and(|c| crate::assoc::is_class_kind(self.decls.get(c).kind()))
    }

    /// One step of [`Ast::begin_loc`]: the operand `e` begins where (`Ok`),
    /// or where `e` itself begins (`Err`).
    fn begin_step(&self, e: ExprId) -> Result<ExprId, kiln_source::Loc> {
        crate::expr::note_walk_step();
        let n = self.exprs.get(e);
        // clang `UserDefinedLiteral::getBeginLoc`: the literal token, not
        // the callee at its ud-suffix.
        if n.kind() == ExprKind::CallExpr && self.is_udl_call(e) {
            return Err(n.loc());
        }
        // clang `CallExpr::getBeginLoc` (`usesMemberSyntax`, WP-3691): a call
        // of an explicit-object member function written with member syntax
        // begins at its object (argument 0).
        if n.kind() == ExprKind::CallExpr
            && n.has(crate::expr::ExprFlags::MEMBER_SYNTAX)
            && let Some(obj) = self.lists.at::<ExprId>(self.exprs.call_args(e), 0)
        {
            return Ok(obj);
        }
        let first = match n.kind() {
            ExprKind::ImplicitCastExpr
            | ExprKind::ConstantExpr
            | ExprKind::MaterializeTemporaryExpr
            | ExprKind::CXXBindTemporaryExpr
            | ExprKind::CXXStdInitializerListExpr
            | ExprKind::ExprWithCleanups
            | ExprKind::BinaryOperator
            | ExprKind::CompoundAssignOperator
            | ExprKind::ConditionalOperator
            | ExprKind::BinaryConditionalOperator
            | ExprKind::ArraySubscriptExpr
            | ExprKind::CallExpr
            | ExprKind::CXXMemberCallExpr
            | ExprKind::CXXPseudoDestructorExpr
            | ExprKind::DesignatedInitUpdateExpr
            | ExprKind::ExtVectorElementExpr
            | ExprKind::MemberExpr => true,
            ExprKind::UnaryOperator => self.exprs.unary_op(e).is_postfix(),
            ExprKind::CXXRewrittenBinaryOperator => {
                return Ok(self.exprs.rewritten_semantic(e));
            }
            ExprKind::PseudoObjectExpr => {
                return Ok(self.exprs.pseudo_syntactic(e, &self.lists));
            }
            // clang's `CXXOperatorCallExpr::getSourceRangeImpl`: a
            // prefix unary operator begins at its token, every other
            // form at its first operand.
            ExprKind::CXXOperatorCallExpr => {
                use crate::names::OverloadedOperator as O;
                let op = self.exprs.operator_call_op(e);
                let args = self.exprs.call_args(e);
                let first = self.lists.at::<ExprId>(args, 0);
                let prefix = self.lists.get(args).len() == 1
                    && !matches!(op, O::Call | O::Subscript | O::Arrow);
                return match first {
                    Some(a) if !prefix => Ok(a),
                    _ => Err(n.loc()),
                };
            }
            _ => false,
        };
        let kid = if first { self.exprs.first_child(e, &self.lists) } else { None };
        // A member access through an implicit `this` (`Q::f` in a member
        // function) begins at its qualifier's recorded begin, not at the
        // `this` (made at the member's name): clang's `MemberExpr::
        // getBeginLoc` of an implicit access (WP-2722, spec/ast.md §21.2).
        if n.kind() == ExprKind::MemberExpr
            && let Some(&b) = self.templates.expr_begin.get(e)
            && kid.is_some_and(|k| self.is_implicit_this(k))
        {
            return Err(b);
        }
        match kid {
            Some(k) => Ok(k),
            None => Err(self.templates.expr_begin.get(e).copied().unwrap_or(n.loc())),
        }
    }

    /// Whether `e` is an implicit `this` (under implicit conversions):
    /// the object of a member access written without one.
    pub(crate) fn is_implicit_this(&self, mut e: ExprId) -> bool {
        loop {
            match self.exprs.get(e).kind() {
                ExprKind::ImplicitCastExpr | ExprKind::MaterializeTemporaryExpr => {
                    match self.exprs.first_child(e, &self.lists) {
                        Some(x) => e = x,
                        None => return false,
                    }
                }
                ExprKind::CXXThisExpr => return self.exprs.this_is_implicit(e),
                _ => return false,
            }
        }
    }

    /// A new AST holding only the `TranslationUnitDecl`.
    pub fn new(symbols: Arc<Interner>, types: TypeContext) -> Ast {
        let mut decls = DeclArena::new();
        let tu = decls.push(
            NewDecl {
                kind: DeclKind::TranslationUnit,
                flags: DeclFlags::empty(),
                misc: DeclMisc::new(),
                name: DeclName::EMPTY,
                ctx: None,
                loc: kiln_source::Loc::INVALID,
                ty: None,
            },
            Payload::Scope(ScopeData { members: crate::decl::Members::default(), aux: 0 }),
        );
        Ast {
            types,
            decls,
            exprs: ExprArena::new(),
            stmts: StmtArena::new(),
            attrs: AttrArena::new(),
            annots: crate::annot::AnnotArena::new(),
            lists: IdLists::new(),
            strings: StringPool::default(),
            names: NameTable::new(),
            lookup: LookupTables::new(),
            redecls: RedeclTable::new(),
            templates: TemplateTables::default(),
            consts: ConstStore::default(),
            lexical_lists: crate::lexical_lists::LexicalLists::default(),
            reflections: ReflectionTable::default(),
            layouts: LayoutCache::default(),
            virtuals: ClassCache::default(),
            vtables: ClassCache::default(),
            cmp_categories: CmpCategories::default(),
            tu,
            modules: crate::modules::ModuleTable::default(),
            contract_semantic: crate::stmt::ContractSemantic::default(),
            lang_c: false,
            freestanding: false,
            contract_sites: crate::slot::ColdMap::new("contract_sites"),
            written_refs: crate::written_refs::WrittenRefs::default(),
            decl_extents: crate::decl_extents::DeclExtents::default(),
            placement_lex_options: None,
            non_gluing_rparens: kiln_source::fx::FxHashSet::default(),
            placement_index: std::sync::OnceLock::new(),
            textual_observer: std::sync::OnceLock::new(),
            clause_extents: crate::clause_extents::ClauseExtents::default(),
            fn_names: crate::fn_names::FnNames::default(),
            split_greaters: kiln_source::fx::FxHashSet::default(),
            builtin_literals: crate::builtin_literals::BuiltinLiterals::default(),
            static_init_facts: false,
            static_init_records: crate::static_init::StaticInitRecords::default(),
            odr_uses: crate::odr_uses::OdrUses::default(),
            availability_target: None,
            eval_rejected: None,
            dependent_libraries: Vec::new(),
            instance_id: next_ast_id(),
            eval_rejected_gen: 0,
            restored_decls: 0,
            definitions: 0,
            symbols,
            inst: InstantiationMeter::default(),
        }
    }

    /// True if sema recorded any pre-evaluated constant reliance flags in this
    /// translation unit (always `false` in clean and compat-22 units; WP-3772).
    #[inline]
    pub fn has_eval_rejected(&self) -> bool {
        self.eval_rejected.is_some()
    }

    /// Records non-zero reliance flag bits on pre-evaluated variable `d`
    /// (keyed by its first declaration; WP-3772).
    pub fn note_var_eval_rejected(&mut self, d: DeclId, bits: u8) {
        if bits == 0 {
            return;
        }
        let first = self.first(d);
        let map = self.eval_rejected.get_or_insert_with(|| Box::new(EvalRejected::default()));
        *map.decls.entry(first).or_insert(0) |= bits;
    }

    /// Records non-zero reliance flag bits on pre-evaluated expression `e`
    /// (`ConstantExpr` or written non-type template argument; WP-3772).
    pub fn note_expr_eval_rejected(&mut self, e: ExprId, bits: u8) {
        if bits == 0 {
            return;
        }
        let map = self.eval_rejected.get_or_insert_with(|| Box::new(EvalRejected::default()));
        let entry = map.exprs.entry(e).or_insert(0);
        let updated = *entry | bits;
        if updated != *entry {
            *entry = updated;
            self.eval_rejected_gen = self.eval_rejected_gen.wrapping_add(1);
        }
    }

    /// Reliance flag bits recorded on variable `d`'s pre-evaluated value
    /// (`0` when clean; O(1) null check when [`Ast::has_eval_rejected`] is
    /// false; WP-3772).
    #[inline]
    pub fn var_eval_rejected(&self, d: DeclId) -> u8 {
        let Some(r) = self.eval_rejected.as_deref() else { return 0 };
        r.decls.get(&self.first(d)).copied().unwrap_or(0)
    }

    /// Reliance flag bits recorded on expression `e` (`0` when clean; WP-3772).
    #[inline]
    pub fn expr_eval_rejected(&self, e: ExprId) -> u8 {
        let Some(r) = self.eval_rejected.as_deref() else { return 0 };
        r.exprs.get(&e).copied().unwrap_or(0)
    }

    /// Iterates `(first_decl, bits)` entries recorded in `Ast::eval_rejected`
    /// (empty when `None`; used by BMI module image encoding, WP-3772).
    pub fn eval_rejected_decls(&self) -> impl Iterator<Item = (DeclId, u8)> + '_ {
        self.eval_rejected
            .as_deref()
            .into_iter()
            .flat_map(|r| r.decls.iter().map(|(&d, &bits)| (d, bits)))
    }

    /// Iterates `(expr, bits)` entries recorded in `Ast::eval_rejected`
    /// (empty when `None`; WP-3772).
    pub fn eval_rejected_exprs(&self) -> impl Iterator<Item = (ExprId, u8)> + '_ {
        self.eval_rejected
            .as_deref()
            .into_iter()
            .flat_map(|r| r.exprs.iter().map(|(&e, &bits)| (e, bits)))
    }

    /// Transient cache key `(ast_instance_id, eval_rejected_expr_generation)`
    /// for `Oven::type_rej_cache` (invalidates on any new `Ast` instance or
    /// any change to `Ast::eval_rejected.exprs`, including merging new bits
    /// into an existing entry; WP-3772).
    #[inline]
    pub fn eval_rejected_cache_key(&self) -> (u64, u64) {
        (self.instance_id, self.eval_rejected_gen)
    }

    /// Reliance flag bits carried by a `DeclRefExpr`'s own flag, explicit
    /// template arguments, or nested-name-specifier qualifier (`0` when clean;
    /// O(1) null check when [`Ast::has_eval_rejected`] is false; WP-3772).
    ///
    /// Deliberately does NOT walk `e`'s type so reading an unrelated member
    /// (`y.k`) on a variable of specialized type `Y<(void*)&fn>` is not
    /// over-tainted.
    #[inline]
    pub fn decl_ref_eval_rejected(&self, e: ExprId) -> u8 {
        if self.eval_rejected.is_none() {
            return 0;
        }
        let mut cache = kiln_source::fx::FxHashMap::default();
        self.decl_ref_eval_rejected_cached(e, &mut cache)
    }

    /// As [`Ast::decl_ref_eval_rejected`], reusing a per-`TypeId` `cache`
    /// across lookups so shared type sugar is walked at most once (WP-3772).
    #[inline]
    pub fn decl_ref_eval_rejected_cached(
        &self,
        e: ExprId,
        cache: &mut kiln_source::fx::FxHashMap<crate::ids::TypeId, u8>,
    ) -> u8 {
        if self.eval_rejected.is_none() {
            return 0;
        }
        self.decl_ref_eval_rejected_slow(e, cache)
    }

    #[inline]
    fn finish_eval_rejected_walk(&self, bits: u8, trunc: bool) -> u8 {
        if !trunc {
            return bits;
        }
        bits | self
            .eval_rejected
            .as_deref()
            .map_or(0, |r| r.exprs.values().copied().fold(0u8, |a, b| a | b))
    }

    #[cold]
    fn decl_ref_eval_rejected_slow(
        &self,
        e: ExprId,
        cache: &mut kiln_source::fx::FxHashMap<crate::ids::TypeId, u8>,
    ) -> u8 {
        let mut bits = self.expr_eval_rejected(e);
        let mut trunc = false;
        if let Some(extra) = self.exprs.decl_ref_extra(e) {
            if let Some(args) = extra.template_args {
                let (b, t) = self.arg_list_eval_rejected(args, 0, cache);
                bits |= b;
                trunc |= t;
            }
            if let Some(nns) = extra.qualifier {
                let (b, t) = self.nns_eval_rejected(nns, 0, cache);
                bits |= b;
                trunc |= t;
            }
        }
        self.finish_eval_rejected_walk(bits, trunc)
    }

    /// Reliance flag bits carried by a `MemberExpr`'s own flag, explicit
    /// template arguments, nested-name-specifier qualifier, and (for static
    /// data members, enumerators, and member functions) the object's written
    /// type (`z.v`, `z.get()`; WP-3772).
    ///
    /// Deliberately does NOT walk `base`'s type for non-static data members
    /// (`y.k`, `z.k`) so unrelated field reads on a tainted specialization
    /// stay clean.
    #[inline]
    pub fn member_eval_rejected(&self, e: ExprId) -> u8 {
        if self.eval_rejected.is_none() {
            return 0;
        }
        let mut cache = kiln_source::fx::FxHashMap::default();
        self.member_eval_rejected_cached(e, &mut cache)
    }

    /// As [`Ast::member_eval_rejected`], reusing a per-`TypeId` `cache`
    /// across lookups (WP-3772).
    #[inline]
    pub fn member_eval_rejected_cached(
        &self,
        e: ExprId,
        cache: &mut kiln_source::fx::FxHashMap<crate::ids::TypeId, u8>,
    ) -> u8 {
        if self.eval_rejected.is_none() {
            return 0;
        }
        self.member_eval_rejected_slow(e, cache)
    }

    #[cold]
    fn member_eval_rejected_slow(
        &self,
        e: ExprId,
        cache: &mut kiln_source::fx::FxHashMap<crate::ids::TypeId, u8>,
    ) -> u8 {
        let mut bits = self.expr_eval_rejected(e);
        let mut trunc = false;
        if let Some(name) = self.member_access_name(e) {
            if let Some(args) = name.template_args {
                let (b, t) = self.arg_list_eval_rejected(args, 0, cache);
                bits |= b;
                trunc |= t;
            }
            if let Some(nns) = name.qualifier {
                let (b, t) = self.nns_eval_rejected(nns, 0, cache);
                bits |= b;
                trunc |= t;
            }
        }
        let dk = self.decls.get(self.exprs.decl(e)).kind();
        if matches!(dk, DeclKind::Var | DeclKind::EnumConstant | DeclKind::FunctionTemplate)
            || dk.is_function()
        {
            let mut base = self.exprs.operand(e);
            for _ in 0..8 {
                let (b, t) = self.type_eval_rejected_depth(self.exprs.get(base).ty(), 0, cache);
                bits |= b;
                trunc |= t;
                base = match self.exprs.get(base).kind() {
                    ExprKind::ImplicitCastExpr
                    | ExprKind::ParenExpr
                    | ExprKind::MaterializeTemporaryExpr
                    | ExprKind::ExprWithCleanups
                    | ExprKind::CXXBindTemporaryExpr => self.exprs.operand(base),
                    _ => break,
                };
            }
        }
        self.finish_eval_rejected_walk(bits, trunc)
    }

    /// Reliance flag bits carried by any written template arguments in `ty`
    /// (`0` when clean; WP-3772).
    #[inline]
    pub fn type_eval_rejected(&self, ty: crate::ids::QualType) -> u8 {
        if self.eval_rejected.is_none() {
            return 0;
        }
        let mut cache = kiln_source::fx::FxHashMap::default();
        self.type_eval_rejected_cached(ty, &mut cache)
    }

    /// As [`Ast::type_eval_rejected`], reusing a per-`TypeId` `cache` so
    /// shared type sugar is walked at most once (WP-3772).
    #[inline]
    pub fn type_eval_rejected_cached(
        &self,
        ty: crate::ids::QualType,
        cache: &mut kiln_source::fx::FxHashMap<crate::ids::TypeId, u8>,
    ) -> u8 {
        let Some(rej) = self.eval_rejected.as_deref() else {
            return 0;
        };
        if rej.exprs.is_empty() {
            return 0;
        }
        let (bits, trunc) = self.type_eval_rejected_depth(ty, 0, cache);
        self.finish_eval_rejected_walk(bits, trunc)
    }

    fn arg_list_eval_rejected(
        &self,
        list: crate::ids::ArgListId,
        depth: u32,
        cache: &mut kiln_source::fx::FxHashMap<crate::ids::TypeId, u8>,
    ) -> (u8, bool) {
        if depth >= TYPE_EVAL_REJ_DEPTH_LIMIT {
            return (0, true);
        }
        let mut bits = 0u8;
        let mut trunc = false;
        for a in self.types.args(list) {
            match a.view() {
                crate::types::ArgView::Expr { expr, .. } => {
                    bits |= self.expr_eval_rejected(expr);
                }
                crate::types::ArgView::Pack(inner) => {
                    let (b, t) = self.arg_list_eval_rejected(inner, depth + 1, cache);
                    bits |= b;
                    trunc |= t;
                }
                crate::types::ArgView::Type(q) => {
                    let (b, t) = self.type_eval_rejected_depth(q, depth + 1, cache);
                    bits |= b;
                    trunc |= t;
                }
                _ => {}
            }
        }
        (bits, trunc)
    }

    fn nns_eval_rejected(
        &self,
        mut nns: crate::ids::NnsId,
        depth: u32,
        cache: &mut kiln_source::fx::FxHashMap<crate::ids::TypeId, u8>,
    ) -> (u8, bool) {
        if depth >= TYPE_EVAL_REJ_DEPTH_LIMIT {
            return (0, true);
        }
        let mut bits = 0u8;
        let mut trunc = false;
        let mut hops = 0u32;
        while hops < TYPE_EVAL_REJ_DEPTH_LIMIT {
            hops += 1;
            let next = match self.types.nns_view(nns) {
                crate::types::Nns::Type { prefix, ty, .. } => {
                    let (b, t) = self.type_eval_rejected_depth(ty, depth + 1, cache);
                    bits |= b;
                    trunc |= t;
                    prefix
                }
                crate::types::Nns::Namespace { prefix, .. }
                | crate::types::Nns::NamespaceAlias { prefix, .. }
                | crate::types::Nns::Identifier { prefix, .. } => prefix,
                crate::types::Nns::Global | crate::types::Nns::Splice { .. } => None,
            };
            match next {
                Some(p) => nns = p,
                None => break,
            }
        }
        if hops >= TYPE_EVAL_REJ_DEPTH_LIMIT {
            trunc = true;
        }
        (bits, trunc)
    }

    fn type_eval_rejected_depth(
        &self,
        ty: crate::ids::QualType,
        depth: u32,
        cache: &mut kiln_source::fx::FxHashMap<crate::ids::TypeId, u8>,
    ) -> (u8, bool) {
        let start_tid = ty.ty();
        if let Some(&cached) = cache.get(&start_tid) {
            return (cached, false);
        }
        if depth >= TYPE_EVAL_REJ_DEPTH_LIMIT {
            return (0, true);
        }
        let mut cur = ty;
        let mut bits = 0u8;
        let mut trunc = false;
        let mut hops = 0u32;
        loop {
            let tid = cur.ty();
            if tid != start_tid
                && let Some(&cached) = cache.get(&tid)
            {
                bits |= cached;
                break;
            }
            if hops >= TYPE_EVAL_REJ_HOP_LIMIT {
                trunc = true;
                break;
            }
            hops += 1;
            let next = match self.types.view(tid) {
                crate::types::TypeView::TemplateSpecialization { args, underlying, .. } => {
                    let (b, t) = self.arg_list_eval_rejected(args, depth, cache);
                    bits |= b;
                    trunc |= t;
                    underlying
                }
                crate::types::TypeView::Elaborated { nns, named, .. } => {
                    if let Some(nns) = nns {
                        let (b, t) = self.nns_eval_rejected(nns, depth, cache);
                        bits |= b;
                        trunc |= t;
                    }
                    Some(named)
                }
                crate::types::TypeView::Typedef { underlying, .. }
                | crate::types::TypeView::Using { underlying, .. }
                | crate::types::TypeView::Decltype { underlying, .. } => Some(underlying),
                crate::types::TypeView::TypeOf { underlying, .. } => underlying,
                crate::types::TypeView::Auto { deduced, args, .. } => {
                    if let Some(args) = args {
                        let (b, t) = self.arg_list_eval_rejected(args, depth, cache);
                        bits |= b;
                        trunc |= t;
                    }
                    deduced
                }
                crate::types::TypeView::DeducedTemplateSpecialization { deduced, .. } => deduced,
                crate::types::TypeView::SubstTemplateTypeParm { replacement, .. } => {
                    Some(replacement)
                }
                crate::types::TypeView::Paren(inner)
                | crate::types::TypeView::Pointer(inner)
                | crate::types::TypeView::LValueRef(inner)
                | crate::types::TypeView::RValueRef(inner)
                | crate::types::TypeView::IncompleteArray(inner)
                | crate::types::TypeView::Atomic(inner)
                | crate::types::TypeView::Complex(inner)
                | crate::types::TypeView::ExtQual { base: inner, .. }
                | crate::types::TypeView::Attributed { modified: inner, .. }
                | crate::types::TypeView::Decayed { original: inner, .. } => Some(inner),
                crate::types::TypeView::ConstantArray(ca) => Some(ca.elem),
                crate::types::TypeView::QualifiedArray { base, .. } => Some(base.into()),
                crate::types::TypeView::MemberPointer { pointee, class } => {
                    let (b, t) = self.type_eval_rejected_depth(class.into(), depth + 1, cache);
                    bits |= b;
                    trunc |= t;
                    Some(pointee)
                }
                crate::types::TypeView::UnaryTransform { base, result, .. } => {
                    let (b, t) = self.type_eval_rejected_depth(base, depth + 1, cache);
                    bits |= b;
                    trunc |= t;
                    result
                }
                crate::types::TypeView::PackIndexing { pattern, selected, .. } => {
                    selected.or(Some(pattern))
                }
                crate::types::TypeView::Splice { designated, .. } => designated,
                _ => None,
            };
            match next {
                Some(n) if n.ty() != tid => cur = n,
                _ => break,
            }
        }
        if !trunc {
            cache.insert(start_tid, bits);
        }
        (bits, trunc)
    }

    /// A builder appending to this AST.
    pub fn builder(&mut self) -> crate::AstBuilder<'_> {
        crate::AstBuilder::new(self)
    }

    /// Re-records the minimum argument count of function `f` from its
    /// parameter list ([`crate::decl::DeclArena::min_args`]), after
    /// default arguments were added to parameters already in the list.
    pub fn refresh_min_args(&mut self, f: DeclId) {
        let Some(fd) = self.decls.function(f) else { return };
        let list = fd.params;
        self.decls.refresh_min_args(f, self.lists.iter::<DeclId>(list));
    }

    /// The access path of an `IndirectField`: the `Field`s from its
    /// context down to the named member (a `ListId` of `DeclId`s).
    ///
    /// # Panics
    /// If `d` is not an `IndirectField`.
    pub fn indirect_field_chain(&self, d: DeclId) -> crate::ids::ListId {
        let n = self.decls.get(d);
        assert!(n.kind() == DeclKind::IndirectField, "not an IndirectField: {:?}", n.kind());
        crate::ids::ListId::new(n.data())
    }

    /// The leaf member `Field` of an `IndirectField` (`None` if `d` is not an
    /// `IndirectField`).
    pub fn indirect_field_leaf(&self, d: DeclId) -> Option<DeclId> {
        (self.decls.get(d).kind() == DeclKind::IndirectField)
            .then(|| self.lists.iter::<DeclId>(self.indirect_field_chain(d)).last())
            .flatten()
    }

    /// True when `d` is an anonymous union or anonymous struct record
    /// ([class.union.anon]).
    pub fn is_anonymous_record(&self, d: DeclId) -> bool {
        let d = self.primary_context(d);
        self.decls.get(d).name() == DeclName::EMPTY
            && self
                .decls
                .record(d)
                .is_some_and(|r| r.defn.contains(crate::decl::DefinitionBits::ANONYMOUS))
    }

    /// The inline payload word of a using-family declaration
    /// (spec/ast.md §4.2): a `UsingShadow`'s target, a `UsingEnum`'s
    /// enumeration, a `NamespaceAlias`'s aliased namespace or alias as
    /// written, a `UsingDirective`'s nominated namespace. `None` for other
    /// kinds.
    pub fn using_target(&self, d: DeclId) -> Option<DeclId> {
        let n = self.decls.get(d);
        match n.kind() {
            DeclKind::UsingShadow
            | DeclKind::ConstructorUsingShadow
            | DeclKind::UsingEnum
            | DeclKind::NamespaceAlias
            | DeclKind::UsingDirective => DeclId::try_new(n.data()),
            _ => None,
        }
    }

    /// The shadows using-declaration `u` introduced, in introduction
    /// order (spec/ast.md §4.2, WP-2025): for a `Using`, the `UsingShadow`
    /// of each declaration its using-declarator named (at namespace,
    /// block or class scope; a `ConstructorUsingShadow` per inherited
    /// constructor for `using B::B;`); for a `UsingEnum`, one per
    /// enumerator. A using-declarator repeated through another class makes
    /// its own shadow of the entity (WP-3403). Empty for any other
    /// declaration, for a class-scope `using E::A;` naming an enumerator
    /// of a member enumeration (already a member), and for a dependent
    /// using-declarator (`UnresolvedUsingValue`/`UnresolvedUsingTypename`),
    /// which introduces nothing until instantiated: the instantiation's
    /// `Using` has the shadows. A shadow a member of the class hides
    /// ([namespace.udecl]/14), declared before or after it, stays in the
    /// list, marked ([`crate::decl::DeclArena::hidden_shadow`]).
    pub fn using_shadows(&self, u: DeclId) -> impl ExactSizeIterator<Item = DeclId> + '_ {
        let list = self.decls.using_shadow_list(u).unwrap_or(crate::ids::ListId::EMPTY);
        self.lists.iter::<DeclId>(list)
    }

    /// The using-declaration (`Using` or `UsingEnum`) that introduced
    /// shadow `s` (the reverse of [`Ast::using_shadows`]); `None` for a
    /// declaration that is not a shadow.
    pub fn shadow_using(&self, s: DeclId) -> Option<DeclId> {
        self.decls.shadow_using(s)
    }

    /// The name for the type of shadow `s` that its using-declaration names.
    /// A using-declaration whose lookup finds a class or enumeration and a
    /// typedef-name for that very type names the typedef-name, the first of
    /// several: clang keeps one result per type, and this is no tag lookup
    /// (`LookupResult::resolveKind`, `isPreferredLookupResult`), so it makes
    /// one shadow. kiln keeps a shadow of each name ([`Ast::using_named`]).
    /// `s` itself when it is no shadow or names no type.
    pub fn using_result(&self, s: DeclId) -> DeclId {
        let Some(using) = self.shadow_using(s) else { return s };
        let Some(ty) = self.designated_type(self.strip_shadow(s)) else { return s };
        self.using_shadows(using)
            .find(|&other| {
                let other = self.strip_shadow(other);
                matches!(self.decls.get(other).kind(), DeclKind::Typedef | DeclKind::TypeAlias)
                    && self.designated_type(other) == Some(ty)
            })
            .unwrap_or(s)
    }

    /// The member of its class that hides using-shadow `s`
    /// ([namespace.udecl]/4, /14; [`crate::decl::DeclArena::hidden_shadow`]):
    /// the member's declaration in the member-specification (its first
    /// declaration; an implicit one for an implicitly-declared member),
    /// exactly the member that corresponds to the shadow's target, the
    /// same in either declaration order (spec/ast.md §4.2, WP-3403).
    /// `None` for a shadow no member hides and for any other declaration.
    pub fn shadow_hider(&self, s: DeclId) -> Option<DeclId> {
        self.decls.hidden_shadow(s)
    }

    /// The using-shadow that shadow `s`'s using-declaration named, when
    /// what its lookup found for `s`'s target was itself a shadow
    /// (spec/ast.md §4.2, WP-3401): in `namespace a { using std::string;
    /// } using a::string;` the second `UsingShadow` names `a`'s, while
    /// its target is `std::string` (a shadow's target is never a shadow).
    /// The first link only: the named shadow's own `shadow_named` gives
    /// the next one, and a chain ends at a shadow whose lookup found its
    /// target directly. For a `ConstructorUsingShadow` it is the shadow
    /// in the nominated base the constructor was inherited through
    /// (`using B::B;` where `B` has `using A::A;`: `B`'s shadow; clang's
    /// nominated base class shadow). `None` for a shadow whose lookup
    /// found its target directly (declared in the scope searched, or
    /// made visible there by a using-directive), for a shadow of `using
    /// enum` or of an `UnresolvedUsingIfExists`, and for any other
    /// declaration.
    pub fn shadow_named(&self, s: DeclId) -> Option<DeclId> {
        match self.decls.get(s).kind() {
            DeclKind::UsingShadow => self.decls.cold.shadow_named.get(s).copied(),
            DeclKind::ConstructorUsingShadow => self.decls.ctor_shadow_nominated(s),
            _ => None,
        }
    }

    /// The terminal declaration and ordered [`Ast::shadow_named`] steps
    /// of a using-shadow (spec/ast.md §4.2, WP-5267). The steps start
    /// with the shadow named by `shadow` and exclude the input and the
    /// terminal declaration. A directly named target gives no steps,
    /// and a non-shadow is its own terminal.
    ///
    /// On a cycle, returns the input's recorded target and the distinct
    /// steps seen before the first repeat.
    pub fn using_terminal(&self, shadow: DeclId) -> (DeclId, Vec<DeclId>) {
        let mut steps = Vec::new();
        let Some(mut next) = self.shadow_named(shadow) else {
            return (self.strip_shadow(shadow), steps);
        };
        let mut visited = kiln_source::fx::FxHashSet::default();
        visited.insert(shadow);
        loop {
            if !visited.insert(next) {
                return (self.strip_shadow(shadow), steps);
            }
            steps.push(next);
            let Some(link) = self.shadow_named(next) else {
                return (self.strip_shadow(next), steps);
            };
            next = link;
        }
    }

    /// What using-declaration `u` names, in [`Ast::using_shadows`] order:
    /// each shadow with its target and the member that hides it, if any
    /// ([`Ast::shadow_hider`]). The named set is the targets; the members
    /// it brings into its class are those with no hider (spec/ast.md §4.2,
    /// WP-3403). Empty for any other declaration, for a dependent
    /// using-declarator (its instantiation's `Using` has the shadows) and
    /// for a class-scope `using E::A;` naming an enumerator of a member
    /// enumeration (already a member of the class: no shadow).
    pub fn using_named(&self, u: DeclId) -> impl ExactSizeIterator<Item = UsingNamed> + '_ {
        self.using_shadows(u).map(move |shadow| UsingNamed {
            shadow,
            target: self.strip_shadow(shadow),
            hider: self.decls.hidden_shadow(shadow),
        })
    }

    /// The using-shadows of `m`'s class that member `m` hides (those whose
    /// [`Ast::shadow_hider`] is `m`'s first declaration), in member order:
    /// what would become visible in the class if `m` were renamed or
    /// removed. A scan of the class's members; empty when `m` is not a
    /// member function or member function template of a class, or hides
    /// nothing (spec/ast.md §4.2, WP-3403).
    pub fn shadows_hidden_by(&self, m: DeclId) -> impl Iterator<Item = DeclId> + '_ {
        let m = self.first(m);
        let k = self.decls.get(m).kind();
        let fnlike = k.is_function() || k == DeclKind::FunctionTemplate;
        let class = self.decls.get(m).ctx().filter(|&c| {
            fnlike
                && matches!(
                    self.decls.get(c).kind(),
                    DeclKind::CXXRecord
                        | DeclKind::ClassTemplateSpecialization
                        | DeclKind::ClassTemplatePartialSpecialization
                )
        });
        class
            .into_iter()
            .flat_map(move |c| self.decls.members(c))
            .filter(move |&s| self.decls.hidden_shadow(s) == Some(m))
    }

    /// The virtual functions method `m` overrides ([class.virtual]/2), as
    /// recorded at its first declaration; any redeclaration of `m`
    /// answers the same. Empty for a method that overrides nothing and for
    /// any other declaration (WP-3403).
    pub fn overridden_methods(&self, m: DeclId) -> impl ExactSizeIterator<Item = DeclId> + '_ {
        let list = self
            .decls
            .cold
            .overrides
            .get(m)
            .or_else(|| self.decls.cold.overrides.get(self.first(m)))
            .copied()
            .unwrap_or(crate::ids::ListId::EMPTY);
        self.lists.iter::<DeclId>(list)
    }

    /// The template (a `StringLiteral`) of a `FileScopeAsm` declaration.
    pub fn file_scope_asm_string(&self, d: DeclId) -> Option<ExprId> {
        let n = self.decls.get(d);
        (n.kind() == DeclKind::FileScopeAsm).then(|| ExprId::new(n.data()))
    }

    /// The nested-name-specifier written in a `Using` declaration.
    pub fn using_qualifier(&self, d: DeclId) -> Option<crate::ids::NnsId> {
        let n = self.decls.get(d);
        if matches!(
            n.kind(),
            DeclKind::Using | DeclKind::UnresolvedUsingValue | DeclKind::UnresolvedUsingTypename
        ) {
            crate::ids::NnsId::try_new(n.data())
        } else {
            None
        }
    }

    /// The nested-name-specifier written on declaration `d` (its own
    /// declarator-id, tag head, `using` / `using enum` declarator, or
    /// qualified friend), with template arguments, alias template
    /// specializations, typedefs, and namespace aliases kept as written;
    /// `None` when unqualified (spec/ast.md §4.2, WP-3690, WP-3721).
    ///
    /// Explicit instantiations are recorded separately on
    /// [`Ast::explicit_inst_qualifiers`], so an instantiated specialization
    /// or member whose declaration came from the template pattern returns
    /// `None` here.
    ///
    /// Answers identically to [`Ast::using_qualifier`] for `Using`,
    /// `UnresolvedUsingValue`, and `UnresolvedUsingTypename` (stored inline
    /// in `DeclNode.data`), and reads [`crate::decl::ColdDeclData::decl_qualifier`]
    /// for all other kinds. For a template declaration (`ClassTemplate`,
    /// `FunctionTemplate`, `VarTemplate`, `TypeAliasTemplate`), forwards to
    /// its pattern declaration.
    pub fn decl_qualifier(&self, d: DeclId) -> Option<crate::ids::NnsId> {
        self.using_qualifier(d).or_else(|| self.decls.decl_qualifier(d)).or_else(|| {
            let pat = self.template_info(d)?.pattern?;
            self.decls.decl_qualifier(pat)
        })
    }

    /// Every explicit instantiation targeting declaration `d`, in source order,
    /// as `(directive_loc, qualifier)` (spec/ast.md §4.2, WP-3721).
    ///
    /// `directive_loc` is the location of the `extern` keyword (for an
    /// explicit instantiation declaration) or the `template` keyword (for an
    /// explicit instantiation definition). `qualifier` is `Some(nns)` when
    /// the directive wrote a nested-name-specifier (keeping sugar as
    /// written), or `None` when written unqualified. Includes explicit
    /// instantiations that have no effect (e.g. after an explicit
    /// specialization, or a duplicate declaration/definition). Keys on
    /// `self.first(d)`, so passing any redeclaration of the entity returns
    /// the same sequence.
    pub fn explicit_inst_qualifiers(
        &self,
        d: DeclId,
    ) -> impl Iterator<Item = (kiln_source::Loc, Option<crate::ids::NnsId>)> + '_ {
        self.templates.explicit_inst_qualifiers(self.first(d)).iter().copied()
    }

    /// Written declarator types of explicit instantiations targeting `d`
    /// that contain at least one written expression (such as `noexcept(expr)`),
    /// in source order, as `(directive_loc, ty)` (spec/ast.md §8.3, WP-3784).
    /// Keys on `self.first(d)`.
    pub fn explicit_inst_written_types(
        &self,
        d: DeclId,
    ) -> impl Iterator<Item = (kiln_source::Loc, crate::ids::QualType)> + '_ {
        self.templates.explicit_inst_types(self.first(d)).iter().copied()
    }

    /// Every written template argument list of explicit specialization or
    /// explicit instantiation `d`, in source order, as `(name_loc, args)`
    /// (spec/ast.md §8.3, WP-3766).
    ///
    /// Covers only declarations that write a template argument list: deduced
    /// explicit specializations (e.g. `template<> void g(int);`) and deduced
    /// explicit instantiations are omitted, while a written `f<>` yields an
    /// entry whose [`ArgListId`] is empty.
    ///
    /// Keys on `self.first(d)`, so passing any declaration of the entity
    /// returns the same sequence. Independent of `-fclang-compat`: unlike
    /// [`crate::templates::TemplateTables::args_as_written`] (which keeps
    /// clang's single slot), every declaration's written arguments (including
    /// type sugar such as `__typeof_unqual__`, aliases, and `decltype`, and
    /// unevaluated non-type expressions) are preserved.
    ///
    /// Single-declaration class explicit specializations and instantiations,
    /// single-declaration variable explicit specializations, and pure
    /// redeclared function explicit specializations store nothing in the
    /// overflow map (`TemplateTables::spec_written_args`); variable explicit
    /// instantiations and function explicit instantiations that write `<...>`
    /// record an overflow row.
    pub fn spec_written_args(&self, d: DeclId) -> crate::templates::SpecWrittenArgs<'_> {
        use crate::templates::SpecWrittenArgs;
        let first = self.first(d);
        if let Some(extra) = self.templates.spec_written_args_extra(first) {
            return SpecWrittenArgs::Borrowed(extra);
        }
        if self.latest(first) == first {
            if let Some(w) = self.templates.args_as_written(first) {
                return SpecWrittenArgs::One([(self.decls.get(first).loc(), w)]);
            }
            return SpecWrittenArgs::Borrowed(&[]);
        }
        let mut found: Option<(kiln_source::Loc, crate::ids::ArgListId)> = None;
        let mut many: Option<Vec<(kiln_source::Loc, crate::ids::ArgListId)>> = None;
        for r in self.redecls_of(first) {
            let Some(w) = self.templates.args_as_written(r) else { continue };
            let entry = (self.decls.get(r).loc(), w);
            if let Some(ref mut v) = many {
                v.push(entry);
            } else if let Some(prev) = found {
                many = Some(vec![prev, entry]);
            } else {
                found = Some(entry);
            }
        }
        if let Some(mut v) = many {
            v.reverse();
            SpecWrittenArgs::Owned(v)
        } else if let Some(entry) = found {
            SpecWrittenArgs::One([entry])
        } else {
            SpecWrittenArgs::Borrowed(&[])
        }
    }

    /// The written name of the member access `e` (spec/ast.md §5.10,
    /// WP-2020): its nested-name-specifier, its explicit template
    /// arguments and, for an overloaded access (a `MemberExpr` of
    /// overloaded type, kiln's `UnresolvedMemberExpr`), the naming class
    /// ([class.access.base]/5) overload resolution checks access in. A
    /// resolved `MemberExpr` and a `CXXDependentScopeMemberExpr` have no
    /// naming class. `None` when `e` is not a member access. Unlike the
    /// candidate set, which sema consumes when the access is resolved,
    /// these stay for the life of the `Ast`.
    pub fn member_access_name(&self, e: ExprId) -> Option<crate::expr::MemberAccessName> {
        use crate::expr::MemberAccessName;
        match self.exprs.get(e).kind() {
            ExprKind::MemberExpr => Some(match self.exprs.member_overload(e) {
                Some(m) => MemberAccessName {
                    qualifier: m.qualifier,
                    template_args: m.template_args,
                    naming_class: Some(m.naming_class),
                },
                None => self.exprs.decl_ref_extra(e).map_or_else(MemberAccessName::default, |x| {
                    MemberAccessName {
                        qualifier: x.qualifier,
                        template_args: x.template_args,
                        naming_class: None,
                    }
                }),
            }),
            ExprKind::CXXDependentScopeMemberExpr => Some(MemberAccessName {
                qualifier: self.templates.expr_nns.get(e).copied(),
                template_args: self.templates.expr_targs.get(e).copied(),
                naming_class: None,
            }),
            _ => None,
        }
    }

    /// `d` with using-shadows looked through: the declaration a
    /// `UsingShadow` introduces (an `UnresolvedUsingIfExists` for an
    /// unresolved `using_if_exists` target), else `d`.
    pub fn strip_shadow(&self, d: DeclId) -> DeclId {
        if matches!(
            self.decls.get(d).kind(),
            DeclKind::UsingShadow | DeclKind::ConstructorUsingShadow
        ) {
            self.using_target(d).unwrap_or(d)
        } else {
            d
        }
    }

    /// The class (first declaration) whose constructor
    /// constructor-using-shadow `shadow` nominates: that of its
    /// nominated base's shadow `s`, or for `None` that of its target.
    pub fn shadow_base_class(&self, s: Option<DeclId>, shadow: DeclId) -> Option<DeclId> {
        let d = match s {
            Some(s) => s,
            None => self.using_target(shadow)?,
        };
        self.decls.get(d).ctx().map(|c| self.first(c))
    }

    /// clang `ConstructorUsingShadowDecl`'s constructed base class shadow
    /// (`None`: the target's class) and `constructsVirtualBase`: a
    /// shadow whose nominated base is a virtual base, or whose nominated
    /// shadow constructs one, constructs that virtual base directly
    /// ([class.inhctor.init]/2).
    pub fn shadow_constructed(&self, s: DeclId) -> (Option<DeclId>, bool) {
        let mut chain = vec![s];
        let mut cur = s;
        while let Some(n) = self.decls.ctor_shadow_nominated(cur) {
            if chain.len() > 256 {
                break;
            }
            chain.push(n);
            cur = n;
        }
        // Innermost first: the first shadow nominating a virtual base
        // fixes the constructed shadow for every shadow above it.
        let mut out: (Option<DeclId>, bool) = (None, false);
        for &sh in chain.iter().rev() {
            let ns = self.decls.ctor_shadow_nominated(sh);
            if out.1 {
                continue;
            }
            let virt = match (self.decls.get(sh).ctx(), self.shadow_base_class(ns, sh)) {
                (Some(d), Some(n)) => self.definition(d).is_some_and(|def| {
                    self.decls.bases(def, &self.lists).any(|b| {
                        b.is_virtual
                            && self.types.as_record(b.ty).is_some_and(|c| self.first(c) == n)
                    })
                }),
                _ => false,
            };
            out = (ns, virt);
        }
        out
    }

    /// Maximum alias hops followed by [`Ast::alias_chain`] and
    /// [`Ast::resolve_alias`].
    const MAX_ALIAS_HOPS: usize = 10_000;

    /// The targets a `NamespaceAlias` denotes, in hop order: each
    /// intermediate `NamespaceAlias` followed by the final `Namespace`
    /// as its first declaration (matching [`Ast::resolve_alias`]).
    ///
    /// For a dependent namespace alias (`namespace X = [:r:];` in a
    /// template), whose target is stored as a `TypeAlias` carrying the
    /// splice (`kiln_sema/src/splice.rs`), `alias_chain` yields that
    /// `TypeAlias` as its last element rather than a `Namespace`.
    ///
    /// For `namespace A {} namespace B = A; namespace C = B; namespace D = C;`,
    /// `alias_chain(D)` yields `[C, B, A]`. Empty when `d` is not a
    /// `NamespaceAlias` (or has no target). Bounded to at most
    /// [`Self::MAX_ALIAS_HOPS`] hops so a malformed cyclic chain always
    /// terminates.
    pub fn alias_chain(&self, d: DeclId) -> impl Iterator<Item = DeclId> + '_ {
        let mut cur = (self.decls.get(d).kind() == DeclKind::NamespaceAlias).then_some(d);
        let mut remaining = Self::MAX_ALIAS_HOPS;
        std::iter::from_fn(move || {
            if remaining == 0 {
                cur = None;
                return None;
            }
            let c = cur?;
            remaining -= 1;
            let Some(t) = self.using_target(c) else {
                cur = None;
                return None;
            };
            match self.decls.get(t).kind() {
                DeclKind::NamespaceAlias => {
                    cur = Some(t);
                    Some(t)
                }
                DeclKind::Namespace => {
                    cur = None;
                    Some(self.first(t))
                }
                _ => {
                    cur = None;
                    Some(t)
                }
            }
        })
    }

    /// The namespace a `NamespaceAlias` denotes (aliases of aliases
    /// followed), as its first declaration; `d` itself (or its first
    /// declaration when `d` is a `Namespace`) otherwise.
    pub fn resolve_alias(&self, d: DeclId) -> DeclId {
        let cur = self.alias_chain(d).last().unwrap_or(d);
        if self.decls.get(cur).kind() == DeclKind::Namespace { self.first(cur) } else { cur }
    }

    /// The shared identifier interner (an `Arc` clone).
    pub fn symbols_arc(&self) -> Arc<Interner> {
        Arc::clone(&self.symbols)
    }

    /// The expression the `CXXDefaultArgExpr` `e` stands for: its
    /// parameter's default argument without the `ExprWithCleanups` of its
    /// own full-expression (clang `ParmVarDecl::getDefaultArg`). Its
    /// temporaries are destroyed with the full-expression containing the
    /// call ([intro.execution]/5, [class.temporary]/6.9), unless sema
    /// rebuilt it for this use in a lifetime-extending context
    /// ([`ExprArena::default_arg_rewritten`]).
    pub fn default_arg_expr(&self, e: ExprId) -> Option<ExprId> {
        if let Some(r) = self.exprs.default_arg_rewritten(e) {
            return Some(r);
        }
        let p = self.exprs.default_arg_param(e);
        let d = self.decls.param(p)?.default_arg?;
        Some(match self.exprs.get(d).kind() {
            ExprKind::ExprWithCleanups => self.exprs.operand(d),
            _ => d,
        })
    }

    /// The value of immediate invocation `c` (a `ConstantExpr` of a
    /// default argument or default member initializer, or of one that it
    /// uses) at the use `u` (a `CXXDefaultArgExpr` / `CXXDefaultInitExpr`)
    /// that encloses it, as sema evaluated it there (CWG 2631,
    /// [expr.const]/16; spec/ast.md §5.10): the use's own value when the
    /// use has source-location values ([`ExprArena::use_immediates`]),
    /// else the one every such use shares
    /// ([`ExprArena::default_immediate_value`]). `None` when sema kept
    /// none: the invocation failed, its value depends on the evaluation
    /// point (`access_context::current()`), or the use is in a template
    /// or an imported module body (codegen evaluates it there).
    pub fn default_use_immediate_value(&self, u: ExprId, c: ExprId) -> Option<ConstValueId> {
        if self.exprs.source_loc_values(u).is_some() {
            self.exprs.use_immediate(u, c)
        } else {
            self.exprs.default_immediate_value(c)
        }
    }

    /// The expression the `CXXDefaultInitExpr` `e` stands for: its
    /// field's default member initializer, a full-expression of its own
    /// (with its `ExprWithCleanups`), unless sema rebuilt it for this use
    /// in a lifetime-extending context (P2718R0, [class.temporary]/7,
    /// [intro.execution]/5; [`ExprArena::default_arg_rewritten`]), whose
    /// temporaries belong to the use's full-expression.
    pub fn default_init_expr(&self, e: ExprId) -> Option<ExprId> {
        if let Some(r) = self.exprs.default_arg_rewritten(e) {
            return Some(r);
        }
        let f = self.exprs.default_init_field(e);
        self.decls.field(f)?.init
    }

    /// The FP pragma state constructor `d`'s mem-initializers or field
    /// `d`'s default member initializer were parsed in
    /// ([`crate::decl::ColdDeclData::init_fp`]): an instantiation's is
    /// its pattern's (on the declaration of the chain that has it, the
    /// definition), as clang's instantiated expressions keep the
    /// pattern's `FPOptionsOverride` (WP-1904).
    pub fn init_fp(&self, d: DeclId) -> crate::fp::FpOverride {
        let m = &self.decls.cold.init_fp;
        if m.is_empty() {
            return crate::fp::FpOverride::NONE;
        }
        let mut cur = d;
        for _ in 0..64 {
            if let Some(&o) = self.redecls_of(cur).find_map(|r| m.get(r)) {
                return o;
            }
            match self.instantiated_from(cur) {
                Some(p) if p != cur => cur = p,
                _ => break,
            }
        }
        crate::fp::FpOverride::NONE
    }

    /// The FP pragma state parameter `p`'s default argument was parsed
    /// in ([`crate::decl::ColdDeclData::init_fp`], WP-1919): on `p`, or
    /// for a default argument inherited from an earlier declaration
    /// ([dcl.fct.default]/4) on that declaration's parameter, the one
    /// holding the same expression. An instantiated default argument
    /// gets its pattern's entry when it is substituted.
    pub fn default_arg_fp(&self, p: DeclId) -> crate::fp::FpOverride {
        let m = &self.decls.cold.init_fp;
        if m.is_empty() {
            return crate::fp::FpOverride::NONE;
        }
        if let Some(&o) = m.get(p) {
            return o;
        }
        let Some(pd) = self.decls.param(p) else { return crate::fp::FpOverride::NONE };
        let (Some(def), Some(f)) = (pd.default_arg, self.decls.get(p).ctx()) else {
            return crate::fp::FpOverride::NONE;
        };
        let i = usize::from(pd.index);
        self.redecls_of(f)
            .find_map(|r| {
                let rp = self.lists.at::<DeclId>(self.decls.function(r)?.params, i)?;
                if self.decls.param(rp)?.default_arg != Some(def) {
                    return None;
                }
                m.get(rp).copied()
            })
            .unwrap_or(crate::fp::FpOverride::NONE)
    }

    /// CWG 3135 ([dcl.struct.bind]/7, C++26): the holding variable `r`
    /// of a tuple-like structured binding whose initializer (`get<i>`)
    /// is a prvalue is declared `S T_i r = initializer;`, an object of
    /// type `T_i`, not a reference. Kiln, as clang, keeps the reference
    /// and the lifetime-extended temporary `t` it binds (the same
    /// storage, address and lifetime), so `t` *is* `r`'s object: not a
    /// temporary object for [expr.const.init] or [temp.arg.nontype]/6,
    /// and a template argument naming it mangles as `r`. Returns `r`.
    pub fn holding_object(&self, t: DeclId) -> Option<DeclId> {
        let r = self.decls.lifetime_extended(t)?.extending;
        // Holding variables are implicit; the binding scan only for those.
        if !self.decls.get(r).has(DeclFlags::IMPLICIT) {
            return None;
        }
        let ti = self.decls.get(self.decls.holding_binding(r)?).ty()?;
        let tt = self.decls.get(t).ty()?;
        (!self.types.is_reference(ti) && self.types.same_unqualified(ti, tt)).then_some(r)
    }

    /// The structured binding whose CWG 3135 holding variable's object is
    /// temporary `t` ([`Self::holding_object`]): the name that denotes it.
    pub fn holding_object_binding(&self, t: DeclId) -> Option<DeclId> {
        self.decls.holding_binding(self.holding_object(t)?)
    }

    /// Stable 0-based index of a block-scope variable among its enclosing
    /// function's or lambda call operator's local objects, in declaration
    /// (locus) order (spec/ast.md §4.2; WP-4833).
    ///
    /// - A variable receives a fresh index iff its `DeclSpec` came from the
    ///   parser (`DeclSpec::from_parser`), it is a new entity (not block-scope
    ///   `extern`, no previous declaration), and its semantic context is the
    ///   open function or lambda call operator. This covers automatic,
    ///   `static`, `thread_local`, `constexpr`, and `constinit` locals,
    ///   init-statement and condition variables, range-based `for` and
    ///   `template for` loop variables, structured-binding decomposition
    ///   variables (`DeclArena::is_decomposition`), `catch`-handler exception
    ///   variables, and block-scope anonymous union objects.
    /// - Each enclosing function, member function (including methods of local
    ///   classes), and lambda call operator maintains its own 0-based counter.
    /// - `Substituter`-created block-scope variables copy their pattern
    ///   variable's `Option<u32>` without advancing the counter. Within one
    ///   function, index <-> pattern declaration is a bijection: two locals
    ///   with different declaration loci never share an index, discarded
    ///   `if constexpr` branches never shift following indices, and expanded
    ///   copies of one pattern local across `template for` iterations share
    ///   the pattern's index by design without shifting following locals.
    /// - Returns `None` for everything else: non-variables, parameters
    ///   (`ParmVar` / `ImplicitParam`), structured binding names (`Binding` —
    ///   identify via
    ///   `(ast.local_index(ast.decls.binding_decomp(b)?), pos_in_decomp_bindings)`),
    ///   namespace-scope / global variables, class fields and static data
    ///   members, variable template specializations, block-scope `extern`
    ///   declarations and redeclarations, and every sema-synthesized variable
    ///   (range-for `__range`/`__begin`/`__end`, `template for` implicit
    ///   iteration vars and destructuring `[__u...]` decompositions,
    ///   tuple-like per-binding holding variables, coroutine implicit
    ///   variables, lambda init-captures, and synthesized helper variables).
    pub fn local_index(&self, d: DeclId) -> Option<u32> {
        self.decls.local_index(d)
    }

    // -- redeclarations (§4.4) ------------------------------------------

    /// The first declaration of `d`'s entity (`d` itself if not
    /// redeclarable).
    ///
    /// A template decl has no redeclaration group of its own; its
    /// redeclarations are those of its pattern ([temp.decls]/1), so the
    /// first one is the template described by the pattern's first
    /// declaration (clang's `RedeclarableTemplateDecl::getFirstDecl`).
    #[inline]
    pub fn first(&self, d: DeclId) -> DeclId {
        if self.decls.get(d).misc().is_first() {
            debug_assert_eq!(self.first_slow(d), d, "stale first bit");
            return d;
        }
        self.first_slow(d)
    }

    /// Whether function `f`'s exception specification is computed rather
    /// than written ([except.spec]/7-8, [dcl.fct.def.default]; WP-2505):
    /// its type still defers it to the function itself
    /// (`ExcSpec::Deferred` naming `f`'s entity), or sema resolved it from
    /// such a deferral ([`crate::decl::FnSpec::exc_spec_computed`]). So
    /// `S() noexcept(false) = default;` (written) and `S() = default;`
    /// resolved to `noexcept(false)` (computed) have the same type but
    /// differ here. `false` for a non-function, and for a written
    /// specification still to be instantiated from a template's pattern
    /// (deferred to the pattern). While a class is being defined, a
    /// member's written *noexcept-specifier* saved for the complete-class
    /// context also defers to the member until it is parsed.
    pub fn exception_spec_computed(&self, f: DeclId) -> bool {
        let Some(fd) = self.decls.function(f) else { return false };
        if fd.spec.exc_spec_computed() {
            return true;
        }
        let Some(ty) = self.decls.get(f).ty() else { return false };
        self.types.proto(ty).is_some_and(|p| match self.types.exc_spec(p) {
            crate::types::ExcSpec::Deferred(d) => self.first(d) == self.first(f),
            _ => false,
        })
    }

    /// [`Ast::first`] through the redeclaration group.
    fn first_slow(&self, d: DeclId) -> DeclId {
        match self.decls.redecl(d) {
            Some(r) => self.redecls.get(r.group).first,
            None => self.template_redecl(d, true),
        }
    }

    /// The canonical first declaration the checked sink compares owners by
    /// (§18.14.12): [`Ast::first`]'s redeclaration chain, and for a template
    /// whose pattern is a redeclaration, the template of that pattern.
    fn attempt_owner_first(
        decls: &DeclArena,
        redecls: &RedeclTable,
        templates: &TemplateTables,
        d: DeclId,
    ) -> DeclId {
        if decls.get(d).misc().is_first() {
            return d;
        }
        if let Some(r) = decls.redecl(d) {
            return redecls.get(r.group).first;
        }
        let n = decls.get(d);
        let Some(pattern) = matches!(
            n.kind(),
            DeclKind::FunctionTemplate
                | DeclKind::ClassTemplate
                | DeclKind::VarTemplate
                | DeclKind::TypeAliasTemplate
                | DeclKind::BuiltinTemplate
        )
        .then(|| templates.info(n.data()).and_then(|t| t.pattern))
        .flatten() else {
            return d;
        };
        let Some(link) = decls.redecl(pattern) else { return d };
        let target = redecls.get(link.group).first;
        let tlink = match decls.get(target).kind().payload() {
            crate::decl::PayloadClass::Function => decls.function(target).map(|x| x.templ),
            crate::decl::PayloadClass::Var => decls.var(target).map(|x| x.templ),
            crate::decl::PayloadClass::Record => decls.record(target).map(|x| x.templ),
            crate::decl::PayloadClass::Enum => decls.enumeration(target).map(|x| x.templ),
            crate::decl::PayloadClass::Typedef => decls.typedef(target).map(|x| x.templ),
            _ => None,
        }
        .unwrap_or_default();
        match tlink.get() {
            Some((crate::decl::TemplLinkKind::Pattern, i)) => {
                templates.info(i).map_or(d, |t| t.decl)
            }
            _ => d,
        }
    }

    /// Checked sink wrapper for [`WrittenRefs::link_attempt`] using split field
    /// borrows of `self.decls` / `self.redecls` / `self.templates` (§18.14.12,
    /// WP-4790 §2.3).
    pub fn link_attempt(
        &mut self,
        place: crate::written_refs::SelectionPlace,
        key: crate::written_refs::SubstKeyId,
        owner: crate::written_refs::AttemptOwner,
    ) -> bool {
        self.link_attempt_as(place, key, owner, crate::written_refs::DelegationRole::Attempt)
    }

    /// Checked sink wrapper for [`WrittenRefs::link_attempt_as`] recording
    /// `(place, key)` with `role` (§18.14.12, WP-5479).
    pub fn link_attempt_as(
        &mut self,
        place: crate::written_refs::SelectionPlace,
        key: crate::written_refs::SubstKeyId,
        owner: crate::written_refs::AttemptOwner,
        role: crate::written_refs::DelegationRole,
    ) -> bool {
        let (decls, redecls, templates) = (&self.decls, &self.redecls, &self.templates);
        let first = |d: DeclId| Self::attempt_owner_first(decls, redecls, templates, d);
        let parent_ctx = |d: DeclId| decls.get(d).ctx();
        self.written_refs.link_attempt_as(place, key, owner, role, first, parent_ctx)
    }

    /// Whether [`Self::link_attempt`] accepts `place` for an attempt owned by
    /// `owner` (the sink's owner check alone; nothing is linked).
    #[must_use]
    pub fn attempt_place_matches_owner(
        &self,
        place: crate::written_refs::SelectionPlace,
        owner: crate::written_refs::AttemptOwner,
    ) -> bool {
        let (decls, redecls, templates) = (&self.decls, &self.redecls, &self.templates);
        let first = |d: DeclId| Self::attempt_owner_first(decls, redecls, templates, d);
        let parent_ctx = |d: DeclId| decls.get(d).ctx();
        self.written_refs.attempt_place_matches_owner(place, owner, first, parent_ctx)
    }

    /// Batch wrapper around [`Self::link_attempt`].
    pub fn link_attempts(
        &mut self,
        place: crate::written_refs::SelectionPlace,
        keys: &[crate::written_refs::SubstKeyId],
        owner: crate::written_refs::AttemptOwner,
    ) {
        for &key in keys {
            let _ = self.link_attempt(place, key, owner);
        }
    }

    /// The function contract assertions of function `f`
    /// ([dcl.contract.func]/1, spec/contracts.md §4): the sequence on
    /// `f` itself, else the one on its first declaration (a later
    /// declaration repeats it or has none, [dcl.contract.func]/4).
    pub fn function_contracts(&self, f: DeclId) -> Option<crate::ids::ListId> {
        let c = &self.decls.cold.contracts;
        c.get(f).or_else(|| c.get(self.contract_first(f))).copied()
    }

    /// The first declaration of function `f`'s entity in the sense of
    /// [dcl.contract.func]/3-4: [`Ast::first`], except that an explicit
    /// specialization of a non-template member starts with its first
    /// written declaration after class instantiation. An explicit
    /// function template specialization already starts at its first
    /// written declaration ([temp.expl.spec]/12; spec/contracts.md §4).
    pub fn contract_first(&self, f: DeclId) -> DeclId {
        use crate::templates::SpecKind;
        let first = self.first(f);
        let explicit_member = self
            .member_spec_info(first)
            .is_some_and(|(_, i)| i.kind == SpecKind::ExplicitSpecialization);
        let first_written = || {
            let mut found = None;
            for r in self.redecls_of(first) {
                if r != first && self.decls.get(r).misc().friend() == crate::decl::FriendKind::None
                {
                    found = Some(r);
                }
            }
            found
        };
        if first == f {
            // A call names the specialization's first declaration, the
            // one made before it was explicitly specialized: its
            // assertions are those of the first written declaration
            // (WP-1520; a caller-side check needs them).
            if self.latest(f) != f && explicit_member {
                return first_written().unwrap_or(f);
            }
            return f;
        }
        if !explicit_member {
            return first;
        }
        first_written().unwrap_or(first)
    }

    /// When the function contract assertions of `f` were written on
    /// another declaration (its first; [dcl.contract.func]/4), that
    /// declaration's parameters paired with `f`'s: the predicates name
    /// the former, an evaluation binds them to the latter. Empty when
    /// they are `f`'s own.
    pub fn contract_param_aliases(&self, f: DeclId) -> Vec<(DeclId, DeclId)> {
        let c = &self.decls.cold.contracts;
        let src = self.contract_first(f);
        if c.get(f).is_some() || src == f || c.get(src).is_none() {
            return Vec::new();
        }
        let params = |d: DeclId| -> Vec<DeclId> {
            self.decls
                .function(d)
                .map(|x| self.lists.iter::<DeclId>(x.params).collect())
                .unwrap_or_default()
        };
        params(src).into_iter().zip(params(f)).collect()
    }

    /// The latest declaration of `d`'s entity (a template's follows its
    /// pattern's, as for [`Ast::first`]).
    pub fn latest(&self, d: DeclId) -> DeclId {
        match self.decls.redecl(d) {
            Some(r) => self.redecls.get(r.group).latest,
            None => self.template_redecl(d, false),
        }
    }

    /// The template described by the first (or latest) declaration of
    /// template `d`'s pattern; `d` itself for other declarations.
    fn template_redecl(&self, d: DeclId, first: bool) -> DeclId {
        let Some(pattern) = self.template_info(d).and_then(|t| t.pattern) else { return d };
        let Some(link) = self.decls.redecl(pattern) else { return d };
        let group = self.redecls.get(link.group);
        let target = if first { group.first } else { group.latest };
        self.described_template(target).unwrap_or(d)
    }

    /// [`Self::definition`] for a lookup that does not read the class's
    /// contents (identity, bookkeeping): not logged by the trait read-set
    /// audit (spec/ast.md §18.14.11).
    #[inline]
    pub fn definition_unaudited(&self, d: DeclId) -> Option<DeclId> {
        let _quiet = audit_quiet();
        self.definition(d)
    }

    /// The definition of `d`'s entity, once seen.
    #[inline]
    pub fn definition(&self, d: DeclId) -> Option<DeclId> {
        #[cfg(debug_assertions)]
        if matches!(
            self.decls.get(d).kind(),
            DeclKind::CXXRecord | DeclKind::ClassTemplateSpecialization
        ) {
            // The read-set audit (spec/ast.md §18.14.11, WP-5055).
            crate::trait_read_audit::note(d);
        }
        if self.decls.get(d).misc().is_definition() {
            debug_assert_eq!(self.definition_slow(d), Some(d), "stale definition bit");
            return Some(d);
        }
        self.definition_slow(d)
    }

    /// [`Ast::definition`] through the redeclaration group.
    fn definition_slow(&self, d: DeclId) -> Option<DeclId> {
        match self.decls.redecl(d) {
            Some(r) => self.redecls.get(r.group).definition,
            None => Some(d),
        }
    }

    /// The static-initialization fact recorded for variable `d`'s entity
    /// (§25): on the declaration holding its initializer, else on its
    /// definition. `None` when none is recorded: the unit did not record
    /// them (`-fkiln-static-init-facts`), the variable has neither static
    /// nor thread storage duration, no definition, or is in a dependent
    /// context.
    pub fn static_init_fact(&self, d: DeclId) -> Option<crate::static_init::StaticInitFact> {
        self.static_init_record(d).map(|r| r.fact)
    }

    /// Number of integer disagreements between the plain walk and recorded
    /// values in this unit. Like the facts, this is never serialized.
    pub fn static_plain_mismatches(&self) -> usize {
        self.static_init_records.plain_mismatches
    }

    /// Records one integer disagreement in the plain walk (§25.8).
    pub fn note_static_plain_mismatch(&mut self) {
        self.static_init_records.plain_mismatches += 1;
    }

    /// The static-initialization fact on this declaration alone. Iterating
    /// declarations with this lookup gives one row per recorded entity.
    pub fn static_init_fact_on(&self, d: DeclId) -> Option<crate::static_init::StaticInitFact> {
        self.static_init_records.get(d).map(|r| r.fact)
    }

    /// The value of variable `d`'s constant initializer, as the evaluation
    /// behind its static-initialization fact gave it (§25.3). `None` when
    /// no fact is recorded, the variable is not constant-initialized, or it
    /// is zero-initialized with nothing to evaluate. The variable's own
    /// `VarData::eval` holds what sema's checks evaluated, whether or not
    /// facts are recorded.
    pub fn static_init_value(&self, d: DeclId) -> Option<ConstValueId> {
        self.static_init_record(d)?.value
    }

    /// The whole record behind [`Ast::static_init_fact`] and
    /// [`Ast::static_init_value`], from any redeclaration of `d`.
    pub fn static_init_record(&self, d: DeclId) -> Option<crate::static_init::StaticInitRecord> {
        self.decls.var(d)?;
        self.redecls_of(d).find_map(|r| self.static_init_records.get(r).copied())
    }

    /// Records `record` for the entity of variable `holder`, the
    /// declaration that holds its initializer (else its definition),
    /// replacing any recorded on it before (§25.3). No declaration changes.
    pub fn set_static_init_record(
        &mut self,
        holder: DeclId,
        record: crate::static_init::StaticInitRecord,
    ) {
        // Every reader relies on it: a retired variable (§5.1) answers as
        // one without an initializer. Bodies retire theirs while they are
        // analyzed, before the end of the unit, and sema's eligibility
        // skips what is retired (`Sema::static_init_eligible`).
        debug_assert!(!self.decls.var_is_retired(holder), "{holder:?} is retired");
        self.static_init_records.set(holder, record);
    }

    /// The evaluation state of the initializer that variable declaration
    /// `holder` itself holds: `VarData::eval` where a check wrote it, else
    /// what the evaluation behind the static-initialization fact found
    /// (§25.2). For whoever would evaluate the initializer again; the
    /// variable's own data stays what it is without the option. `None` for
    /// a declaration that is no variable.
    pub fn var_eval_state(&self, holder: DeclId) -> Option<crate::decl::VarEvalState> {
        use crate::decl::VarEvalState;
        Some(match self.decls.var(holder)?.eval.state() {
            VarEvalState::NotEvaluated => self.static_init_records.get(holder).map_or(
                VarEvalState::NotEvaluated,
                crate::static_init::StaticInitRecord::eval_state,
            ),
            s => s,
        })
    }

    /// The reliance flags of the value [`Ast::var_eval_state`] gives for
    /// variable `d`: [`Ast::var_eval_rejected`]'s, or those of its record
    /// (WP-3772).
    pub fn var_value_rejected(&self, d: DeclId) -> u8 {
        let bits = self.var_eval_rejected(d);
        if bits != 0 || !self.static_init_records.any_rejected() {
            return bits;
        }
        self.static_init_record(d).map_or(0, |r| r.rejected)
    }

    /// Whether any evaluated value has reliance flags: in the unit's own
    /// data ([`Ast::has_eval_rejected`]) or in the side table.
    pub fn has_value_rejected(&self) -> bool {
        self.has_eval_rejected() || self.static_init_records.any_rejected()
    }

    /// The constant value of lifetime-extended temporary `t`
    /// ([class.temporary]/6): `LetData::value` where it is written, else
    /// the one the evaluation of its variable's static-initialization fact
    /// gave (§25.3).
    pub fn temporary_value(&self, t: DeclId) -> Option<ConstValueId> {
        self.decls.lifetime_extended(t)?.value.or_else(|| self.static_init_records.temporary(t))
    }

    /// Whether the static-initialization facts are being recorded: the
    /// values of evaluations go to the side table.
    pub fn recording_static_init(&self) -> bool {
        self.static_init_records.recording
    }

    /// Sets [`Ast::recording_static_init`].
    pub fn set_recording_static_init(&mut self, on: bool) {
        self.static_init_records.recording = on;
    }

    /// Records the value a static-initialization evaluation gave
    /// lifetime-extended temporary `t` (write-once; §25.3). No declaration
    /// changes.
    pub fn set_static_init_temporary(&mut self, t: DeclId, v: ConstValueId) {
        self.static_init_records.set_temporary(t, v);
    }

    /// Whether variable `d`'s initialization was settled as dynamic at its
    /// declaration ([`crate::decl::VarSpec::is_init_final`], on the
    /// declaration holding the initializer; §25.1).
    pub fn is_init_final(&self, d: DeclId) -> bool {
        self.redecls_of(d).any(|r| self.decls.var(r).is_some_and(|v| v.spec.is_init_final()))
    }

    /// Whether variable `d` was found at its declaration to need its
    /// destructor registered ([`crate::decl::VarSpec::is_dtor_final`], on
    /// the declaration holding the initializer; §25.1).
    pub fn is_dtor_final(&self, d: DeclId) -> bool {
        self.redecls_of(d).any(|r| self.decls.var(r).is_some_and(|v| v.spec.is_dtor_final()))
    }

    /// The previous declaration of `d`'s entity (a template's follows its
    /// pattern's, as for [`Ast::first`] and [`Ast::latest`]).
    pub fn prev(&self, d: DeclId) -> Option<DeclId> {
        match self.decls.redecl(d) {
            Some(r) => r.prev,
            None => self
                .template_info(d)
                .and_then(|t| t.pattern)
                .and_then(|p| self.decls.redecl(p))
                .and_then(|r| r.prev)
                .and_then(|p| self.described_template(p)),
        }
    }

    /// Makes `d`, a friend declaration of a templated class's pattern that
    /// redeclares `prev`'s entity, a declaration of that entity off its
    /// chain (spec/ast.md §4.4 "Friend declarations", WP-5134): `first(d)`
    /// is the entity's first declaration and `prev(d)` its latest
    /// declaration so far, while the entity's group keeps its latest
    /// declaration and its definition (lookup, instantiation and codegen
    /// read them; the friend redeclares the entity only once its class is
    /// instantiated, [temp.friend]/1), so `redecls_of` never visits `d`.
    /// A template is linked through its pattern. `d` must still be alone in
    /// the group it was created with and not be a definition; returns
    /// whether it was linked (`false`, changing nothing, otherwise).
    pub fn link_pattern_friend(&mut self, d: DeclId, prev: DeclId) -> bool {
        let pattern =
            |ast: &Self, x: DeclId| ast.template_info(x).and_then(|t| t.pattern).unwrap_or(x);
        let (dp, pp) = (pattern(self, d), pattern(self, prev));
        let (Some(own), Some(target)) = (self.decls.redecl(dp), self.decls.redecl(pp)) else {
            return false;
        };
        let group = *self.redecls.get(own.group);
        if own.group == target.group
            || own.prev.is_some()
            || group.first != dp
            || group.latest != dp
            || group.definition.is_some()
            || self.decls.get(dp).kind() != self.decls.get(pp).kind()
        {
            return false;
        }
        let latest = self.redecls.get(target.group).latest;
        let first = self.redecls.get(target.group).first;
        // The redeclaration index keyed `dp` by the latest declaration of its
        // own group, which is now the entity's (`RedeclTable::journal`).
        self.redecls.journal.push(dp);
        self.decls.relink_redecl(dp, Redecl { prev: Some(latest), group: target.group });
        if let Some(t) = self.described_template(dp) {
            self.decls.unmark_first(t);
        }
        // Types refer to the first declaration (spec/types.md: `Record(first)`).
        if self.decls.get(dp).kind() == DeclKind::CXXRecord
            && let Some(ty) = self.decls.get(first).ty()
        {
            self.decls.set_ty(dp, ty);
        }
        true
    }

    /// Records that `d`, the first declaration outside any templated class
    /// of a function or class template, declares the entity `f`, a friend
    /// of a templated class's pattern, declared first (spec/ast.md §4.4
    /// "Friend declarations", WP-5134; [namespace.memdef]/3,
    /// [temp.friend]/1): `f` keys the entity, in a side relation of the
    /// arena (`ColdDeclData::pattern_friend_key` and its inverse). No
    /// redeclaration group changes: `first`, `prev`, `latest`,
    /// `definition`, `redecls_of` and the types answer for `d`, for every
    /// redeclaration of it and for `f` exactly as without the relation, so
    /// every property of the entity stays its chain's; only
    /// [`Ast::entity_key`] of the entity's declarations is `f`. A template
    /// is recorded through its pattern. `d` must be the first declaration
    /// of its group and keyed by no friend, `f` a friend that is alone in
    /// its own group, not a definition, and keying no other entity; returns
    /// whether it was recorded (`false`, changing nothing, otherwise).
    pub fn link_after_pattern_friend(&mut self, d: DeclId, f: DeclId) -> bool {
        let pattern =
            |ast: &Self, x: DeclId| ast.template_info(x).and_then(|t| t.pattern).unwrap_or(x);
        let (dp, fp) = (pattern(self, d), pattern(self, f));
        let (Some(own), Some(target)) = (self.decls.redecl(dp), self.decls.redecl(fp)) else {
            return false;
        };
        let (group, fgroup) = (*self.redecls.get(own.group), *self.redecls.get(target.group));
        if own.group == target.group
            || own.prev.is_some()
            || group.first != dp
            || target.prev.is_some()
            || fgroup.first != fp
            || fgroup.latest != fp
            || fgroup.definition.is_some()
            || self.decls.get(fp).misc().friend() == crate::decl::FriendKind::None
            || self.decls.get(dp).kind() != self.decls.get(fp).kind()
            || self.decls.cold.pattern_friend_key.contains(dp)
            || self.decls.cold.pattern_friend_keyed.contains(fp)
        {
            return false;
        }
        let _ = self.decls.cold.pattern_friend_key.insert(dp, fp);
        let _ = self.decls.cold.pattern_friend_keyed.insert(fp, dp);
        true
    }

    /// The declaration that keys `d`'s entity for a client that asks which
    /// entity a declaration belongs to (spec/ast.md §4.4 "The entity key",
    /// WP-5134): [`Ast::first`], or, when a friend of a templated class's
    /// pattern declared the entity first ([`Ast::link_after_pattern_friend`]),
    /// that friend; a template answers a template, a pattern or a
    /// non-template the declaration itself, like `first`. O(1), idempotent,
    /// and equal for all declarations of one entity, the pattern friends
    /// linked to it included. Never used for a property of the entity
    /// (linkage, language linkage, export, attachment, default arguments,
    /// ...): those are the redeclaration chain's (`first`).
    pub fn entity_key(&self, d: DeclId) -> DeclId {
        let first = self.first(d);
        if self.decls.cold.pattern_friend_key.is_empty() {
            return first;
        }
        // Like `first`: a template answers a template, a pattern (or a
        // non-template) the declaration itself.
        match self.template_info(first).and_then(|t| t.pattern) {
            Some(p) => match self.decls.cold.pattern_friend_key.get(p) {
                Some(&f) => self.described_template(f).unwrap_or(f),
                None => first,
            },
            None => self.decls.cold.pattern_friend_key.get(first).copied().unwrap_or(first),
        }
    }

    /// Whether `d` (a template through its pattern) is a friend declaration
    /// linked off its entity's chain ([`Ast::link_pattern_friend`]): it
    /// shares its entity's group but [`Ast::redecls_of`] its entity does
    /// not visit it (WP-5134). A friend that keys its entity
    /// ([`Ast::link_after_pattern_friend`]) is alone in its group and does
    /// not answer true.
    pub fn is_pattern_friend_link(&self, d: DeclId) -> bool {
        let dp = self.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
        self.decls.get(dp).misc().friend() != crate::decl::FriendKind::None
            && self.decls.redecl(dp).is_some()
            && !self.redecls_of(dp).any(|x| x == dp)
    }

    /// The friend that keys the entity of `d` (a template through its
    /// pattern) when `d` is the entity's first declaration outside any
    /// templated class ([`Ast::link_after_pattern_friend`], WP-5134): the
    /// friend's declaration (its template, for a template).
    pub fn pattern_friend_first(&self, d: DeclId) -> Option<DeclId> {
        let dp = self.template_info(d).and_then(|t| t.pattern).unwrap_or(d);
        let f = *self.decls.cold.pattern_friend_key.get(dp)?;
        Some(self.described_template(f).unwrap_or(f))
    }

    /// The first declaration outside any templated class of the entity
    /// that `f` (a template through its pattern), a friend of a templated
    /// class's pattern, keys ([`Ast::link_after_pattern_friend`], WP-5134):
    /// the head of the chain lookup, instantiation and codegen read (a
    /// template for a template); the inverse of
    /// [`Ast::pattern_friend_first`].
    pub fn pattern_friend_declared(&self, f: DeclId) -> Option<DeclId> {
        let fp = self.template_info(f).and_then(|t| t.pattern).unwrap_or(f);
        let d = *self.decls.cold.pattern_friend_keyed.get(fp)?;
        Some(self.described_template(d).unwrap_or(d))
    }

    /// All declarations of `d`'s entity, latest first.
    pub fn redecls_of(&self, d: DeclId) -> impl Iterator<Item = DeclId> + '_ {
        std::iter::successors(Some(self.latest(d)), move |&x| self.prev(x))
    }

    /// The latest declaration in `d`'s redeclaration chain that is not an
    /// explicit-instantiation directive-only redeclaration (WP-4738, WP-4753).
    #[must_use]
    pub fn latest_non_directive(&self, d: DeclId) -> DeclId {
        self.redecls_of(d).find(|&r| !self.decls.get(r).misc().expl_inst_directive()).unwrap_or(d)
    }

    /// `d` and the declarations of its entity before it, `d` first: the
    /// declarations whose alignment attributes `d` carries (clang
    /// `mergeAlignedAttrs` gives each redeclaration the strictest earlier
    /// request, so `Decl::getMaxAlignment` of `d` never sees a later
    /// declaration's; spec/abi.md §3.1, WP-2830).
    pub fn self_and_prev(&self, d: DeclId) -> impl Iterator<Item = DeclId> + '_ {
        std::iter::successors(Some(d), move |&x| self.prev(x))
    }

    /// Whether class declaration `d` is an explicit or partial
    /// specialization of a class template (or of a member class template):
    /// each of its declarations keeps its own attributes, nothing is
    /// merged from an earlier or a later one (clang
    /// `ActOnClassTemplateSpecialization`, which has no
    /// `mergeDeclAttributes`; spec/sema-templates.md "Attributes of a
    /// specialization", WP-5800). Not an explicit specialization of a
    /// member class, `template<> struct O<int>::M;`, whose declarations
    /// are merged.
    #[must_use]
    pub fn class_keeps_own_attrs(&self, d: DeclId) -> bool {
        // Every kind of class has a record payload; the template link says
        // which specialization it is.
        if self.decls.get(d).kind().payload() != crate::decl::PayloadClass::Record {
            return false;
        }
        self.partial_spec_info(d).is_some()
            || self
                .spec_info(d)
                .is_some_and(|(_, s)| s.kind == crate::templates::SpecKind::ExplicitSpecialization)
    }

    /// The declarations whose attributes entity `d` has, latest first:
    /// all of them, but only the definition (else `d`) of a class whose
    /// declarations each keep their own ([`Self::class_keeps_own_attrs`]).
    pub fn attr_redecls(&self, d: DeclId) -> impl Iterator<Item = DeclId> + '_ {
        let own = self.class_keeps_own_attrs(d);
        let start = if own { self.definition(d).unwrap_or(d) } else { self.latest(d) };
        std::iter::successors(Some(start), move |&x| if own { None } else { self.prev(x) })
    }

    /// The declarations whose alignment attributes declaration `d` has,
    /// `d` first: [`Self::self_and_prev`], but `d` alone for a class whose
    /// declarations each keep their own ([`Self::class_keeps_own_attrs`]).
    pub fn attr_self_and_prev(&self, d: DeclId) -> impl Iterator<Item = DeclId> + '_ {
        let own = self.class_keeps_own_attrs(d);
        std::iter::successors(Some(d), move |&x| if own { None } else { self.prev(x) })
    }

    /// The declarations, oldest first, whose attributes an implicit
    /// specialization of a variable template has when it is instantiated
    /// from `from`, a declaration of the template's pattern or of a partial
    /// specialization (spec/sema-templates.md "Attributes of a
    /// specialization", WP-5800): the first one alone at namespace scope
    /// (clang `BuildVarTemplateInstantiation` takes `getFirstDecl()`), and
    /// every one up to `from` for a member variable template (clang
    /// `InstantiateVariableDefinition` merges the instantiated out-of-line
    /// definition with the instantiated declaration, `MergeVarDecl`).
    #[must_use]
    pub fn var_spec_attr_decls(&self, from: DeclId) -> Vec<DeclId> {
        let first = self.first(from);
        let member = self.decls.get(first).ctx().is_some_and(|c| {
            self.decls.get(c).kind().payload() == crate::decl::PayloadClass::Record
        });
        if !member {
            return vec![first];
        }
        let mut v: Vec<DeclId> = self.self_and_prev(from).collect();
        v.reverse();
        v
    }

    /// [`Self::inherited_attr`] for an attribute that is only on an
    /// entity's emission (`used`, `retain`, `tls_model`): a specialization
    /// of a variable template has those of
    /// [`Self::var_spec_attr_decls`] alone, and `used` and `retain` count
    /// only on a declaration that is a definition (clang ignores them on
    /// any other).
    pub fn emission_attr(&self, d: DeclId, kind: crate::attr::AttrKind) -> Option<AttrNode> {
        use crate::attr::AttrKind;
        if !self.attrs.has_kind(kind) {
            return None;
        }
        let first = self.first(d);
        let from = match self.spec_info(first) {
            Some((_, s))
                if self.decls.get(first).kind() == DeclKind::Var
                    && s.kind != crate::templates::SpecKind::ExplicitSpecialization =>
            {
                s.from
            }
            _ => return self.inherited_attr(d, kind),
        };
        let on = |r: DeclId| {
            self.lists
                .iter::<crate::ids::AttrId>(self.attrs.of_decl(r))
                .map(|a| *self.attrs.get(a))
                .find(|n| n.kind == kind)
        };
        let def_only = kind == AttrKind::USED || kind == AttrKind::RETAIN;
        self.redecls_of(d).find_map(on).or_else(|| {
            self.var_spec_attr_decls(from)
                .into_iter()
                .rev()
                .filter(|&r| !def_only || self.is_var_definition(r))
                .find_map(on)
        })
    }

    /// Records `d` as the definition of its entity (once).
    ///
    /// # Panics
    /// If `d` is not redeclarable.
    pub fn set_definition(&mut self, d: DeclId) -> Result<(), crate::slot::AlreadySet> {
        let r = self.decls.redecl(d).expect("set_definition on a non-redeclarable decl");
        self.redecls.set_definition(r.group, d)?;
        self.decls.mark_definition(d);
        self.definitions = self.definitions.wrapping_add(1);
        Ok(())
    }

    /// How many times [`Ast::set_definition`] recorded one so far, also
    /// for an entity declared long before. Only a difference within one
    /// parse means anything.
    pub fn definitions_recorded(&self) -> u32 {
        self.definitions
    }

    /// Makes `d` its entity's definition in place of an earlier one (a C
    /// GNU89 `extern inline` definition that a later definition
    /// replaces; clang `canRedefineFunction`).
    ///
    /// # Panics
    /// If `d` is not redeclarable.
    pub fn replace_definition(&mut self, d: DeclId) {
        let r = self.decls.redecl(d).expect("replace_definition on a non-redeclarable decl");
        if let Some(old) = self.redecls.replace_definition(r.group, d) {
            self.decls.unmark_definition(old);
        }
        self.decls.mark_definition(d);
    }

    // -- contexts and lookup (§4.3) ------------------------------------

    /// True for contexts whose names are visible in the enclosing context
    /// (clang's `isTransparentContext`): `LinkageSpec`, `Export` and
    /// unscoped enumerations.
    pub fn is_transparent(&self, ctx: DeclId) -> bool {
        match self.decls.get(ctx).kind() {
            DeclKind::LinkageSpec | DeclKind::Export => true,
            DeclKind::Enum => {
                self.decls.enumeration(ctx).is_some_and(|e| e.flags & EnumData::SCOPED == 0)
            }
            _ => false,
        }
    }

    /// The nearest enclosing context of `ctx` (itself included) that is
    /// not a `LinkageSpec` or `Export` (where its names are declared).
    pub fn redecl_context(&self, mut ctx: DeclId) -> DeclId {
        while matches!(self.decls.get(ctx).kind(), DeclKind::LinkageSpec | DeclKind::Export) {
            ctx = self.decls.get(ctx).ctx().expect("transparent context has a parent");
        }
        ctx
    }

    /// The context whose lookup table holds `ctx`'s names: the first
    /// declaration of a namespace, the definition of a class or
    /// enumeration, else `ctx` itself.
    pub fn primary_context(&self, ctx: DeclId) -> DeclId {
        match self.decls.get(ctx).kind() {
            DeclKind::Namespace => self.first(ctx),
            DeclKind::CXXRecord
            | DeclKind::ClassTemplateSpecialization
            | DeclKind::ClassTemplatePartialSpecialization
            | DeclKind::Enum => self.definition(ctx).unwrap_or(ctx),
            _ => ctx,
        }
    }

    /// The innermost enclosing namespace of `d` (itself included when `d`
    /// is a `Namespace` or `TranslationUnit`), climbing semantic contexts
    /// (`DeclNode::ctx`) through classes, functions, enumerations,
    /// `LinkageSpec`, `Export`, and any other non-namespace declaration,
    /// with [`Self::primary_context`] applied so reopened namespaces
    /// return their first declaration. The translation unit (`self.tu`)
    /// counts as the global namespace.
    ///
    /// Inline namespaces are not skipped: an inline namespace is itself a
    /// namespace, so `enclosing_namespace` of an inline namespace (or of a
    /// member declared inside it) returns that inline namespace's primary
    /// declaration.
    ///
    /// Because the walk follows semantic contexts (`DeclNode::ctx`), a
    /// `DeclKind::Friend` node (whose semantic context is the befriending
    /// class) yields the befriending class's enclosing namespace, whereas
    /// the befriended declaration (`Function`, `FunctionTemplate`,
    /// `CXXRecord`, ...) yields its own semantic enclosing namespace (the
    /// befriending class's enclosing namespace for an unqualified hidden
    /// friend; the nominated namespace for a qualified cross-namespace
    /// friend such as `friend void M::g();`). For tag and class-template
    /// redeclarations (`struct L::C {}` defining `L::v1::C`), `Decl::ctx()`
    /// keeps the written outer namespace `L` to match clang's ABI, while
    /// this query follows [`Self::first`] so it returns the entity's owning
    /// namespace (`v1`). An unscoped enumerator inside an out-of-line
    /// `enum L::E : int { le };` is injected into `L` only (matching lookup
    /// and routes), so walking up through an unscoped `Enum` keeps `L`;
    /// `E` itself, scoped enumerators, and class members/nested classes
    /// still yield `v1`.
    pub fn enclosing_namespace(&self, mut d: DeclId) -> DeclId {
        let mut from_child = false;
        for _ in 0..10_000 {
            let kind = self.decls.get(d).kind();
            if matches!(kind, DeclKind::Namespace | DeclKind::TranslationUnit) {
                return self.primary_context(d);
            }
            let follow_first = match kind {
                DeclKind::CXXRecord
                | DeclKind::ClassTemplate
                | DeclKind::ClassTemplateSpecialization
                | DeclKind::ClassTemplatePartialSpecialization => true,
                DeclKind::Enum => {
                    !from_child || self.decls.enumeration(d).is_some_and(EnumData::is_scoped)
                }
                _ => false,
            };
            let cur = if follow_first { self.first(d) } else { d };
            match self.decls.get(cur).ctx() {
                Some(c) => {
                    d = c;
                    from_child = true;
                }
                None => return self.tu,
            }
        }
        self.tu
    }

    /// Plain semantic-context walk to the innermost enclosing primary
    /// namespace (or translation unit) of `d`, without redirecting tag
    /// redeclarations through [`Self::first`]. Internal sema/view queries
    /// (friend binding rules, elaborated-tag scope checks, `extern "C"`
    /// checks) use this so out-of-line tag definitions (`struct L::C {}`)
    /// stay in their written `Decl::ctx()` (`L`), matching clang.
    pub fn enclosing_namespace_by_ctx(&self, mut d: DeclId) -> DeclId {
        for _ in 0..10_000 {
            if matches!(self.decls.get(d).kind(), DeclKind::Namespace | DeclKind::TranslationUnit) {
                return self.primary_context(d);
            }
            match self.decls.get(d).ctx() {
                Some(c) => d = c,
                None => return self.tu,
            }
        }
        self.tu
    }

    /// Records a using-directive in namespace or translation unit `ctx`
    /// nominating namespace `nominated` ([namespace.udir]). The directive
    /// is also recorded in each enclosing namespace of which `ctx` is an
    /// inline member ([namespace.def.general]/7: the members, and so the
    /// using-directives, of an inline namespace are seen from its
    /// enclosing namespace), so [`LookupTables::using_directives`] of a
    /// namespace covers its inline namespace set.
    ///
    /// [`LookupTables::using_directives`]: crate::lookup::LookupTables::using_directives
    pub fn add_using_directive(&mut self, ctx: DeclId, nominated: DeclId) {
        let nominated = self.first(nominated);
        let mut cur = self.primary_context(self.redecl_context(ctx));
        for _ in 0..4096 {
            self.lookup.add_using_directive(cur, nominated);
            let inline =
                self.decls.namespace(cur).is_some_and(crate::decl::NamespaceData::is_inline);
            match self.decls.get(cur).ctx() {
                Some(p) if inline => cur = self.primary_context(self.redecl_context(p)),
                _ => return,
            }
        }
    }

    /// The declarations named `name` in context `ctx` (its own table:
    /// no hiding, using-directives or ADL; those rules are sema's). Each
    /// result is the latest declaration of its entity, in order of first
    /// declaration.
    pub fn lookup_local(&self, ctx: DeclId, name: DeclName) -> LookupResult<'_> {
        self.lookup.lookup_local(self.primary_context(self.redecl_context(ctx)), name)
    }

    /// The lexical members of `ctx` in declaration order.
    pub fn members(&self, ctx: DeclId) -> crate::decl::MemberIter<'_> {
        self.decls.members(ctx)
    }

    /// Whether `d`, listed in the lexical member list of a class
    /// ([`Ast::members`]), is declared by a *member-declaration* of that
    /// class and so is its member. A friend declaration of a function is
    /// listed too, but names no member of the class ([class.friend]/6,
    /// [class.mem.general]/3): its function belongs to a namespace or to
    /// another class. The declaration a friend declaration adds has the
    /// friend mark or, a template or an elaborated-type-specifier's tag, a
    /// semantic context other than the list's owner.
    pub fn is_own_member(&self, d: DeclId) -> bool {
        let n = self.decls.get(d);
        n.misc().friend() == crate::decl::FriendKind::None && !n.has(DeclFlags::HAS_LEXICAL_CTX)
    }

    /// The members of class definition `class` in declaration order:
    /// [`Ast::members`] without the declarations that are only lexically
    /// in it ([`Ast::is_own_member`]). Whatever derives a property of the
    /// class from its member functions (its layout, triviality, vtable,
    /// key function, special members, debug info) walks this list.
    pub fn own_members(&self, class: DeclId) -> impl Iterator<Item = DeclId> + '_ {
        self.members(class).filter(|&d| self.is_own_member(d))
    }

    /// Whether `d` belongs to a failed silent substitution of one of the
    /// no-entity kinds (1, 2, 3, 5: `FunctionSignature`, `ExplicitSpecifier`,
    /// `VariablePartialAmbiguity`, `LocalOfFailedSignature`; spec/ast.md
    /// §4.1 "Silent failures"): `true` when `d` itself or a declaration on
    /// its `closure_owner` / lexical `ctx` chain carries one of those kinds,
    /// walking past kinds 4 (`ClassPartialAmbiguity`) and 6 (`OtherTrapped`).
    /// This marks declarations whose types a client skips (it does not mean
    /// a kind 4 `ClassPartialAmbiguity` declaration is dead). A caller
    /// checking a self-mark of kind 4 or 6 reads
    /// [`DeclArena::subst_failed`](crate::decl::DeclArena::subst_failed)
    /// directly.
    pub fn in_failed_substitution(&self, d: DeclId) -> bool {
        let is_no_entity = |k: crate::decl::SubstFailedKind| {
            matches!(
                k,
                crate::decl::SubstFailedKind::FunctionSignature
                    | crate::decl::SubstFailedKind::ExplicitSpecifier
                    | crate::decl::SubstFailedKind::VariablePartialAmbiguity
                    | crate::decl::SubstFailedKind::LocalOfFailedSignature
            )
        };
        let mut cur = d;
        let limit = self.decls.len();
        let mut steps = 0usize;
        loop {
            if self.decls.subst_failed(cur).is_some_and(is_no_entity) {
                return true;
            }
            let Some(parent) = self.closure_owner(cur).or_else(|| self.decls.get(cur).ctx()) else {
                return false;
            };
            steps += 1;
            debug_assert!(
                parent != cur && steps < limit,
                "cycle in closure_owner/ctx chain starting at {d:?}"
            );
            if parent == cur || steps >= limit {
                return false;
            }
            cur = parent;
        }
    }

    // -- classes (spec/sema-class.md §8.1) ------------------------------

    /// Whether `d` is a destroying operator delete
    /// ([basic.stc.dynamic.deallocation]/5, clang
    /// `FunctionDecl::isDestroyingOperatorDelete`): a class member
    /// `operator delete` whose second parameter is
    /// `std::destroying_delete_t`.
    pub fn is_destroying_operator_delete(&self, d: DeclId) -> bool {
        let decl = self.decls.get(d);
        if decl.kind() != DeclKind::CXXMethod
            || decl.name().as_operator() != Some(crate::names::OverloadedOperator::Delete)
        {
            return false;
        }
        let Some(proto) = decl.ty().and_then(|t| self.types.proto(t)) else { return false };
        let Some(&p1) = self.types.params(proto).get(1) else { return false };
        self.types.as_record(p1).is_some_and(|r| self.is_std_named(r, "destroying_delete_t"))
    }

    /// Whether `d` is named `name` and declared in namespace `::std`,
    /// through inline namespaces (clang `isInStdNamespace`).
    pub fn is_std_named(&self, d: DeclId, name: &str) -> bool {
        let named = |x: DeclId, n: &str| {
            self.decls.get(x).name().as_ident().is_some_and(|s| self.symbols().as_str(s) == n)
        };
        if !named(d, name) {
            return false;
        }
        let mut ns = self.decls.get(d).ctx();
        for _ in 0..64 {
            let Some(n) = ns else { return false };
            let Some(data) = self.decls.namespace(n) else { return false };
            if !data.is_inline() {
                break;
            }
            ns = self.decls.get(n).ctx();
        }
        ns.is_some_and(|n| {
            self.decls.get(n).kind() == DeclKind::Namespace
                && named(n, "std")
                && self.decls.get(n).ctx().is_some_and(|c| {
                    let c = self.redecl_context(c);
                    self.decls.get(c).kind() == DeclKind::TranslationUnit
                })
        })
    }

    /// The destructor of class `record`, if one has been declared (a table
    /// read: never declares the implicit destructor, which is sema's job).
    /// Of several prospective destructors ([class.dtor]/4), the one
    /// selected at the end of the class definition: the first not marked
    /// [`crate::decl::FnSpec::not_selected`] (before selection, or when
    /// it failed, the first declared).
    pub fn destructor(&self, record: DeclId) -> Option<DeclId> {
        let ty = self.decls.get(record).ty()?;
        let name = self.names.find_destructor(self.types.canonical(ty).ty())?;
        let found = self.lookup_local(record, name);
        let first = found.iter().next()?;
        Some(
            found
                .iter()
                .find(|&d| !self.decls.function(d).is_some_and(|f| f.spec.not_selected()))
                .unwrap_or(first),
        )
    }

    /// Whether some declaration of function `d` carries a `NoThrowAttr`
    /// (clang `hasAttr<NoThrowAttr>()`, inherited by redeclarations): the
    /// implicit one of a recognized C library function
    /// (spec/sema.md §5.4) or of a lazily declared builtin.
    pub fn has_nothrow_attr(&self, d: DeclId) -> bool {
        self.redecls_of(d).any(|r| {
            self.lists
                .iter::<crate::ids::AttrId>(self.attrs.of_decl(r))
                .any(|a| self.attrs.get(a).kind == crate::attr::AttrKind::NOTHROW)
        })
    }

    /// WP-803: the `pass_object_size` of parameter `p` (clang
    /// `PassObjectSizeAttr`): its object-size type and whether it is the
    /// dynamic spelling.
    pub fn pass_object_size(&self, p: DeclId) -> Option<(u32, bool)> {
        self.lists
            .iter::<crate::ids::AttrId>(self.attrs.of_decl(p))
            .map(|a| self.attrs.get(a))
            .find(|n| n.kind == crate::attr::AttrKind::PASS_OBJECT_SIZE)
            .map(|n| (n.a, n.b != 0))
    }

    /// WP-803: `(index, type, dynamic)` of each parameter of function `d`
    /// with a `pass_object_size` (each takes a hidden `size_t` argument
    /// after it).
    pub fn pass_object_size_params(&self, d: DeclId) -> Vec<(usize, u32, bool)> {
        let Some(f) = self.decls.function(d) else { return Vec::new() };
        let params = self.lists.iter::<DeclId>(f.params);
        params
            .enumerate()
            .filter_map(|(i, p)| self.pass_object_size(p).map(|(t, y)| (i, t, y)))
            .collect()
    }

    /// WP-803: some declaration of `d` is `overloadable` (clang
    /// `OverloadableAttr`).
    pub fn is_overloadable(&self, d: DeclId) -> bool {
        self.any_redecl_has(d, crate::attr::AttrKind::OVERLOADABLE)
    }

    /// WP-810: the ACLE builtin some declaration of function `d` aliases
    /// ([`crate::attr::AttrKind::BUILTIN_ALIAS`]): its name, and whether
    /// the spelling is `__clang_arm_builtin_alias`.
    pub fn builtin_alias(&self, d: DeclId) -> Option<(kiln_source::symbol::Symbol, bool)> {
        self.redecls_of(d).find_map(|r| {
            self.lists.iter::<crate::ids::AttrId>(self.attrs.of_decl(r)).find_map(|a| {
                let n = self.attrs.get(a);
                (n.kind == crate::attr::AttrKind::BUILTIN_ALIAS)
                    .then(|| (kiln_source::symbol::Symbol::from_index(n.a), n.b == 1))
            })
        })
    }

    /// WP-809: some declaration of variable `d` is `selectany` (clang
    /// `SelectAnyAttr`, inherited by its redeclarations).
    pub fn is_selectany(&self, d: DeclId) -> bool {
        self.any_redecl_has(d, crate::attr::AttrKind::SELECTANY)
    }

    /// Whether declaration `d` itself (not an earlier redeclaration)
    /// carries `selectany`: clang's `VarDecl::isThisDeclarationADefinition`
    /// then makes it a definition even with `extern` and no initializer
    /// (a non-inherited `SelectAnyAttr`; WP-1745).
    pub fn has_own_selectany(&self, d: DeclId) -> bool {
        self.lists
            .iter::<crate::ids::AttrId>(self.attrs.of_decl(d))
            .any(|a| self.attrs.get(a).kind == crate::attr::AttrKind::SELECTANY)
    }

    /// WP-809: class `d` uses the Microsoft bit-field layout: some
    /// declaration of it is `ms_struct` (written, or implied by `#pragma
    /// ms_struct on`) and none is clang 22 `gcc_struct`.
    pub fn is_ms_struct(&self, d: DeclId) -> bool {
        self.any_redecl_has(d, crate::attr::AttrKind::MS_STRUCT)
            && !self.any_redecl_has(d, crate::attr::AttrKind::GCC_STRUCT)
    }

    /// Whether some declaration of C variable `d` carries GNU `common`
    /// (kept by sema in C only): its tentative definition then has
    /// common linkage even under `-fno-common`.
    pub fn has_common_attr(&self, d: DeclId) -> bool {
        self.any_redecl_has(d, crate::attr::AttrKind::COMMON)
    }

    /// Whether some declaration of `d` carries `attr`.
    fn any_redecl_has(&self, d: DeclId, attr: crate::attr::AttrKind) -> bool {
        self.attr_redecls(d).any(|r| {
            self.lists
                .iter::<crate::ids::AttrId>(self.attrs.of_decl(r))
                .any(|a| self.attrs.get(a).kind == attr)
        })
    }

    /// Whether some declaration of `d`, or of the pattern it was
    /// instantiated from, carries clang `internal_linkage` (an inheritable
    /// attribute: clang `computeLVForDecl` gives the entity internal
    /// linkage).
    pub fn has_internal_linkage_attr(&self, d: DeclId) -> bool {
        self.inherited_attr(d, crate::attr::AttrKind::INTERNAL_LINKAGE).is_some()
    }

    /// The first `kind` attribute on a declaration of `d` (in declaration
    /// order), else on one of the pattern it was instantiated from: an
    /// inheritable attribute (clang `mergeDeclAttributes`), as far as the
    /// declarations are merged ([`Self::attr_redecls`]).
    pub fn inherited_attr(&self, d: DeclId, kind: crate::attr::AttrKind) -> Option<AttrNode> {
        // Most kinds never occur in a translation unit: then no
        // redeclaration chain is walked (WP-1076).
        if !self.attrs.has_kind(kind) {
            return None;
        }
        let mut d = d;
        // Each step leaves one level of instantiation.
        for _ in 0..64 {
            let redecls: Vec<DeclId> = self.attr_redecls(d).collect();
            let found = redecls.iter().rev().find_map(|&r| {
                self.lists
                    .iter::<crate::ids::AttrId>(self.attrs.of_decl(r))
                    .map(|a| *self.attrs.get(a))
                    .find(|n| n.kind == kind)
            });
            if found.is_some() {
                return found;
            }
            match self.instantiated_from(self.first(d)) {
                Some(p) if p != d => d = p,
                _ => return None,
            }
        }
        None
    }

    /// Whether some declaration of `d` carries GNU `weak` or `weakref`
    /// (a definition is emitted weak).
    pub fn is_weak_decl(&self, d: DeclId) -> bool {
        self.any_redecl_has(d, crate::attr::AttrKind::WEAK)
            || self.any_redecl_has(d, crate::attr::AttrKind::WEAKREF)
    }

    /// Whether `d` is a weak declaration (clang `Decl::isWeak`):
    /// [`Ast::is_weak_decl`] or [`Ast::is_weak_imported`]. Its address
    /// may be null at run time, so a test of it is not a constant
    /// expression ([expr.const]) and is not folded.
    pub fn is_weak(&self, d: DeclId) -> bool {
        self.is_weak_decl(d) || self.is_weak_imported(d)
    }

    /// clang `Decl::isWeakImported`: `d` is not a function the
    /// translation unit defines (codegen emits a definition with its own
    /// linkage; [`Ast::extern_inst_has_no_body`] is no definition), and
    /// `d` (or the pattern it was instantiated from) carries
    /// `weak_import` on some declaration (sema dropped the attribute
    /// from a variable's definition), or an `availability` attribute
    /// introduces it after the target's version
    /// ([`Ast::availability_weak_imported`]; clang's `AR_NotYetIntroduced`,
    /// the NDK's weak-symbol mode). One predicate for codegen's
    /// `extern_weak`, the Oven's weak comparisons and the folding of null
    /// tests.
    pub fn is_weak_imported(&self, d: DeclId) -> bool {
        if self.decls.function(d).is_some()
            && self.definition(d).is_some()
            && !self.extern_inst_has_no_body(d)
        {
            return false;
        }
        let k = crate::attr::AttrKind::WEAK_IMPORT;
        (self.attrs.has_kind(k) && self.inherited_attr(d, k).is_some())
            || self.availability_weak_imported(d)
    }

    /// Whether function `d` is a specialization under an explicit
    /// instantiation declaration whose body clang has not instantiated
    /// when the unit uses it ([temp.explicit]/12): its
    /// `InstantiateFunctionDefinition` skips a function that is neither
    /// inline nor has a deduced return type, and instantiates an inline
    /// one only at the end of the unit, after codegen has declared it;
    /// a `constexpr`/`consteval` function is instantiated when it is
    /// referenced (`MarkFunctionReferenced`), one with a deduced return
    /// type to know its type, and one explicitly defaulted on its first
    /// declaration is defined where it is odr-used ([dcl.fct.def.default]/5).
    pub fn extern_inst_has_no_body(&self, d: DeclId) -> bool {
        let first = self.first(d);
        if self.governing_explicit_inst_kind(first)
            != Some(crate::templates::SpecKind::ExplicitInstantiationDeclaration)
        {
            return false;
        }
        if self
            .decls
            .function(first)
            .is_some_and(|f| f.spec.defaulted() == crate::decl::Defaulted::Explicit)
        {
            return false;
        }
        !self.redecls_of(first).any(|r| {
            self.decls.function(r).is_some_and(|f| {
                f.spec.constexpr_kind() != crate::decl::ConstexprKind::None
                    || f.spec.return_deduced()
            })
        })
    }

    /// The symbol a GNU `weakref` declaration `d` refers to: the target of
    /// the `alias` attribute that accompanies its `weakref` (clang
    /// `GetWeakRefReference`), or `None` when `d` is no weak reference.
    pub fn weakref_target(&self, d: DeclId) -> Option<crate::ids::StringLitId> {
        use crate::ids::RawId as _;
        if !self.any_redecl_has(d, crate::attr::AttrKind::WEAKREF) {
            return None;
        }
        self.redecls_of(d).find_map(|r| {
            self.lists
                .iter::<crate::ids::AttrId>(self.attrs.of_decl(r))
                .map(|a| self.attrs.get(a))
                .find(|a| a.kind == crate::attr::AttrKind::ALIAS)
                .and_then(|a| crate::ids::StringLitId::from_raw(a.a))
        })
    }

    /// The GNU `alias("target")` or `ifunc("resolver")` that makes `d` a
    /// definition (clang `Decl::getDefiningAttr`, ignoring the `alias` of
    /// a `weakref`): `(is_ifunc, target)` from the first declaration of
    /// `d` that carries one, or `None`.
    pub fn alias_definition(&self, d: DeclId) -> Option<(bool, crate::ids::StringLitId)> {
        use crate::ids::RawId as _;
        if self.any_redecl_has(d, crate::attr::AttrKind::WEAKREF) {
            return None;
        }
        self.redecls_of(d).find_map(|r| {
            self.lists
                .iter::<crate::ids::AttrId>(self.attrs.of_decl(r))
                .map(|a| self.attrs.get(a))
                .find(|a| {
                    matches!(a.kind, crate::attr::AttrKind::ALIAS | crate::attr::AttrKind::IFUNC)
                })
                .and_then(|a| {
                    let l = crate::ids::StringLitId::from_raw(a.a)?;
                    Some((a.kind == crate::attr::AttrKind::IFUNC, l))
                })
        })
    }

    /// The section a GNU `section("name")` attribute on any declaration
    /// of `d` places it in (clang `SectionAttr`, inherited by
    /// redeclarations).
    pub fn section_of(&self, d: DeclId) -> Option<crate::ids::StringLitId> {
        use crate::ids::RawId as _;
        self.redecls_of(d).find_map(|r| {
            self.lists
                .iter::<crate::ids::AttrId>(self.attrs.of_decl(r))
                .map(|a| self.attrs.get(a))
                .find(|a| a.kind == crate::attr::AttrKind::SECTION)
                .and_then(|a| crate::ids::StringLitId::from_raw(a.a))
        })
    }

    /// The label of a GNU `goto *&&l;` (clang `IndirectGotoStmt::
    /// getConstantTarget`: the target with parentheses and implicit casts
    /// peeled is an `AddrLabelExpr`), which behaves as `goto l;`.
    pub fn indirect_goto_constant_target(&self, s: crate::ids::StmtId) -> Option<DeclId> {
        let mut e = self.stmts.indirect_goto_target(s);
        for _ in 0..64 {
            match self.exprs.get(e).kind() {
                ExprKind::AddrLabelExpr => return Some(self.exprs.addr_label(e)),
                ExprKind::ImplicitCastExpr
                | ExprKind::ParenExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::ConstantExpr => {
                    e = self.exprs.first_child(e, &self.lists)?;
                }
                _ => return None,
            }
        }
        None
    }

    /// Whether the function `d` does not return (clang
    /// `FunctionDecl::isNoReturn` minus the Microsoft spelling): some
    /// declaration of it carries `[[noreturn]]` /
    /// `__attribute__((noreturn))` / C11 `_Noreturn` ([dcl.attr.noreturn]/1: the attribute
    /// appertains to the function), or its type is `noreturn`.
    pub fn is_noreturn_fn(&self, d: DeclId) -> bool {
        let attr = |r: DeclId| {
            self.lists
                .iter::<crate::ids::AttrId>(self.attrs.of_decl(r))
                .any(|a| self.attrs.get(a).kind == crate::attr::AttrKind::NORETURN)
        };
        self.redecls_of(d).any(attr)
            || self
                .decls
                .get(d)
                .ty()
                .and_then(|t| self.types.proto(t))
                .is_some_and(|p| p.info().noreturn())
    }

    /// clang `VarDecl::needsDestruction`: the (array element) type is a class
    /// with a non-trivial destructor ([basic.life]/1). Sema declares the
    /// destructor of every variable's class (spec/sema-class.md §4.8), so a
    /// class without a declared destructor is not destroyed.
    pub fn needs_destruction(&self, t: crate::ids::QualType) -> bool {
        let mut t = t;
        for _ in 0..256 {
            match self.types.element(t) {
                Some(e) if self.types.is_array(t) => t = e,
                _ => break,
            }
        }
        let Some(def) = self.types.as_record(t).and_then(|r| self.definition(r)) else {
            return false;
        };
        self.decls
            .record(def)
            .is_some_and(|x| !x.defn.contains(crate::decl::DefinitionBits::TRIVIAL_DTOR))
            && self
                .destructor(def)
                .and_then(|d| self.decls.function(d))
                .is_some_and(|f| !f.spec.is_trivial())
    }

    /// The GCC type class of `q` that `__builtin_classify_type` returns
    /// (clang `EvaluateBuiltinClassifyType` in C++, identical in clang 19
    /// and 22; WP-419, spec/sema.md §5.4): `void` 0, integer and character
    /// types 1, enumerations 3, `bool` 4, pointers, arrays and functions 5
    /// (the decayed type), pointers to data members 7, floating types 8,
    /// `_Complex` 9, classes and pointers to member functions 12, unions
    /// 13, `_BitInt` 18, vectors 19, and -1 (`no_type_class`) for
    /// `std::nullptr_t`, the sizeless SVE types and `std::meta::info`.
    /// `_Atomic(T)` classifies as `T` and a reference as its referee.
    pub fn gcc_type_class(&self, q: crate::ids::QualType) -> i32 {
        use crate::types::{BuiltinType as B, TypeView as V};
        let mut q = q;
        for _ in 0..8 {
            q = self.types.canonical(q);
            match self.types.canonical_view(q) {
                V::Atomic(t) | V::LValueRef(t) | V::RValueRef(t) => q = t,
                V::Builtin(b) => {
                    return match b {
                        B::Void => 0,
                        B::Bool => 4,
                        B::Char
                        | B::SChar
                        | B::UChar
                        | B::WChar
                        | B::Char8
                        | B::Char16
                        | B::Char32
                        | B::Short
                        | B::UShort
                        | B::Int
                        | B::UInt
                        | B::Long
                        | B::ULong
                        | B::LongLong
                        | B::ULongLong
                        | B::Int128
                        | B::UInt128 => 1,
                        B::Float16
                        | B::BFloat16
                        | B::Float
                        | B::Double
                        | B::LongDouble
                        | B::Float128
                        | B::Half
                        | B::Float32
                        | B::Float64
                        | B::StdFloat128
                        | B::Float32x
                        | B::Float64x => 8,
                        _ => -1,
                    };
                }
                V::BitInt { .. } => return 18,
                V::Pointer(_)
                | V::ConstantArray(_)
                | V::IncompleteArray(_)
                | V::VariableArray { .. }
                | V::Function(_) => return 5,
                V::MemberPointer { pointee, .. } => {
                    return if self.types.is_function(pointee) { 12 } else { 7 };
                }
                V::Record(d) => {
                    let union =
                        self.decls.record(d).is_some_and(|r| r.tag == crate::decl::TagKind::Union);
                    return if union { 13 } else { 12 };
                }
                V::Enum(_) => return 3,
                V::Complex(_) => return 9,
                V::Vector { .. } => return 19,
                _ => return -1,
            }
        }
        -1
    }

    /// True if `e` is a `CXXConstructExpr` calling a trivial constructor
    /// with no arguments: default-initialization that performs no
    /// initialization ([dcl.init.general]/7, [class.default.ctor]/3).
    /// Codegen and the Oven leave the object uninitialized.
    pub fn is_trivial_default_construction(&self, e: ExprId) -> bool {
        matches!(
            self.exprs.get(e).kind(),
            ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr
        ) && self.lists.is_empty(self.exprs.construct_args(e))
            && self.decls.function(self.exprs.constructor(e)).is_some_and(|f| f.spec.is_trivial())
    }

    /// Whether initializer `e` is an initializer list to clang's
    /// `ConstExprEmitter`, which emits it element by element: also one whose
    /// elements create temporaries (`ExprWithCleanups`) and, for a class
    /// object, one written with the class name (`H{..}`, a cast), before
    /// C++17 copied by an elidable trivial constructor.
    pub fn is_emitted_by_element(&self, mut e: ExprId) -> bool {
        if self.types.as_record(self.exprs.get(e).ty()).is_none() {
            while self.exprs.get(e).kind() == ExprKind::ExprWithCleanups {
                e = self.exprs.operand(e);
            }
            return self.exprs.get(e).kind() == ExprKind::InitListExpr;
        }
        loop {
            e = match self.exprs.get(e).kind() {
                ExprKind::InitListExpr => return true,
                ExprKind::ParenExpr
                | ExprKind::ExprWithCleanups
                | ExprKind::MaterializeTemporaryExpr
                | ExprKind::ImplicitCastExpr
                | ExprKind::CXXFunctionalCastExpr
                | ExprKind::CXXStaticCastExpr
                | ExprKind::CStyleCastExpr => self.exprs.operand(e),
                ExprKind::CXXConstructExpr => {
                    let trivial = self
                        .decls
                        .function(self.exprs.constructor(e))
                        .is_some_and(|f| f.spec.is_trivial());
                    match self.elidable_copy_source(e) {
                        Some(x) if trivial => x,
                        _ => return false,
                    }
                }
                _ => return false,
            };
        }
    }

    /// GNU: the initializer of the flexible array member that the list
    /// `init` of a static object gives elements (WP-1286). The Oven builds
    /// the object without them; they are folded on their own, and code
    /// generation appends them past the object.
    pub fn flexible_elements_init(&self, init: ExprId) -> Option<ExprId> {
        if self.exprs.get(init).kind() != ExprKind::InitListExpr {
            return None;
        }
        let def = self.definition(self.types.as_record(self.exprs.get(init).ty())?)?;
        let x = self.lists.iter(self.exprs.init_list_inits(init)).last()?;
        let sized = matches!(
            self.types.canonical_view(self.exprs.get(x).ty()),
            crate::types::TypeView::ConstantArray(c) if c.size > 0
        );
        if !sized {
            return None;
        }
        // A union's flexible array member is the member the list
        // initializes; a structure's is its last member.
        let last = if self.decls.record(def).is_some_and(|r| r.tag == crate::decl::TagKind::Union) {
            self.exprs.init_list(init).union_field?
        } else {
            self.decls
                .members(def)
                .filter(|&m| self.decls.get(m).kind() == DeclKind::Field)
                .last()?
        };
        let ty = self.decls.get(last).ty()?;
        matches!(self.types.canonical_view(ty), crate::types::TypeView::IncompleteArray(_))
            .then_some(x)
    }

    /// The source of an elidable copy (clang `CXXConstructExpr::isElidable`):
    /// when `e` is a complete-object `CXXConstructExpr` /
    /// `CXXTemporaryObjectExpr` calling a non-template copy or move
    /// constructor with one real argument (the rest default arguments)
    /// that is a temporary of the same class (through
    /// `MaterializeTemporaryExpr`, `CXXBindTemporaryExpr`, no-op casts and
    /// parentheses, a prvalue that is not a derived-to-base conversion, a
    /// member access, a `.*`/`->*` or an opaque value; clang
    /// `Expr::isTemporaryObject`), the argument expression. The copy is
    /// then omitted and the temporary constructed in its place: C++14
    /// [class.copy]/31.3, and from C++17 the CWG2327 practice of clang and
    /// GCC for `T x(a)` where `a` reaches `T`'s copy constructor through a
    /// user-defined conversion (`T(...)`, a converting constructor, a
    /// conversion function). Codegen omits the copy unless
    /// `-fno-elide-constructors`; the Oven always does, as clang's
    /// constant evaluator does (spec/codegen.md "Elidable copies").
    pub fn elidable_copy_source(&self, e: ExprId) -> Option<ExprId> {
        use crate::types::TypeView;
        let n = self.exprs.get(e);
        if !matches!(n.kind(), ExprKind::CXXConstructExpr | ExprKind::CXXTemporaryObjectExpr)
            || self.exprs.construct_info(e).kind != crate::expr::ConstructionKind::Complete
        {
            return None;
        }
        let mut args = self.lists.iter(self.exprs.construct_args(e));
        let arg = args.next()?;
        if !args.all(|a| self.exprs.get(a).kind() == ExprKind::CXXDefaultArgExpr) {
            return None;
        }
        let ctor = self.exprs.constructor(e);
        let class = self.first(self.decls.get(ctor).ctx()?);
        let fd = self.decls.function(ctor)?;
        if fd.templ.get().is_some_and(|(k, _)| {
            matches!(
                k,
                crate::decl::TemplLinkKind::Pattern | crate::decl::TemplLinkKind::Specialization
            )
        }) {
            return None;
        }
        let proto = self.types.proto(self.decls.get(ctor).ty()?)?;
        let &p0 = self.types.params(proto).first()?;
        let (TypeView::LValueRef(referred) | TypeView::RValueRef(referred)) =
            self.types.canonical_view(p0)
        else {
            return None;
        };
        if self.types.as_record(referred).is_none_or(|r| self.first(r) != class) {
            return None;
        }
        // clang `skipTemporaryBindingsNoOpCastsAndParens`.
        let mut x = arg;
        loop {
            let k = self.exprs.get(x).kind();
            x = match k {
                ExprKind::MaterializeTemporaryExpr
                | ExprKind::CXXBindTemporaryExpr
                | ExprKind::ParenExpr => self.exprs.operand(x),
                ExprKind::ImplicitCastExpr
                    if self.exprs.cast_kind(x) == crate::expr::CastKind::NoOp =>
                {
                    self.exprs.operand(x)
                }
                _ => break,
            };
        }
        let xn = self.exprs.get(x);
        if xn.value_category() != crate::expr::ValueCategory::PRValue
            || self.types.as_record(xn.ty()).is_none_or(|r| self.first(r) != class)
        {
            return None;
        }
        match xn.kind() {
            ExprKind::MemberExpr | ExprKind::OpaqueValueExpr => return None,
            ExprKind::ImplicitCastExpr
                if matches!(
                    self.exprs.cast_kind(x),
                    crate::expr::CastKind::DerivedToBase
                        | crate::expr::CastKind::UncheckedDerivedToBase
                ) =>
            {
                return None;
            }
            ExprKind::BinaryOperator if self.exprs.binary_op(x).is_ptr_mem() => return None,
            _ => {}
        }
        // The kept braces of a pattern's argument are not its form.
        Some(if self.exprs.is_braced_element(arg) { self.exprs.operand(arg) } else { arg })
    }

    /// The constructors of class `record` declared so far (a table read:
    /// never declares implicit constructors), in order of first
    /// declaration; templates included.
    pub fn constructors(&self, record: DeclId) -> LookupResult<'_> {
        let Some(ty) = self.decls.get(record).ty() else { return LookupResult::Empty };
        match self.names.find_constructor(self.types.canonical(ty).ty()) {
            Some(name) => self.lookup_local(record, name),
            None => LookupResult::Empty,
        }
    }

    /// The ctor-initializers of constructor `ctor` in initialization order
    /// (empty until set, or if it has none).
    pub fn ctor_inits(
        &self,
        ctor: DeclId,
    ) -> impl ExactSizeIterator<Item = &crate::decl::CtorInit> + '_ {
        self.decls.ctor_inits(ctor, &self.lists)
    }

    /// The ctor-initializer of constructor definition `ctor` in a
    /// template (the pattern), as written (spec/ast.md §8.6, WP-3026):
    /// `None` for a constructor that is no pattern (its resolved list is
    /// [`Ast::ctor_inits`]) and for a pattern without mem-initializers.
    pub fn pattern_mem_inits(&self, ctor: DeclId) -> Option<&crate::templates::PatternMemInits> {
        self.templates.pattern_mem_inits.get(ctor)
    }

    // -- instantiation accounting (§13 Q6) -----------------------------

    /// Starts an instantiation. Nested calls nest; the outermost
    /// `begin`/`end` pair adds the growth of the AST node arenas to the
    /// `instantiation.retained` memory row.
    pub fn begin_instantiation(&mut self) {
        if self.inst.depth == 0 {
            self.inst.start = self.node_live_bytes();
            self.written_refs.begin_inst_decls(self.decls.len());
        }
        self.inst.depth += 1;
    }

    /// Ends the instantiation started by the matching
    /// [`Ast::begin_instantiation`].
    ///
    /// # Panics
    /// Without a matching `begin_instantiation`.
    pub fn end_instantiation(&mut self) {
        assert!(self.inst.depth > 0, "end_instantiation without begin_instantiation");
        self.inst.depth -= 1;
        if self.inst.depth == 0 {
            self.inst.retained += self.node_live_bytes().saturating_sub(self.inst.start);
            self.written_refs.end_inst_decls(self.decls.len());
        }
        self.inst.count += 1;
    }

    /// Live bytes of the arenas instantiation appends to (declarations,
    /// expressions, statements, attributes, lists, lookup, redeclaration
    /// groups). Types and constants interned during an instantiation are
    /// shared and not attributed to it.
    pub fn node_live_bytes(&self) -> u64 {
        self.decls.live_bytes()
            + self.exprs.live_bytes()
            + self.stmts.live_bytes()
            + self.attrs.live_bytes()
            + self.annots.live_bytes()
            + self.lists.live_bytes()
            + self.lookup.live_bytes()
            + self.redecls.live_bytes()
    }

    /// The number of instantiations ended so far (every
    /// [`Ast::end_instantiation`]).
    pub fn instantiation_count(&self) -> u64 {
        self.inst.count
    }

    /// The number of declaration, expression and statement nodes (the
    /// instantiation report's `nodes`, sema-templates.md §11.3).
    pub fn node_count(&self) -> u64 {
        (self.decls.len() + self.exprs.len() + self.stmts.len()) as u64
    }

    /// The identifier interner shared with the lexer and preprocessor.
    pub fn symbols(&self) -> &Interner {
        &self.symbols
    }

    /// The written-reference table's position now, for a declaration's
    /// claim on the names parsed after it (§18.3).
    pub fn written_ref_mark(&self) -> crate::written_refs::RefMark {
        self.written_refs.mark(self.decls.len())
    }

    /// The source extents of declaration `d` as written (§19), when it
    /// was parsed with the declaration-extent table on. A template
    /// shares its pattern's; implicit declarations and instantiations
    /// have none.
    pub fn decl_extent(&self, d: DeclId) -> Option<&crate::decl_extents::DeclExtent> {
        self.decl_extents.get(d)
    }

    /// The `inline` keyword written on namespace opening `d` (§19.4,
    /// WP-3850), when it was parsed with the declaration-extent table on:
    /// per opening, so `None` for an extension that omits it although the
    /// namespace is inline ([`crate::decl::NamespaceData::is_inline`]).
    pub fn written_inline(&self, d: DeclId) -> Option<kiln_source::Loc> {
        self.decl_extents.written_inline(d)
    }

    /// The namespace-definition record of opening `d` (§19.4, WP-3875),
    /// or `None` when `d` is not a recorded namespace opening or the
    /// declaration-extent table is off.
    pub fn namespace_def(&self, d: DeclId) -> Option<crate::decl_extents::NamespaceDef> {
        self.decl_extents.namespace_def(self, d)
    }

    /// Every recorded namespace-definition opening in declaration order
    /// (§19.4, WP-3875); empty when the declaration-extent table is off.
    pub fn namespace_defs(&self) -> crate::decl_extents::NamespaceDefs<'_> {
        self.decl_extents.namespace_defs(self)
    }

    /// The smallest contiguous byte range in one source file covering
    /// declaration `d`'s text, including whole outermost macro invocations
    /// (§19.10, WP-3875).
    pub fn decl_file_range(
        &self,
        d: DeclId,
        sm: &kiln_source::SourceManager,
    ) -> Result<crate::decl_extents::FileRange, crate::decl_extents::FileRangeError> {
        self.decl_extents.decl_file_range(d, sm)
    }

    /// The memory report of every arena (spec/ast.md §2.3), the
    /// redeclaration index's change journals (`journal.*`), plus the
    /// derived `instantiation.retained` row (count = instantiations, bytes
    /// = node-arena growth inside outermost instantiations; excluded from
    /// [`MemReport::live_bytes`] as it is a subset of the other rows).
    pub fn memory(&self) -> MemReport {
        let mut r = MemReport::new();
        r.extend_prefixed("types", self.types.heap_bytes());
        r.extend_prefixed("decls", self.decls.heap_bytes());
        r.extend_prefixed("exprs", self.exprs.heap_bytes());
        r.extend_prefixed("stmts", self.stmts.heap_bytes());
        r.extend_prefixed("attrs", self.attrs.heap_bytes());
        r.extend_prefixed("annots", self.annots.heap_bytes());
        r.extend_prefixed("lists", self.lists.heap_bytes());
        r.extend_prefixed("strings", self.strings.heap_bytes());
        r.extend_prefixed("names", self.names.heap_bytes());
        r.extend_prefixed("lookup", self.lookup.heap_bytes());
        r.extend_prefixed("redecls", self.redecls.heap_bytes());
        r.extend_prefixed("templates", self.templates.heap_bytes());
        r.extend_prefixed("consts", self.consts.heap_bytes());
        r.extend_prefixed("reflections", self.reflections.heap_bytes());
        r.extend_prefixed("lexical_lists", self.lexical_lists.mem());
        r.extend_prefixed("layouts", self.layouts.heap_bytes());
        r.extend_prefixed("virtuals", self.virtuals.heap_bytes());
        r.extend_prefixed("vtables", self.vtables.heap_bytes());
        // The change journals of sema's redeclaration index (WP-658,
        // spec/sema.md §3): bookkeeping, not nodes, so outside the
        // per-instantiation node meter.
        r.push(self.lookup.journal.mem_row("journal.lookup"));
        r.push(self.decls.ty_journal.mem_row("journal.decl_types"));
        r.push(self.redecls.journal.mem_row("journal.redecls"));
        if let Some(row) = self.written_refs.mem_row() {
            r.push(row);
        }
        if let Some(row) = self.written_refs.subst_mem_row() {
            r.push(row);
        }
        if let Some(row) = self.written_refs.formed_mem_row() {
            r.push(row);
        }
        if let Some(row) = self.written_refs.pseudo_dtor_mem_row() {
            r.push(row);
        }
        if let Some(row) = self.written_refs.candidates_mem_row() {
            r.push(row);
        }
        if let Some(row) = self.written_refs.template_ids_mem_row() {
            r.push(row);
        }
        if let Some(row) = self.written_refs.marks_mem_row() {
            r.push(row);
        }
        for row in self.written_refs.roots_mem_rows().into_iter().flatten() {
            r.push(row);
        }
        for row in self.written_refs.subst_account_mem_rows().into_iter().flatten() {
            r.push(row);
        }
        if let Some(row) = self.decl_extents.mem_row() {
            r.push(row);
        }
        if let Some(row) = self.clause_extents.mem_row() {
            r.push(row);
        }
        if let Some(row) = self.fn_names.mem_row() {
            r.push(row);
        }
        if let Some(row) = self.builtin_literals.mem_row() {
            r.push(row);
        }
        for row in self.static_init_records.mem_rows() {
            r.push(row);
        }
        r.push(MemRow::new(
            "instantiation.retained",
            self.inst.count,
            self.inst.retained,
            self.inst.retained,
        ));
        r
    }
}

impl Ast {
    /// The maker of the string object that the frozen pointer `v` points
    /// into, with the object's origin (spec/ast.md §5.8.1): `None` when `v`
    /// is no pointer into a string object, or into one the source spells
    /// (a `StringLiteral` of the program, or a predefined `__func__`).
    ///
    /// Every pointer to a string kiln makes leads to one maker: a
    /// source-location use of one role evaluated in one declaration, a
    /// reflection, or a contract site.
    pub fn string_maker_of(&self, v: ConstValueId) -> Option<(crate::expr::StringMaker, ExprId)> {
        match self.consts.scalar(v)? {
            crate::consts::Scalar::Pointer {
                base: crate::consts::PtrBase::StringLit { origin, .. },
                ..
            } => self.exprs.string_maker(origin).map(|m| (m, origin)),
            _ => None,
        }
    }

    /// Number of concatenated string-literal tokens of `e` (clang's
    /// `StringLiteral::getNumConcatenated`; spec/ast.md §5.3, WP-3716).
    /// Returns `1` for a single-token `StringLiteral`, `k >= 2` for a
    /// concatenation of `k` tokens, and `0` for any non-`StringLiteral`.
    pub fn string_token_count(&self, e: ExprId) -> u32 {
        self.exprs.string_token_count(e, &self.lists)
    }

    /// The `index`-th string-literal token location of `e` (0-based, source
    /// order; clang's `StringLiteral::getStrTokenLoc(index)`, spec/ast.md
    /// §5.3, WP-3716). Returns `None` if `e` is not a `StringLiteral` or
    /// `index >= self.string_token_count(e)`.
    pub fn string_token_loc(&self, e: ExprId, index: u32) -> Option<kiln_source::Loc> {
        self.exprs.string_token_loc(e, &self.lists, index)
    }

    /// Source-order locations of every string-literal token of `e` (clang's
    /// `getStrTokenLoc(0..getNumConcatenated())`; spec/ast.md §5.3, WP-3716).
    /// Empty for any non-`StringLiteral`.
    pub fn string_token_locs(&self, e: ExprId) -> crate::expr::StringTokenLocs<'_> {
        self.exprs.string_token_locs(e, &self.lists)
    }
}

/// While alive, the debug-only trait read-set audit (spec/ast.md
/// §18.14.11, WP-5055) does not log the classes whose definitions are
/// looked up: for bookkeeping that reads no class contents the trait's
/// answer depends on. Zero-sized; a no-op in release builds.
#[must_use]
#[derive(Debug)]
pub struct AuditQuiet(());

/// Opens an [`AuditQuiet`] section, closed when the guard drops.
#[inline]
pub fn audit_quiet() -> AuditQuiet {
    #[cfg(debug_assertions)]
    crate::trait_read_audit::quiet(true);
    AuditQuiet(())
}

impl Drop for AuditQuiet {
    #[inline]
    fn drop(&mut self) {
        #[cfg(debug_assertions)]
        crate::trait_read_audit::quiet(false);
    }
}

#[cfg(test)]
mod in_failed_substitution_tests {
    use std::sync::Arc;

    use kiln_source::Loc;
    use kiln_source::symbol::Interner;

    use crate::Ast;
    use crate::builder::DeclHead;
    use crate::decl::{DeclFlags, DeclKind, FnSpec, SubstFailedKind, TagKind, VarSpec};
    use crate::ids::QualType;
    use crate::names::DeclName;
    use crate::types::TypeContext;

    fn make_fn(ast: &mut Ast, ctx: crate::DeclId, name: &str) -> crate::DeclId {
        let sym = ast.symbols.intern(name);
        let head = DeclHead::new(ctx, DeclName::ident(sym), Loc::INVALID);
        ast.builder().function(head, DeclKind::Function, QualType::ERROR, FnSpec::new(), None)
    }

    fn make_var(ast: &mut Ast, ctx: crate::DeclId, name: &str) -> crate::DeclId {
        let sym = ast.symbols.intern(name);
        let head = DeclHead::new(ctx, DeclName::ident(sym), Loc::INVALID);
        ast.builder().var(head, QualType::INT, VarSpec::new(), None)
    }

    fn make_record(ast: &mut Ast, ctx: crate::DeclId, name: &str) -> crate::DeclId {
        let sym = ast.symbols.intern(name);
        let head = DeclHead::new(ctx, DeclName::ident(sym), Loc::INVALID);
        ast.builder().record(head, TagKind::Struct, None)
    }

    fn mark(ast: &mut Ast, d: crate::DeclId, kind: SubstFailedKind) {
        ast.decls.set_flags(d, DeclFlags::INVALID);
        ast.decls.set_subst_failed(d, kind);
    }

    #[test]
    fn narrows_to_no_entity_kinds_and_walks_past_kinds_4_and_6() {
        let mut ast = Ast::new(Arc::new(Interner::new()), TypeContext::default());
        let tu = ast.tu;

        // Direct self-marks: {1, 2, 3, 5} -> true; {4, 6} -> false.
        for k in SubstFailedKind::ALL {
            let d = make_fn(&mut ast, tu, "self_k");
            mark(&mut ast, d, k);
            let want = matches!(
                k,
                SubstFailedKind::FunctionSignature
                    | SubstFailedKind::ExplicitSpecifier
                    | SubstFailedKind::VariablePartialAmbiguity
                    | SubstFailedKind::LocalOfFailedSignature
            );
            assert_eq!(ast.in_failed_substitution(d), want, "self-mark {k:?}");
        }

        // Descendant solely under kind 4 or kind 6 -> false.
        let k4_only = make_record(&mut ast, tu, "K4");
        mark(&mut ast, k4_only, SubstFailedKind::ClassPartialAmbiguity);
        let under_k4 = make_var(&mut ast, k4_only, "v4");
        assert!(!ast.in_failed_substitution(k4_only));
        assert!(!ast.in_failed_substitution(under_k4));

        let k6_only = make_record(&mut ast, tu, "K6");
        mark(&mut ast, k6_only, SubstFailedKind::OtherTrapped);
        let under_k6 = make_var(&mut ast, k6_only, "v6");
        assert!(!ast.in_failed_substitution(k6_only));
        assert!(!ast.in_failed_substitution(under_k6));

        // Descendant under kind 1 THROUGH a kind 6 (or kind 4) link on the chain -> true.
        let k1_root = make_fn(&mut ast, tu, "failed_fn");
        mark(&mut ast, k1_root, SubstFailedKind::FunctionSignature);

        let k6_mid = make_record(&mut ast, k1_root, "K6Mid");
        mark(&mut ast, k6_mid, SubstFailedKind::OtherTrapped);
        let child_via_k6 = make_var(&mut ast, k6_mid, "child6");
        assert!(ast.in_failed_substitution(k6_mid));
        assert!(ast.in_failed_substitution(child_via_k6));

        let k4_mid = make_record(&mut ast, k1_root, "K4Mid");
        mark(&mut ast, k4_mid, SubstFailedKind::ClassPartialAmbiguity);
        let child_via_k4 = make_var(&mut ast, k4_mid, "child4");
        assert!(ast.in_failed_substitution(k4_mid));
        assert!(ast.in_failed_substitution(child_via_k4));
    }
}
