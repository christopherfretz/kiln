# Design: unit 1 of the spelling query, as amended

Status: a design. Nothing in it is implemented.

This page stands beside "Design: the spelling query on an edited parse"
(below: the page) and refers to its sections by number. Where it says
"replaces", the page's text no longer holds for unit 1 and the units after
it. The tree read is commit `6aade788819d`. A statement about today's code
names its file and function, or says "not read". Where the code was not
read, kiln's behaviour is not stated as a rule: it is "to be measured by
unit 1".

## A. The amended contract of unit 1

### A.1 What changed, in one paragraph

The query returns the **ordered list** of every candidate spelling the
replay does not disprove, each with flags, instead of one answer chosen
with a `tried` list. The list is a function of (image, site, K) and of
nothing else. K is a **declaration** of the image; a second entry lists
the declarations a name can denote so that a tooling client can key them
itself. Cases the judge can decide are **flags** on a candidate, not
refusals. This replaces 2.2, 2.3, the last paragraph of 2.4 (calibration),
2.9 and 2.11 of the page, the entries `Exhausted`, `NoSuchEntity`,
`SeveralScopes`, `DependentAdl`, `Declarative` of 2.10, and S3 of 2.8
(termination is now the client's: the list is finite and fixed per image).

### A.2 Input

```rust
impl<'a> SpellingSession<'a> {
    pub fn new(fe: &'a FrontEnd) -> Result<Self, SpellingRefusal>;

    /// Every candidate spelling for `wanted` at `site` that the replay
    /// does not disprove, in candidate order.
    pub fn spellings_at(&self, site: &Site, wanted: DeclId)
        -> Result<SpellingList, SpellingRefusal>;

    /// The declarations of the unit that `name` can denote.
    pub fn denotable(&self, name: DeclName) -> Vec<Denoted>;
}

pub struct Site {
    pub range: Span,              // the terminal name, as a row's `range`
    pub role: Option<RefRole>,    // the role the client means; None: the row's
}

pub struct Denoted {
    pub entity: DeclId,     // first declaration of the entity
    pub found: DeclId,      // what the table holds: the entity, a using-shadow,
                            // a namespace alias
    pub context: DeclId,    // the namespace or class whose table holds it
    pub in_class: bool,
    pub adl_only: bool,     // entered for argument-dependent lookup only
}
```

`wanted` is any declaration of the entity; the query takes its first
declaration, through a using-shadow.

`denotable` is the index of the page's 3.4 without the key encoder: one
pass over `LookupTables::keys()` (`crates/kiln_ast/src/lookup.rs`; it
yields every `(context, name)` of the table), and for each context that
has the name, `lookup_local(context, name)` with the entry flags
(`iter_with_flags`). The result is sorted by declaration id. It lists
entities kiln cannot key (internal linkage, unnamed namespace). It does
not list block-scope declarations and template parameters: they have no
table (`crates/kiln_sema/src/scope.rs`, module text).

### A.3 Output

```rust
pub struct SpellingList {
    pub site: SiteFacts,
    pub candidates: Vec<Candidate>,      // never empty: else a refusal
}

pub struct SiteFacts {
    pub row: Option<WrittenRefId>,       // None: a site with no row (A.6)
    pub role: RefRole,
    pub class: SiteClass,                // Plain | Call | ClosedDependentCall
                                         // | Declarator | Friend
    pub calibration: Calibration,        // Agrees | Blocked | Skipped(why)
    pub written_rooted: bool,
    pub written_components: u8,          // namespace components now written
    pub in_macro_argument: bool,         // B, question (a)
    pub selection_at_instantiation: bool,// class ClosedDependentCall
    pub unit_has_errors: bool,           // B, question (d)
}

pub struct Candidate {
    pub text: SpellingText,              // (replaced, rooted, components), 2.3
    pub as_written: bool,
    pub decided: Decided,                // Binds | Undecided(LocalScope | View)
    pub proved: Proved,                  // Entity | LookupSetOnly
    pub via: Via,                        // Direct | UsingDeclaration(DeclId)
                                         // | UsingDirective
    pub adl: AdlChange,                  // Same | Ends | Starts
    pub several_scopes: bool,
    pub glues: Glue,                     // No | Yes | NotChecked
}
```

A refusal carries, where it helps, the candidates that were disproved and
why (`found another entity`, `found nothing`, `ambiguous`).

### A.4 Candidates and their order

The generated forms and their order are those of the page's 2.4: the bare
name, the suffixes of P(K) by length, `::` and all of P(K); at each length
the form without inline components first. Added:

- **The spelling as written** is a candidate like any other. If it is not
  one of the generated forms (an alias, a path that is no suffix of P(K))
  it stands first. It is listed iff its replay does not disprove it, and
  is marked `as_written`.
- A candidate is **listed** when its replay found a set that satisfies the
  site kind's condition (2.5: {K} for a non-function, K ∈ set for a
  function name), with `decided: Binds`; or when its replay could not be
  decided, with `decided: Undecided`. A candidate whose replay found
  another entity, nothing, or an ambiguity is not listed.
- An `Undecided` candidate keeps its place in the order. A client that
  wants only proved spellings skips it; the first `Binds` candidate is the
  page's answer with `minimal: false` when an `Undecided` one precedes it.

### A.5 Calibration (replaces the page's rule)

Before the candidates, the spelling as written is replayed and compared
with the row. Three outcomes, and three cases without a comparison:

| Row | Comparison | Result |
|---|---|---|
| resolved, not a function name | replay set = {row's entity} | `Agrees`, or the refusal `Undecided(ReplayDisagrees)` |
| resolved, a function name (call or not), `how` = `Unqualified`, `Qualified`, `Both` | row's entity ∈ replay set; for a specialization, its template ∈ set | the same |
| resolved, `how` = `Adl` | none: the ordinary replay need not hold the entity | `Skipped(FoundByAdl)` |
| flagged `UNRESOLVED` | none | `Skipped(Unresolved)` |
| no row (A.6) | none | `Skipped(NoRow)` |
| any row, replay of the written spelling unanswerable (a local, a class member, a template parameter of the first name) | none | `Blocked` |

`Blocked` and `Skipped` do not refuse. Every candidate is then decided by
its own replay. In particular the rooted full form is listed with `Binds`
when a local blocks the written spelling: `ns_lookup_exact.rs`,
`lookup_from_scope`, starts a rooted lookup at the translation unit and
sends no component through `prove_no_local_shadow_with_opts`.

**The `UNRESOLVED` rule (corrects 2.4 and 2.9).** `REF_UNRESOLVED` is
"lookup or overload resolution failed"
(`crates/kiln_ast/src/written_refs.rs`, the constant's doc). `spec/ast.md`
§18.2 lists, outside a template: an undeclared identifier, a member name
whose object expression is invalid, "a call no candidate fits", a name in
an expression that could not be formed. So the replay of such a row's
written spelling may be non-empty, and nothing is concluded from it. The
written spelling is judged as a candidate: listed as `as_written` when its
set holds K, not listed otherwise.

```cpp
namespace legacy { void run(int); }
namespace acme { void run(const char *); void go() { run /*here*/ (1); } }
// the image's row: UNRESOLVED (no candidate fits); replay of `run`: {acme::run}.
// K = legacy::run: `run` is disproved; listed: legacy::run, ::legacy::run.
```

### A.6 What each kind of row returns

The lookup kind per role is the table of `requal.rs`, `lookup_kind`
(page 2.5); the unit copies the table, not that function's refusals.

| Site | Unit 1 returns |
|---|---|
| `Expr`, not a call; `Type`, `Base`, `Template`, `Concept`; `Nns` at a leader; `UsingDirective`, `NamespaceAlias` | the list; `proved: Entity` (function names: `LookupSetOnly`) |
| `Expr`, the callee of a call | the list; `LookupSetOnly`; `adl` per A.7 |
| an unscoped enumerator (an `Expr` row; `RefRole::Expr`'s doc names enumerators) | as a namespace member: `spec/ast.md` §4.3 enters an unscoped enumeration's enumerators in the nearest non-transparent enclosing context |
| a closed qualified call in a template (`requal.rs`, `closed_qualified_call`: a `DEPENDENT` `Expr` row with no entity, a namespace-only qualifier, a closed found set at the definition found by qualified lookup, no argument-dependent set) | the list, class `ClosedDependentCall`, `selection_at_instantiation: true`, `LookupSetOnly`. A candidate is listed iff its set holds K. Calibration compares the written spelling's replay with the row's found set at the definition, as `closed_call_found_set` does. The site binds no single key; the digest of each instantiated function is the judge |
| a redeclaration that is its own leader (`Redecl`: `int old::helper() { }` outside `old`), `SpecTarget` | the list, class `Declarator`: qualified candidates only (the bare form would declare another entity), each listed iff its set holds K *and* K is a member of the nominated namespace or of its inline set (`NamespaceLookupAt::owns_at`; its `DeclarativeSpelling` argument was not read) |
| a friend that names an existing entity, written qualified (`Elaborated` with an entity) | the list, class `Friend`; lookup kind `Tag`, `Ordinary` for a function |
| the same friend written bare, which in the image declares a new entity (`friend class Stayer;` in a class that moved) | **there is no row**: `spec/ast.md` §18.4: "an unqualified `friend class Unseen;` that declares the class ... has no entry". The client passes the range and `role: Elaborated`. The unit takes the position from the range and the enclosing declaration from the declaration extents, lists the qualified candidates (`legacy::Stayer`, `::legacy::Stayer`), and lists the bare form only when K's namespace is the innermost namespace around the site (a bare friend looks no further out, [namespace.memdef]/3). `calibration: Skipped(NoRow)` |
| `MemInit` naming a base class, with K a namespace member | as `Base`; that lookup kind `Type` matches what the parser did for a mem-initializer-id is to be measured by unit 1 (calibration) |
| `MemInit` naming a member; `Designator`; `Member`; a row flagged `REF_MEMBER`; a bare name bound to a non-static member | refusal `MemberAccess` |
| `Operator`, `UdSuffix` | refusal `NoNameWritten` |
| `Label` | refusal `Unnameable(Label)` |
| a name whose qualifier ends in a class, an enum or a dependent type | refusal `NotLeader { leader }` |
| a `DEPENDENT` row that is not a closed qualified call | refusal `Dependent` (an unqualified dependent call: unit 9, part D) |
| `UsingDecl`; K a class member | refusal `Later(UsingDecl)`, `Later(ClassMember)`: answered by later units |

The page's contradiction between 2.5 (2) and 2.7 on friends is resolved
this way: `Declarative` is not a refusal. A friend or a redeclaration that
names an existing entity is answered; a name that introduces its entity
has no row, and without a role from the client it is `NoSuchSite`.

### A.7 Flags

- **`adl`.** For a site that is the callee of a call
  (`requal.rs`, `is_direct_call_callee`): `Ends` when the written spelling
  is bare and the candidate is qualified; `Starts` when the written
  spelling is qualified and the candidate is bare; else `Same`. The rule is
  syntactic and over-reports (a parenthesized callee runs no
  argument-dependent lookup and is flagged all the same). The digest judges.
- **`several_scopes`.** K is a function with declarations in more than one
  scope, so two spellings can reach different default arguments (page, T2).
  A flag, because the judge sees it: `crates/kiln_sema/src/outcome/expr.rs`,
  `default_use`, is called for every `CXXDefaultArgExpr` and embeds the
  digest of the default argument's tree at the use. Two limits read there:
  a use under a floating-point pragma, and a use with no tree, give an
  unknown outcome, not a digest.
- **`glues`.** Set for a candidate whose `::` in front differs from the
  written spelling's. `requal.rs`, `check_boundary_token(session, prev,
  separated, adding, landing, edit_at)`, answers both directions: adding
  `::` after an identifier that is not a keyword is `QualifierGlues`
  (`check_root_identifier`: `Ret ::a::f` reads as `Ret::a::f`), after `>`,
  `)`, `]`, `::` likewise, after `<` or `:` only when not separated
  (`check_root_punct`). `Yes`: the candidate is listed and must not be
  written as it is. `NotChecked`: the function had no evidence (no lexer
  options recorded, a macro of the keyword's name), or the site is in a
  macro argument.
- **`via`**, **`proved`**, **`decided`**: as on the page.
- Not in unit 1: the flag for a stringized copy of a macro argument (unit
  8, part D).

### A.8 The refusals unit 1 can return

`UnitNotUsable`; `NoSuchSite`; `NotLeader`; `MemberAccess`; `SpecialName`
(a destructor name: `requal.rs` reads `WrittenRefs::tilde`; how a
constructor name's row is told apart is to be measured by unit 1);
`NoNameWritten`; `MacroBody`; `Dependent`; `NotDenoted` (K is not among the
entities the terminal name denotes in this unit; replaces `NoSuchEntity`);
`Unnameable(why)`; `DeclaredLater`; `HiddenInOwnScope`; `Ambiguous`;
`NoCandidate` (every candidate was disproved and no kind above explains
it; the disproofs are attached); `Undecided(ReplayDisagrees | View)`;
`Later(class)`.

### A.9 Out of unit 1

K a class member, a local or a template parameter; using-declaration
rows; unqualified dependent calls; the landings of a macro argument and
its stringized copies; the probe at a site; T5 and T6 of the page; a batch
entry.

## B. Answers

**Point 3 (the `UNRESOLVED` defect).** Accepted; A.5 states the rule and
its example. The page's 2.9, state 2, is withdrawn.

**Point 4 (glue; the rooted form under a blocked calibration).** The glue
check exists and is kiln's: `check_boundary_token` and its callees in
`crates/kiln_driver/src/requal.rs`. Unit 1 calls it for every candidate
whose rootedness differs from the written spelling and reports `glues`
(A.7). The rooted form is listed when calibration is blocked (A.5, with
the code read). What the rooted form still needs is the site's position:
(a) below.

**Point 5 (what the named rows return).** A.6, row by row. Read for it:
the role docs in `crates/kiln_ast/src/written_refs.rs` (`RefRole`),
`lookup_kind` and `closed_qualified_call` in `requal.rs`, `spec/ast.md`
§18.4 on friends and redeclarations, §4.3 on enumerators. Not read: how a
`Designator` or `MemInit` row records its lookup; `owns_at`'s body.

**(a) A name in a macro argument.** `NamespaceLookupAt::lookup` calls
`edit_scope` for every lookup, rooted or not (`lookup_with_owner`), and
`resolve_edit_scope` returns `Unanswerable` when the position is not a
file position. A row of a name in a macro argument has a range in an
expansion's location space. The existing certificates do not pass that
range: they pass `sm.expansion_loc(...)` of it (`requal.rs`, for example
`lexical_opening` and the row positions in `Positions::new`,
`requal/position.rs`), the file position of the invocation, which is where
the name takes part in the parse. Unit 1 does the same:

- the name is spelled in a replacement list (`pp.written_range` gives the
  place of the spelling; read at `requal.rs`, `macro_operator_tokens`):
  refusal `MacroBody`;
- the name is spelled in an argument: the list, replayed at the expansion
  position, with `in_macro_argument: true` and `glues: NotChecked`. The
  list is the answer for this landing only. Other landings of the same
  bytes and stringized copies are not looked at in unit 1.

That the expansion position is the right replay position for an argument
of a nested invocation is to be measured by unit 1 (calibration on the
macro tests of the written-reference directory).

**(b) Is anything missing from `6aade788819d`?** No. `git diff --stat`
between `4b8604b0e164` and `6aade788819d`, restricted to
`crates/kiln_ast`, `crates/kiln_driver/src`, `crates/kiln_parse`,
`crates/kiln_source`, `crates/kiln_pp`, the four files of `kiln_sema` the
design uses (`written_refs.rs`, `lookup.rs`, `scope.rs`,
`written_marks.rs`), `spec/driver.md` and `spec/sema.md`, is empty. The
two trees are not one history (their common ancestor is `a2bfc1cb5fc1`).
They differ in the identity code for qualifiers of unresolved names
(`crates/kiln_sema/src/bmi_ast/inst/identity/qualifier.rs`, a field of
`DeclIdentityMove`), in `outcome/sequence.rs`, in tests, documents and
three hunks of `spec/ast.md` on identity keys. Unit 1 reads none of these;
with K a declaration it does not form keys at all.

**(c) What calibration compares for a call.** Containment, not equality.
Today's certificate does the same: `requal.rs`,
`unqualified_function_found_set`, requires that the row's recorded routes
are all in the replayed unqualified set, and its doc says that an
unqualified function name's routes record the selected overload, not the
losing candidates; `original_found_set_with_selection` accepts the
template in the set where the row's entity is a specialization. So: the
row's entity, through a using-shadow, or its template, is in the replay
set of the written spelling. For a row found by argument-dependent lookup
only (`RefLookup::Adl`: "the selected function was found only by
argument-dependent lookup") there is nothing to compare, the ordinary
replay need not hold the entity: `Skipped(FoundByAdl)`. `Both` is compared
like an ordinary row. If the ordinary replay of an `Adl` row *does* hold
the entity, that is a disagreement; how often it happens (hidden friends
are entered with an `ADL_ONLY` flag, `spec/ast.md` §4.3) is to be measured
by unit 1.

**(d) Rows after the first error.** Not promised by the specification.
`spec/ast.md` §18 (completeness, item 4): a fail-closed consumer must
treat any unit with parse or semantic errors as incomplete. Item 5: after
a fatal error (the error limit, a missing include) the text that follows
has neither rows nor errors, and the library entry withholds the unit
(`UnitEnd::CutShort`) unless the caller opts in. For an ordinary error the
table records `(unresolved)` rows through recovery expressions (§18.2) and
has conformance tests named for error recovery; the recording code after
an error was not read. So:

- a unit cut short: `UnitNotUsable`;
- a unit with errors: answered, with `unit_has_errors: true` on every
  list. The replay reads tables that an error may have left short (a
  declaration that failed is not entered), so a candidate can be disproved
  that the corrected image would bind. A client corrects the sites up to
  the first error and parses again before it trusts a list after it;
- unit 1 measures, on images made by breaking one name in each test
  program: whether the sites after the broken one have rows with the
  ranges and roles of the unbroken parse, and whether their lists equal
  those of the unbroken parse.

## C. The size of unit 1

With the changes the unit is **L and does not fit one pass**. It is cut in
two; each half is **M** and fits one pass.

**Unit 1a: the list for plain sites.** M.

- New module `crates/kiln_driver/src/requal/spelling.rs`, a child of
  `requal` so that it can call the private helpers named above
  (`check_boundary_token`, `written_token_neighbors`, `scope_set`,
  `is_direct_call_callee`) and build on a `RequalSession` made with the
  empty counterfactual. Touched: `requal.rs` (the `mod` line),
  `crates/kiln_driver/src/lib.rs` (exports), `spec/driver.md` (a section
  "Spelling query"), a changelog entry.
- Content: the session; site resolution by range and role; `denotable`;
  the candidates and their order; replay; calibration (A.5) with the
  `UNRESOLVED` rule; sites `Expr` (call and not), `Type`, `Base`,
  `Template`, `Concept`, `Nns` leader, `UsingDirective`, `NamespaceAlias`,
  unscoped enumerators; `glues`; macro arguments as in (a); the refusals of
  A.8, with `Later(...)` for everything of unit 1b.
- Its tests (`crates/kiln_driver/tests/spelling_query.rs`, programs beside
  it) must pin, each as a whole list with every flag:
  1. bare through a using-directive; a relative form; the full and the
     rooted form after them;
  2. a first component shadowed by a nested namespace (disproved) and by a
     local (`Undecided`, calibration `Blocked`, the rooted form `Binds`);
  3. an inline namespace left out, and one that must be written; an
     unnamed namespace passed, and one that blocks (`Unnameable`);
  4. `DeclaredLater`, `NotLeader`, `HiddenInOwnScope`, `Ambiguous`,
     `MacroBody`, `MemberAccess`, `NoNameWritten`, `NotDenoted`;
  5. an unscoped enumerator;
  6. an `UNRESOLVED` call whose written spelling finds only a function of
     another signature (A.5's program), and one whose written set holds K
     (`as_written` first);
  7. a call among overloads (calibration by containment) and a row with
     `how` = `Adl` (`Skipped`);
  8. `glues: Yes` after an identifier and after `>`; `No` after `(`;
  9. a name in a macro argument (flag) and in a nested invocation;
  10. `denotable`: a namespace member, a using-shadow, a namespace alias,
      a class member (flagged), an internal-linkage function, a member of
      an unnamed namespace;
  11. the same query twice gives the same list (no session state leaks
      into the result).

**Unit 1b: flags and special rows.** M. Depends on 1a; same file.

- Content: `adl`; `several_scopes`; the closed qualified call; `Redecl`
  and `SpecTarget` with `owns_at`; friends, with and without a row;
  `MemInit` naming a base; the measurement of (d).
- Its tests must pin: `adl: Ends` and `Starts` on a pair of programs;
  `several_scopes` on a function redeclared in two namespaces; a closed
  qualified call with a dependent argument (`selection_at_instantiation`);
  `int old::helper() { }` after `helper` moved (qualified candidates only);
  an explicit specialization's target; a qualified friend; a bare friend
  that now declares (no row, role from the client; rooted form listed); a
  mem-initializer naming a moved base; a designator (`MemberAccess`); and
  the table of (d) as printed counts with the programs that differ.

If 1b runs long, the friend without a row is the piece to split off: it is
the only one that works from a position without a row.

## D. What changes in the page's units 2 to 9

2. The differential test asks with a declaration, takes the first `Binds`
   candidate, requires that the spelling as written is in the list of an
   unbroken program, and prints the calibration classes; no `tried`.
3. Not wanted as designed: no key input, no `spelling_binds`. `denotable`
   moved into unit 1a; a batch entry that shares the session is added to
   unit 2 when the test needs it.
4. T1 and T2 became flags in unit 1b; what is left is T5, T6 and the
   elaborated and tag-hiding rules: S.
5. Unchanged in content; it returns lists and removes `Later(ClassMember)`.
6. Using-declarations: each candidate carries the set it would name; no
   `introduces` ordering duty in kiln (the list is per image).
7. The probe: unchanged; its effect is that `Undecided(LocalScope)`
   candidates become `Binds` or disappear.
8. Macro arguments: a stringized copy is a flag on the list
   (`stringized_copy`), judged by the digest; `MacroLandings` remains only
   for landings that need different spellings.
9. Dependent calls: the qualified form is listed with `adl: Ends` and
   `selection_at_instantiation`; no evidence from recorded specializations
   is required and `DependentAdl` is gone: M instead of L.

## Non-claims of this page

- No program on this page was run through kiln.
- The costs of the page's part 3 are unchanged except that `denotable`
  runs no encoder.
- Not read: `owns_at`'s body and `DeclarativeSpelling`; the recording of
  `MemInit`, `Designator` and constructor-name rows; the parser's recovery
  after an error; `written_token_neighbors` beyond its signature; whether a
  `RequalSession` with the empty counterfactual builds anything the query
  does not use (its lookups are created on first use: `OnceCell` fields,
  read on the first page's pass).
