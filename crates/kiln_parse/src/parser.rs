//! The parser state, token access and error recovery (spec/parse.md §3).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use kiln_ast::decl::DeclKind;
use kiln_ast::types::{TypeView, UnaryTransformKind};
use kiln_ast::written_refs::RefQualifier;
use kiln_ast::{AttrId, DeclId, ExprId, NnsId, QualType};
use kiln_diag::{Diag, DiagId};
use kiln_lex::literal::LiteralOptions;
use kiln_lex::{LexOptions, Punct, Std, TokFlags, TokKind, Token};
use kiln_sema::using::Qualifier;
use kiln_sema::{NameClass, Sema};
use kiln_source::symbol::Symbol;
use kiln_source::{Loc, SourceManager, Span};

use crate::class::LateClass;
use crate::keywords::{Keywords, Kw};
use crate::tentative::TypeIdContext;

use crate::tokens::TokenSource;

/// How many classified names [`Parser::note_classified`] keeps.
const CLASSIFIED_NAMES: usize = 8;

/// The result of parsing an expression: `None` when a syntax error was
/// reported (clang's invalid `ExprResult`); the caller recovers by
/// skipping. Semantic errors produce an error expression instead.
pub type PExpr = Option<ExprId>;

/// Whether a dependent qualified name in the parameter-declaration being
/// parsed is implicitly a type ([temp.res.general]/4).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum ParamTypename {
    /// It is (a member, friend, qualified or lambda declarator, ...).
    Implicit,
    /// It is not: a missing `typename` is diagnosed.
    Required,
    /// It was not, and a missing `typename` was diagnosed: the function
    /// declaration is invalid (clang), so a later out-of-line definition
    /// does not match it.
    Missing,
}

/// The bracket kinds whose nesting [`Parser::bump`] tracks.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Bracket {
    Paren = 0,
    Square = 1,
    Brace = 2,
}

/// A saved token buffer being re-parsed (spec/parse.md §2.4): while one
/// is active, [`Parser::tok_at`] and [`Parser::bump`] read its tokens
/// (indices from 0) and then an `Eof` sentinel, and the state of the
/// interrupted stream is restored by [`Parser::end_replay`].
///
/// An `inject` frame instead holds tokens inserted before the current
/// one (clang's `EnterToken`, [`Parser::inject_semi`]): after them the
/// interrupted stream continues, and the frame pops itself once they are
/// consumed.
struct Replay {
    toks: Vec<Token>,
    /// Deferred events saved with `toks`, keyed by local token index in `toks`
    /// (`toks.len()` precedes the `eof` sentinel).
    events: std::collections::VecDeque<(usize, crate::tokens::Event)>,
    eof: Token,
    pos: usize,
    cur: Token,
    prev_hi: Loc,
    prev_lo: Loc,
    depth: [u32; 3],
    /// The interrupted stream's `greater_is_op` and `greater_off_depth`.
    greater: (bool, u32),
    inject: bool,
}

/// A recursive-descent parser over the preprocessor's token stream,
/// driving [`Sema`].
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent parse-state flags, as clang's Parser"
)]
pub struct Parser<'a, 'sm> {
    /// Semantic analysis.
    pub(crate) s: Sema<'a, 'sm>,
    /// The sources (for literal spellings and diagnostics).
    pub(crate) sm: &'sm SourceManager,
    /// The token stream; lookahead (`&self`) fills its window lazily.
    src: RefCell<TokenSource<'a, 'sm>>,
    /// The token at `pos`.
    cur: Token,
    /// The end of the token before `pos`.
    prev_hi: Loc,
    /// The start of the token before `pos`.
    prev_lo: Loc,
    pos: usize,
    /// The start of the last `__attribute__((...))`'s closing `)`, or
    /// `Loc::INVALID` (a member declarator's end, clang `SetRangeEnd`).
    pub(crate) gnu_attr_end: Loc,
    /// The GNU declaration attributes of the last ptr-operator's
    /// attribute positions (`int *__attribute__((may_alias)) p`): clang
    /// applies them to the declaration (`ProcessDeclAttributes` walks the
    /// declarator chunks).
    pub(crate) chunk_decl_attrs: Vec<AttrId>,
    /// The last run of adjacent `[[...]]` specifiers: the start of the
    /// token before it and of its final `]` (a declarator's end excludes
    /// them, clang `ParseFunctionDeclarator`).
    pub(crate) cxx11_attr_run: (Loc, Loc),
    /// Open `(`, `[`, `{` consumed and not yet closed (clang's
    /// `ParenCount`/`BracketCount`/`BraceCount`).
    depth: [u32; 3],
    pub(crate) kw: Keywords,
    pub(crate) lex_opts: LexOptions,
    pub(crate) lit_opts: LiteralOptions,
    pub(crate) std: Std,
    /// Active token replays, innermost last.
    replay: Vec<Replay>,
    /// Module state, once modules are active (spec/modules.md).
    pub(crate) mods: Option<Box<crate::modules::ParseModules>>,
    /// The classes being defined whose complete-class contexts are saved
    /// for replay (clang's `ParsingClassStack`), innermost last.
    pub(crate) late: Vec<LateClass>,
    /// The saved default arguments and *noexcept-specifier* of the member
    /// function declarator being parsed, taken by the member-declaration.
    pub(crate) late_fn: crate::class::LateFnParts,
    /// The deprecation delay level of the member-declaration being
    /// parsed, closed by its first declarator ([`Sema::begin_delayed_deprecation`]).
    pub(crate) member_depr: Option<usize>,
    /// Declaration-entry/exit ambient-state log recorded when §19 declaration
    /// extents are enabled (WP-3994, Rule A-sample; transient, never snapshotted).
    pub(crate) ambient_log: kiln_sema::AmbientLog,
    /// Last sampled `Sema::ambient_epoch()` for O(1) Rule A-sample fast path.
    pub(crate) ambient_last_epoch: u64,
    /// Snapshot index in `ambient_log.snapshots` for `ambient_last_epoch`.
    pub(crate) ambient_last_snap: u32,
    /// Open declaration-entry samples `(begin_loc, entry_epoch, entry_snap)`
    /// pushed at declaration entry and consumed by `ext_finish`.
    pub(crate) ambient_lead_stack: Vec<(Loc, u64, u32)>,
    /// `ORDERED` pragmas (`#pragma weak`, `#pragma redefine_extname`) recorded
    /// in TU order when §19 declaration extents are enabled (WP-3994; transient,
    /// never snapshotted).
    pub(crate) ordered_pragmas: Vec<kiln_sema::OrderedPragmaEvent>,
    /// Macro-expanded token digest per `#pragma clang attribute` entry keyed by
    /// `entry.name_loc` (WP-3994; transient, never snapshotted).
    pub(crate) attr_pragma_entry_digests: HashMap<Loc, u128>,
    /// The `act_on_*` calls the class parser made, in order (for the
    /// sequence tests of spec/sema-class.md §2.1).
    #[cfg(test)]
    pub(crate) trace: Vec<String>,
    /// The next statement parsed is directly in a statement expression's
    /// compound statement (clang's `ParsedStmtContext::InStmtExpr`); taken
    /// by `parse_statement`, passed on through labels.
    pub(crate) in_stmt_expr: bool,
    /// The expression being parsed is invalid as clang's `ExprError`
    /// though the parser goes on past it: a call whose `)` is missing
    /// after a delayed typo (clang's `ParsePostfixExpressionSuffix` sets
    /// `LHS = ExprError()`). An expression statement then skips to its
    /// `;` with no "expected ';'" (`parse_expression_statement`).
    pub(crate) expr_invalid: bool,
    /// The written-reference table (spec/ast.md §18): the expression or
    /// member name the innermost id-expression or member access being
    /// parsed consumed, with its qualifier link and the `~` of a
    /// destructor name (`Loc::INVALID` for any other), recorded once the
    /// expression is built ([`crate::written_refs`]). The name is measured
    /// when it is noted, before its template arguments or the rest of the
    /// expression ([`kiln_sema::Sema::measure_written_name`], WP-4973).
    pub(crate) wname: Option<(kiln_sema::MeasuredName, RefQualifier, Loc)>,
    /// The role of [`Parser::wname`] when it is not the site's own: a
    /// member named after `.template` is a template name (§18.4).
    pub(crate) wname_role: Option<kiln_ast::written_refs::RefRole>,
    /// Selection attempts raised by the current member-access sema call
    /// (never by parsing qualifiers or template arguments), attached to the
    /// member's recorded `WrittenRef` in `with_written_name`.
    pub(crate) wname_attempts: kiln_sema::AttemptBuf,
    /// Template-id recognition record committed while parsing the current
    /// [`Parser::wname`], linked to its `WrittenRef` in `with_written_name`
    /// (§18.18).
    pub(crate) wname_tid: Option<kiln_ast::written_refs::TemplateIdRecognitionId>,
    /// The last qualifier component written before the `::~` of the
    /// destructor name being parsed (spec/ast.md §18.11.1), for the link
    /// `with_written_name` gives the pseudo-destructor it built.
    pub(crate) wname_dtor_qual: RefQualifier,
    /// The qualifier link the last nested-name-specifier parsed leaves
    /// for the name after it (its last component's entry).
    pub(crate) nns_link: RefQualifier,
    /// The name of the last component of the last nested-name-specifier
    /// parsed (`C` of `A<int>::C<U>::`; clang 19's
    /// `getLastQualifierNameLoc`), invalid when it had none.
    pub(crate) nns_last_loc: Loc,
    /// The written-reference mark of the member declaration being
    /// parsed, claimed by its declarators (spec/ast.md §18.3).
    pub(crate) member_ref_mark: Option<kiln_ast::written_refs::RefMark>,
    /// The declaration the innermost template head's templated
    /// declaration declared last, when a simple-declaration: the holder of
    /// the head's names when no template owns the head's parameter list
    /// (a partial specialization, an out-of-line member of a class
    /// template; spec/ast.md §18.3).
    pub(crate) templated_decl: Option<DeclId>,
    /// The entry of the type or template name recorded last
    /// ([`Parser::note_type_name`]): the outermost name of the type just
    /// parsed, which a base-specifier or mem-initializer re-roles.
    pub(crate) last_tname: Option<kiln_ast::written_refs::WrittenRefId>,
    /// The first token of the declaration about to be parsed, noted by
    /// the construct that starts it (spec/ast.md §19; [`crate::extents`]).
    pub(crate) ext_lead: Option<Loc>,
    /// The qualifier start of the class-head-name being parsed, for the
    /// template-id tag it continues into ([`crate::extents`]).
    pub(crate) ext_tag_qual: Loc,
    /// The written-reference link of that qualifier (spec/ast.md §18.4).
    pub(crate) tag_link: RefQualifier,
    /// Whether that tag's head attributes so far read a missed class
    /// (`kiln_sema::PartRead::TagHead`).
    pub(crate) tag_head_missed: bool,
    /// The written-reference mark taken before that qualifier.
    pub(crate) tag_mark: Option<kiln_ast::written_refs::RefMark>,
    /// The `template` keyword consumed before a class-template-id tag
    /// (`struct A<int>::template Inner<int>`).
    pub(crate) tag_template_kw: Option<Span>,
    /// The template parameter the last template-parameter parsed
    /// declared (spec/ast.md §19).
    pub(crate) ext_tparam: Option<DeclId>,
    /// The `(` of a C-style cast's parenthesized operand, `(T)(a, b)`:
    /// clang parses it as a `ParenListExpr` whose commas are built at
    /// the `(` (`MaybeConvertParenListExprToParenExpr`).
    pub(crate) cast_paren_list: Option<Loc>,
    /// The innermost parenthesized expression being parsed that is a
    /// call's callee, `(e)(args)` or `((e))(args)`: the token index of
    /// its first inner token and of its `)`. A function template-id that
    /// is the whole of it stays an overload set for the call to resolve
    /// ([`Parser::template_id_is_callee`]).
    pub(crate) paren_callee: Option<(usize, usize, bool)>,
    /// The `(` of a C-style cast's parenthesized operand for the next
    /// [`Parser::parse_rhs`] (taken at its entry): its top-level commas
    /// are [`Parser::parse_paren_list_rest`]'s.
    pub(crate) comma_loc: Option<Loc>,
    /// Nesting depth of active `parse_template_arg_list_in` calls; asserted
    /// positive in `parse_template_argument` so every parsed list is recorded.
    pub(crate) template_arg_list_depth: u32,
    /// False while parsing a template argument: a `>` or `>>` ends the
    /// argument instead of being an operator ([temp.names]/4, clang's
    /// `GreaterThanIsOperator`). Brackets restore it: see
    /// [`Parser::greater_ends_arg`].
    pub(crate) greater_is_op: bool,
    /// The total bracket depth where `greater_is_op` was last turned off:
    /// a `>` nested in a bracket opened since is an operator again.
    pub(crate) greater_off_depth: u32,
    /// The parameter-declaration being parsed declares a type with an
    /// unexpanded pack (or `auto`): a `...` before its `)` belongs to the
    /// declarator, not the parameter list ([dcl.fct]/14).
    pub(crate) pack_hint: bool,
    /// The token position just past the last unary `&`: an id-expression
    /// starting there is the operand of `&` (clang's `isAddressOfOperand`).
    pub(crate) addr_operand_at: Option<usize>,
    /// C: the `__builtin_offsetof` whose type-id is being parsed, until a
    /// tag is defined in it ([`Sema::c_type_defined_in_offsetof`]).
    pub(crate) offsetof_at: Option<Loc>,
    /// The declarator being parsed is a handler's exception-declaration,
    /// whose direct declarator takes a misplaced `...` (clang
    /// `ParseDirectDeclarator` consumes one wherever a name may follow;
    /// sema rejects it). Taken by the first direct declarator.
    pub(crate) catch_declarator: bool,
    /// The decl-specifier-seq range of the member-declaration being
    /// parsed, for "expected member name" inside grouping parentheses
    /// (`S((int));`, clang's `ParseDirectDeclarator`).
    pub(crate) member_ds_range: Option<Span>,
    /// A handler's exception-declaration is being parsed (clang does not
    /// run `CheckExtraCXXDefaultArguments` on it, [dcl.fct.default]/3).
    pub(crate) in_exception_decl: bool,
    /// The type-constraint location of the constrained placeholder the
    /// last type-id contained (its decl-specifier's, or one in its
    /// trailing return types), for the enclosing declarator's
    /// [`Declarator::trailing_constraint`]; invalid when none.
    pub(crate) type_id_constraint: Loc,
    /// The type-id about to be parsed is a named cast's (clang builds it
    /// without `ActOnTypeName`: no ignored-`mode` warning).
    pub(crate) named_cast_type_id: bool,
    /// `Some` while `__builtin_has_attribute`'s type-id operand is
    /// parsed: the attributes of its decl-specifier-seq land here (GCC
    /// answers from them; WP-1667).
    pub(crate) type_id_attrs: Option<Vec<AttrId>>,
    /// The decl-specifier-seq of a parameter-declaration being parsed is
    /// not one where a dependent qualified name is implicitly a type
    /// ([temp.res.general]/4: a parameter of a function declared at
    /// namespace or block scope with an unqualified declarator-id), so a
    /// missing `typename` there is diagnosed.
    pub(crate) param_typename: ParamTypename,
    /// A base-specifier's or mem-initializer's class name is being parsed:
    /// a dependent qualified name there has always been a type, so no
    /// pre-C++20 implicit-`typename` warning is given.
    pub(crate) base_type_name: bool,
    /// Specifically a base-specifier's class-name (not a mem-initializer):
    /// lookup is type-only ([class.derived.general]/2).
    pub(crate) base_specifier: bool,
    /// The parameter-declaration whose decl-specifier-seq is being parsed
    /// is the first of a declarator clang disambiguates tentatively
    /// (`Some(true)`) or another one (`Some(false)`); `None` outside one.
    /// Selects clang's recovery for an unqualified `typename T`
    /// (spec/parse.md, typename-specifiers).
    pub(crate) param_recovery: Option<bool>,
    /// The [`kiln_sema::TagSite`] of the next decl-specifier-seq, when its
    /// caller knows more than its [`kiln_sema::DeclaratorContext`] (a
    /// non-type template parameter, `sizeof`, a template argument, an
    /// alias-declaration...): taken by
    /// [`Parser::parse_decl_specifiers_from`], so nested ones get their own
    /// (spec/sema.md §4.4.1).
    pub(crate) next_tag_site: Option<kiln_sema::TagSite>,
    /// Whether the parser is reading a type-alias template's type-id.
    pub(crate) parsing_alias_template_rhs: bool,
    /// Set when an unqualified `typename` ended a parameter's
    /// decl-specifier-seq without consuming its name: the parameter list
    /// stops there (clang's "expected ')'").
    pub(crate) param_abort: bool,
    /// Set when `typename identifier` failed (no qualifier) and the
    /// identifier names no type: the identifier is left unconsumed and
    /// the decl-specifier-seq ends there (clang's `DoneWithDeclSpec`).
    pub(crate) typename_failed: bool,
    /// The name and end of the last `typename T...[i]` whose pack index
    /// was consumed after "expected a qualified name after 'typename'".
    pub(crate) typename_pack_index: Option<(Loc, Loc)>,
    /// The first type-specifier of the last type-id parsed (after its
    /// attributes and cv-qualifiers): an alias-declaration's substituted
    /// type reports there (clang's `TypeLoc` begin).
    pub(crate) type_id_spec_loc: Loc,
    /// Memoized [`Parser::skip_template_args`] results (spec/parse.md
    /// §2.5): parsing `A<B<C<...>>>` scans each nested list once, not
    /// once per enclosing level.
    targs_memo: RefCell<TemplateArgsMemo>,
    /// The latest names the declaration/type-id scan
    /// classified as values (clang's `TryAnnotateName` from
    /// `isCXXDeclarationSpecifier`: a statement start, a parenthesized
    /// type-id candidate, a template argument), by token location, at
    /// most [`CLASSIFIED_NAMES`]. This lets sema diagnose a classified
    /// call even when lookup found only an invalid function
    /// ([`Parser::was_classified`]).
    classified: RefCell<Vec<Loc>>,
    /// Set when the stack guard tripped (spec/sema-templates.md P4 (c)):
    /// every token read from then on is this `Eof`, so every rule
    /// unwinds.
    halt: Cell<Option<Token>>,
    /// What a fatal error stopped, decided at the end of the unit
    /// ([`crate::ParsedTu::stop`], WP-5444).
    pub(crate) unit_stop: Option<crate::UnitStop>,
    /// The parsed `decltype ( expression )` whose `::` is the current
    /// token: the first component of a nested-name-specifier (WP-119,
    /// clang's `annot_decltype`). Cleared by every [`Parser::bump`].
    decltype_scope: Option<DecltypeScope>,
    /// Pre-annotated template/decltype qualifiers at lookahead token positions
    /// ahead of `self.pos` ([`Parser::annotate_scope_at`], WP-4149), promoted
    /// to [`Parser::decltype_scope`] when `self.pos` reaches their start token.
    annotated_scopes: Vec<AnnotatedScope>,
    /// Written-reference and token-less ranges of pre-annotated scopes promoted
    /// during a declaration, claimed by the enclosing parameter in
    /// `parse_param_clause` (WP-4149).
    pub(crate) promoted_wrefs: Vec<PromotedWrefs>,
    /// The access delay level a template head opened for the
    /// declaration after it ([class.access]/7), taken by
    /// `parse_simple_declaration`.
    pub(crate) template_delay_level: Option<usize>,
    /// The kind of template declaration whose declaration is parsed
    /// next, taken by `parse_simple_declaration` and
    /// `parse_member_declaration`: a later declarator is "a template
    /// declaration can only declare a single entity" ([temp.pre]/5).
    pub(crate) template_decl_kind: Option<crate::templ::TemplateDeclKind>,
    /// With declaration extents on, where each attribute parsed inside the
    /// current explicit instantiation ends (the end of its last token), so
    /// the instantiation's row records its attributes as written
    /// (spec/ast.md §19.2; WP-2541). Cleared at every explicit
    /// instantiation's end, so it holds one declaration's attributes only.
    pub(crate) attr_ends: Vec<(AttrId, Loc)>,
    /// Count attribute specifiers even if parsing drops every item and
    /// clause extents are disabled. Only differences within a declaration
    /// matter, so tentative parsing can only make the proof conservative.
    pub(crate) attr_serial: u64,
    /// Count written attributes other than `visibility` and `format`, including
    /// dropped, ignored, `__declspec`, `alignas`, and malformed attribute lists.
    pub(crate) other_attr_serial: u64,
    /// The leading attribute-specifier-seq of a statement, parsed before
    /// it is known to be a declaration: the declaration's decl-specifiers
    /// take it ([dcl.pre]/5, [dcl.attr.grammar]/5).
    pub(crate) stmt_attrs: Vec<AttrId>,
    /// The attributes `parse_decl_specifiers` starts its seq with (a
    /// declaration statement's leading ones).
    pub(crate) lead_decl_attrs: Vec<AttrId>,
    /// Whether leading attributes parsed before `parse_decl_specifiers`
    /// contained any attribute syntax / any attribute outside `{visibility, format}`.
    pub(crate) lead_decl_had_attrs: bool,
    pub(crate) lead_decl_other_attrs: bool,
    /// Where `stmt_attrs` / `lead_decl_attrs` start (`[[` or `alignas`).
    pub(crate) stmt_attrs_loc: Option<Loc>,
    /// Pending loop-hint pragmas, by the location of the token starting
    /// the statement they apply to (spec/parse.md §2.3).
    pub(crate) loop_hints: Vec<(Loc, Vec<crate::tokens::LoopHintInfo>)>,
    /// The FP pragmas not yet taken, keyed by the token they precede
    /// (spec/parse.md §2.3).
    pub(crate) fp_pragmas: Vec<(Loc, crate::tokens::FpPragma)>,
    /// Queued `#pragma unused(...)` pragmas, keyed by the token they precede
    /// (so delayed member function bodies apply them in the method's scope
    /// rather than during class-body capture; WP-4111).
    pub(crate) unused_pragmas: Vec<UnusedPragma>,
    /// A scope of the function body being parsed is FP-constrained: the
    /// function is `strictfp` (`Parser::fn_body_fp`, WP-1744).
    pub(crate) fp_intrin: bool,
    /// Nesting depth inside declaration-order exempt regions (class bodies,
    /// delayed complete-class contexts, named enumerations' enum-bases, and
    /// functions' trailing requires-clauses; spec/ast.md §4.6, WP-4760).
    pub(crate) decl_order_exempt_depth: u32,
}

/// A queued `#pragma unused(...)` pragma or syntax diagnostic waiting for its
/// token `before` (WP-4111, WP-4162).
pub(crate) enum UnusedPragma {
    /// Valid `#pragma unused(id1, ...)` to apply at a TU or compound-statement
    /// position (and reject in invalid contexts).
    Apply { before: Loc, loc: Loc, idents: Vec<(Symbol, Loc)> },
    /// Syntax warning queued behind an earlier `Apply` at the same `before`
    /// token so warnings emit in Clang's source order.
    Diag { before: Loc, id: DiagId, loc: Loc, what: Option<&'static str> },
}

impl UnusedPragma {
    pub(crate) fn before(&self) -> Loc {
        match self {
            Self::Apply { before, .. } | Self::Diag { before, .. } => *before,
        }
    }
}

/// A `decltype(e)` parsed ahead as a nested-name-specifier
/// ([`Parser::annotate_decltype_scope`]).
#[derive(Clone, Copy, Debug)]
struct DecltypeScope {
    /// The replay depth and token index of the `::`.
    level: usize,
    pos: usize,
    /// The scope and specifier; `None` after an error (diagnosed).
    qual: Option<(DeclId, NnsId)>,
    /// The `decltype` keyword.
    loc: Loc,
    /// The written-reference link the scope leaves for the name after
    /// it (spec/ast.md §18.4): its last component's entry for a
    /// qualifier parsed ahead ([`Parser::annotate_template_scope`]) and
    /// the pack's for a pack-index-specifier, the specifier's first
    /// token after `decltype(e)::` or a splice
    /// ([`kiln_ast::written_refs::WrittenRefs::specifier_link`], WP-2828).
    link: RefQualifier,
}

/// Written-reference and token-less ranges of a pre-annotated lookahead scope
/// promoted during a parameter declaration (WP-4149).
#[derive(Clone, Copy, Debug)]
pub(crate) struct PromotedWrefs {
    wref: (u32, u32),
    tl: (u32, u32),
    decls: u32,
}

/// A template or `decltype(e)` qualifier parsed ahead at a lookahead position
/// `start..=cc` ([`Parser::annotate_scope_at`], WP-4149).
#[derive(Clone, Copy, Debug)]
struct AnnotatedScope {
    /// The replay depth where this scope was annotated.
    level: usize,
    /// First token index of the qualifier.
    start: usize,
    /// Token index of the trailing `::` (just before the final name).
    cc: usize,
    /// The resolved scope and specifier; `None` after an error (diagnosed).
    qual: Option<(DeclId, NnsId)>,
    /// Location of token `start`.
    loc: Loc,
    /// Written-reference qualifier link for the name after `::`.
    link: RefQualifier,
    /// Location of the last component name before `::`.
    nns_last_loc: Loc,
    /// Written-reference entries `[lo, hi)` recorded while parsing this scope.
    wref_range: (u32, u32),
    /// Token-less selection rows `[lo, hi)` recorded while parsing this scope.
    tl_range: (u32, u32),
    /// Number of declarations before this scope was parsed (for `claim_range`).
    decls_before: u32,
}

/// The lookahead scan memo: the template-argument scan by its `<` index
/// and the name scan by its first token's index → the scan's result,
/// valid while [`Sema::lookup_stamp`] is `stamp` (name classification
/// unchanged) and the token stream is unchanged (cleared when a replay
/// starts or ends and when [`Parser::split_greater`] rewrites a token).
#[derive(Default)]
struct TemplateArgsMemo {
    stamp: u64,
    map: kiln_source::fx::FxHashMap<usize, Option<(usize, bool)>>,
    /// [`Parser::scan_name_walk`]'s results (WP-919), at most
    /// [`NAME_MEMO_MAX`] of them.
    names: kiln_source::fx::FxHashMap<usize, Result<ScannedName, ScanStop>>,
}

/// The bound on the name-scan memo: it is emptied when full.
const NAME_MEMO_MAX: usize = 4096;

impl TemplateArgsMemo {
    /// Empties the memo unless its results are valid under `stamp`.
    fn refresh(&mut self, stamp: u64) {
        if self.stamp != stamp {
            self.stamp = stamp;
            self.map.clear();
            self.names.clear();
        }
    }

    /// The template-argument scans valid under `stamp`.
    fn valid_for(
        &mut self,
        stamp: u64,
    ) -> &mut kiln_source::fx::FxHashMap<usize, Option<(usize, bool)>> {
        self.refresh(stamp);
        &mut self.map
    }
}

impl std::fmt::Debug for Parser<'_, '_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parser").field("pos", &self.pos).finish_non_exhaustive()
    }
}

impl<'a, 'sm> Parser<'a, 'sm> {
    /// Hands Sema the preprocessor's attribute-macro history (for the
    /// `-Wimplicit-fallthrough` fix-it spelling) when it changed; called
    /// before a function or lambda body is finished.
    pub(crate) fn sync_attr_macros(&mut self) {
        let src = self.src.get_mut();
        let (generation, macros) = src.preprocessor().attr_macros();
        self.s.sync_attr_macros(generation, || {
            macros
                .iter()
                .map(|m| kiln_sema::AttrMacro {
                    name: m.name.clone(),
                    def: m.def,
                    end: m.end,
                    tokens: m.tokens.clone(),
                })
                .collect()
        });
    }

    /// A parser over `src`. `s`'s AST must use the preprocessor's
    /// interner.
    #[allow(clippy::too_many_lines, reason = "one initializer per field")]
    pub fn new(
        mut s: Sema<'a, 'sm>,
        mut src: TokenSource<'a, 'sm>,
        lit_opts: LiteralOptions,
    ) -> Self {
        let lex_opts = src.lex_options();
        s.lex_opts = Some(lex_opts);
        s.ast.placement_lex_options = Some(lex_opts);
        let std = lex_opts.std;
        let cxx11 = std >= Std::Cxx11;
        // `contract_assert` is a keyword from C++26 on, unless
        // `-fno-contracts` turned contracts off (spec/contracts.md §2).
        let cxx26 = std >= Std::Cxx26 && s.contracts != Some(false);
        let mut kw = Keywords::with_std(s.ast.symbols(), s.gnu, cxx11, cxx26, s.clang_compat);
        if !lit_opts.char8() {
            kw.remove(s.ast.symbols(), "char8_t");
        }
        if std < Std::Cxx20 {
            for k in crate::keywords::CXX20_KEYWORDS {
                kw.remove(s.ast.symbols(), k);
            }
        }
        if let Some(c) = lex_opts.c {
            kw.for_c(s.ast.symbols(), c, s.gnu);
        } else if !cxx11 {
            for k in crate::keywords::CXX11_KEYWORDS {
                kw.remove(s.ast.symbols(), k);
            }
        }
        // A restored snapshot's reverted trait keywords stay identifiers
        // (WP-1721).
        for &t in s.reverted_traits() {
            kw.revert_trait(t);
        }
        s.set_std(std);
        let sm = src.source_manager();
        let cur = src.get(0);
        let mut p = Parser {
            s,
            sm,
            src: RefCell::new(src),
            cur,
            prev_hi: Loc::INVALID,
            prev_lo: Loc::INVALID,
            pos: 0,
            gnu_attr_end: Loc::INVALID,
            chunk_decl_attrs: Vec::new(),
            cxx11_attr_run: (Loc::INVALID, Loc::INVALID),
            depth: [0; 3],
            kw,
            lex_opts,
            lit_opts,
            std,
            replay: Vec::new(),
            mods: None,
            late: Vec::new(),
            late_fn: crate::class::LateFnParts::default(),
            member_depr: None,
            #[cfg(test)]
            trace: Vec::new(),
            in_stmt_expr: false,
            expr_invalid: false,
            wname: None,
            wname_role: None,
            wname_attempts: kiln_sema::AttemptBuf::new(),
            wname_tid: None,
            wname_dtor_qual: RefQualifier::NONE,
            nns_link: RefQualifier::NONE,
            nns_last_loc: Loc::INVALID,
            member_ref_mark: None,
            templated_decl: None,
            last_tname: None,
            ext_lead: None,
            ext_tag_qual: Loc::INVALID,
            tag_link: RefQualifier::NONE,
            tag_head_missed: false,
            tag_mark: None,
            tag_template_kw: None,
            ext_tparam: None,
            cast_paren_list: None,
            paren_callee: None,
            comma_loc: None,
            template_arg_list_depth: 0,
            greater_is_op: true,
            greater_off_depth: 0,
            pack_hint: false,
            addr_operand_at: None,
            offsetof_at: None,
            catch_declarator: false,
            member_ds_range: None,
            in_exception_decl: false,
            type_id_constraint: Loc::INVALID,
            named_cast_type_id: false,
            type_id_attrs: None,
            param_typename: ParamTypename::Implicit,
            base_type_name: false,
            base_specifier: false,
            param_recovery: None,
            next_tag_site: None,
            parsing_alias_template_rhs: false,
            param_abort: false,
            typename_failed: false,
            typename_pack_index: None,
            type_id_spec_loc: Loc::INVALID,
            targs_memo: RefCell::new(TemplateArgsMemo::default()),
            classified: RefCell::new(Vec::new()),
            halt: Cell::new(None),
            unit_stop: None,
            decltype_scope: None,
            annotated_scopes: Vec::new(),
            promoted_wrefs: Vec::new(),
            template_delay_level: None,
            template_decl_kind: None,
            attr_ends: Vec::new(),
            attr_serial: 0,
            other_attr_serial: 0,
            stmt_attrs: Vec::new(),
            lead_decl_attrs: Vec::new(),
            lead_decl_had_attrs: false,
            lead_decl_other_attrs: false,
            stmt_attrs_loc: None,
            loop_hints: Vec::new(),
            fp_pragmas: Vec::new(),
            unused_pragmas: Vec::new(),
            fp_intrin: false,
            decl_order_exempt_depth: 0,
            ambient_log: kiln_sema::AmbientLog::default(),
            // Sentinel so the first `sample_ambient()` always captures Sema's
            // live ambient state (including non-default state restored from a
            // PCH snapshot where `Sema::ambient_epoch()` starts at 0).
            ambient_last_epoch: u64::MAX,
            ambient_last_snap: 0,
            ambient_lead_stack: Vec::new(),
            ordered_pragmas: Vec::new(),
            attr_pragma_entry_digests: HashMap::new(),
        };
        if p.src.get_mut().module_lines() {
            p.module_activate();
        }
        p.handle_events(0);
        p
    }

    /// Samples the current ambient state in O(1) when `Sema::ambient_epoch()`
    /// has not moved (Rule A-sample). Only computes `Ambient::portable()` when
    /// the epoch changed.
    #[inline]
    pub(crate) fn sample_ambient(&mut self) -> (u64, u32) {
        let ep = self.s.ambient_epoch();
        if ep != self.ambient_last_epoch {
            let snap = self.s.ambient_snapshot(&self.attr_pragma_entry_digests);
            let idx = if let Some(pos) = self.ambient_log.snapshots.iter().position(|s| s == &snap)
            {
                u32::try_from(pos).unwrap_or(u32::MAX)
            } else {
                let idx = u32::try_from(self.ambient_log.snapshots.len()).unwrap_or(u32::MAX);
                self.ambient_log.snapshots.push(snap);
                idx
            };
            self.ambient_last_epoch = ep;
            self.ambient_last_snap = idx;
        }
        (self.ambient_last_epoch, self.ambient_last_snap)
    }

    /// Records the ambient state at declaration entry token `begin` when §19
    /// declaration extents are enabled.
    #[inline]
    pub(crate) fn note_ambient_entry(&mut self, begin: Loc) {
        if !self.ext_on() || !begin.is_valid() {
            return;
        }
        let (ep, snap) = self.sample_ambient();
        self.ambient_lead_stack.push((begin, ep, snap));
        self.s.push_decl_read_scope(begin);
    }

    /// Refreshes the innermost pending `ext_lead` ambient sample after
    /// declaration-leading file-scope FP pragmas are applied.
    #[inline]
    pub(crate) fn refresh_ext_lead_ambient(&mut self) {
        if !self.ext_on() {
            return;
        }
        if let Some(lead) = self.ext_lead {
            let (ep, snap) = self.sample_ambient();
            if let Some(entry) = self.ambient_lead_stack.iter_mut().rev().find(|e| e.0 == lead) {
                entry.1 = ep;
                entry.2 = snap;
            }
        }
    }

    /// Completes Rule A-sample / Rule A-inert recording for `decls` whose
    /// declaration began at `begin`. Always closes the matching reader scope
    /// (even when `decls` is empty) so no `DeclScope` frame leaks.
    pub(crate) fn finish_ambient_for_decls(&mut self, decls: &[DeclId], begin: Loc) {
        if !self.ext_on() {
            return;
        }
        if decls.is_empty() {
            if let Some(pos) = self.ambient_lead_stack.iter().rposition(|e| e.0 == begin) {
                self.ambient_lead_stack.truncate(pos);
            }
            self.s.finish_decl_read_scope(decls, begin);
            return;
        }
        let (end_ep, end_snap) = self.sample_ambient();
        let (entry_ep, entry_snap) =
            if let Some(pos) = self.ambient_lead_stack.iter().rposition(|e| e.0 == begin) {
                let (_, ep, snap) = self.ambient_lead_stack[pos];
                self.ambient_lead_stack.truncate(pos + 1);
                (ep, snap)
            } else {
                (end_ep, end_snap)
            };
        let mutated = end_ep != entry_ep && end_snap != entry_snap;
        self.s.finish_decl_read_scope(decls, begin);
        for &d in decls {
            self.ambient_log.set_primary(d, entry_snap);
            if mutated {
                self.ambient_log.extra_samples.push(kiln_sema::AmbientSample {
                    decl: d,
                    part: kiln_sema::AmbientPart::Primary,
                    snapshot: end_snap,
                    before_snapshot: entry_snap,
                    by_declaration: true,
                });
            }
            if let Some(t) = self.s.ast.described_template(d) {
                self.ambient_log.set_primary(t, entry_snap);
                if mutated {
                    self.ambient_log.extra_samples.push(kiln_sema::AmbientSample {
                        decl: t,
                        part: kiln_sema::AmbientPart::Primary,
                        snapshot: end_snap,
                        before_snapshot: entry_snap,
                        by_declaration: true,
                    });
                }
            }
        }
    }

    /// Runs `f` for late-parsed `part` of `decl`, recording an entry sample if
    /// the ambient snapshot differs from `decl`'s primary entry and a
    /// `by_declaration` exit sample if `f` mutated ambient state.
    pub(crate) fn with_late_ambient(
        &mut self,
        decl: DeclId,
        part: kiln_sema::AmbientPart,
        f: impl FnOnce(&mut Self),
    ) {
        if !self.ext_on() {
            f(self);
            return;
        }
        let (start_ep, start_snap) = self.sample_ambient();
        let primary_snap = self.ambient_log.primary_snap_idx(decl);
        if start_snap != primary_snap {
            self.ambient_log.extra_samples.push(kiln_sema::AmbientSample {
                decl,
                part,
                snapshot: start_snap,
                before_snapshot: primary_snap,
                by_declaration: false,
            });
        }
        self.s.push_explicit_reader(decl);
        f(self);
        self.s.pop_explicit_reader();
        let (end_ep, end_snap) = self.sample_ambient();
        if end_ep != start_ep && end_snap != start_snap {
            self.ambient_log.extra_samples.push(kiln_sema::AmbientSample {
                decl,
                part,
                snapshot: end_snap,
                before_snapshot: start_snap,
                by_declaration: true,
            });
        }
    }

    /// Records a non-pragma ambient mutation performed directly at `loc` (e.g.
    /// dropped glibc `typedef __float128 _Float128;` or reverted trait keyword)
    /// so Rule A-inert catches moves even when the declaration has no `DeclId`.
    pub(crate) fn record_decl_ambient_mutation(
        &mut self,
        loc: Loc,
        field: kiln_sema::AmbientField,
    ) {
        if !self.ext_on() {
            return;
        }
        let exp = self.sm.expansion_loc(loc);
        let at = if exp.is_file() { exp } else { loc };
        if at.is_file() {
            self.ambient_log.decl_mutations.push((at, field));
        }
    }

    /// Records an `ORDERED` pragma (`#pragma weak`, `#pragma redefine_extname`,
    /// or `#pragma unused` with any non-local target) at `loc` when §19
    /// declaration extents are enabled.
    pub(crate) fn record_ordered_pragma(
        &mut self,
        loc: Loc,
        kind: kiln_sema::OrderedPragmaKind,
        targets: &[Symbol],
    ) {
        if !self.s.ast.decl_extents.is_on() {
            return;
        }
        let exp = self.sm.expansion_loc(loc);
        let at = if exp.is_file() { exp } else { loc };
        if !at.is_file() {
            return;
        }
        let names = targets.iter().map(|&s| self.s.ast.symbols().as_str(s).to_owned()).collect();
        self.ordered_pragmas.push(kiln_sema::OrderedPragmaEvent { loc: at, kind, targets: names });
    }

    /// Computes a location-independent 128-bit digest of macro-expanded tokens
    /// (used for `#pragma clang attribute` snapshots so `#define SEC ".a"` vs
    /// `#define SEC ".b"` on identical raw lines produce distinct digests).
    pub(crate) fn digest_expanded_tokens(&self, toks: &[Token]) -> u128 {
        const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
        const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
        let mut h = OFFSET;
        let mut feed = |bytes: &[u8]| {
            for &b in bytes {
                h ^= u128::from(b);
                h = h.wrapping_mul(PRIME);
            }
        };
        feed(b"clang-attr-exp\0");
        for t in toks {
            let tag: u8 = match t.kind {
                TokKind::Identifier(_) => 1,
                TokKind::PpNumber => 2,
                TokKind::StringLit(_) => 3,
                TokKind::RawStringLit(_) => 4,
                TokKind::CharLit(_) => 5,
                TokKind::Punct(_) => 6,
                TokKind::HeaderName => 7,
                TokKind::Other(_) => 8,
                TokKind::Unknown => 9,
                TokKind::Comment => 10,
                TokKind::Eod => 11,
                TokKind::Eof => 12,
            };
            feed(&[tag]);
            match t.kind {
                TokKind::Identifier(s) => {
                    let sp = self.s.ast.symbols().as_str(s).as_bytes();
                    feed(&(sp.len() as u64).to_le_bytes());
                    feed(sp);
                }
                TokKind::Punct(p) => {
                    let sp = p.as_str().as_bytes();
                    feed(&(sp.len() as u64).to_le_bytes());
                    feed(sp);
                }
                _ => {
                    let sp = kiln_lex::spelling(self.sm, t, &self.lex_opts);
                    feed(&(sp.len() as u64).to_le_bytes());
                    feed(sp.as_bytes());
                }
            }
        }
        h
    }

    /// The builtin-macro literal table (spec/ast.md §22, WP-2821): enters
    /// the literal whose first token is at `key` when one of its tokens
    /// (at `locs`) is a builtin macro's result, or was pasted or
    /// stringized from one. One branch when the preprocessor keeps no
    /// table.
    pub(crate) fn note_builtin_literal(&mut self, key: Loc, locs: impl IntoIterator<Item = Loc>) {
        let pp = self.src.get_mut().preprocessor();
        if !pp.builtin_literals_on() {
            return;
        }
        if let Some(b) = locs.into_iter().find_map(|l| pp.builtin_literal_of(l))
            && let Some(m) = builtin_macro(b)
        {
            self.s.ast.builtin_literals.insert(key, m);
        }
    }

    /// Finishes parsing (handling the events after the last token),
    /// returning the semantic state and the token source.
    pub fn finish(mut self) -> (Sema<'a, 'sm>, TokenSource<'a, 'sm>) {
        self.handle_events(usize::MAX);
        (self.s, self.src.into_inner())
    }

    /// Like [`Self::finish`], also returning the exact-path ambient-state and
    /// ordered-pragma logs after draining EOF-trailing events.
    pub(crate) fn finish_with_exact_logs(
        mut self,
    ) -> (
        Sema<'a, 'sm>,
        TokenSource<'a, 'sm>,
        kiln_sema::AmbientLog,
        Vec<kiln_sema::OrderedPragmaEvent>,
    ) {
        self.handle_events(usize::MAX);
        self.take_fp_pragmas(crate::fp_pragma::FpAt::File);
        (self.s, self.src.into_inner(), self.ambient_log, self.ordered_pragmas)
    }

    /// The end of a snapshot prefix ([`crate::parse_prefix`]): handles the
    /// events after the prefix's last token and applies the file-scope FP
    /// pragmas queued there, as the end of a translation unit does, but
    /// without the end-of-TU work.
    pub(crate) fn end_prefix(&mut self) {
        self.handle_events(usize::MAX);
        self.take_fp_pragmas(crate::fp_pragma::FpAt::File);
        // WP-4099: clang does not carry `#pragma GCC visibility` across a
        // PCH boundary; clear it for both snapshot and in-memory prefix
        // continuation.
        self.s.clear_pragma_visibility();
        self.take_unused_pragmas();
        self.flush_unused_pragmas();
    }

    /// Whether the parser is at rest for a snapshot of the semantic state
    /// (spec/parse.md "Snapshots"): at top level, at the end of the
    /// prefix, nothing saved for later parsing. Nothing of the parser is
    /// written: the consumer builds a new one over its own token source,
    /// so every field is one of
    ///
    /// | field | class | why |
    /// |---|---|---|
    /// | `s` | owned root | [`Sema`], written by its own root |
    /// | `sm` | reference | the consumer's source manager |
    /// | `src` | rebuilt | the consumer's token source over its preprocessor |
    /// | `kw` | configuration | from the options and the interner ([`Parser::new`]), less the trait keywords reverted so far, whose written copy is [`Sema::reverted_traits`] |
    /// | `lex_opts`, `lit_opts`, `std` | configuration | from the options and the interner ([`Parser::new`]) |
    /// | `targs_memo` | rebuilt | a memo valid for one lookup stamp |
    /// | `replay`, `late`, `late_fn`, `mods`, `depth`, `decl_order_exempt_depth`, `fp_pragmas`, `loop_hints`, `stmt_attrs`, `lead_decl_attrs`, `chunk_decl_attrs`, `decltype_scope`, `template_delay_level`, `template_decl_kind`, `member_depr`, `halt`, `unit_stop`, `in_stmt_expr` | transient, checked | token replay, late-parsed class members and default arguments, a module unit (refused), open brackets, exempt-region nesting, pragmas and attributes waiting for their construct |
    /// | `cur`, `prev_hi`, `prev_lo`, `pos` | transient | the token position: the consumer starts at its main file's first token |
    /// | `gnu_attr_end`, `cxx11_attr_run`, `expr_invalid`, `cast_paren_list`, `paren_callee`, `comma_loc`, `greater_is_op`, `greater_off_depth`, `pack_hint`, `addr_operand_at`, `offsetof_at`, `catch_declarator`, `member_ds_range`, `in_exception_decl`, `type_id_constraint`, `named_cast_type_id`, `type_id_attrs`, `param_typename`, `param_recovery`, `next_tag_site`, `parsing_alias_template_rhs`, `param_abort`, `typename_failed`, `typename_pack_index`, `type_id_spec_loc`, `stmt_attrs_loc`, `fp_intrin`, `wname`, `wname_role`, `wname_dtor_qual`, `nns_link`, `nns_last_loc`, `member_ref_mark`, `templated_decl`, `last_tname` | transient | handed from one grammar rule to the next within a declaration; a new parser starts from the defaults, as it does at the start of a translation unit |
    /// | `pragma_state_log`, `ordered_pragmas`, `attr_pragma_entry_digests` | transient (exact-path only) | intentionally omitted from PCH snapshots (zero schema impact); unreachable on the exact path today because `-include-pch` is refused at `run_exact_path` entry (`ExactPathError::PchRefused`) |
    /// | `attr_serial`, `other_attr_serial`, `lead_decl_had_attrs`, `lead_decl_other_attrs` | transient | compared only within a declaration |
    /// | `trace` | transient | test-only parse trace |
    ///
    /// No field is state: the late-parse lists end with their class, and
    /// pragma events are applied as they arrive (the `#pragma` state is
    /// Sema's).
    ///
    /// # Errors
    /// The first field not at rest.
    #[allow(clippy::too_many_lines, reason = "one binding per Parser field, exhaustive on purpose")]
    pub(crate) fn snapshot_ready(&self) -> Result<(), String> {
        let Parser {
            s: _,
            sm: _,
            src: _,
            cur: _,
            prev_hi: _,
            prev_lo: _,
            pos: _,
            gnu_attr_end: _,
            chunk_decl_attrs,
            cxx11_attr_run: _,
            depth,
            kw: _,
            lex_opts: _,
            lit_opts: _,
            std: _,
            replay,
            mods,
            late,
            late_fn,
            member_depr,
            // Exact-path ambient/pragma logs (WP-3994): omitted from PCH
            // snapshots; unreachable on the exact path today because
            // `-include-pch` is refused at `run_exact_path` entry.
            ambient_log: _,
            ambient_last_epoch: _,
            ambient_last_snap: _,
            ambient_lead_stack: _,
            ordered_pragmas: _,
            attr_pragma_entry_digests: _,
            #[cfg(test)]
                trace: _,
            in_stmt_expr,
            expr_invalid: _,
            wname: _,
            wname_role: _,
            wname_attempts: _,
            wname_tid: _,
            wname_dtor_qual: _,
            nns_link: _,
            nns_last_loc: _,
            member_ref_mark: _,
            templated_decl: _,
            last_tname: _,
            ext_lead: _,
            ext_tag_qual: _,
            tag_link: _,
            tag_head_missed: _,
            tag_mark: _,
            tag_template_kw: _,
            ext_tparam: _,
            cast_paren_list: _,
            paren_callee: _,
            comma_loc: _,
            template_arg_list_depth: _,
            greater_is_op: _,
            greater_off_depth: _,
            pack_hint: _,
            addr_operand_at: _,
            offsetof_at: _,
            catch_declarator: _,
            member_ds_range: _,
            in_exception_decl: _,
            type_id_constraint: _,
            named_cast_type_id: _,
            type_id_attrs: _,
            param_typename: _,
            base_type_name: _,
            base_specifier: _,
            param_recovery: _,
            next_tag_site: _,
            parsing_alias_template_rhs: _,
            param_abort: _,
            typename_failed: _,
            typename_pack_index: _,
            type_id_spec_loc: _,
            targs_memo: _,
            classified: _,
            halt,
            unit_stop,
            decltype_scope,
            annotated_scopes,
            promoted_wrefs,
            template_delay_level,
            template_decl_kind,
            stmt_attrs,
            lead_decl_attrs,
            lead_decl_had_attrs: _,
            lead_decl_other_attrs: _,
            stmt_attrs_loc: _,
            loop_hints,
            fp_pragmas,
            unused_pragmas,
            fp_intrin: _,
            decl_order_exempt_depth,
            attr_ends,
            attr_serial: _,
            other_attr_serial: _,
        } = self;
        let open = [
            ("replay", !replay.is_empty()),
            ("decl_order_exempt_depth", *decl_order_exempt_depth != 0),
            ("mods", mods.is_some()),
            ("late", !late.is_empty()),
            ("late_fn", !late_fn.is_empty()),
            ("member_depr", member_depr.is_some()),
            ("depth", *depth != [0; 3]),
            ("fp_pragmas", !fp_pragmas.is_empty()),
            ("loop_hints", !loop_hints.is_empty()),
            ("unused_pragmas", !unused_pragmas.is_empty()),
            ("stmt_attrs", !stmt_attrs.is_empty()),
            ("lead_decl_attrs", !lead_decl_attrs.is_empty()),
            ("chunk_decl_attrs", !chunk_decl_attrs.is_empty()),
            ("decltype_scope", decltype_scope.is_some()),
            ("annotated_scopes", !annotated_scopes.is_empty()),
            ("promoted_wrefs", !promoted_wrefs.is_empty()),
            ("template_delay_level", template_delay_level.is_some()),
            ("template_decl_kind", template_decl_kind.is_some()),
            ("halt", halt.get().is_some()),
            ("unit_stop", unit_stop.is_some()),
            ("in_stmt_expr", *in_stmt_expr),
            ("attr_ends", !attr_ends.is_empty()),
        ];
        match open.iter().find(|o| o.1) {
            Some(("depth", _)) => {
                let [paren, square, brace] = *depth;
                Err(format!(
                    "Parser.depth: the prefix ends inside {brace} '{{', {paren} '(', {square} '[' (an open namespace, linkage specification, class or expression)"
                ))
            }
            Some((name, _)) => Err(format!("Parser.{name}: not at rest")),
            None => Ok(()),
        }
    }

    /// Finishes parsing, returning the semantic state.
    pub fn into_sema(self) -> Sema<'a, 'sm> {
        self.finish().0
    }

    /// Where the `#pragma clang fp eval_method` in effect was entered
    /// (the preprocessor's `__FLT_EVAL_METHOD__` scope, WP-1744).
    pub(crate) fn fp_eval_pragma(&self) -> Option<Loc> {
        self.src.borrow_mut().preprocessor().fp_eval_pragma()
    }

    /// Sets [`Self::fp_eval_pragma`].
    pub(crate) fn set_fp_eval_pragma(&self, at: Option<Loc>) {
        self.src.borrow_mut().preprocessor().set_fp_eval_pragma(at);
    }

    /// Handles the preprocessor events before token `pos` on the base token
    /// source (used at stream start and end when no replay is active).
    fn handle_events(&mut self, pos: usize) {
        while let Some(e) = self.src.get_mut().take_event(pos) {
            self.on_event(e);
        }
    }

    /// Takes the next `(token_index, event)` at or before `self.pos` from the
    /// active stream.
    pub(crate) fn take_pending_event_at(&mut self) -> Option<(usize, crate::tokens::Event)> {
        if let Some(r) = self.replay.last_mut() {
            match r.events.front() {
                Some((at, _)) if *at <= self.pos => r.events.pop_front(),
                _ => None,
            }
        } else {
            self.src.get_mut().take_event_at(self.pos)
        }
    }

    /// Puts deferred `(token_index, event)` items back at the front of the
    /// active stream in their original order.
    fn requeue_pending_events(&mut self, events: Vec<(usize, crate::tokens::Event)>) {
        if let Some(r) = self.replay.last_mut() {
            for item in events.into_iter().rev() {
                r.events.push_front(item);
            }
        } else {
            let src = self.src.get_mut();
            for (at, e) in events.into_iter().rev() {
                src.push_front_event(at, e);
            }
        }
    }

    /// Handles all pending events at or before `self.pos` on the active stream.
    pub(crate) fn handle_pending_events(&mut self) {
        while let Some((_, e)) = self.take_pending_event_at() {
            self.on_event(e);
        }
    }

    /// Handles any non-deferred (eager) events at or before `self.pos` on the
    /// active stream, leaving deferred events queued in order for capture or
    /// later handling.
    fn handle_eager_pending_events(&mut self) {
        let mut deferred = Vec::new();
        let mut eager = Vec::new();
        while let Some((at, e)) = self.take_pending_event_at() {
            if e.is_deferred() {
                deferred.push((at, e));
            } else {
                eager.push(e);
            }
        }
        if !deferred.is_empty() {
            self.requeue_pending_events(deferred);
        }
        for e in eager {
            self.on_event(e);
        }
    }

    // -- token access -----------------------------------------------------------

    /// The index of the current token in the stream.
    pub(crate) fn token_index(&self) -> usize {
        self.pos
    }

    /// Whether the parser is replaying saved tokens.
    pub(crate) fn in_replay(&self) -> bool {
        !self.replay.is_empty()
    }

    /// The current token.
    pub(crate) fn tok(&self) -> Token {
        self.halt.get().unwrap_or(self.cur)
    }

    /// The token `n` ahead of the current one (`Eof` past the end).
    pub(crate) fn peek(&self, n: usize) -> Token {
        self.tok_at(self.pos + n)
    }

    /// The token at absolute index `i` (`Eof` past the end; at most
    /// [`crate::tokens::KEEP_BEHIND`] tokens before the current one).
    pub(crate) fn tok_at(&self, i: usize) -> Token {
        if let Some(t) = self.halt.get() {
            return t;
        }
        if i == self.pos { self.cur } else { self.tok_in(self.replay.len(), i) }
    }

    /// The stack guard's check at a recursive rule (spec/sema-templates.md
    /// P4 (c)): false when the stack is nearly exhausted, after the fatal
    /// "kiln: stack exhausted during parsing", and from then on the
    /// parser reads only `Eof`. Also false once instantiation tripped the
    /// guard.
    #[inline]
    pub(crate) fn stack_ok(&self) -> bool {
        if self.halt.get().is_some() {
            return false;
        }
        if !self.s.stack_exhausted() && !self.s.stack_low() {
            return true;
        }
        self.halt_on_stack()
    }

    #[cold]
    #[inline(never)]
    fn halt_on_stack(&self) -> bool {
        let loc = self.loc();
        let _ = self.s.stack_ok(kiln_sema::stack_guard::StackPhase::Parsing, loc);
        // The parser reads no more tokens: the preprocessing record does
        // not show the rest of the input, as after any fatal error
        // (`PpRecord::stopped_early`, WP-5422; WP-5444).
        self.src.borrow_mut().preprocessor().note_stopped_early();
        let eof = Token { kind: TokKind::Eof, span: Span::new(loc, loc), flags: TokFlags::empty() };
        self.halt.set(Some(eof));
        false
    }

    /// The token at index `i` of the stream `level` replays deep (0 is the
    /// token source).
    fn tok_in(&self, level: usize, i: usize) -> Token {
        let Some(r) = level.checked_sub(1).and_then(|l| self.replay.get(l)) else {
            return self.src.borrow_mut().get(i);
        };
        match r.toks.get(i) {
            Some(t) => *t,
            None if r.inject => self.tok_in(level - 1, r.pos + (i - r.toks.len())),
            None => r.eof,
        }
    }

    /// The current index (for lookahead scans).
    pub(crate) fn pos(&self) -> usize {
        self.pos
    }

    /// The current token's location.
    pub(crate) fn loc(&self) -> Loc {
        self.tok().span.lo
    }

    /// The end of the previous token (where clang's `ExpectAndConsume`
    /// reports a missing token).
    pub(crate) fn prev_end(&self) -> Loc {
        if self.prev_hi == Loc::INVALID { self.loc() } else { self.prev_hi }
    }

    /// The start of the previous token (clang's `PrevTokLocation`, where
    /// a declarator's source range ends).
    pub(crate) fn prev_lo(&self) -> Loc {
        if self.prev_lo == Loc::INVALID { self.loc() } else { self.prev_lo }
    }

    /// Returns the location of the previously consumed token when written-ref
    /// recording is active and that token is a file-spelled `)` (WP-5204).
    pub(crate) fn prev_file_rparen(&self) -> Option<Loc> {
        if !self.s.records_written_refs() {
            return None;
        }
        let prev = self.pos().checked_sub(1)?;
        let tok = self.tok_at(prev);
        (tok.kind == TokKind::Punct(Punct::RParen) && tok.span.lo.is_file()).then_some(tok.span.lo)
    }

    /// Records `loc` as a file-spelled closing `)` of a parsed construct after
    /// which an added leading `::` cannot glue (WP-5204).
    pub(crate) fn record_non_gluing_rparen(&mut self, loc: Loc) {
        self.s.ast.non_gluing_rparens.insert(loc);
    }

    /// Records the previously consumed token as a non-gluing `)` when
    /// written-ref recording is active and it is a file-spelled `)` (WP-5204).
    pub(crate) fn note_non_gluing_rparen(&mut self) {
        if let Some(loc) = self.prev_file_rparen() {
            self.record_non_gluing_rparen(loc);
        }
    }

    /// True at the end of input.
    pub(crate) fn at_eof(&self) -> bool {
        self.tok().kind == TokKind::Eof
    }

    /// Consumes the current token (never `Eof`) and returns it.
    pub(crate) fn bump(&mut self) -> Token {
        self.bump_with(true)
    }

    /// Consumes the current token without firing deferred events queued before
    /// the new current token (eager events like `#pragma clang section` still
    /// run immediately). Used when capturing tokens for late parsing and when
    /// closing an outermost class before complete-class replay.
    pub(crate) fn bump_deferring_events(&mut self) -> Token {
        self.bump_with(false)
    }

    fn bump_with(&mut self, fire_deferred: bool) -> Token {
        let t = self.bump_token(fire_deferred);
        // The lookup-time marks key a lookup by the tokens around it
        // (spec/ast.md §18.17.1).
        if self.s.records_ref_marks() {
            let next = self.tok().span.hi;
            self.s.note_token_end(t.span.hi, next);
        }
        t
    }

    fn bump_token(&mut self, fire_deferred: bool) -> Token {
        let t = self.tok();
        if t.kind == TokKind::Eof {
            return t;
        }
        self.decltype_scope = None;
        if let TokKind::Punct(p) = t.kind {
            match p {
                Punct::LParen => self.depth[Bracket::Paren as usize] += 1,
                Punct::LSquare => self.depth[Bracket::Square as usize] += 1,
                Punct::LBrace => self.depth[Bracket::Brace as usize] += 1,
                Punct::RParen => self.close(Bracket::Paren),
                Punct::RSquare => self.close(Bracket::Square),
                Punct::RBrace => self.close(Bracket::Brace),
                _ => {}
            }
        }
        self.pos += 1;
        if !self.annotated_scopes.is_empty() {
            let lvl = self.replay.len();
            let p = self.pos;
            self.annotated_scopes.retain(|a| a.level != lvl || a.start >= p);
        }
        self.prev_hi = t.span.hi;
        self.prev_lo = t.span.lo;
        if self.s.records_written_refs() {
            self.s.note_consumed_token(t.span);
        }
        if let Some(r) = self.replay.last() {
            if r.inject && self.pos >= r.toks.len() {
                // The inserted tokens are consumed: resume the stream.
                if let Some(r) = self.replay.pop() {
                    self.pos = r.pos;
                    self.cur = r.cur;
                }
                self.forget_scans();
                return t;
            }
            self.cur = r.toks.get(self.pos).copied().unwrap_or(r.eof);
            if r.events.front().is_some_and(|(at, _)| *at <= self.pos) {
                if fire_deferred {
                    self.handle_pending_events();
                } else {
                    self.handle_eager_pending_events();
                }
            }
            return t;
        }
        let src = self.src.get_mut();
        src.release(self.pos);
        self.cur = src.get(self.pos);
        if src.has_event(self.pos) {
            if fire_deferred {
                self.handle_pending_events();
            } else {
                self.handle_eager_pending_events();
            }
        }
        t
    }

    /// Starts re-parsing `toks` (spec/parse.md §2.4): the current token
    /// becomes `toks[0]`, and after the last one an `Eof` sentinel at
    /// `end` (the token that ended the saved range) stops every rule.
    /// Paired with [`Parser::end_replay`].
    pub(crate) fn begin_replay(&mut self, toks: Vec<Token>, end: Loc) {
        self.begin_replay_events(toks, Vec::new(), end);
    }

    /// Starts re-parsing a captured [`crate::class::LateToks`], replaying both
    /// its tokens and any deferred pragma events saved with them.
    pub(crate) fn begin_replay_late(&mut self, late: crate::class::LateToks) {
        self.begin_replay_events(late.toks, late.events, late.end);
    }

    fn begin_replay_events(
        &mut self,
        toks: Vec<Token>,
        events: Vec<(usize, crate::tokens::Event)>,
        end: Loc,
    ) {
        let eof = Token { kind: TokKind::Eof, span: Span::new(end, end), flags: TokFlags::empty() };
        let cur = toks.first().copied().unwrap_or(eof);
        let has_at_0 = events.first().is_some_and(|(at, _)| *at == 0);
        let saved = Replay {
            toks,
            events: events.into(),
            eof,
            pos: self.pos,
            cur: self.cur,
            prev_hi: self.prev_hi,
            prev_lo: self.prev_lo,
            depth: self.depth,
            greater: (self.greater_is_op, self.greater_off_depth),
            inject: false,
        };
        self.replay.push(saved);
        self.forget_scans();
        self.pos = 0;
        self.cur = cur;
        self.prev_hi = Loc::INVALID;
        self.prev_lo = Loc::INVALID;
        self.depth = [0; 3];
        self.greater_is_op = true;
        self.greater_off_depth = 0;
        if has_at_0 {
            self.handle_pending_events();
        }
    }

    /// Inserts a `;` before the current token (at its location), as clang
    /// does to recover from a missing `;` after a class or enum definition
    /// (`PP.EnterToken` + `Tok.setKind(tok::semi)`).
    pub(crate) fn inject_semi(&mut self) {
        let at = self.loc();
        self.inject(TokKind::Punct(Punct::Semi), at);
    }

    /// Inserts a token of kind `kind` at `at` before the current token
    /// (clang's `UnconsumeToken` of a replacement token).
    pub(crate) fn inject(&mut self, kind: TokKind, at: Loc) {
        let semi = Token { kind, span: Span::new(at, at), flags: TokFlags::empty() };
        let saved = Replay {
            toks: vec![semi],
            events: std::collections::VecDeque::new(),
            eof: semi,
            pos: self.pos,
            cur: self.cur,
            prev_hi: self.prev_hi,
            prev_lo: self.prev_lo,
            depth: self.depth,
            greater: (self.greater_is_op, self.greater_off_depth),
            inject: true,
        };
        self.replay.push(saved);
        self.forget_scans();
        self.pos = 0;
        self.cur = semi;
    }

    /// Ends the innermost replay, restoring the interrupted stream, and
    /// returns true if the saved tokens were all consumed.
    pub(crate) fn end_replay(&mut self) -> bool {
        while self.replay.last().is_some_and(|r| r.inject) {
            self.replay.pop();
        }
        let done = self.at_eof();
        self.forget_scans();
        if let Some(r) = self.replay.pop() {
            self.pos = r.pos;
            self.cur = r.cur;
            self.prev_hi = r.prev_hi;
            self.prev_lo = r.prev_lo;
            self.depth = r.depth;
            (self.greater_is_op, self.greater_off_depth) = r.greater;
        }
        if !self.annotated_scopes.is_empty() {
            let lvl = self.replay.len();
            self.annotated_scopes.retain(|a| a.level <= lvl);
        }
        done
    }

    /// Records an `act_on_*` call for the sequence tests (a no-op
    /// outside tests).
    #[cfg_attr(not(test), allow(clippy::unused_self))]
    pub(crate) fn trace(&mut self, what: impl FnOnce(&Self) -> String) {
        #[cfg(test)]
        {
            let s = what(self);
            self.trace.push(s);
        }
        #[cfg(not(test))]
        let _ = what;
    }

    /// How many brackets of the kind `close` closes the parser has open
    /// (0 for a non-closer).
    pub(crate) fn depth_of(&self, close: Punct) -> u32 {
        let b = match close {
            Punct::RParen => Bracket::Paren,
            Punct::RSquare => Bracket::Square,
            Punct::RBrace => Bracket::Brace,
            _ => return 0,
        };
        self.depth[b as usize]
    }

    /// The number of brackets of every kind open at the current token.
    pub(crate) fn total_depth(&self) -> u32 {
        self.depth.iter().sum()
    }

    /// Whether a `>` here ends a template argument rather than being an
    /// operator ([temp.names]/4): not inside a bracket opened since the
    /// template argument began (clang's `BalancedDelimiterTracker`
    /// restores `GreaterThanIsOperator` inside `()`, `[]` and `{}`).
    pub(crate) fn greater_ends_arg(&self) -> bool {
        !self.greater_is_op && self.total_depth() <= self.greater_off_depth
    }

    fn close(&mut self, b: Bracket) {
        let d = &mut self.depth[b as usize];
        *d = d.saturating_sub(1);
    }

    /// The punctuator `t` is.
    pub(crate) fn punct_of(t: Token) -> Option<Punct> {
        match t.kind {
            TokKind::Punct(p) => Some(p),
            _ => None,
        }
    }

    /// True if the current token is `p`.
    pub(crate) fn at(&self, p: Punct) -> bool {
        self.tok().kind == TokKind::Punct(p)
    }

    /// True if the token `n` ahead is `p`.
    pub(crate) fn peek_is(&self, n: usize, p: Punct) -> bool {
        self.peek(n).kind == TokKind::Punct(p)
    }

    /// The keyword `t` is.
    pub(crate) fn kw_of(&self, t: Token) -> Option<Kw> {
        match t.kind {
            TokKind::Identifier(s) => self.kw.get(s),
            _ => None,
        }
    }

    /// The current token's keyword.
    pub(crate) fn kw(&self) -> Option<Kw> {
        self.kw_of(self.tok())
    }

    /// True if the current token is keyword `k`.
    pub(crate) fn at_kw(&self, k: Kw) -> bool {
        self.kw() == Some(k)
    }

    /// The builtin type trait or transform at token `i`: its name
    /// followed by `(` (spec/sema-templates.md §9).
    pub(crate) fn builtin_kw_at(&self, i: usize) -> Option<crate::keywords::BuiltinKw> {
        let TokKind::Identifier(s) = self.tok_at(i).kind else { return None };
        let b = self.kw.builtin(s)?;
        (self.tok_at(i + 1).kind == TokKind::Punct(Punct::LParen)).then_some(b)
    }

    /// The type transform (`__remove_cv(`...) at token `i`.
    pub(crate) fn transform_at(&self, i: usize) -> Option<UnaryTransformKind> {
        match self.builtin_kw_at(i)? {
            crate::keywords::BuiltinKw::Transform(k) => Some(k),
            crate::keywords::BuiltinKw::Trait(_) | crate::keywords::BuiltinKw::IntegerPack => None,
        }
    }

    /// Reverts the revertible trait keyword `s`, the current token, to an
    /// identifier for the rest of the translation unit (clang
    /// `TryKeywordIdentFallback(true)`, with its warning).
    pub(crate) fn revert_trait_keyword(&mut self, s: Symbol) {
        let loc = self.loc();
        let d = self.s.diag(DiagId::parse_keyword_as_ident, loc).arg(self.spelling_of(&self.tok()));
        self.emit(d);
        self.kw.revert_trait(s);
        self.s.revert_trait_keyword(s);
        self.record_decl_ambient_mutation(loc, kiln_sema::AmbientField::RevertedTraits);
    }

    /// The identifier (not a keyword) `t` is.
    pub(crate) fn ident_of(&self, t: Token) -> Option<Symbol> {
        match t.kind {
            TokKind::Identifier(s) if self.kw.is_ident(s) => Some(s),
            _ => None,
        }
    }

    /// True if `t` is the contextual keyword `final` ([class.pre]/1,
    /// [class.mem.general]: an identifier with special meaning).
    pub(crate) fn is_final_tok(&self, t: Token) -> bool {
        t.kind == TokKind::Identifier(self.kw.final_)
    }

    /// True if `t` is the contextual keyword `override`.
    pub(crate) fn is_override_tok(&self, t: Token) -> bool {
        t.kind == TokKind::Identifier(self.kw.override_)
    }

    /// The current token as an identifier.
    pub(crate) fn ident(&self) -> Option<Symbol> {
        self.ident_of(self.tok())
    }

    /// Consumes `p` if it is next.
    pub(crate) fn eat(&mut self, p: Punct) -> Option<Loc> {
        if self.at(p) { Some(self.bump().span.lo) } else { None }
    }

    /// Consumes keyword `k` if it is next.
    pub(crate) fn eat_kw(&mut self, k: Kw) -> Option<Loc> {
        if self.at_kw(k) { Some(self.bump().span.lo) } else { None }
    }

    /// Consumes `p` or reports `expected 'p'` after the previous token
    /// (clang's `ExpectAndConsume`).
    pub(crate) fn expect(&mut self, p: Punct) -> Option<Loc> {
        if let Some(l) = self.eat(p) {
            return Some(l);
        }
        let d = self.s.diag(DiagId::parse_expected, self.expected_loc()).arg(quote(p));
        self.s.emit(d);
        None
    }

    /// Where a missing token is reported: after the previous token, or at
    /// the current one when that is the first token or at end of file
    /// (clang reports at the end of the previous token when it is valid).
    pub(crate) fn expected_loc(&self) -> Loc {
        self.prev_end()
    }

    /// Consumes the closing `close` of `open` at `open_loc`, or reports
    /// `expected 'close'` with `to match this 'open'`.
    pub(crate) fn expect_closing(&mut self, close: Punct, open: Punct, open_loc: Loc) -> Loc {
        if let Some(l) = self.eat(close) {
            return l;
        }
        // A missing closer at a token the parser already stopped at is
        // reported there (clang's `BalancedDelimiterTracker::diagnoseMissingClose`
        // reports at the current token).
        let at = self.loc();
        let note = self.s.diag(DiagId::note_matching, open_loc).arg(quote(open));
        let d = self.s.diag(DiagId::parse_expected, at).arg(quote(close)).with_note(note);
        self.s.emit(d);
        // Unless already at a closing bracket, skip to the closer and
        // take it (clang's `diagnoseMissingClose`: `SkipUntil(close,
        // StopAtSemi | StopBeforeMatch)`).
        if !matches!(
            Self::punct_of(self.tok()),
            Some(Punct::RParen | Punct::RBrace | Punct::RSquare)
        ) && self.skip_until(&[close], true, false)
            && let Some(l) = self.eat(close)
        {
            return l;
        }
        at
    }

    /// Reports `id` at the current token.
    pub(crate) fn error_here(&self, id: DiagId) {
        self.s.error(id, self.loc());
    }

    /// Reports a diagnostic.
    pub(crate) fn emit(&self, d: Diag) {
        self.s.emit(d);
    }

    // -- recovery ---------------------------------------------------------------

    /// clang's `SkipUntil`: skips tokens until one of `stops` (consumed
    /// when `consume`), balancing brackets. Stops before `;` when
    /// `stop_at_semi`, and before a closing bracket that closes one the
    /// parser opened earlier. Returns true if a stop token was found.
    pub(crate) fn skip_until(
        &mut self,
        stops: &[Punct],
        stop_at_semi: bool,
        consume: bool,
    ) -> bool {
        let mut first = true;
        loop {
            let t = self.tok();
            if t.kind == TokKind::Eof {
                return false;
            }
            if let Some(p) = Self::punct_of(t)
                && stops.contains(&p)
            {
                if consume {
                    self.bump();
                }
                return true;
            }
            match Self::punct_of(t) {
                Some(Punct::LParen) => {
                    self.bump();
                    self.skip_until(&[Punct::RParen], false, true);
                }
                Some(Punct::LSquare) => {
                    self.bump();
                    self.skip_until(&[Punct::RSquare], false, true);
                }
                Some(Punct::LBrace) => {
                    self.bump();
                    self.skip_until(&[Punct::RBrace], false, true);
                }
                Some(p @ (Punct::RParen | Punct::RSquare | Punct::RBrace)) => {
                    let b = match p {
                        Punct::RParen => Bracket::Paren,
                        Punct::RSquare => Bracket::Square,
                        _ => Bracket::Brace,
                    };
                    if self.depth[b as usize] > 0 && !first {
                        return false;
                    }
                    self.bump();
                }
                Some(Punct::Semi) if stop_at_semi => return false,
                _ => {
                    self.bump();
                }
            }
            first = false;
        }
    }

    /// Skips to the end of the current declaration or statement: up to and
    /// including the next `;` at this nesting level, or up to (not
    /// including) a `}` that closes an enclosing brace.
    pub(crate) fn skip_to_semi(&mut self) {
        self.skip_until(&[Punct::RBrace], true, false);
        if self.at(Punct::RBrace) && self.depth[Bracket::Brace as usize] == 0 {
            // A stray `}` at file scope is reported by the caller.
            return;
        }
        self.eat(Punct::Semi);
    }

    // -- names --------------------------------------------------------------------

    /// Records a classified unqualified value or a simple qualified
    /// callee in the classified name's token range ([`Parser::classified`]).
    pub(crate) fn note_classified(&self, start: usize, end: usize) {
        let name = self.tok_at(end - 1);
        if end != start + 1
            && (self.ident_of(name).is_none()
                || Self::punct_of(self.tok_at(end)) != Some(Punct::LParen))
        {
            return;
        }
        let loc = name.span.lo;
        let mut v = self.classified.borrow_mut();
        if !v.contains(&loc) {
            if v.len() == CLASSIFIED_NAMES {
                v.remove(0);
            }
            v.push(loc);
        }
    }

    /// Whether the name at `loc` was classified by the declaration scan
    /// ([`Parser::note_classified`]).
    pub(crate) fn was_classified(&self, loc: Loc) -> bool {
        self.classified.borrow().contains(&loc)
    }

    /// Classifies the (possibly qualified) name starting at token index
    /// `i`, without consuming or diagnosing: returns the index after it
    /// and the classification of its last component. `None` if there is
    /// no name at `i` or a qualifier does not name a scope.
    ///
    /// A template-id `X<args>` ([temp.names]) is part of the name: its
    /// arguments are skipped ([`Parser::skip_template_args`]) and a
    /// class or alias template specialization classifies as
    /// `NameClass::Type` (of the template decl, with a dependent
    /// placeholder type: lookahead only asks whether it is a type). If
    /// the list closes in the middle of a `>>`-like token, the returned
    /// index is that token's.
    pub(crate) fn scan_name(&self, i: usize) -> Option<(usize, NameClass, Symbol)> {
        self.scan_name_at(i).map(|(end, _, c, n)| (end, c, n))
    }

    /// [`Parser::scan_name`], also saying whether the name's last
    /// argument list closed on the first `>` of the `>>`-like token at the
    /// returned index.
    pub(crate) fn scan_name_at(&self, i: usize) -> Option<(usize, bool, NameClass, Symbol)> {
        self.scan_name_qual_at(i).map(|(end, split, c, n, _)| (end, split, c, n))
    }

    /// [`Parser::scan_name_at`], also giving the context the name's
    /// qualifier names (`None` when unqualified).
    pub(crate) fn scan_name_qual_at(
        &self,
        i: usize,
    ) -> Option<(usize, bool, NameClass, Symbol, Option<DeclId>)> {
        self.scan_name_walk(i).ok()
    }

    /// Whether the name at token `i` is qualified by a component that
    /// names no scope (an undeclared name, a class template without
    /// arguments, a variable or function before `::`): parsing the
    /// qualifier diagnoses it ("use of undeclared identifier", "requires
    /// template arguments"; clang's `ActOnCXXNestedNameSpecifier`).
    /// Returns the index after the name's last component (before any
    /// template arguments of it), found by tokens alone.
    pub(crate) fn not_a_scope_name(&self, i: usize) -> Option<usize> {
        if !matches!(self.scan_name_walk(i), Err(ScanStop::NotAScope)) {
            return None;
        }
        let mut i = i;
        if Self::punct_of(self.tok_at(i)) == Some(Punct::ColonColon) {
            i += 1;
        }
        loop {
            if self.kw_of(self.tok_at(i)) == Some(Kw::Template) {
                i += 1;
            }
            self.ident_of(self.tok_at(i))?;
            let mut j = i + 1;
            if Self::punct_of(self.tok_at(j)) == Some(Punct::Less) {
                match self.skip_template_args(j) {
                    Some((close, false)) => j = close + 1,
                    _ => return None,
                }
            }
            if Self::punct_of(self.tok_at(j)) != Some(Punct::ColonColon) {
                return Some(i + 1);
            }
            i = j + 1;
        }
    }

    /// [`Parser::scan_name_qual_at`], saying why there is no name.
    ///
    /// Memoized per token index like [`Parser::skip_template_args`]
    /// (spec/parse.md §2.5): each component of a nested template-id is
    /// scanned by several lookahead predicates before it is parsed. Not
    /// while a decltype qualifier is pending (the walk reads it) or after
    /// the stack guard halted the parse.
    fn scan_name_walk(&self, i: usize) -> Result<ScannedName, ScanStop> {
        let memoizable = || {
            self.decltype_scope.is_none()
                && self.annotated_scopes.is_empty()
                && self.halt.get().is_none()
        };
        if !memoizable() {
            return self.scan_name_walk_in(i, None);
        }
        let stamp = self.s.lookup_stamp();
        {
            let mut m = self.targs_memo.borrow_mut();
            m.refresh(stamp);
            if let Some(&r) = m.names.get(&i) {
                return r;
            }
        }
        let r = self.scan_name_walk_in(i, None);
        let mut m = self.targs_memo.borrow_mut();
        if m.stamp == stamp && memoizable() {
            if m.names.len() >= NAME_MEMO_MAX {
                m.names.clear();
            }
            let _ = m.names.insert(i, r);
        }
        r
    }

    /// Whether `class` is a class or alias template whose argument list
    /// `<` at `open` .. `>` at `close` is not dependent and is followed by
    /// `::` (`O<int>::`): a non-dependent qualifier component for
    /// [`Parser::scan_name_walk_in`] (WP-1084).
    fn nondependent_template_qualifier(&self, class: NameClass, open: usize, close: usize) -> bool {
        matches!(class, NameClass::TypeTemplate(d)
        if matches!(
            self.s.ast.decls.get(d).kind(),
            DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate
        )) && self.tok_at(close + 1).kind == TokKind::Punct(Punct::ColonColon)
            && !self.template_args_dependent(open, close)
    }

    /// An already-defined specialization of class template `d` whose
    /// canonical arguments match the tokens between `open` and `close`,
    /// found read-only without instantiating anything (WP-4103). Handles
    /// simple type arguments (builtins, cv/pointer/reference modifiers,
    /// named types) and integer/bool/`sizeof(name)` non-type arguments;
    /// complex arguments return `None` and fall back to
    /// [`Parser::annotate_template_scope`].
    ///
    /// Matches both explicit specializations (`template<> struct O<int>`)
    /// and already-instantiated specializations (e.g. `O<int>` whose member
    /// class `O<int>::Regular` is explicitly specialized, or Boost.ScopeExit's
    /// `resolve<sizeof(args)>::cmp1<0>::cmp2`).
    fn lookahead_existing_spec(&self, d: DeclId, open: usize, close: usize) -> Option<DeclId> {
        if self.s.ast.decls.get(d).kind() != DeclKind::ClassTemplate || !self.s.has_class_specs(d) {
            return None;
        }
        let mut args = Vec::new();
        let mut i = open + 1;
        while i < close {
            let (arg, next) = self.lookahead_template_arg(i, close)?;
            args.push(arg);
            i = if next == close {
                next
            } else if self.tok_at(next).kind == TokKind::Punct(Punct::Comma) {
                next + 1
            } else {
                return None;
            };
        }
        self.s.existing_spec_for_lookahead_args(d, &args)
    }

    /// Parses one simple template argument starting at `i` (before `close`)
    /// for [`Parser::lookahead_existing_spec`], returning the argument and
    /// the token index right after it (`close` or `,`).
    fn lookahead_template_arg(
        &self,
        i: usize,
        close: usize,
    ) -> Option<(kiln_sema::decl::LookaheadArg, usize)> {
        use kiln_sema::decl::LookaheadArg;
        let t = self.tok_at(i);
        let at_end = |next: usize| {
            next == close
                || (next < close && self.tok_at(next).kind == TokKind::Punct(Punct::Comma))
        };
        if self.kw_of(t) == Some(Kw::True) && at_end(i + 1) {
            return Some((LookaheadArg::Int(1), i + 1));
        }
        if self.kw_of(t) == Some(Kw::False) && at_end(i + 1) {
            return Some((LookaheadArg::Int(0), i + 1));
        }
        if t.kind == TokKind::PpNumber && at_end(i + 1) {
            return Some((LookaheadArg::Int(decimal_literal(&self.spelling_of(&t))?), i + 1));
        }
        if matches!(t.kind, TokKind::Punct(Punct::Minus | Punct::Plus))
            && i + 1 < close
            && self.tok_at(i + 1).kind == TokKind::PpNumber
            && at_end(i + 2)
        {
            let v = decimal_literal(&self.spelling_of(&self.tok_at(i + 1)))?;
            let v = if t.kind == TokKind::Punct(Punct::Minus) { v.checked_neg()? } else { v };
            return Some((LookaheadArg::Int(v), i + 2));
        }
        if self.kw_of(t) == Some(Kw::Sizeof)
            && i + 3 < close
            && self.tok_at(i + 1).kind == TokKind::Punct(Punct::LParen)
            && self.tok_at(i + 3).kind == TokKind::Punct(Punct::RParen)
            && at_end(i + 4)
        {
            let v = self.s.lookahead_sizeof_name(self.ident_of(self.tok_at(i + 2))?)?;
            return Some((LookaheadArg::Int(v), i + 4));
        }
        if (self.ident_of(t).is_some() || t.kind == TokKind::Punct(Punct::ColonColon))
            && let Ok((end, false, NameClass::Value(d), _, _)) = self.scan_name_walk_in(i, None)
            && at_end(end)
            && let Some(v) = self.s.lookahead_const_int(d)
        {
            return Some((LookaheadArg::Int(v), end));
        }
        let (ty, next) = self.lookahead_type_arg(i, close)?;
        at_end(next).then_some((LookaheadArg::Type(ty), next))
    }

    /// Parses a simple type-id (builtin or named type with cv-qualifiers
    /// and `*`/`&`/`&&` suffixes) starting at `i` (before `close`) for
    /// [`Parser::lookahead_template_arg`].
    fn lookahead_type_arg(
        &self,
        mut j: usize,
        close: usize,
    ) -> Option<(kiln_sema::decl::LookaheadType, usize)> {
        use kiln_ast::types::Quals;
        use kiln_sema::decl::LookaheadType;
        let mut quals = Quals::NONE;
        let mut signed = false;
        let mut unsigned = false;
        let mut short = false;
        let mut longs = 0u8;
        let mut builtin: Option<Kw> = None;
        let mut named: Option<QualType> = None;
        let mut any_spec = false;
        while j < close {
            let tok = self.tok_at(j);
            match self.kw_of(tok) {
                Some(Kw::Const) => {
                    quals |= Quals::CONST;
                    j += 1;
                }
                Some(Kw::Volatile) => {
                    quals |= Quals::VOLATILE;
                    j += 1;
                }
                Some(Kw::Signed) if named.is_none() && !signed && !unsigned => {
                    signed = true;
                    any_spec = true;
                    j += 1;
                }
                Some(Kw::Unsigned) if named.is_none() && !signed && !unsigned => {
                    unsigned = true;
                    any_spec = true;
                    j += 1;
                }
                Some(Kw::Short) if named.is_none() && !short && longs == 0 => {
                    short = true;
                    any_spec = true;
                    j += 1;
                }
                Some(Kw::Long) if named.is_none() && !short && longs < 2 => {
                    longs += 1;
                    any_spec = true;
                    j += 1;
                }
                Some(
                    k @ (Kw::Void
                    | Kw::Bool
                    | Kw::Char
                    | Kw::WChar
                    | Kw::Char8
                    | Kw::Char16
                    | Kw::Char32
                    | Kw::Int
                    | Kw::Float
                    | Kw::Double
                    | Kw::Int128),
                ) if named.is_none() && builtin.is_none() => {
                    builtin = Some(k);
                    any_spec = true;
                    j += 1;
                }
                Some(Kw::Struct | Kw::Class | Kw::Union | Kw::Enum) if !any_spec => {
                    j += 1;
                    let (end, split, class, _, _) = self.scan_name_walk_in(j, None).ok()?;
                    if split || end > close {
                        return None;
                    }
                    named = Some(self.lookahead_named_type(class)?);
                    any_spec = true;
                    j = end;
                }
                None if !any_spec
                    && (self.ident_of(tok).is_some()
                        || tok.kind == TokKind::Punct(Punct::ColonColon)) =>
                {
                    let (end, split, class, _, _) = self.scan_name_walk_in(j, None).ok()?;
                    if split || end > close {
                        return None;
                    }
                    named = Some(self.lookahead_named_type(class)?);
                    any_spec = true;
                    j = end;
                }
                _ => break,
            }
        }
        let base = if let Some(ty) = named {
            ty
        } else if any_spec {
            lookahead_builtin_type(builtin, signed, unsigned, short, longs)?
        } else {
            return None;
        };
        let mut ty = LookaheadType::Exact(base);
        if !quals.is_empty() {
            ty = LookaheadType::Qualified { inner: Box::new(ty), quals };
        }
        Some(self.lookahead_ptr_ref_suffixes(ty, j, close))
    }

    /// Consumes trailing `* [const] [volatile]`, `&`, and `&&` suffixes on
    /// a lookahead type argument before `close`.
    fn lookahead_ptr_ref_suffixes(
        &self,
        mut ty: kiln_sema::decl::LookaheadType,
        mut j: usize,
        close: usize,
    ) -> (kiln_sema::decl::LookaheadType, usize) {
        use kiln_ast::types::Quals;
        use kiln_sema::decl::LookaheadType;
        while j < close {
            match self.tok_at(j).kind {
                TokKind::Punct(Punct::Star) => {
                    j += 1;
                    let mut pquals = Quals::NONE;
                    while j < close {
                        match self.kw_of(self.tok_at(j)) {
                            Some(Kw::Const) => {
                                pquals |= Quals::CONST;
                                j += 1;
                            }
                            Some(Kw::Volatile) => {
                                pquals |= Quals::VOLATILE;
                                j += 1;
                            }
                            _ => break,
                        }
                    }
                    ty = LookaheadType::Pointer { pointee: Box::new(ty), quals: pquals };
                }
                TokKind::Punct(Punct::Amp) => {
                    j += 1;
                    ty = LookaheadType::LValueRef(Box::new(ty));
                }
                TokKind::Punct(Punct::AmpAmp) => {
                    j += 1;
                    ty = LookaheadType::RValueRef(Box::new(ty));
                }
                _ => break,
            }
        }
        (ty, j)
    }

    /// Extracts a concrete `QualType` from a `NameClass::Type` scanned by
    /// lookahead (returning `None` for dependent/error/unresolved template
    /// placeholders).
    fn lookahead_named_type(&self, class: NameClass) -> Option<QualType> {
        let NameClass::Type(ty, d) = class else { return None };
        let ty = if ty == QualType::DEPENDENT
            && matches!(self.s.ast.decls.get(d).kind(), DeclKind::CXXRecord | DeclKind::Enum)
        {
            self.s.tag_type(d)
        } else {
            ty
        };
        if ty == QualType::DEPENDENT || ty == QualType::ERROR || self.s.is_dependent_type(ty) {
            return None;
        }
        Some(ty)
    }

    /// What `class` names once followed by the template argument list
    /// between `open` and `close`, and whether it is a class template with
    /// non-dependent arguments ([`Parser::nondependent_template_qualifier`];
    /// never when the list was `split`). Such a template-id names the
    /// already-defined specialization its arguments select, when the
    /// lookahead can tell ([`Parser::lookahead_existing_spec`]).
    fn class_with_args(
        &self,
        class: NameClass,
        split: bool,
        open: usize,
        close: usize,
    ) -> (bool, NameClass) {
        let nondep = !split && self.nondependent_template_qualifier(class, open, close);
        let spec = match class {
            NameClass::TypeTemplate(d) if nondep => self.lookahead_existing_spec(d, open, close),
            _ => None,
        };
        let with_args = match spec {
            Some(s) => NameClass::Type(self.s.tag_type(s), s),
            None => type_if_args(class),
        };
        (nondep, with_args)
    }

    /// The lookahead's classification of the name at token `i`: a name
    /// before `::` is looked up for a scope only ([basic.lookup.qual]/1).
    /// The lookup is the name's, not the current token's (spec/ast.md
    /// §18.17.1).
    fn scan_classify(&self, i: usize, name: Symbol, qual: Option<DeclId>) -> NameClass {
        self.s.set_lookahead_key(self.tok_at(i).span.hi);
        let class = if self.tok_at(i + 1).kind == TokKind::Punct(Punct::ColonColon) {
            self.s.classify_nested_name(name, qual)
        } else {
            self.s.classify_name(name, qual)
        };
        self.s.set_lookahead_key(Loc::INVALID);
        class
    }

    /// [`Parser::scan_name_walk`] from token `i`, the first component
    /// after a `::` whose scope `scope` is already known.
    fn scan_name_walk_in(&self, i: usize, scope: Option<DeclId>) -> Result<ScannedName, ScanStop> {
        self.scan_name_walk_dep(i, scope, false).map(|(n, _)| n)
    }

    /// Whether the class or alias template named at token `i`, with or
    /// without arguments, is certainly a member of an unknown
    /// specialization ([`Parser::scan_name_walk_dep`]).
    pub(crate) fn names_unknown_member(&self, i: usize) -> bool {
        self.scan_name_walk_dep(i, None, true).is_ok_and(|(_, unknown)| unknown)
    }

    /// Whether template `class`, found in `qual`, with the arguments
    /// between `open` and `close` and followed by `::` certainly names an
    /// unknown specialization ([temp.dep.type]/6): a class template outside
    /// its own scope or an alias for one, found unqualified or in a
    /// namespace or a class that is not part of a template (a
    /// specialization `L<int>` can have another `N` than the pattern),
    /// with an argument [`Parser::template_args_certainly_dependent`] knows.
    fn names_unknown_specialization(
        &self,
        class: NameClass,
        qual: Option<DeclId>,
        open: usize,
        close: usize,
    ) -> bool {
        let NameClass::TypeTemplate(d) = class else { return false };
        let kind = |d: DeclId| self.s.ast.decls.get(d).kind();
        Self::punct_of(self.tok_at(close + 1)) == Some(Punct::ColonColon)
            && qual.is_none_or(|q| {
                matches!(kind(q), DeclKind::Namespace | DeclKind::TranslationUnit)
                    || self.s.is_nondependent_class_qualifier(q)
            })
            && match kind(d) {
                DeclKind::ClassTemplate if self.s.may_name_current_instantiation(d) => false,
                DeclKind::ClassTemplate => {
                    self.template_args_certainly_dependent(open, close, u64::MAX)
                }
                DeclKind::TypeAliasTemplate if !self.s.alias_may_name_current_instantiation(d) => {
                    let used = self.s.alias_used_params(d);
                    self.template_args_certainly_dependent(open, close, used)
                }
                _ => false,
            }
    }

    /// [`Parser::scan_name_walk_in`], also, if `want_unknown`, whether the
    /// name is certainly a member of an unknown specialization: the first
    /// qualifier component with dependent arguments names one
    /// ([`Parser::names_unknown_specialization`]), or the qualifier names
    /// the current instantiation and the name is found in a dependent base.
    /// False in doubt.
    #[allow(clippy::too_many_lines, reason = "single qualified-name scanning loop")]
    fn scan_name_walk_dep(
        &self,
        mut i: usize,
        scope: Option<DeclId>,
        want_unknown: bool,
    ) -> Result<(ScannedName, bool), ScanStop> {
        use ScanStop::NoName;
        if !self.stack_ok() {
            return Err(NoName);
        }
        let mut qual: Option<DeclId> = scope;
        // A qualifier component was a class template named with dependent
        // arguments outside its own scope ([temp.dep.type]/6): a type
        // found in it by lookahead is a member of an unknown specialization.
        let mut dep_tid = false;
        let mut unknown = false;
        // `X<args>::` that may name the current instantiation, with
        // arguments that may not be dependent (`X<Always<T>>::`).
        let mut doubt = !want_unknown;
        // The qualifier component was `X<args>::` naming the current
        // instantiation ([temp.dep.type]/1): its members stay dependent.
        let mut qual_cur_inst = false;
        // A non-dependent unresolved specialization scope stepped over an
        // inner qualifier component (`O<0+1>::Regular::Inner::`) whose real
        // class depends on the specialization: keep subsequent components
        // `Dependent` so `template_scope_end` annotates up to the final `::`
        // (WP-4149).
        let mut unresolved_subscope = false;
        if scope.is_some() {
        } else if let Some(d) = self.decltype_scope_at(i) {
            let q = d.qual.ok_or(NoName)?.0;
            // A parsed-ahead `X<T>::` that is not the current
            // instantiation stays the class template (a dependent marker).
            dep_tid = self.s.ast.decls.get(q).kind() == DeclKind::ClassTemplate;
            qual = Some(q);
            i += 1;
        } else if let Some(a) = self.annotated_scope_at(i) {
            let q = a.qual.ok_or(NoName)?.0;
            dep_tid = self.s.ast.decls.get(q).kind() == DeclKind::ClassTemplate;
            qual = Some(q);
            i = a.cc + 1;
        } else if self.tok_at(i).kind == TokKind::Punct(Punct::ColonColon) {
            qual = Some(self.s.ast.tu);
            i += 1;
        }
        // A qualifier component was a non-dependent class (`O<int>::`):
        // a member class found below it is not dependent, even where the
        // lookahead finds it in the template's pattern because `O<int>`
        // is not instantiated yet (WP-276, WP-1084).
        let mut nondep_class = qual.is_some_and(|q| self.s.is_nondependent_class_qualifier(q));
        loop {
            let template_kw = qual.is_some() && self.kw_of(self.tok_at(i)) == Some(Kw::Template);
            if template_kw {
                i += 1;
            }
            let name = self.ident_of(self.tok_at(i)).ok_or(NoName)?;
            let mut class = if unresolved_subscope {
                NameClass::Dependent
            } else {
                self.scan_classify(i, name, qual)
            };
            if dep_tid && matches!(class, NameClass::Type(..)) {
                class = NameClass::Dependent;
            }
            // A base class specialization's injected-class-name not
            // followed by `<` is a type-name ([temp.local]/1).
            if !template_kw
                && matches!(class, NameClass::TypeTemplate(_))
                && self.tok_at(i + 1).kind != TokKind::Punct(Punct::Less)
                && let Some(c) = self.s.injected_specialization_name(name, qual)
            {
                class = c;
            }
            let mut end = i + 1;
            let mut cur_inst = false;
            if (template_kw || is_template_class(class))
                && self.tok_at(end).kind == TokKind::Punct(Punct::Less)
            {
                let (close, split) = self.skip_template_args(end).ok_or(NoName)?;
                if want_unknown && !dep_tid && !unknown && !split {
                    unknown = self.names_unknown_specialization(class, qual, end, close);
                }
                if let NameClass::TypeTemplate(d) = class
                    && !split
                    && self.tok_at(close + 1).kind == TokKind::Punct(Punct::ColonColon)
                    && self.s.ast.decls.get(d).kind() == DeclKind::ClassTemplate
                    && self.template_args_dependent(end, close)
                {
                    if self.s.may_name_current_instantiation(d) {
                        cur_inst = true;
                        doubt =
                            doubt || !self.template_args_certainly_dependent(end, close, u64::MAX);
                    } else {
                        dep_tid = true;
                    }
                }
                let (nondep, with_args) = self.class_with_args(class, split, end, close);
                (nondep_class, class) = (nondep_class | nondep, with_args);
                if split {
                    return Ok(((close, true, class, name, qual), unknown));
                }
                end = close + 1;
            }
            if self.tok_at(end).kind == TokKind::Punct(Punct::ColonColon) {
                // `X<args>::m::` (or `D::m::`, `D` a typedef of `X<args>`)
                // with `m` a member typedef of `X`'s pattern naming
                // `Y<...>`: scan on in `Y` (WP-668). Not for a qualifier
                // in a dependent context (`X<T>::`), nor for a dependent
                // `m` of the current instantiation (`X<S>::` in `X`'s
                // definition, or its injected-class-name `X::`), which
                // names a member of an unknown specialization: there
                // `X<S>::m::name` needs `typename` (WP-676).
                let tid_member = |d: DeclId| {
                    let q = qual?;
                    let template = self.s.ast.decls.get(q).kind() == DeclKind::ClassTemplate;
                    if !template && self.s.is_dependent_ctx(q) {
                        return None;
                    }
                    if (qual_cur_inst || !template)
                        && self.s.ast.decls.get(d).ty().is_some_and(|t| self.s.is_dependent_type(t))
                    {
                        return None;
                    }
                    self.s.member_typedef_class_template(d)
                };
                let prev_qual = qual;
                qual = Some(match class {
                    NameClass::Type(_, d) if let Some(t) = tid_member(d) => t,
                    NameClass::Namespace(d) | NameClass::Type(_, d) => d,
                    // `T::x::`: still dependent.
                    NameClass::Dependent => {
                        let q = qual.ok_or(NoName)?;
                        if !dep_tid && !qual_cur_inst && self.unresolved_specialization_scope(q) {
                            unresolved_subscope = true;
                        }
                        q
                    }
                    // The injected-class-name `X::` in (a member
                    // declarator of) `X<A...>` ([temp.local]/1).
                    // A class template without arguments names no scope
                    // outside its own ("requires template arguments").
                    NameClass::TypeTemplate(d) if end == i + 1 => {
                        self.s.injected_class_decl(d).ok_or(ScanStop::NotAScope)?
                    }
                    _ => return Err(ScanStop::NotAScope),
                });
                if !dep_tid
                    && !qual_cur_inst
                    && prev_qual.is_some_and(|pq| self.s.template_spec_declares(pq, name))
                {
                    unresolved_subscope = true;
                }
                qual_cur_inst = cur_inst;
                nondep_class |= qual.is_some_and(|q| self.s.is_nondependent_class_qualifier(q));
                i = end + 1;
                continue;
            }
            // A type found in a class that is dependent but not the
            // current instantiation here (`L::N` for a local class `L` of
            // a function template, outside `L`; `A::N` for a member class
            // `A` of a class template, outside `A`) is a member of an
            // unknown specialization ([temp.dep.type]/6): without
            // `typename` it is a type only where [temp.res.general]/4
            // makes it one, so `L::N()` and `sizeof(L::N)` are
            // expressions (clang's `computeDeclContext` has no context
            // for `L::`; spec/sema-templates.md §3.1.1, WP-1084).
            if matches!(class, NameClass::Type(..))
                && !nondep_class
                && qual.is_some_and(|q| self.s.is_unentered_dependent_qualifier(q))
            {
                class = NameClass::Dependent;
            }
            if !doubt
                && !nondep_class
                && let (Some(q), NameClass::Type(_, d) | NameClass::TypeTemplate(d)) = (qual, class)
            {
                unknown |= self.s.found_in_dependent_base(q, d);
            }
            return Ok(((end, false, class, name, qual), unknown));
        }
    }

    /// Lookahead for a `decltype(e)::name` that was not parsed ahead
    /// (WP-843): when `e`, the tokens between the `decltype (` at `kw`
    /// and the `)` before the `::` at `cc`, is an unparenthesized
    /// id-expression naming a variable, data member or enumerator whose
    /// declared type is a non-dependent class or enumeration that is
    /// already defined ([dcl.type.decltype]/1.3: `decltype` gives that
    /// type), the class of `name` looked up in it, with the index after
    /// the qualified name. `None` when the scope needs the expression
    /// parsed (anything else), so the caller falls back to the tokens.
    pub(crate) fn peek_decltype_scope_name(
        &self,
        kw: usize,
        cc: usize,
    ) -> Option<(usize, NameClass)> {
        let (end, class, _) = self.scan_name(kw + 2)?;
        if end + 1 != cc || self.tok_at(end).kind != TokKind::Punct(Punct::RParen) {
            return None;
        }
        let NameClass::Value(d) = class else { return None };
        let decl = self.s.ast.decls.get(d);
        if !matches!(
            decl.kind(),
            DeclKind::Var | DeclKind::ParmVar | DeclKind::Field | DeclKind::EnumConstant
        ) {
            return None;
        }
        let ty = decl.ty()?;
        let t = &self.s.ast.types;
        if t.is_dependent(ty) || t.is_reference(ty) {
            return None;
        }
        let r = t.as_record(ty).or_else(|| t.as_enum(ty))?;
        let def = self.s.ast.definition(r)?;
        if self.s.is_dependent_ctx(def) {
            return None;
        }
        let (end, split, class, _, _) = self.scan_name_walk_in(cc + 1, Some(def)).ok()?;
        (!split).then_some((end, class))
    }

    /// Whether a name at token `i` may be qualified: not an identifier
    /// followed by neither `::` nor `<`. The qualified-name predicates
    /// below answer no for one without a scan, which would look the
    /// identifier up through every enclosing scope: a class head
    /// `struct C {` in N nested classes cost O(N^2) lookups (WP-2478).
    fn may_be_qualified_at(&self, i: usize) -> bool {
        self.ident_of(self.tok_at(i)).is_none()
            || matches!(Self::punct_of(self.tok_at(i + 1)), Some(Punct::ColonColon | Punct::Less))
    }

    /// Whether the name at token `i` is qualified by a non-dependent
    /// class or namespace in which lookup finds a non-type (a variable,
    /// function or enumerator).
    pub(crate) fn nontype_scope_name(&self, i: usize) -> bool {
        self.may_be_qualified_at(i)
            && matches!(
                self.scan_name_qual_at(i),
                Some((end, false, NameClass::Value(_), _, Some(q)))
                    if end > i + 1 && !self.s.is_dependent_ctx(q)
            )
    }

    /// Whether the name at token `i` is qualified by a non-dependent
    /// class or namespace in which lookup finds nothing (clang's
    /// `TryAnnotateName` giving `ANK_Unresolved` after a scope).
    pub(crate) fn unresolved_scope_name(&self, i: usize) -> bool {
        self.may_be_qualified_at(i)
            && matches!(
                self.scan_name_qual_at(i),
                Some((end, false, NameClass::Undeclared, _, Some(q)))
                    if end > i + 1 && !self.s.is_dependent_ctx(q)
            )
    }

    /// Whether the name at token `i` is qualified by a class or
    /// enumeration that is incomplete as a nested-name-specifier
    /// ([`Sema::nns_ctx_incomplete`]): the parse of the qualified name
    /// reports it, wherever it stands.
    ///
    /// [`Sema::nns_ctx_incomplete`]: kiln_sema::Sema::nns_ctx_incomplete
    pub(crate) fn incomplete_scope_name(&self, i: usize) -> bool {
        self.may_be_qualified_at(i)
            && matches!(
                self.scan_name_qual_at(i),
                Some((end, false, NameClass::Undeclared, _, Some(q)))
                    if end > i + 1 && self.s.nns_ctx_incomplete(q)
            )
    }

    /// Whether the template argument list between `<` at `lt` and its
    /// closer at `close` names a template parameter or a dependent name
    /// ([temp.dep.type]/7): lookahead approximation by the unqualified
    /// identifiers in it.
    fn template_args_dependent(&self, lt: usize, close: usize) -> bool {
        (lt + 1..close).any(|j| {
            let Some(name) = self.ident_of(self.tok_at(j)) else { return false };
            if matches!(
                Self::punct_of(self.tok_at(j - 1)),
                Some(Punct::ColonColon | Punct::Period | Punct::Arrow)
            ) {
                return false;
            }
            let kind = |d: DeclId| self.s.ast.decls.get(d).kind();
            let dep_ty = |d: DeclId| {
                self.s.ast.decls.get(d).ty().is_some_and(|t| self.s.is_dependent_type(t))
            };
            match self.s.classify_name(name, None) {
                NameClass::Dependent => true,
                NameClass::Type(t, d) => {
                    matches!(kind(d), DeclKind::TemplateTypeParm | DeclKind::TemplateTemplateParm)
                        || self.s.is_dependent_type(t)
                }
                NameClass::Value(d) => kind(d) == DeclKind::NonTypeTemplateParm || dep_ty(d),
                NameClass::TypeTemplate(d) => kind(d) == DeclKind::TemplateTemplateParm,
                _ => false,
            }
        })
    }

    /// Whether an argument of the list between `<` at `lt` and its closer
    /// at `close` is certainly dependent: it names a template parameter
    /// ([`Parser::names_dependent`]) and nothing that can hide it
    /// ([`Parser::may_hide_parameter`]). Only the arguments for the
    /// parameters in the bit set `used` count.
    fn template_args_certainly_dependent(&self, lt: usize, close: usize, used: u64) -> bool {
        let (mut start, mut k, mut arg) = (lt + 1, lt + 1, 0);
        loop {
            let p = Self::punct_of(self.tok_at(k));
            if k >= close || p == Some(Punct::Comma) {
                if used & (1 << arg) != 0
                    && self.names_dependent(start, k)
                    && !self.may_hide_parameter(start, k)
                {
                    return true;
                }
                if k >= close || arg == 63 {
                    return false;
                }
                (start, arg) = (k + 1, arg + 1);
            }
            // A bracket that does not close here is an operator (`<`).
            let end = match p {
                Some(Punct::Less) => {
                    self.skip_template_args(k).map(|(c, split)| c + usize::from(!split))
                }
                Some(Punct::LParen | Punct::LSquare | Punct::LBrace) => self.skip_balanced(k),
                _ => None,
            };
            k = end.filter(|&e| e > k && e <= close).unwrap_or(k + 1);
        }
    }

    /// Whether tokens `start..end` name a template parameter
    /// ([`Parser::template_args_dependent`]) or a class that is part of a
    /// template ([`Parser::is_templated_class`]).
    fn names_dependent(&self, start: usize, end: usize) -> bool {
        self.template_args_dependent(start - 1, end)
            || (start..end).any(|j| {
                self.ident_of(self.tok_at(j)).is_some_and(|name| {
                    !matches!(
                        Self::punct_of(self.tok_at(j - 1)),
                        Some(Punct::ColonColon | Punct::Period | Punct::Arrow)
                    ) && Self::punct_of(self.tok_at(j + 1)) != Some(Punct::Less)
                        && self.is_templated_class(self.s.classify_name(name, None))
                })
            })
    }

    /// Whether `class` is a class declared in a template, or the class
    /// template around this point, named without arguments
    /// ([temp.dep.type]/7).
    fn is_templated_class(&self, class: NameClass) -> bool {
        let record = match class {
            NameClass::TypeTemplate(d) => self.s.injected_class_decl(d),
            NameClass::Type(_, d) => {
                (self.s.ast.decls.get(d).kind() == DeclKind::CXXRecord).then_some(d)
            }
            _ => None,
        };
        record.is_some_and(|c| !self.s.is_nondependent_class_qualifier(c))
    }

    /// Whether the template argument in tokens `start..end`, which names a
    /// template parameter, may be the same for all of its values:
    /// `Always<Q>` with an alias template that ignores its parameter, a
    /// member of the current instantiation (`E<Q>::t` in `E`),
    /// `sizeof(N)` with a constant `N`, `decltype(sizeof(Q))`.
    fn may_hide_parameter(&self, start: usize, end: usize) -> bool {
        // The scope of the next name; `None` in a dependent type.
        let mut scope = Some(None);
        let mut size_of = false;
        let mut k = start;
        while k < end {
            let t = self.tok_at(k);
            let Some(name) = self.ident_of(t) else {
                match self.kw_of(t) {
                    Some(Kw::Template) => {}
                    Some(kw @ (Kw::Decltype | Kw::Typeof | Kw::TypeofUnqual)) => {
                        let Some(close) = self.skip_balanced(k + 1) else { return true };
                        let of_type = || {
                            kw != Kw::Decltype
                                && matches!(self.scan_name(k + 2),
                                    Some((e, NameClass::Type(..), _)) if e + 1 == close)
                                && !self.may_hide_parameter(k + 2, close - 1)
                        };
                        if self.names_dependent(k + 2, close - 1)
                            && !of_type()
                            && !self.certainly_type_dependent(k + 2, close - 1)
                        {
                            return true;
                        }
                        (scope, k) = (None, close);
                        continue;
                    }
                    Some(Kw::Sizeof | Kw::Alignof | Kw::GnuAlignof | Kw::DataSizeof) => {
                        size_of |= Self::punct_of(self.tok_at(k + 1)) != Some(Punct::Ellipsis);
                    }
                    _ if Self::punct_of(t) == Some(Punct::ColonColon) => {}
                    _ => scope = Some(None),
                }
                k += 1;
                continue;
            };
            let class = scope.map(|q| self.s.classify_name(name, q));
            let kind = |d: DeclId| self.s.ast.decls.get(d).kind();
            let mut next = k + 1;
            let mut dependent = false;
            if Self::punct_of(self.tok_at(next)) == Some(Punct::Less)
                && class.is_none_or(is_template_class)
                && let Some((close, split)) = self.skip_template_args(next)
            {
                dependent = self.names_dependent(next + 1, close);
                let used = match class {
                    Some(NameClass::TypeTemplate(d)) if kind(d) == DeclKind::TypeAliasTemplate => {
                        self.s.alias_used_params(d)
                    }
                    _ => u64::MAX,
                };
                if dependent && !self.template_args_certainly_dependent(next, close, used) {
                    return true;
                }
                next = close + usize::from(!split);
            }
            let scoped = Self::punct_of(self.tok_at(next)) == Some(Punct::ColonColon);
            scope = match class {
                None => None,
                Some(NameClass::TypeTemplate(d)) if dependent => {
                    if scoped && self.s.may_name_current_instantiation(d) {
                        return true;
                    }
                    None
                }
                Some(NameClass::Value(d))
                    if size_of && kind(d) == DeclKind::NonTypeTemplateParm =>
                {
                    return true;
                }
                Some(NameClass::Namespace(d)) => Some(Some(d)),
                Some(c) if scoped && self.is_templated_class(c) => return true,
                Some(NameClass::Type(t, d)) if scoped => {
                    if !self.s.is_dependent_type(t) {
                        Some(Some(d))
                    } else if self.s.ast.types.as_record(t).is_some() {
                        return true;
                    } else {
                        None
                    }
                }
                _ if scoped => return true,
                _ => None,
            };
            k = next;
        }
        false
    }

    /// Whether the operand of `decltype` in tokens `start..end` is
    /// certainly type-dependent ([temp.dep.expr]/1): it has a subexpression
    /// that is, outside a construct with a type of its own (`sizeof`, a
    /// cast or a conversion to a known type), none of which may be named
    /// before it.
    fn certainly_type_dependent(&self, start: usize, end: usize) -> bool {
        let mut k = start;
        while k < end {
            let t = self.tok_at(k);
            if self.ident_of(t).is_none() && Self::punct_of(t) != Some(Punct::ColonColon) {
                let sized = matches!(
                    self.kw_of(t),
                    Some(Kw::Sizeof | Kw::Alignof | Kw::GnuAlignof | Kw::Noexcept)
                );
                k = match Self::punct_of(self.tok_at(k + 1)) {
                    Some(Punct::LParen) if sized => match self.skip_balanced(k + 1) {
                        Some(close) => close,
                        None => return false,
                    },
                    // A keyword, a lambda-expression, a statement-expression.
                    _ if self.kw_of(t).is_some()
                        || matches!(Self::punct_of(t), Some(Punct::LSquare | Punct::LBrace)) =>
                    {
                        return false;
                    }
                    // A member of an object of known type.
                    None if matches!(Self::punct_of(t), Some(Punct::Period | Punct::Arrow)) => {
                        k + 2
                    }
                    _ => k + 1,
                };
                continue;
            }
            let Some((after, false, class, _)) = self.scan_name_at(k) else { return false };
            let p = Self::punct_of(self.tok_at(after));
            let opens = matches!(p, Some(Punct::LParen | Punct::LBrace));
            // A member of the current instantiation can have a known type.
            let member = |after| {
                matches!(Self::punct_of(self.tok_at(after)), Some(Punct::Period | Punct::Arrow))
            };
            let parameter = |t: QualType| {
                let types = &self.s.ast.types;
                let mut t = types.canonical(t).ty();
                while let TypeView::Pointer(x) | TypeView::LValueRef(x) | TypeView::RValueRef(x) =
                    types.view(t)
                {
                    t = types.canonical(x).ty();
                }
                matches!(types.view(t), TypeView::CanonTemplateTypeParm { .. })
            };
            let certain = match class {
                NameClass::Value(d) => {
                    self.names_unknown_member(k)
                        || self.s.ast.decls.get(d).ty().is_some_and(|t| {
                            self.s.is_dependent_type(t) && (!member(after) || parameter(t))
                        })
                }
                NameClass::Type(..) | NameClass::TypeTemplate(_) | NameClass::Dependent
                    if opens =>
                {
                    let known = !self.is_templated_class(class)
                        && match class {
                            NameClass::Type(t, _) => !self.s.is_dependent_type(t),
                            NameClass::TypeTemplate(_) => true,
                            _ => false,
                        };
                    let Some(close) = self.skip_balanced(after) else { return false };
                    let param = matches!(class, NameClass::Type(t, _) if parameter(t));
                    if known || self.may_hide_parameter(k, after) || (member(close) && !param) {
                        return false;
                    }
                    true
                }
                NameClass::Type(..) => return false,
                NameClass::Dependent => !self.may_hide_parameter(k, after),
                NameClass::FunctionTemplate(_) | NameClass::VarTemplate(_) => {
                    after > k + 1
                        && self.names_dependent(k + 1, after)
                        && !self.may_hide_parameter(k, after)
                }
                _ => false,
            };
            if certain {
                return true;
            }
            k = after;
        }
        false
    }

    /// Skips the template argument list whose `<` is at index `i`
    /// ([temp.names]/4): a `<` opens a nested list only after a name that
    /// classifies as a template (or after `template`); `>` (or each `>` of
    /// a `>>`-like token) closes the innermost list when no bracket is
    /// open inside it. Returns the index of the token that closes the
    /// list and whether it closed before that token's last character (a
    /// `>>` with one list open, `>>=`). A `>=` is a relational operator
    /// inside the list, never a closer. `None` if a bracket closes
    /// unbalanced, or a `;` or the end of input is reached first.
    ///
    /// Memoized per `<` index (spec/parse.md §2.5): nested lists are
    /// scanned by the enclosing list's scan, and each level of
    /// `A<B<C<...>>>` asks again when it is parsed, so without the memo
    /// the parse is quadratic in the nesting depth.
    pub(crate) fn skip_template_args(&self, i: usize) -> Option<(usize, bool)> {
        let stamp = self.s.lookup_stamp();
        if let Some(&r) = self.targs_memo.borrow_mut().valid_for(stamp).get(&i) {
            return r;
        }
        let r = self.scan_template_args(i);
        let mut m = self.targs_memo.borrow_mut();
        // A nested scan may have refreshed the memo; keep only results
        // computed under the current stamp.
        if m.stamp == stamp {
            let _ = m.map.insert(i, r);
        }
        r
    }

    /// Clears the template-argument memo: the token indices or the
    /// tokens themselves changed.
    fn forget_scans(&mut self) {
        let m = self.targs_memo.get_mut();
        m.map.clear();
        m.names.clear();
    }

    /// The token after splice `[: r :]` at `j` inside a template argument
    /// scan; the `<` after it opens a nested list (pushed on `stack`)
    /// when `template` (`templ_kw`) or `typename` precedes the splice.
    fn scan_splice_in_args(
        &self,
        j: usize,
        templ_kw: bool,
        stack: &mut Vec<Punct>,
    ) -> Option<usize> {
        let after = self.splice_end(j)?;
        let typename = self.kw_of(self.tok_at(j - 1)) == Some(Kw::Typename);
        if (templ_kw || typename) && self.tok_at(after).kind == TokKind::Punct(Punct::Less) {
            stack.push(Punct::Less);
            return Some(after + 1);
        }
        Some(after)
    }

    /// [`Parser::skip_template_args`] without the memo.
    #[allow(clippy::too_many_lines, reason = "one token-scanning loop, an arm per token kind")]
    fn scan_template_args(&self, i: usize) -> Option<(usize, bool)> {
        let mut stack = vec![Punct::Less];
        let mut j = i + 1;
        let mut after_template_kw = false;
        loop {
            let t = self.tok_at(j);
            let templ_kw = after_template_kw;
            after_template_kw = false;
            match t.kind {
                TokKind::Eof => return None,
                // A splice `[: r :]` is skipped whole (`>` is an operator
                // inside it); a `<` after it opens a list after
                // `template` or `typename` (P2996 [temp.names]/3).
                TokKind::Punct(Punct::SpliceOpen) => {
                    j = self.scan_splice_in_args(j, templ_kw, &mut stack)?;
                    continue;
                }
                TokKind::Identifier(_) if self.kw_of(t) == Some(Kw::Template) => {
                    after_template_kw = true;
                    j += 1;
                    continue;
                }
                TokKind::Identifier(_) if self.kw_of(t) == Some(Kw::Decltype) => {
                    // `decltype(e)::name<...>` (WP-119): the components'
                    // own lists are skipped with the name.
                    j = match self.decltype_scope_end(j) {
                        Some(cc) => self.skip_qualified_rest(cc).unwrap_or(cc + 1),
                        None => j + 1,
                    };
                    continue;
                }
                TokKind::Identifier(_)
                    if matches!(
                        self.kw_of(t),
                        Some(
                            Kw::StaticCast | Kw::DynamicCast | Kw::ReinterpretCast | Kw::ConstCast
                        )
                    ) && self.tok_at(j + 1).kind == TokKind::Punct(Punct::Less) =>
                {
                    // `static_cast<T>(e)` ([expr.post.general]): the cast's
                    // `<` always opens a type list of its own.
                    stack.push(Punct::Less);
                    j += 2;
                    continue;
                }
                TokKind::Identifier(_) if self.kw_of(t).is_some() => {
                    j += 1;
                    continue;
                }
                TokKind::Identifier(_) if templ_kw => {
                    // `template name<`: always a template-id.
                    if self.tok_at(j + 1).kind == TokKind::Punct(Punct::Less) {
                        stack.push(Punct::Less);
                        j += 2;
                    } else {
                        j += 1;
                    }
                    continue;
                }
                TokKind::Identifier(_) | TokKind::Punct(Punct::ColonColon) => {
                    if let Some((end, split, _, _)) = self.scan_name_at(j)
                        && end > j
                    {
                        if !split {
                            j = end;
                            continue;
                        }
                        // The name's own list took the first `>` of
                        // token `end`; the rest may close this one.
                        if let Some(r) =
                            close_angles(&mut stack, Self::punct_of(self.tok_at(end)), 1)
                        {
                            return Some((end, r));
                        }
                        j = end + 1;
                        continue;
                    }
                    // A member pointer's qualifier `X<T>::*` ([dcl.mptr];
                    // boost's `safe_bool<I base<I, T>::*>`) is no name on
                    // its own, but its components' lists are still nested
                    // lists: skipped up to the `*`.
                    if let Some(star) = self.member_pointer_at(j) {
                        j = star;
                        continue;
                    }
                    j += 1;
                    continue;
                }
                _ => {}
            }
            let Some(p) = Self::punct_of(t) else {
                j += 1;
                continue;
            };
            match p {
                Punct::LParen | Punct::LSquare | Punct::LBrace => stack.push(p),
                Punct::RParen | Punct::RSquare | Punct::RBrace => {
                    let want = match p {
                        Punct::RParen => Punct::LParen,
                        Punct::RSquare => Punct::LSquare,
                        _ => Punct::LBrace,
                    };
                    if stack.last() != Some(&want) {
                        return None;
                    }
                    stack.pop();
                }
                // A `;` ends the scan unless inside braces (a
                // requires-expression or lambda body in the argument).
                Punct::Semi if !stack.contains(&Punct::LBrace) => return None,
                // `>=` is a relational operator inside a template
                // argument ([temp.names]/4 splits only `>` and `>>`;
                // clang parses `B<n >= 1>` as one argument).
                Punct::GreaterEqual => {}
                _ => {
                    if let Some(r) = close_angles(&mut stack, Some(p), 0) {
                        return Some((j, r));
                    }
                }
            }
            j += 1;
        }
    }

    /// Consumes the first `>` of the current token (`>`, `>>`, `>=`,
    /// `>>=`) as the end of a template argument list ([temp.names]/4):
    /// the rest stays the current token. Returns the `>`'s location.
    pub(crate) fn split_greater(&mut self) -> Loc {
        let t = self.tok();
        let rest = match Self::punct_of(t) {
            Some(Punct::GreaterGreater) => Punct::Greater,
            Some(Punct::GreaterEqual) => Punct::Equal,
            Some(Punct::GreaterGreaterEqual) => Punct::GreaterEqual,
            _ => return self.bump().span.lo,
        };
        let lo = t.span.lo;
        let mid = lo.with_offset(1);
        self.s.note_split_greater(lo);
        if rest == Punct::Greater {
            self.s.note_split_greater(mid);
        }
        self.forget_scans();
        self.cur = Token {
            kind: TokKind::Punct(rest),
            span: Span::new(mid, t.span.hi),
            flags: TokFlags::empty(),
        };
        self.prev_hi = mid;
        self.prev_lo = lo;
        lo
    }

    /// The index of the `::` when a `decltype ( expression ) ::`, a
    /// splice-scope-specifier `[: r :] ::` or a pack-index-specifier
    /// `T ... [ expression ] ::` starts at token `i`
    /// ([expr.prim.id.qual]: a *computed-type-specifier* as the first
    /// component of a nested-name-specifier; [dcl.type.pack.index]).
    /// `decltype(auto)` is never one.
    pub(crate) fn decltype_scope_end(&self, i: usize) -> Option<usize> {
        let t = self.tok_at(i);
        match self.kw_of(t) {
            // A splice-scope-specifier `template [: r :] < args > ::`
            // ([expr.prim.id.qual]/1, P2996): `template` is required
            // before the arguments (as GCC 16.1).
            Some(Kw::Template) => {
                let after = self.splice_end(i + 1)?;
                if self.tok_at(after).kind != TokKind::Punct(Punct::Less) {
                    return None;
                }
                let (end, split) = self.skip_template_args(after)?;
                (!split && self.tok_at(end + 1).kind == TokKind::Punct(Punct::ColonColon))
                    .then_some(end + 1)
            }
            Some(Kw::Decltype) => {
                if self.tok_at(i + 1).kind != TokKind::Punct(Punct::LParen)
                    || (self.kw_of(self.tok_at(i + 2)) == Some(Kw::Auto)
                        && self.tok_at(i + 3).kind == TokKind::Punct(Punct::RParen))
                {
                    return None;
                }
                let after = self.skip_balanced(i + 1)?;
                (self.tok_at(after).kind == TokKind::Punct(Punct::ColonColon)).then_some(after)
            }
            Some(_) => None,
            None if matches!(t.kind, TokKind::Identifier(_)) => self.pack_index_scope_end(i),
            // A splice-scope-specifier `[: r :] ::` ([expr.prim.id.qual]/1).
            None => {
                let after = self.splice_end(i)?;
                (self.tok_at(after).kind == TokKind::Punct(Punct::ColonColon)).then_some(after)
            }
        }
    }

    /// [`Parser::decltype_scope_end`] for `T ... [ expression ] ::` with
    /// `T` a type name (C++26 [dcl.type.pack.index]).
    pub(crate) fn pack_index_scope_end(&self, i: usize) -> Option<usize> {
        if self.tok_at(i + 1).kind != TokKind::Punct(Punct::Ellipsis)
            || self.tok_at(i + 2).kind != TokKind::Punct(Punct::LSquare)
            || !matches!(self.scan_name(i), Some((e, NameClass::Type(..), _)) if e == i + 1)
        {
            return None;
        }
        let after = self.skip_balanced(i + 2)?;
        (self.tok_at(after).kind == TokKind::Punct(Punct::ColonColon)).then_some(after)
    }

    /// The index after the bracket group whose opener is token `i`
    /// (`None` at an unbalanced closer or the end of input).
    pub(crate) fn skip_balanced(&self, mut i: usize) -> Option<usize> {
        let mut stack: Vec<Punct> = Vec::new();
        loop {
            match self.tok_at(i).kind {
                TokKind::Eof => return None,
                TokKind::Punct(Punct::LParen) => stack.push(Punct::RParen),
                TokKind::Punct(Punct::LSquare) => stack.push(Punct::RSquare),
                TokKind::Punct(Punct::LBrace) => stack.push(Punct::RBrace),
                // A matching closer is popped by the guard.
                TokKind::Punct(c @ (Punct::RParen | Punct::RSquare | Punct::RBrace))
                    if stack.pop() != Some(c) =>
                {
                    return None;
                }
                _ => {}
            }
            i += 1;
            if stack.is_empty() {
                return Some(i);
            }
        }
    }

    /// At a `decltype ( expression ) ::` ([`Parser::decltype_scope_end`]),
    /// parses the decltype-specifier and records it as the pending first
    /// component of the nested-name-specifier at the `::`, diagnosing a
    /// type that is not a class or enumeration. True if the current token
    /// is then that `::` (whose annotation may carry an error).
    pub(crate) fn annotate_decltype_scope(&mut self) -> bool {
        if self.decltype_scope_at(self.pos).is_some() {
            return true;
        }
        let loc = self.loc();
        if self.kw() == Some(Kw::Template) && self.peek_is(1, Punct::SpliceOpen) {
            // `template [: r :] < args > ::`: the specialization is the scope.
            self.bump();
            let open = self.loc();
            let (e, _) = self.parse_splice_specifier().unzip();
            let ty = match e {
                Some(e) if self.at(Punct::Less) => self
                    .parse_template_arg_list()
                    .and_then(|(args, _, r)| self.s.act_on_splice_template_type(e, &args, open, r)),
                _ => None,
            };
            if !self.at(Punct::ColonColon) {
                return false;
            }
            let require_complete = !self.peek_is(1, Punct::Star);
            let collecting = self.s.push_attempt_collector();
            let qual =
                ty.and_then(|t| self.s.act_on_nested_name_decltype(t, loc, require_complete));
            if collecting {
                let attempts = self.s.pop_attempt_collector();
                self.s.finish_decltype_scope_attempts(loc, attempts);
            }
            let link = self.s.ast.written_refs.specifier_link(loc);
            self.set_decltype_scope_link(qual, loc, link);
            return true;
        }
        if self.at_splice() {
            let e = self.parse_splice_operand();
            if !self.at(Punct::ColonColon) {
                return false;
            }
            let require_complete = !self.peek_is(1, Punct::Star);
            let qual = e.and_then(|e| self.s.act_on_nested_name_splice(e, loc, require_complete));
            let link = if let Some((ns, _)) = qual
                && matches!(
                    self.s.ast.decls.get(ns).kind(),
                    DeclKind::Namespace | DeclKind::TranslationUnit
                ) {
                self.s.ast.written_refs.specifier_link_in_namespace(loc, ns)
            } else {
                self.s.ast.written_refs.specifier_link(loc)
            };
            self.set_decltype_scope_link(qual, loc, link);
            return true;
        }
        let is_pack_index = self.ident().is_some();
        let (ty, link) = if is_pack_index {
            self.parse_pack_index_scope(loc)
        } else {
            let ty = self.parse_decltype_specifier().1;
            (ty, self.s.ast.written_refs.specifier_link(loc))
        };
        if !self.at(Punct::ColonColon) {
            return false;
        }
        let require_complete = !self.peek_is(1, Punct::Star);
        let qual = if is_pack_index {
            let qual_place = match link.link() {
                kiln_ast::written_refs::QualLink::Entry(id) => {
                    Some(kiln_sema::performer::Performer::written_type(id, loc))
                }
                _ => None,
            };
            ty.and_then(|t| {
                self.s.with_selection_place(qual_place, |s| {
                    s.act_on_nested_name_decltype(t, loc, require_complete)
                })
            })
        } else {
            let collecting = self.s.push_attempt_collector();
            let qual =
                ty.and_then(|t| self.s.act_on_nested_name_decltype(t, loc, require_complete));
            if collecting {
                let attempts = self.s.pop_attempt_collector();
                self.s.finish_decltype_scope_attempts(loc, attempts);
            }
            qual
        };
        self.set_decltype_scope_link(qual, loc, link);
        true
    }

    /// After `typename`, at `[: r :] < args > ::`: the index of that `::`
    /// ([temp.names]/3: the `<` after a splice-specifier that follows
    /// `typename` opens a template argument list).
    pub(crate) fn typename_splice_scope_end(&self) -> Option<usize> {
        let after = self.splice_end(self.pos)?;
        if self.tok_at(after).kind != TokKind::Punct(Punct::Less) {
            return None;
        }
        let (end, split) = self.skip_template_args(after)?;
        (!split && self.tok_at(end + 1).kind == TokKind::Punct(Punct::ColonColon))
            .then_some(end + 1)
    }

    /// The token index past `[: r :] [< args >] {:: name [< args >]}` at
    /// token `i` after `typename` (lookahead; the qualified name a
    /// splice-specialization-specifier scopes, [temp.names]/3).
    pub(crate) fn typename_splice_end(&self, i: usize) -> Option<usize> {
        let mut e = self.splice_spec_end(i)?;
        while self.tok_at(e).kind == TokKind::Punct(Punct::ColonColon)
            && self.ident_of(self.tok_at(e + 1)).is_some()
        {
            e += 2;
            if self.tok_at(e).kind == TokKind::Punct(Punct::Less) {
                e = self.skip_template_args(e)?.0 + 1;
            }
        }
        Some(e)
    }

    /// Records `qual` (made from the tokens before the current `::`, a
    /// splice specifier whose first token is at `loc`) as the pending
    /// first component of the nested-name-specifier there.
    pub(crate) fn set_decltype_scope(&mut self, qual: Option<(DeclId, NnsId)>, loc: Loc) {
        let link = self.s.ast.written_refs.specifier_link(loc);
        self.set_decltype_scope_link(qual, loc, link);
    }

    fn set_decltype_scope_link(
        &mut self,
        qual: Option<(DeclId, NnsId)>,
        loc: Loc,
        link: RefQualifier,
    ) {
        if let Some((d, n)) = qual {
            if kiln_ast::assoc::is_class_kind(self.s.ast.decls.get(d).kind()) {
                self.s.ast.written_refs.note_specifier_class(link, self.s.ast.first(d));
            }
            self.s.note_written_specifier_qualifier(link, n);
        }
        self.decltype_scope =
            Some(DecltypeScope { level: self.replay.len(), pos: self.pos, qual, loc, link });
    }

    /// At a `T ... [ expression ] ::` ([`Parser::pack_index_scope_end`]),
    /// parses the pack-index-specifier up to the `::`, with the
    /// written-reference link of the pack's name `T` (role `nns`, the
    /// next component's qualifier; spec/ast.md §18.4). No type after an
    /// error.
    fn parse_pack_index_scope(&mut self, loc: Loc) -> (Option<QualType>, RefQualifier) {
        let Some((_, NameClass::Type(ty, d), name)) = self.scan_name(self.pos) else {
            return (None, RefQualifier::NONE);
        };
        let name_span = self.bump().span;
        self.s.mark_type_referenced(d);
        self.s.check_type_name_access(name, None, d, loc);
        let link = if self.s.records_written_refs() {
            self.s.note_written_nns_decl(name_span, Some(d), RefQualifier::NONE)
        } else {
            RefQualifier::NONE
        };
        let ty = match self.parse_pack_index(loc) {
            Ok(Some((ellipsis, index, _))) => {
                let ty = self.s.act_pack_indexing_type_named(ty, name, loc, ellipsis, index);
                (!self.s.is_error_type(ty)).then_some(ty)
            }
            _ => None,
        };
        if let Some(ty) = ty
            && let kiln_ast::written_refs::QualLink::Entry(pack) = link.link()
        {
            self.s.ast.written_refs.mark_pack_index_qualifier(pack);
            if self.s.ast.types.is_dependent(ty) {
                self.s.ast.written_refs.note_dependent_type_qualifier(link);
            }
        }
        (ty, link)
    }

    /// The index of the last `::` of the qualified name at token `i`
    /// when its qualifier is a class template specialization `X<A...>`
    /// in which the lookahead does not find the name: the lookahead
    /// looks in `X`'s primary pattern only, and the name may be declared
    /// by a partial or explicit specialization, or inherited from a base
    /// the specialization's instantiation names. Such a qualifier is
    /// parsed ahead ([`Parser::annotate_template_scope`]), as clang
    /// annotates a scope before disambiguating.
    pub(crate) fn template_scope_end(&self, i: usize) -> Option<usize> {
        let min_cc = if let Some(d) = self.decltype_scope_at(i) {
            d.qual?;
            i + 1
        } else if let Some(a) = self.annotated_scope_at(i) {
            a.qual?;
            a.cc + 1
        } else if self.decltype_scope_end(i).is_some() {
            return None;
        } else {
            i + 1
        };
        let (end, split, class, _, qual) = self.scan_name_qual_at(i)?;
        let q = qual?;
        if split
            || !matches!(class, NameClass::Dependent | NameClass::Undeclared)
            || end < min_cc + 2
            || !self.unresolved_specialization_scope(q)
            || self.tok_at(end - 2).kind != TokKind::Punct(Punct::ColonColon)
        {
            return None;
        }
        Some(end - 2)
    }

    /// True if the lookahead's scope `q` stands for a class template
    /// specialization it cannot look into: a class template (`X<A>::`,
    /// looked up in the primary pattern), a member class of a class
    /// template's pattern (`X<A>::Regular::`, `X<A>::Mid::Regular::`;
    /// WP-4103) or an uninstantiated specialization / member class of one,
    /// a typedef naming a specialization that is not instantiated yet
    /// (`hours::period` with `typedef duration<long, ratio<3600>> hours`),
    /// an alias template whose pattern names no class template it can
    /// follow (`A<R>::` with `template<class T> using A = decltype(f(T()))`),
    /// a member typedef of a class template's pattern naming a dependent
    /// type (`rr<V>::type::`; WP-724), or a member typedef of a class
    /// template's primary pattern reached through `X<A>::m::` (an explicit
    /// or partial specialization may declare `m` otherwise: folly's
    /// `clock_traits<steady_clock>::spec::`; WP-726).
    pub(crate) fn unresolved_specialization_scope(&self, q: DeclId) -> bool {
        use kiln_ast::decl::DeclKind;
        let ast = &self.s.ast;
        match ast.decls.get(q).kind() {
            DeclKind::ClassTemplate | DeclKind::TypeAliasTemplate => true,
            DeclKind::CXXRecord => {
                (ast.definition(q).is_none()
                    && (ast.spec_info(ast.first(q)).is_some()
                        || ast.member_spec_info(ast.first(q)).is_some()))
                    || self.in_noncurrent_class_template_pattern(q)
            }
            DeclKind::Typedef | DeclKind::TypeAlias => {
                let ty = ast.decls.get(q).ty().unwrap_or(QualType::ERROR);
                ast.types.as_record(ty).is_some_and(|r| {
                    ast.definition(r).is_none()
                        && (ast.spec_info(ast.first(r)).is_some()
                            || ast.member_spec_info(ast.first(r)).is_some())
                }) || self.s.is_dependent_type(ty) && self.in_class_template_pattern(q)
                    || self.in_noncurrent_class_template_pattern(q)
            }
            _ => false,
        }
    }

    /// Whether `d` is declared inside a class template's pattern (at any
    /// member class nesting depth, e.g. `O<T>::Regular` or
    /// `O<T>::Mid::Regular`) that cannot name the current instantiation here.
    fn in_noncurrent_class_template_pattern(&self, d: DeclId) -> bool {
        use kiln_ast::decl::DeclKind;
        let ast = &self.s.ast;
        let mut cur = ast.decls.get(d).ctx();
        for _ in 0..64 {
            let Some(c) = cur else { return false };
            if ast.decls.get(c).kind() != DeclKind::CXXRecord {
                return false;
            }
            if let Some(t) = ast.described_template(ast.first(c))
                && ast.decls.get(t).kind() == DeclKind::ClassTemplate
            {
                return !self.s.may_name_current_instantiation(t);
            }
            cur = ast.decls.get(c).ctx();
        }
        false
    }

    /// Whether `d` is a member of a class template's pattern: a member
    /// typedef naming a template parameter (`rr<V>::type::` with
    /// `typedef T type;` in `rr`'s pattern) that the lookahead reached
    /// through a specialization it does not instantiate (WP-724).
    fn in_class_template_pattern(&self, d: DeclId) -> bool {
        use kiln_ast::decl::DeclKind;
        let ast = &self.s.ast;
        ast.decls
            .get(d)
            .ctx()
            .and_then(|c| ast.described_template(c))
            .is_some_and(|t| ast.decls.get(t).kind() == DeclKind::ClassTemplate)
    }

    /// At a qualified name whose qualifier the lookahead cannot resolve
    /// ([`Parser::template_scope_end`]): parses the qualifier up to (not
    /// including) its last `::` and records it as that `::`'s pending
    /// scope, like a `decltype(e)::` ([`Parser::annotate_decltype_scope`]).
    /// True if the current token is then that `::`.
    pub(crate) fn annotate_template_scope(&mut self) -> bool {
        let Some(cc) = self.template_scope_end(self.pos) else { return false };
        let loc = self.decltype_scope_at(self.pos).map_or_else(|| self.loc(), |d| d.loc);
        let r = self.parse_nested_name_upto(Some(cc));
        if self.pos != cc || !self.at(Punct::ColonColon) {
            return false;
        }
        let qual = r.ok().flatten().map(|q| (q.ctx, q.nns));
        let link = self.nns_link;
        self.decltype_scope =
            Some(DecltypeScope { level: self.replay.len(), pos: self.pos, qual, loc, link });
        true
    }

    /// Repeatedly annotates nested specialization scopes starting at `self.pos`
    /// (e.g. `P<1+2>::Regular::New<1+1>::T` where resolving `P<3>::Regular`
    /// reveals another specialization scope `New<1+1>::`; WP-4133, WP-4197).
    pub(crate) fn annotate_template_scope_loop(&mut self) {
        for _ in 0..16 {
            if !self.annotate_template_scope() {
                break;
            }
        }
    }

    /// Pre-annotated lookahead scope starting at token `i`, if any (WP-4149).
    fn annotated_scope_at(&self, i: usize) -> Option<AnnotatedScope> {
        let lvl = self.replay.len();
        self.annotated_scopes.iter().copied().find(|a| {
            a.level == lvl
                && a.start == i
                && self.tok_at(a.start).span.lo == a.loc
                && self.tok_at(a.cc).kind == TokKind::Punct(Punct::ColonColon)
        })
    }

    /// True when token `i` starts a pre-annotated lookahead scope (WP-4149).
    pub(crate) fn has_annotated_scope_at(&self, i: usize) -> bool {
        self.annotated_scope_at(i).is_some()
    }

    /// True when token `i` starts a pre-annotated lookahead scope whose parse
    /// failed (already diagnosed; WP-4149).
    pub(crate) fn is_failed_annotated_scope_at(&self, i: usize) -> bool {
        self.annotated_scope_at(i).is_some_and(|a| a.qual.is_none())
    }

    /// If token `i` starts a failed pre-annotated lookahead scope, returns the
    /// token index past the qualified name following its trailing `::` so
    /// tentative disambiguation can continue past it (WP-4198).
    pub(crate) fn failed_annotated_scope_end(&self, i: usize) -> Option<usize> {
        let a = self.annotated_scope_at(i).filter(|a| a.qual.is_none())?;
        self.skip_qualified_rest(a.cc).or(Some(a.cc + 1))
    }

    /// Whether any template-argument list strictly inside `start..cc` appears
    /// dependent (so tentative lookahead should leave it dependent instead of
    /// annotating it early; WP-4149).
    fn has_dependent_template_args_in(&self, start: usize, cc: usize) -> bool {
        let mut j = start;
        while j < cc {
            if self.tok_at(j).kind == TokKind::Punct(Punct::Less)
                && let Some((close, false)) = self.skip_template_args(j)
                && close < cc
            {
                if self.template_args_dependent(j, close) {
                    return true;
                }
                j = close + 1;
                continue;
            }
            j += 1;
        }
        false
    }

    /// If token `i` starts an unannotated non-dependent specialization or
    /// `decltype` scope whose final name could not be definitively classified
    /// read-only, returns the token index of the `::` before that final name
    /// so [`Parser::annotate_scope_at`] can resolve it (WP-4149, WP-4197).
    pub(crate) fn unannotated_scope_end(&self, i: usize) -> Option<usize> {
        if self.decltype_scope_at(i).is_some() {
            return None;
        }
        if let Some(a) = self.annotated_scope_at(i) {
            a.qual?;
            let cc = self.template_scope_end(i)?;
            return (!self.has_dependent_template_args_in(a.cc + 1, cc)).then_some(cc);
        }
        if let Some(cc) = self.template_scope_end(i) {
            return (!self.has_dependent_template_args_in(i, cc)).then_some(cc);
        }
        if let Some(cc) = self.decltype_scope_end(i)
            && self.kw_of(self.tok_at(i)) == Some(Kw::Decltype)
            && self.peek_decltype_scope_name(i, cc).is_none()
            && !self.template_args_dependent(i + 1, cc - 1)
        {
            let end = self.skip_qualified_rest(cc)?;
            let last_cc = if end >= cc + 2
                && self.tok_at(end - 2).kind == TokKind::Punct(Punct::ColonColon)
            {
                end - 2
            } else {
                cc
            };
            return (!self.has_dependent_template_args_in(i, last_cc)).then_some(last_cc);
        }
        None
    }

    /// Repeatedly annotates any unannotated non-dependent specialization or
    /// `decltype` scopes starting at lookahead position `i` (WP-4196, WP-4197).
    pub(crate) fn annotate_scope_loop_at(&mut self, i: usize) {
        for _ in 0..16 {
            let Some(cc) = self.unannotated_scope_end(i) else { break };
            if !self.annotate_scope_at(i, cc) {
                break;
            }
        }
    }

    /// Parses the qualifier spanning tokens `start..cc` ahead at a lookahead
    /// position without advancing `self.pos`, caching the resolved scope in
    /// [`Parser::annotated_scopes`] so subsequent tentative scans classify the
    /// name after `cc` in the real specialization and the real parser promotes
    /// it via [`Parser::promote_annotated_scope_here`] without re-parsing or
    /// creating orphan expressions (WP-4149, WP-4197). When an earlier prefix
    /// `start..=prev.cc` is already cached, extends it from `prev.cc` without
    /// re-parsing the prefix.
    pub(crate) fn annotate_scope_at(&mut self, start: usize, cc: usize) -> bool {
        if cc <= start || self.tok_at(cc).kind != TokKind::Punct(Punct::ColonColon) {
            return false;
        }
        let outer_level = self.replay.len();
        let prev_idx = self.annotated_scopes.iter().position(|a| {
            a.level == outer_level
                && a.start == start
                && self.tok_at(a.start).span.lo == a.loc
                && self.tok_at(a.cc).kind == TokKind::Punct(Punct::ColonColon)
        });
        let prev = prev_idx.map(|idx| self.annotated_scopes[idx]);
        if let Some(p) = prev
            && (p.qual.is_none() || cc <= p.cc)
        {
            return false;
        }
        let replay_start = prev.map_or(start, |p| p.cc);
        // Pull tokens through `cc + 1` first so any preprocessor events at or
        // before `cc` are queued; bail if a pragma event lies in the span.
        let toks: Vec<Token> = (replay_start..=cc + 1).map(|j| self.tok_at(j)).collect();
        let has_event = match self.replay.last() {
            Some(r) => r.events.front().is_some_and(|(at, _)| *at <= cc),
            None => self.src.borrow().has_event(cc),
        };
        if has_event {
            return false;
        }
        let loc = prev.map_or_else(|| toks[0].span.lo, |p| p.loc);
        let end_loc = toks.last().map_or(Loc::INVALID, |t| t.span.hi);
        let rel_cc = cc - replay_start;
        let is_direct_decltype = prev.is_none() && self.decltype_scope_end(start) == Some(cc);
        let wmark = self.s.ast.written_ref_mark();
        let saved_nns_link = self.nns_link;
        let saved_nns_last_loc = self.nns_last_loc;
        let saved_decltype_scope = self.decltype_scope.take();

        self.begin_replay(toks, end_loc);
        if let Some(p) = prev {
            self.nns_link = p.link;
            self.nns_last_loc = p.nns_last_loc;
            self.decltype_scope = Some(DecltypeScope {
                level: self.replay.len(),
                pos: 0,
                qual: p.qual,
                loc: p.loc,
                link: p.link,
            });
        }
        let (ok, qual, link, nns_last_loc) = if is_direct_decltype {
            let parsed = self.annotate_decltype_scope();
            let ds = self.decltype_scope.take();
            match ds {
                Some(d) => (true, d.qual, d.link, Loc::INVALID),
                None => (parsed, None, RefQualifier::NONE, Loc::INVALID),
            }
        } else {
            let r = self.parse_nested_name_upto(Some(rel_cc));
            match r {
                Ok(Some(q)) if self.pos == rel_cc && self.at(Punct::ColonColon) => {
                    (true, Some((q.ctx, q.nns)), self.nns_link, self.nns_last_loc)
                }
                Err(()) => (true, None, self.nns_link, self.nns_last_loc),
                _ => (false, None, RefQualifier::NONE, Loc::INVALID),
            }
        };
        self.end_replay();

        self.nns_link = saved_nns_link;
        self.nns_last_loc = saved_nns_last_loc;
        self.decltype_scope = saved_decltype_scope;
        if self.s.records_ref_marks() {
            self.s.note_token_end(self.prev_hi, self.cur.span.hi);
        }
        if !ok {
            return false;
        }
        let wref_end = self.s.ast.written_refs.len() as u32;
        let tl_end = self.s.ast.written_refs.token_less_len() as u32;
        let entry = AnnotatedScope {
            level: outer_level,
            start,
            cc,
            qual,
            loc,
            link,
            nns_last_loc,
            wref_range: (
                prev.map_or(wmark.entries, |p| p.wref_range.0.min(wmark.entries)),
                wref_end,
            ),
            tl_range: (
                prev.map_or(wmark.token_less, |p| p.tl_range.0.min(wmark.token_less)),
                tl_end,
            ),
            decls_before: prev.map_or(wmark.decls, |p| p.decls_before.min(wmark.decls)),
        };
        if let Some(idx) = prev_idx {
            self.annotated_scopes[idx] = entry;
        } else {
            self.annotated_scopes.push(entry);
        }
        self.forget_scans();
        true
    }

    /// If a pre-annotated lookahead scope starts at `self.pos`, consumes its
    /// tokens up to its trailing `::` and installs it as `self.decltype_scope`
    /// so the parser reuses the already-resolved qualifier (WP-4149).
    pub(crate) fn promote_annotated_scope_here(&mut self) -> bool {
        if self.annotated_scopes.is_empty() {
            return false;
        }
        let lvl = self.replay.len();
        let pos = self.pos;
        let Some(idx) = self.annotated_scopes.iter().position(|a| {
            a.level == lvl
                && a.start == pos
                && self.tok_at(a.start).span.lo == a.loc
                && self.tok_at(a.cc).kind == TokKind::Punct(Punct::ColonColon)
        }) else {
            return false;
        };
        let a = self.annotated_scopes.remove(idx);
        while self.pos < a.cc && !self.at_eof() {
            self.bump();
        }
        self.nns_link = a.link;
        self.nns_last_loc = a.nns_last_loc;
        self.decltype_scope = Some(DecltypeScope {
            level: lvl,
            pos: self.pos,
            qual: a.qual,
            loc: a.loc,
            link: a.link,
        });
        if self.param_recovery.is_some()
            && (a.wref_range.0 < a.wref_range.1 || a.tl_range.0 < a.tl_range.1)
        {
            self.promoted_wrefs.push(PromotedWrefs {
                wref: a.wref_range,
                tl: a.tl_range,
                decls: a.decls_before,
            });
        }
        true
    }

    /// Claims any written-reference ranges from pre-annotated scopes promoted
    /// since `mark` on behalf of `decl`, then pops them (WP-4149).
    pub(crate) fn claim_promoted_wrefs_since(&mut self, mark: usize, decl: Option<DeclId>) {
        if self.promoted_wrefs.len() <= mark {
            return;
        }
        for p in self.promoted_wrefs.drain(mark..) {
            self.s.claim_written_ref_range(
                p.wref.0 as usize..p.wref.1 as usize,
                p.tl.0 as usize..p.tl.1 as usize,
                p.decls,
                decl,
            );
        }
    }

    /// The pending decltype qualifier whose `::` is token `i`.
    fn decltype_scope_at(&self, i: usize) -> Option<DecltypeScope> {
        self.decltype_scope.filter(|d| d.level == self.replay.len() && d.pos == i)
    }

    /// At the `::` of a pending decltype qualifier at token `i`: the
    /// scope it names (`Err` after an error).
    pub(crate) fn decltype_scope_qual_at(&self, i: usize) -> Option<Result<DeclId, ()>> {
        self.decltype_scope_at(i).map(|d| d.qual.map(|q| q.0).ok_or(()))
    }

    /// After a nested-name-specifier that failed just past one of its
    /// `::`s: skips the components that follow it
    /// ([`Parser::skip_qualified_rest`]).
    pub(crate) fn skip_after_failed_qualifier(&mut self) {
        let Some(cc) = self.pos.checked_sub(1) else { return };
        if self.tok_at(cc).kind != TokKind::Punct(Punct::ColonColon) {
            return;
        }
        if let Some(end) = self.skip_qualified_rest(cc) {
            while self.pos < end {
                self.bump();
            }
        }
    }

    /// The index after the components following the `::` at token `cc`,
    /// skipped without classifying them (the scope is unknown): `template`,
    /// identifiers, template argument lists after a `<` that close, and
    /// `::`s (not a `::*`). `None` if no identifier follows a `::`.
    pub(crate) fn skip_qualified_rest(&self, cc: usize) -> Option<usize> {
        let mut i = cc + 1;
        loop {
            if self.kw_of(self.tok_at(i)) == Some(Kw::Template) {
                i += 1;
            }
            self.ident_of(self.tok_at(i))?;
            i += 1;
            if self.tok_at(i).kind == TokKind::Punct(Punct::Less) {
                // Not an argument list unless it closes (`x < y` is an
                // expression).
                let Some((close, split)) = self.skip_template_args(i) else { return Some(i) };
                if split {
                    return Some(close);
                }
                i = close + 1;
            }
            if self.tok_at(i).kind != TokKind::Punct(Punct::ColonColon)
                || self.tok_at(i + 1).kind == TokKind::Punct(Punct::Star)
            {
                return Some(i);
            }
            i += 1;
        }
    }

    /// Where a name starting at the current token begins: the `decltype`
    /// of a pending decltype qualifier, else the current token.
    pub(crate) fn name_begin(&self) -> Loc {
        self.decltype_scope_at(self.pos).map_or_else(|| self.loc(), |d| d.loc)
    }

    /// True when the current token is the `::` of a pending decltype
    /// qualifier that named a scope (no error).
    pub(crate) fn decltype_scope_ok(&self) -> bool {
        self.decltype_scope_at(self.pos).is_some_and(|d| d.qual.is_some())
    }

    /// Skips the rest of a qualified name after a `decltype(e)` qualifier
    /// that was diagnosed (clang recovers silently): `::`, then
    /// `template`, identifiers, template argument lists and `::`s.
    pub(crate) fn skip_failed_decltype_scope(&mut self) {
        if !self.at(Punct::ColonColon) {
            return;
        }
        self.bump();
        loop {
            if self.kw_of(self.tok()) == Some(Kw::Template) {
                self.bump();
            }
            if self.ident_of(self.tok()).is_none() {
                return;
            }
            self.bump();
            if self.at(Punct::Less)
                && let Some((close, false)) = self.skip_template_args(self.pos)
            {
                while self.pos <= close && !self.at_eof() {
                    self.bump();
                }
            }
            if !self.at(Punct::ColonColon) {
                return;
            }
            self.bump();
        }
    }

    /// True when the current token is the `::` of a pending decltype
    /// qualifier.
    pub(crate) fn at_decltype_scope(&self) -> bool {
        self.is_decltype_scope_at(self.pos)
    }

    /// True when token `i` is the `::` of a pending decltype qualifier.
    pub(crate) fn is_decltype_scope_at(&self, i: usize) -> bool {
        self.decltype_scope_at(i).is_some()
    }

    /// Parses an optional nested-name-specifier (`::`, `N::`, `N::M::`),
    /// diagnosing unknown names. Returns `Ok(None)` when there is none,
    /// `Err(())` after an error.
    pub(crate) fn parse_nested_name(&mut self) -> Result<Option<DeclId>, ()> {
        Ok(self.parse_nested_name_nns()?.map(|q| q.ctx))
    }

    /// [`Parser::parse_nested_name`], also building the specifier as
    /// written (namespace aliases and typedef names kept).
    pub(crate) fn parse_nested_name_nns(&mut self) -> Result<Option<Qualifier>, ()> {
        self.parse_nested_name_upto(None)
    }

    /// [`Parser::parse_nested_name_nns`], stopping before the `::` at
    /// token index `limit` (left unconsumed) when there is one.
    pub(crate) fn parse_nested_name_upto(
        &mut self,
        limit: Option<usize>,
    ) -> Result<Option<Qualifier>, ()> {
        self.parse_nested_name_with_partial_args(limit, None)
    }

    /// Also captures the argument entries of a partial specialization
    /// named in a qualified member declarator-id (§18.19).
    #[allow(clippy::too_many_lines, reason = "one loop over the specifier's components")]
    pub(crate) fn parse_nested_name_with_partial_args(
        &mut self,
        limit: Option<usize>,
        mut partial_args: Option<&mut Option<(u32, u32)>>,
    ) -> Result<Option<Qualifier>, ()> {
        let mut start = self.loc();
        let mut qual: Option<(DeclId, NnsId)> = None;
        // The written-reference qualifier link (spec/ast.md §18.4).
        let mut link = RefQualifier::NONE;
        self.nns_last_loc = Loc::INVALID;
        self.promote_annotated_scope_here();
        if self.decltype_scope_end(self.pos).is_some() {
            let saved = self.s.suspend_member_qualifier();
            self.annotate_decltype_scope();
            self.s.restore_member_qualifier(saved);
        }
        if let Some(d) = self.decltype_scope_at(self.pos) {
            self.bump();
            start = d.loc;
            link = d.link;
            qual = Some(d.qual.ok_or(())?);
        } else if self.at(Punct::ColonColon) {
            let colon = self.bump().span.lo;
            qual = Some((self.s.ast.tu, self.s.nns_global()));
            link = self.s.ast.written_refs.global_link(colon);
        }
        loop {
            // `nns template name<args>::` ([temp.names]/5).
            let template_kw = qual.is_some()
                && self.kw_of(self.tok_at(self.pos)) == Some(Kw::Template)
                && self.ident_of(self.tok_at(self.pos + 1)).is_some();
            let k = usize::from(template_kw);
            let Some(name) = self.ident_of(self.tok_at(self.pos + k)) else { break };
            let next = self.tok_at(self.pos + k + 1).kind;
            if !template_kw && next == TokKind::Punct(Punct::ColonColon) {
                let stop = limit == Some(self.pos + 1);
                let name_span = self.bump().span;
                let loc = name_span.lo;
                self.nns_last_loc = loc;
                let cc = self.tok().span.lo;
                if !stop {
                    self.bump();
                }
                let require_complete =
                    !if stop { self.peek_is(1, Punct::Star) } else { self.at(Punct::Star) };
                self.s.nns_start = Some(start);
                let collecting = self.s.push_attempt_collector();
                let q = self.s.act_on_nested_name_component(qual, name, loc, require_complete);
                self.s.nns_start = None;
                let attempts = if collecting {
                    self.s.pop_attempt_collector()
                } else {
                    kiln_sema::AttemptBuf::new()
                };
                let Some(q) = q else {
                    self.s.propagate_selection_attempts(attempts);
                    return Err(());
                };
                let prev_link = link;
                if self.s.records_written_refs() {
                    link = self.s.note_written_nns(name_span, q.1, None, link);
                }
                let nns_place = (link != prev_link)
                    .then(|| match link.link() {
                        kiln_ast::written_refs::QualLink::Entry(id) => {
                            Some(kiln_sema::performer::Performer::written_type(id, name_span.lo))
                        }
                        _ => None,
                    })
                    .flatten();
                if !attempts.is_empty() {
                    if let Some(p) = nns_place {
                        self.s.attach_selection_attempts(p, attempts);
                    } else {
                        self.s.propagate_selection_attempts(attempts);
                    }
                }
                // The next name is looked up in `q`, which must be
                // complete; a pointer-to-member's class need not be
                // ([dcl.mptr]/1, clang checks only at lookup).
                if !stop && !self.at(Punct::Star) {
                    self.s.nns_start = Some(start);
                    if !self
                        .s
                        .with_selection_place(nns_place, |s| s.require_complete_nns_ctx(q.0, loc))
                    {
                        // Recover past the rest of the specifier, as
                        // clang's invalid `CXXScopeSpec` does; the caller
                        // sees the final name.
                        self.skip_nested_name_rest();
                        return Err(());
                    }
                }
                self.s.act_on_nns_component_use(q.1, cc);
                qual = Some(q);
                if stop {
                    break;
                }
                continue;
            }
            if next != TokKind::Punct(Punct::Less) {
                break;
            }
            // `name < args > ::` with the list closing on a whole `>`.
            match self.skip_template_args(self.pos + k + 1) {
                Some((close, false))
                    if self.tok_at(close + 1).kind == TokKind::Punct(Punct::ColonColon) => {}
                _ => break,
            }
            let dep_prefix = qual.is_some_and(|(c, _)| {
                self.s.is_dependent_ctx(c) || self.s.is_unentered_dependent_member_qualifier(c)
            });
            let member = if qual.is_none() && !template_kw {
                // `x.X<int>::f()`: a member template of the object's class
                // first ([basic.lookup.qual.general]/2).
                self.s
                    .member_qualifier_class()
                    .map(|c| self.s.classify_name(name, Some(c)))
                    .filter(|c| matches!(c, NameClass::TypeTemplate(_)))
            } else {
                None
            };
            let class = if dep_prefix {
                NameClass::Dependent
            } else if let Some(m) = member {
                m
            } else if template_kw {
                // Still at `template`: the name's lookup notes under the
                // name, as a lookahead's does (spec/ast.md §18.17.1).
                self.s.set_lookahead_key(self.tok_at(self.pos + k).span.hi);
                let c = self.s.classify_name(name, qual.map(|q| q.0));
                self.s.set_lookahead_key(Loc::INVALID);
                c
            } else {
                self.s.classify_name(name, qual.map(|q| q.0))
            };
            if !template_kw && !is_template_class(class) {
                if class != NameClass::Dependent {
                    break;
                }
                // [temp.names]/3: without `template` the `<` after a
                // dependent name is less-than. It is diagnosed and read as
                // a list only when nothing but a list fits: `<>` or a
                // leading unambiguous type (clang's `isTemplateArgumentList`
                // returning True). `if_c<rank<T>::value < rank<U>::value,
                // U, T>::type` is a comparison.
                let less = self.pos + k + 1;
                let first = self.tok_at(less + 1).kind;
                if !matches!(first, TokKind::Punct(Punct::Greater | Punct::GreaterGreater))
                    && !self.is_cxx_type_id_at(less + 1, TypeIdContext::Unambiguous).0
                {
                    break;
                }
                let text = self.s.ast.symbols().as_str(name).to_owned();
                let d = self
                    .s
                    .diag(
                        DiagId::parse_missing_dependent_template_kw,
                        self.tok_at(self.pos).span.lo,
                    )
                    .arg(text);
                self.emit(d);
            }
            let kw = if template_kw { Some(self.bump().span.lo) } else { None };
            let name_span = self.bump().span;
            let loc = name_span.lo;
            self.nns_last_loc = loc;
            let tid_cap = if self.s.records_template_id_recognitions() {
                let cap_qual = if member.is_some() {
                    self.s.member_qualifier_class()
                } else {
                    qual.map(|q| q.0)
                };
                if dep_prefix && kw.is_none() {
                    self.s.capture_template_id_fixed(
                        kiln_ast::written_refs::TemplateIdRecognitionBasis::DependentMember,
                    )
                } else {
                    self.s.capture_template_id_from_class(class, cap_qual, kw)
                }
            } else {
                None
            };
            let args_lo = partial_args.as_ref().map(|_| self.s.written_ref_len());
            let saved_mq = self.s.suspend_member_qualifier();
            let parsed_args = self.parse_template_arg_list();
            self.s.restore_member_qualifier(saved_mq);
            let Some((args, langle, rangle)) = parsed_args else {
                return Err(());
            };
            let args_span = args_lo.map(|lo| (lo, self.s.written_ref_len()));
            let tid = self.record_template_id(
                tid_cap,
                Some(kiln_ast::names::DeclName::ident(name)),
                name_span,
                (langle, rangle),
                kiln_ast::written_refs::TemplateIdContext::NestedName,
                qual.is_some(),
                false,
            );
            let stop = limit == Some(self.pos);
            if !stop {
                self.expect(Punct::ColonColon);
            }
            let require_complete =
                !if stop { self.peek_is(1, Punct::Star) } else { self.at(Punct::Star) };
            self.s.nns_start = Some(start);
            let collecting = self.s.push_attempt_collector();
            let q =
                self.nested_name_template_id(class, qual, name, &args, kw, loc, require_complete);
            self.s.nns_start = None;
            let attempts = if collecting {
                self.s.pop_attempt_collector()
            } else {
                kiln_sema::AttemptBuf::new()
            };
            let Ok(q) = q else {
                if !attempts.is_empty() {
                    let prev_link = link;
                    let err_link = if self.s.records_written_refs()
                        && let NameClass::TypeTemplate(d) = class
                    {
                        let l = self.s.note_written_nns_decl(name_span, Some(d), link);
                        if l != prev_link {
                            self.s.note_written_formed_nns(l, None);
                        }
                        l
                    } else {
                        link
                    };
                    let nns_place = (err_link != prev_link)
                        .then(|| match err_link.link() {
                            kiln_ast::written_refs::QualLink::Entry(id) => Some(
                                kiln_sema::performer::Performer::written_type(id, name_span.lo),
                            ),
                            _ => None,
                        })
                        .flatten();
                    if let Some(p) = nns_place {
                        self.s.attach_selection_attempts(p, attempts);
                    } else {
                        self.s.propagate_selection_attempts(attempts);
                    }
                }
                return Err(());
            };
            if let Some(out) = partial_args.as_deref_mut()
                && self.s.ast.partial_spec_info(q.0).is_some()
            {
                *out = args_span;
            }
            let prev_link = link;
            if self.s.records_written_refs() {
                let tmpl = match class {
                    NameClass::TypeTemplate(d) => Some(d),
                    _ => None,
                };
                link = self.s.note_written_nns(name_span, q.1, tmpl, link);
                if link != prev_link {
                    self.s.note_written_formed_nns(link, Some(q.1));
                }
                if link != prev_link
                    && let kiln_ast::written_refs::QualLink::Entry(id) = link.link()
                {
                    self.s.link_template_id_entry(tid, id);
                }
            }
            if !attempts.is_empty() {
                let nns_place = (link != prev_link)
                    .then(|| match link.link() {
                        kiln_ast::written_refs::QualLink::Entry(id) => {
                            Some(kiln_sema::performer::Performer::written_type(id, name_span.lo))
                        }
                        _ => None,
                    })
                    .flatten();
                if let Some(p) = nns_place {
                    self.s.attach_selection_attempts(p, attempts);
                } else {
                    self.s.propagate_selection_attempts(attempts);
                }
            }
            qual = Some(q);
            if stop {
                break;
            }
        }
        self.nns_link = link;
        Ok(qual.map(|(ctx, nns)| Qualifier { ctx, nns, loc: start }))
    }

    /// Skips the `name ::` and `name<args> ::` components left after a
    /// nested-name-specifier that failed (diagnosed), so the declarator
    /// goes on at its unqualified-id (clang annotates the whole invalid
    /// `CXXScopeSpec`).
    pub(crate) fn skip_nested_name_rest(&mut self) {
        loop {
            let mut i = self.pos;
            if self.kw_of(self.tok_at(i)) == Some(Kw::Template) {
                i += 1;
            }
            if self.ident_of(self.tok_at(i)).is_none() {
                return;
            }
            let mut j = i + 1;
            if Self::punct_of(self.tok_at(j)) == Some(Punct::Less) {
                match self.skip_template_args(j) {
                    Some((close, false)) => j = close + 1,
                    _ => return,
                }
            }
            if Self::punct_of(self.tok_at(j)) != Some(Punct::ColonColon) {
                return;
            }
            while self.pos <= j {
                self.bump();
            }
        }
    }

    /// The `name<args>::` component of a nested-name-specifier after `qual`,
    /// with the location of its `template` keyword (`kw`) if one is written.
    #[allow(
        clippy::too_many_arguments,
        reason = "component fields plus member-pointer completeness flag"
    )]
    fn nested_name_template_id(
        &mut self,
        class: NameClass,
        qual: Option<(DeclId, NnsId)>,
        name: Symbol,
        args: &[kiln_ast::types::TemplateArg],
        kw: Option<Loc>,
        loc: Loc,
        require_complete: bool,
    ) -> Result<(DeclId, NnsId), ()> {
        let template_kw = kw.is_some();
        // The component begins at its `template` keyword, if any (clang's
        // last-qualifier-name location).
        let head = kw.unwrap_or(loc);
        let dep_prefix = qual.is_some_and(|(c, _)| self.s.is_dependent_ctx(c));
        let prefix_nns = qual.map(|q| q.1);
        Ok(match (class, qual) {
            (NameClass::TypeTemplate(d), _) if !dep_prefix => {
                let qctx = qual.map(|q| q.0).or_else(|| {
                    self.s.member_qualifier_class().filter(|&c| {
                        matches!(self.s.classify_name(name, Some(c)), NameClass::TypeTemplate(_))
                    })
                });
                if self.s.ambiguous_injected_class_in(name, qctx).is_none() {
                    self.s.diagnose_ambiguous_name(name, qctx, loc);
                }
                // [class.access]/4: the template name before `<...>::` is
                // access-checked like any other nested-name component.
                self.s.check_type_name_access(name, qual.map(|q| q.0), d, loc);
                let tn = self.s.template_name_for(d);
                let Ok(kiln_sema::templ::actions::TemplateIdRef::Type(ty)) =
                    self.s.act_template_id_in_parse(tn, args, loc, self.parsing_alias_template_rhs)
                else {
                    return Err(());
                };
                self.s
                    .act_on_nested_name_template_id(
                        prefix_nns,
                        d,
                        ty,
                        template_kw,
                        head,
                        require_complete,
                    )
                    .ok_or(())?
            }
            (_, Some((c, pn))) if dep_prefix || class == NameClass::Dependent => {
                let list = self.s.ast.types.arg_list(args);
                let ty = self.s.act_dependent_name_at(
                    pn,
                    name,
                    Some(list),
                    kiln_ast::types::TagKeyword::None,
                    loc,
                );
                self.s
                    .act_on_nested_name_template_id(
                        Some(pn),
                        c,
                        ty,
                        template_kw,
                        head,
                        require_complete,
                    )
                    .ok_or(())?
            }
            _ => {
                let text = self.s.ast.symbols().as_str(name).to_owned();
                let d = self.s.diag(DiagId::sema_no_template_named, loc).arg(text);
                self.emit(d);
                return Err(());
            }
        })
    }
}

/// True for a name class that a following `<` makes a template-id.
pub(crate) fn is_template_class(c: NameClass) -> bool {
    matches!(
        c,
        NameClass::TypeTemplate(_)
            | NameClass::VarTemplate(_)
            | NameClass::FunctionTemplate(_)
            | NameClass::Concept(_)
    )
}

/// A scanned name: the index after it, whether its last argument list
/// closed inside a `>>`-like token, its class, last component and
/// qualifier context ([`Parser::scan_name_qual_at`]).
type ScannedName = (usize, bool, NameClass, Symbol, Option<DeclId>);

/// Why [`Parser::scan_name_walk`] found no name.
#[derive(Copy, Clone)]
enum ScanStop {
    /// No name, or one lookahead cannot classify.
    NoName,
    /// A qualifier component names no scope ([`Parser::not_a_scope_name`]).
    NotAScope,
}

/// The value of `spelling` when it is a decimal-literal with no suffix or
/// digit separator ([lex.icon]): `0` or digits not starting with `0`.
fn decimal_literal(spelling: &str) -> Option<i128> {
    let octal = spelling.len() > 1 && spelling.starts_with('0');
    if octal || !spelling.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    spelling.parse().ok()
}

/// A class or alias template specialization scans as a type.
fn type_if_args(c: NameClass) -> NameClass {
    match c {
        NameClass::TypeTemplate(d) => NameClass::Type(QualType::DEPENDENT, d),
        c => c,
    }
}

/// Applies the `>` characters of token `p` from character `from` to the
/// open-bracket `stack` of [`Parser::skip_template_args`]: each `>` closes
/// an innermost `<`. `Some(split)` when the stack empties (`split`: before
/// the token's last character).
fn close_angles(stack: &mut Vec<Punct>, p: Option<Punct>, from: usize) -> Option<bool> {
    let chars: &[bool] = match p {
        Some(Punct::Greater) => &[true],
        Some(Punct::GreaterGreater) => &[true, true],
        Some(Punct::GreaterEqual) => &[true, false],
        Some(Punct::GreaterGreaterEqual) => &[true, true, false],
        _ => return None,
    };
    for (k, &is_gt) in chars.iter().enumerate().skip(from) {
        if !is_gt || stack.last() != Some(&Punct::Less) {
            return None;
        }
        stack.pop();
        if stack.is_empty() {
            return Some(k + 1 < chars.len());
        }
    }
    None
}

/// `'p'` as clang quotes a token in "expected" diagnostics.
pub(crate) fn quote(p: Punct) -> String {
    format!("'{}'", p.as_str())
}

/// The AST's name of builtin `b`, for the ones the preprocessor's
/// builtin-macro literal table records (spec/ast.md §22.1).
fn builtin_macro(b: kiln_pp::Builtin) -> Option<kiln_ast::builtin_literals::BuiltinMacro> {
    use kiln_ast::builtin_literals::BuiltinMacro as M;
    use kiln_pp::Builtin as B;
    Some(match b {
        B::Line => M::Line,
        B::File => M::File,
        B::FileName => M::FileName,
        B::BaseFile => M::BaseFile,
        B::Counter => M::Counter,
        B::IncludeLevel => M::IncludeLevel,
        B::Date => M::Date,
        B::Time => M::Time,
        B::Timestamp => M::Timestamp,
        B::FltEvalMethod => M::FltEvalMethod,
        _ => return None,
    })
}

/// Maps a combination of builtin type-specifier keywords scanned during
/// read-only template-argument lookahead to its canonical `QualType`.
fn lookahead_builtin_type(
    base: Option<Kw>,
    signed: bool,
    unsigned: bool,
    short: bool,
    longs: u8,
) -> Option<QualType> {
    if signed && unsigned {
        return None;
    }
    match base {
        Some(Kw::Void) if !signed && !unsigned && !short && longs == 0 => Some(QualType::VOID),
        Some(Kw::Bool) if !signed && !unsigned && !short && longs == 0 => Some(QualType::BOOL),
        Some(Kw::Char) if !short && longs == 0 => Some(if signed {
            QualType::SCHAR
        } else if unsigned {
            QualType::UCHAR
        } else {
            QualType::CHAR
        }),
        Some(Kw::WChar) if !signed && !unsigned && !short && longs == 0 => Some(QualType::WCHAR),
        Some(Kw::Char8) if !signed && !unsigned && !short && longs == 0 => Some(QualType::CHAR8),
        Some(Kw::Char16) if !signed && !unsigned && !short && longs == 0 => Some(QualType::CHAR16),
        Some(Kw::Char32) if !signed && !unsigned && !short && longs == 0 => Some(QualType::CHAR32),
        Some(Kw::Float) if !signed && !unsigned && !short && longs == 0 => Some(QualType::FLOAT),
        Some(Kw::Double) if !signed && !unsigned && !short && longs == 0 => Some(QualType::DOUBLE),
        Some(Kw::Double) if !signed && !unsigned && !short && longs == 1 => {
            Some(QualType::LONGDOUBLE)
        }
        Some(Kw::Int128) if !short && longs == 0 => {
            Some(if unsigned { QualType::UINT128 } else { QualType::INT128 })
        }
        Some(Kw::Int) | None => Some(match (short, longs, unsigned) {
            (true, 0, false) => QualType::SHORT,
            (true, 0, true) => QualType::USHORT,
            (false, 0, false) => QualType::INT,
            (false, 0, true) => QualType::UINT,
            (false, 1, false) => QualType::LONG,
            (false, 1, true) => QualType::ULONG,
            (false, 2, false) => QualType::LONGLONG,
            (false, 2, true) => QualType::ULONGLONG,
            _ => return None,
        }),
        _ => None,
    }
}
