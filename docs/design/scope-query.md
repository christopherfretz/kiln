# WP-3696: unqualified name lookup at a written position, after the parse

Design and feasibility note, 2026-11-29. Status: proposal, nothing implemented.
Basis: a read of `main` (`spec/ast.md` §4.3, §18, §19, §21, §26;
`crates/kiln_sema/src/{scope,lookup,written_refs}.rs`;
`crates/kiln_ast/src/{lookup,written_refs}.rs`) and clang++-19 checks of the
semantics (§4). Nothing was built or measured: every size below is an
estimate from the published figures of §18.7.6 and is marked as such.

## 0. The request

A tooling client that renames entities must know, before it edits, whether
the new name would change what some written reference finds. It asks for
**ordinary unqualified lookup, run on the finished translation unit, at a
written reference's lexical position**: "if the name `g` were written here,
what would [basic.lookup.unqual] find?" The answer must respect enclosing
scopes and block locals, template parameters, the using-directives and
using-declarations in effect, and the point of declaration (only earlier
declarations count, except in a complete-class context).

```cpp
namespace m { struct A {}; int f(A) { return 1; } }
int g(m::A) { return 2; }
template <class T> int call(T t) { return f(t); }
int u() { return call(m::A()); }
```

Renaming `m::f` to `g` makes the dependent call `g(t)` find `::g` at the
definition and `m::g` by argument-dependent lookup at the instantiation.
clang 19 on the renamed program: `error: call to 'g' is ambiguous`. With
`int g(int)` instead it compiles (a silently larger candidate set); with a
variable `int g;` it is `called object type 'int' is not a function`
(ordinary lookup found a non-function, so argument-dependent lookup does not
run, [basic.lookup.argdep]/1). All three are "capture"; the client can see
all three only if it can ask what `g` finds at the position of `f`.

## 1. Verdict

**Feasible, exactly, for every position that is a written reference, with a
small amount of new opt-in data recorded at parse time. Not feasible exactly
from today's `Ast` alone.**

### 1.1 What today's `Ast` already answers exactly

- The lookup that actually ran for the name actually written: `entity`,
  `found` (using-shadow), `how`, the using-directive it came through
  (`using_directive(id)`, the dump's `udir=`), the ADL set (§18.7), and for a
  dependent name the definition-context found set (§18.12) and each
  specialization's selection (§18.9).
- The **end-of-unit** content of every namespace and class scope:
  `Ast::lookup_local(ctx, name)`, with the latest declaration of each entity,
  the `VIA_INLINE` entries of inline namespaces, the enumerators an unscoped
  enumeration adds to its enclosing scope, using-shadows, and the `ADL_ONLY`
  flag of a hidden friend (§4.3).
- Per namespace, the namespaces its using-directives nominate
  (`LookupTables::using_directives`), deduplicated and **without positions**;
  each directive is also a `UsingDirective` declaration in the member list.
- Parent chains: `ctx`, `lexical_ctx`, `written_ns`; redeclaration chains;
  template parameter lists; function parameters; the statement tree of every
  written body, with block declarations in `DeclStmt`s.
- Positions: every written reference's `range` and `enclosing` holder
  (§18.3); declaration extents (§19, opt-in); statement and expression
  extents (§26, §21: computed views, exact or `None`).

### 1.2 What it does not keep

- **The scope chain of a reference.** Block-scope names live only in sema's
  scope stack (`Scope::locals`), which is popped and dropped; §4.3 says so:
  "Function-local scopes are not tables: block-scope lookup is sema's scope
  stack during parsing". Block-scope using-directives (`Scope::using_dirs`)
  and the operator names of block-scope using-declarators
  (`Scope::local_names`) go the same way.
- **Lookup state that is not on the scope stack at all**: the parameters of a
  declarator being parsed (`Sema::prototype_params`, attached to a stack
  depth), a lambda's init-captures before its body opens (`Sema::lambdas`,
  `lambda_init_captures_named`), the class scopes entered after a qualified
  declarator-id (`declarator_records`, `push_scopes_between`), the parameters
  of a requires-expression.
- **Time.** The tables are "as of the end of the unit". Sema never needed a
  filter because it ran the lookup when the name was parsed. Nothing ties a
  reference to "which declarations existed then". A `Loc` comparison is not a
  substitute: locations are per file and per macro expansion, not in
  translation order (no before-in-translation-unit helper exists in
  `kiln_source`), and a complete-class context is parsed after later members
  that precede the reference's position textually but follow it in parse
  order - or the reverse.
- `using_directives(ctx)` has no position; a redeclared entity's table entry
  is its latest declaration; `ADL_ONLY` is the final state, not the state at
  a position.

`udir=` (§18.7.3) is the directive the *found* declaration came through, not
the set of directives in effect, so it cannot seed a hypothetical lookup of
another name. The §18.12 found set is the result for the written name only.

### 1.3 What no approach can answer

- **The outcome of overload resolution** for the hypothetical name. The query
  returns what lookup finds (a set); whether a call then selects another
  function, becomes ambiguous or is unchanged needs argument types,
  conversions and template deduction, i.e. sema on the edited program.
- **Lookup at instantiation** for a hypothetical name: members of an unknown
  specialization, a dependent base, ADL for a template nobody instantiated.
  The definition-context half is answerable; the instantiation half only for
  the specializations the unit made (their ADL sets are recorded, §18.9.4).
- **Parse changes.** If the new name is a type or template where the old one
  was not (or the reverse), the surrounding tokens parse differently
  (`g < x`, `g * p;`, `g(x);`). The query reports what kind of thing was
  found; it cannot say what the re-parse would build.
- Positions with no parse: skipped preprocessor regions, discarded tentative
  parses, names produced by token pasting whose spelling is not in a file.

For these the exact instrument is the one the client already has: apply the
edit to a copy and parse it again, then compare the written-reference tables.
The lookup query is the cheap filter that says which renames need that, and
explains to the user why one fails.

## 2. Approaches

### 2.1 (a) Post-parse scope reconstruction

From the position: find the holder (`enclosing`), map the position into the
holder's statement tree through §26/§21 extents, collect the `DeclStmt`
declarations of each enclosing block that precede it, then the condition and
init-statement variables, the parameters, the template parameters, the class
(members and bases), the namespaces and their directives; filter by location.

- **Correctness.** Right for plain blocks. Every other hard edge has to be
  re-derived from syntax by a second implementation of sema's *scope
  structure* (not only of its lookup): control scopes versus the implicit
  block of a sub-statement, a function-try-block's handlers, lambda parameter
  scopes and init-captures (which are in no statement), requires-expression
  parameters, prototype scopes of nested declarators
  (`void f(int a, int (*p)(int a))`), names inside a declarator at namespace
  scope where there is no statement tree at all (default arguments, trailing
  return types, template heads, requires-clauses, `noexcept`), expansion
  statements. Complete-class contexts must be classified syntactically.
  "Before the position" needs a translation-order comparison of locations
  across includes and macro expansions that does not exist; an extent that is
  `None` (macro bodies) makes the position unanswerable.
- **Memory.** Zero recorded. An index over all statements (as `StmtExtents`)
  is needed to avoid an O(function body) search per query.
- **Query speed.** Position mapping O(log n) with the index, then the walk.
- **Complexity.** High, and concentrated in the part that cannot be checked
  against parse-time truth: there is no recorded scope to compare with.
- **Thread safety.** Pure over `&Ast`; the index behind a `OnceLock`.
- **Carriage.** Nothing to carry, but it needs the body statements, which a
  module image carries only for what it exports the definition of.
- **Templates.** Pattern positions only; same as the others.

### 2.2 (b) Recorded lookup context per written reference (recommended)

Behind the written-refs option, record for each written reference a compact
**lookup context**: the id of a frozen scope node (the innermost scope when
the name was looked up) and a **declaration watermark** (the declaration
arena's length then; `Ast::written_ref_mark()` already takes this pair for
the §18.3 claims). A scope node is `{parent, kind, entity}`; local names are
rows `(node, name, decl)`. After the parse a query walks the node chain as
`Sema::lookup_name_walk` walks the stack, reading namespace and class levels
from the existing tables and admitting only declarations made before the
watermark.

The watermark is the key idea. `DeclId`s are allocated in creation order, so
"index < watermark" is "existed when sema looked the name up", in *parse
order*, which is the order the standard's rules reduce to:

- a later block declaration, a later namespace member, a later reopening of
  the namespace: index ≥ watermark, not found ([basic.scope.pdecl]);
- a member function body, default argument, default member initializer or
  `noexcept` operand is parsed after the class is closed, so its watermark is
  past every member, and the whole class is visible, while a member's
  declared type sees only earlier members: the complete-class rule
  ([class.mem.general]/7) falls out with no syntactic classification;
- `int x = x;` (the declaration is made before its initializer),
  `enum { a = a0 }` (the enumerator is made after its value), a template
  parameter's own default argument: whatever sema did is what is replayed.

Scope membership (the chain) and time (the watermark) are independent, and
both are needed: a function parameter exists (index below every later
watermark) but only references whose chain contains its prototype or function
scope find it.

- **Correctness.** The scope structure is sema's own, including the
  pseudo-scopes of §1.2, which get nodes (§3.2). The lookup rules are
  replayed by a second walk; unlike (a) this one has ground truth for every
  reference: replaying the *written* name at its own position must return the
  recorded `entity` / `found` / directive, and for a dependent entry the
  §18.12 found set. That self-check runs over whole corpora (§6.1).
- **Memory** (estimates, to be measured in package 1). Per reference: 4 bytes
  of node id + 4 bytes of watermark = 8 bytes, on a 28-byte entry. Per scope
  that holds a reference: a 12-byte node. Per local name visible to some
  reference: a 12-byte row. On `<bits/stdc++.h>` (204 820 entries, table
  5.90 MB, §18.7.6): 1.64 MB for the per-reference columns, and, assuming
  40-80 k scope nodes and as many local rows, 1-2 MB more: about +3 MB on a
  151 MB profile (+2 %), +50 % on the table. Options if that is too much: the
  watermark as a run table (a row only when the arena grew since the last
  entry: at most min(entries, declarations) rows, binary search) and the node
  id run-length encoded (consecutive references share a scope); both bring
  the per-reference cost to an estimated 2-4 bytes for a binary search per
  query. Off: one branch at the recording site, nothing allocated.
- **Query speed.** The parse-time walk's cost: O(chain depth) with empty
  blocks skipped (a `visit_parent` link computed at freeze, as the stack's
  walk index does), a scan of each visited node's rows, one hash probe per
  namespace or class level, a redeclaration-chain step for the as-of filter
  (usually 1-2 links). Expect the order of a microsecond; a rename that asks
  10^5 questions stays well under a second.
- **Complexity.** Recording is small (§3.2). The replay is a port of
  `lookup_name_walk`, `lookup_in_block_scope`, `visible_using_directives` and
  the class-scope step onto `&Ast` plus the frozen chain: about the size of
  those functions, plus the as-of filter. The class member search
  (`class_leaves`) must be reachable without a live `Sema` (package 3).
- **Thread safety.** The recorded data is plain arrays in `Ast`; the query is
  a pure function of `&Ast` with no interior mutability, so `Send + Sync`
  holds as for the rest of the tree. A using-directive position index (§3.4)
  is built once when the parse finishes, not lazily.
- **Carriage.** PCH snapshots: three more arrays in the written-refs section;
  declaration ids are the snapshot's, so watermarks stay valid (to confirm in
  package 4; the front-end library entry refuses `-include-pch` today, so no
  client depends on it). Module images: a watermark is an index in the
  *exporting* unit's arena and means nothing in the importer. Recommendation:
  do not carry in images in the first version; a query at a position inside
  an imported unit returns `Unanswerable(Imported)`. The client answers such
  positions by parsing the interface unit itself, as it must to edit it.
- **Templates.** References exist at pattern positions only
  (`note_written_name` returns early inside an instantiation). The query at a
  pattern position is the definition-context lookup of [temp.res.general] and
  [temp.dep.candidate]/1: exactly the half the client lacks. It reports a
  dependent base that the class-scope step skipped ([temp.dep.general]/4)
  with a flag, as §18.12's `DEPENDENT_BASE`. The instantiation half comes
  from the per-specialization rows (§5).

### 2.3 (c) Keep sema's scope structures alive, frozen

Do not drop a `Scope` at `pop`; keep the tree of them and run sema's own
`lookup_name_walk` against a reinstated stack.

- **Correctness.** The same walk, so no drift in the rules. But the walk also
  reads `prototype_params`, `lambdas`, `declarator_records`, `self.ctx`,
  `inst.stack` and the module visibility state, none of which is in a
  `Scope`; each needs its own frozen form. And the as-of filter is still
  needed: the tables keep growing after the scope was popped, so "the same
  function over the same scopes" returns end-of-unit answers for namespace
  and class levels. (c) therefore needs everything (b) needs, plus the
  retained scopes.
- **Memory.** A `Scope` is four `Vec`s and about 120 bytes before its heap
  blocks; kept for every scope pushed, with or without a reference in it:
  roughly ten times (b)'s node, plus allocator overhead per vector.
- **Query speed.** As the parse (after rebuilding a stack per query, or a
  walk rewritten for a parent-linked tree, which is then (b)).
- **Complexity.** `Scope` and the walk are `kiln_sema` types and methods on
  `Sema`; a finished `Ast` is handed to clients without a `Sema` (the
  front-end library entry gives `&Ast`). Only the evaluation session retains
  one. Either `Sema` is retained for every tooling parse, or the scope types
  move to `kiln_ast`.
- **Thread safety.** `ScopeStack` holds a `RefCell` walk index and `Sema` is
  single-threaded: not `Sync` as it stands.
- **Carriage.** `Scope` already derives `Snap`, so a snapshot could carry the
  tree; images would need a new encoding, with the same watermark problem.
- **Templates.** As (b).

### 2.4 Comparison and recommendation

| | (a) reconstruct | (b) recorded context | (c) frozen sema scopes |
|---|---|---|---|
| scope structure | re-derived from syntax | sema's, recorded | sema's, retained |
| time ("declared before") | location comparison (no translation order today) | watermark, parse order | needs the watermark too |
| pseudo-scopes (prototype, init-capture, declarator class) | re-derived | nodes | separate frozen state |
| macros | unanswerable where extents are `None` | unaffected | unaffected |
| ground truth for testing | none | every written reference | every written reference |
| memory per reference (est.) | 0 | 8 B, 2-4 B compressed, + 12 B per scope and per local | 0 + ~150-250 B per scope pushed |
| normal compilation | untouched | one branch per recording site | scope retention must be switched |
| `&Ast` query, `Send + Sync` | yes | yes | no (needs `Sema`, `RefCell`) |
| crate layering | `kiln_ast` views | data in `kiln_ast`, query beside sema | sema types exposed or `Sema` retained |

**Recommend (b).** It is the only one whose scope structure is sema's and
whose query is a pure `&Ast` function, it is the cheapest that is exact, and
it is the only one with a whole-corpus self-check. (a) stays useful later for
one thing (b) cannot do, positions where no name is written (§3.5), but with
(b)'s nodes as anchors rather than from syntax alone.

## 3. Design of (b)

### 3.1 Data (`kiln_ast::lookup_ctx`, field `Ast::written_refs.ctx` or beside it)

```rust
/// A frozen scope: sema's `Scope` reduced to what unqualified lookup reads.
#[repr(C)]
pub struct ScopeNode {                // 12 bytes, a size_of test
    parent: u32,                      // ScopeNodeId, u32::MAX for the root
    entity: Option<DeclId>,           // namespace, class, enum, function, lambda closure
    kind: ScopeNodeKind,              // u8
    flags: u8,                        // HAS_ROWS, HAS_USING_DIR, COMPLETE_CLASS_CONTEXT, ...
    _pad: u16,
}
#[repr(u8)]
pub enum ScopeNodeKind {
    TranslationUnit, Namespace, LinkageSpec, Record, Enum,
    Prototype,            // also the open parameter list of a declarator (a frame of `prototype_params`)
    Function, Block, Control, TemplateParams, RequiresExpr,
    LambdaCaptures,       // a lambda's init-captures from its introducer on ([expr.prim.lambda.capture]/6)
}
/// One name a local scope declares, in declaration order within its node.
pub struct LocalRow { node: u32, name: DeclName /*u32*/, decl: u32 /* DeclId | TAG bit */ }  // 12 bytes
// kinds of row by the declaration: an ordinary or tag local, a using-shadow,
// a block-scope UsingDirective (name = none), an operator / literal-operator
// using-declarator (`Scope::local_names`).

// Per written reference (dense, indexed by WrittenRefId), or the run tables of §2.2:
ctx_node: Vec<u32>,       // innermost ScopeNodeId at lookup
ctx_mark: Vec<u32>,       // declaration watermark at lookup
```

Rows are grouped by node when the parse finishes (a stable sort or a counting
pass to a CSR index), so a node's rows are a slice in declaration order.
Labels, NRVO state and the diagnostic fields of `Scope` are not kept.

### 3.2 Recording

- `Scope` gains `node: u32` (`u32::MAX` = none). Scopes are numbered
  **lazily**, at the first reference recorded while they are on the stack:
  the recording site walks from the top of the stack down to the first scope
  that already has a node. Amortised O(1) per reference; a scope that never
  holds a reference costs nothing; no hook in `push`/`pop`/`truncate`, which
  matters because the stack is also mutated through `DerefMut`.
- When a scope gets its node, its existing `locals`, `local_names` and
  `using_dirs` are flushed to rows; afterwards the (about twenty) sites that
  push to those vectors append a row when the scope has a node and the option
  is on. Rows carry their declaration, so the as-of filter needs no order
  beyond the declaration index.
- The pseudo-scopes become nodes at the place the walk consults them: a
  `prototype_params` frame is a `Prototype` node whose parent is the node of
  the scope at its `depth`; a `LambdaScope`'s init-captures a
  `LambdaCaptures` node at `scope_base`. `declarator_records` and
  `push_scopes_between` already push real `Record` scopes.
- The watermark is `decls.len()` when the name is looked up. The existing
  sites record an entry when its expression is built, which is after the
  name's own template argument list; a declaration can be created in between
  only by the argument list itself (a closure type; an
  elaborated-type-specifier that declares a class in the enclosing scope,
  `x<sizeof(struct N*)>`). Package 1 takes the mark when the name token is
  consumed wherever the site has it; the self-check (§6.1) covers the rest.
- Speculation: `truncate(mark)` drops the per-reference columns with the
  entries; rows and nodes made after the mark are dropped by count (a mark
  gains two counters). Indices reused after a truncation are consistent: a
  surviving reference's watermark is at most the mark.
- Cost off: the recording sites are already inside `records_written_refs()`;
  the row sites add one test of `scope.node != u32::MAX`, which is false for
  every scope when the option is off. Must be shown on `<bits/stdc++.h>` and
  one LLVM unit: tracked memory byte-identical off, time within noise.

### 3.3 The API

The data is `kiln_ast`'s; the query lives with the lookup rules
(`kiln_sema::scope_query`, re-exported by `kiln_parse` as the other client
views are), over `&Ast` only.

```rust
pub struct ScopeQuery<'a> { /* &'a Ast; no interior mutability */ }

impl<'a> ScopeQuery<'a> {
    /// `None` when the unit was parsed without lookup contexts.
    pub fn new(ast: &'a Ast) -> Option<Self>;

    /// "If `name` were written where `at` is, what would unqualified lookup find?"
    pub fn lookup(&self, at: Position, name: DeclName, kind: QueryKind) -> Lookup<'a>;

    /// Every scope level, innermost first, in which `name` is declared and
    /// visible at `at`; `lookup` is its first item after hiding. For
    /// "would declaration D, renamed, be found before what is found now".
    pub fn lookup_levels(&self, at: Position, name: DeclName, kind: QueryKind)
        -> impl Iterator<Item = Level<'a>>;

    /// The level at which `d` itself is visible at `at` under its current
    /// name, ignoring nearer declarations that hide it; `None` if it is not
    /// in scope there (not yet declared, another block, a hidden friend).
    pub fn visible_at(&self, at: Position, d: DeclId) -> Option<LevelId>;

    /// The scope chain itself, innermost first (for clients that iterate).
    pub fn scopes(&self, at: Position) -> impl Iterator<Item = ScopeInfo>;
}

pub enum Position {
    /// A written reference: its recorded context. Exact.
    Ref(WrittenRefId),
    /// A location: answered only when exactly one written reference's
    /// `range` contains it (several entries from one macro body with
    /// different contexts are `Unanswerable(Ambiguous)`).
    Loc(Loc),
    /// The declarator-id of a declaration: the scope it is declared in, at
    /// its point of declaration (package 4; see §3.5).
    DeclName(DeclId),
}

pub enum QueryKind {
    Ordinary,    // [basic.lookup.unqual]; a non-type hides a class or enum of its scope
    Type,        // type-only ([basic.lookup.general]/4): a base-specifier, after `typename`
    Tag,         // an elaborated-type-specifier ([basic.lookup.elab])
    Nested,      // a name before `::` ([basic.lookup.qual.general]/1)
    Namespace,   // a namespace-name ([basic.lookup.udir])
    All,         // no hiding: what a using-declarator would see
    Operator,    // an operator name in an expression: class scopes skipped ([over.match.oper]/3.2)
}

pub enum Lookup<'a> {
    /// Nothing is visible.
    NotFound,
    /// One entity, or an overload set (`set.is_overload_set()`).
    Found(FoundSet<'a>),
    /// Declarations of different entities that are not all functions
    /// ([basic.lookup.general]/1), a class member found in several base
    /// subobjects ([class.member.lookup]/6), or several name-independent
    /// declarations ([basic.scope.scope]/5).
    Ambiguous { why: Ambiguity, set: FoundSet<'a> },
    Unanswerable(Why),
}
pub enum Why {
    Off,            // parsed without lookup contexts
    NoContext,      // an entry made without a lookup (token-less §18.15, names parsed for the table alone)
    NotUnqualified, // the position is after `::`, `.` or `->`: unqualified lookup does not apply there (§3.6)
    Imported,       // an entry carried from a module image
    Ambiguous,      // `Position::Loc` matched several contexts
    NoReference,    // `Position::Loc` matched no entry
}

pub struct FoundSet<'a> { /* borrowed */ }
impl FoundSet<'_> {
    pub fn decls(&self) -> &[Found];
    pub fn level(&self) -> Level<'_>;
    pub fn is_overload_set(&self) -> bool;
    /// The class-scope step skipped a dependent base ([temp.dep.general]/4):
    /// instantiations may find more.
    pub fn dependent_base_skipped(&self) -> bool;
    /// What was found is a type, a template, a namespace, a value...: the
    /// client's test for "the re-parse may differ".
    pub fn category(&self) -> NameCategory;
}
pub struct Found {
    pub decl: DeclId,     // the entity's first declaration (as FoundDecl of §18.12.3)
    pub as_of: DeclId,    // its latest declaration before the position (what sema held then)
    pub found: DeclId,    // the using-shadow lookup went through, else `decl`
    pub via: Via,
}
pub enum Via {
    /// Declared in the level's own scope (or an inline namespace of it, or
    /// an unscoped enumeration / anonymous union in it).
    Scope,
    /// A member of `nominated`, visible because of `directive`
    /// ([namespace.udir]/2): the innermost link of a transitive chain, by
    /// the rules of §18.7.3, so it compares equal to `using_directive(id)`.
    Directive { directive: DeclId, nominated: DeclId },
    /// A member of a base class of the level's class; `naming` is the class searched.
    Base { naming: DeclId },
}
pub struct Level<'a> { pub id: LevelId, pub scope: ScopeInfo, pub set: FoundSet<'a> }
pub struct ScopeInfo {
    pub node: ScopeNodeId, pub kind: ScopeNodeKind, pub entity: Option<DeclId>,
    /// For a namespace level: the namespace the using-directives' members
    /// appear in here; `LevelId` orders levels innermost = 0.
    pub depth: u32,
}
```

**Using-directive provenance.** Per found declaration, `Via::Directive`
names the `UsingDirective` declaration (its location is the directive's) and
the nominated namespace; a declaration in the level's own scope is
`Via::Scope` even when a directive also reaches it, as §18.7.3 has it. The
level is the namespace [namespace.udir]/2 makes the members appear in (the
nearest enclosing namespace of both the directive and the nominated
namespace), which is what decides hiding and so what a client compares.
`scopes(at)` plus `ScopeInfo` lets a client list every directive in effect.

**Where in the expression.** The context belongs to a *name token*, not to
a statement or full-expression: within one full-expression the scope chain
changes (a lambda body, a requires-expression, a condition's declaration)
and so does the watermark (`int a = 1, b = a;`, `int x = x;`,
`sizeof(struct N*)`). So the position is a written reference, and
`Position::Loc` is a convenience that resolves to one. The entry's `range`
is the name only (`a::b::f` is three entries), so "the first component of a
qualified name" and "the name after `::`" are different positions, and only
the first is an unqualified lookup. A client that wants "this statement"
picks a reference in it and accepts that reference's context; the API does
not pretend a statement has one.

### 3.4 The replay

One walk from the reference's node to the root, mirroring
`lookup_name_walk` arm by arm:

1. `TemplateParams`: its rows, for identifiers ([temp.local]/6).
2. `Prototype`, `LambdaCaptures`, `Function`, `Block`, `Control`,
   `RequiresExpr`: the node's rows with `decl < mark`, by
   `lookup_in_block_scope`'s rules (latest ordinary name, else a tag; a
   function joins the block's other functions and using-declarator targets of
   the name; name-independent `_`).
3. `Record`: [temp.local]/7 first (a member template's own parameters outside
   a re-entered class scope), then the class member search with the as-of
   filter on the members of the class of this level and none on base classes
   (a base is complete when it is searched).
4. `Enum`: a scoped enumeration's own table; an unscoped one is skipped (its
   enumerators are in the enclosing scope's table).
5. `Namespace`, `TranslationUnit`: the table, united with the nominated
   namespaces that appear here ([namespace.udir]/2), each entry admitted as
   of the mark.

**As-of admission** of a table entry `e` (a latest declaration) at mark `W`:
some declaration `r` of the entity (`Ast::redecls_of`) has `index(r) < W` and
is visible to ordinary lookup, i.e. is not a friend declaration that is the
entity's only declaration before `W` ([class.friend], formerly
[namespace.memdef]/3: this recomputes `ADL_ONLY` at the position instead of
reading the final flag). `Found::as_of` is the latest such `r`. A
using-shadow is admitted by its own index.

**Using-directives as of `W`.** A namespace-scope directive is a
`UsingDirective` declaration with an index; `using_directives(ctx)` loses
it. When the parse finishes with the option on, build
`dir_index: ctx -> [(directive DeclId, nominated)]` from the member lists
(the walk §18.7.3 already does per pair); the replay filters by index. A
block-scope directive is a row. The transitive closure and the "appears in"
namespace follow `visible_using_directives`.

**What the replay shares with sema.** `accept` and `filter` read the tree
plus two facts (C mode; whether an instantiation is running, never true
here); `is_dependent_base` reads the current context, which the node chain
gives. Package 2 moves these to functions over `&Ast` and an explicit small
context struct that `Sema` also calls (no change of behaviour, no generic
code on the hot path). The scope walk itself is written twice, once over the
live stack and once over nodes, and held together by the self-check; folding
both into one generic walk is possible later but touches the hottest lookup
path and is not needed for correctness.

Known imprecision, each reported rather than hidden:

- **Module visibility.** `filter` drops declarations that are reachable but
  not visible; the replay uses the end-of-unit visibility. Import is eager
  today, so an imported declaration's index is its import time and the
  watermark is right for "imported before the position"; a later lazy import
  (spec/modules.md S-lazy) must keep a visibility order or this breaks.
- **Lazily declared implicit members** (`operator=`, constructors) have late
  indices. They are not identifier names; `QueryKind::Operator` of
  `operator=` treats a class's implicit members as always present.
- **Units with errors.** Sema's recovery rules (`prefer_valid_local`, the
  invalid-typedef rule) are replayed, but the self-check is only required to
  hold on error-free units.

### 3.5 Positions that are not references

- **A declaration's own name** (`Position::DeclName`): needed for "does the
  new name collide where the declaration is". For a namespace or class
  member this is `lookup_local` plus the as-of rule; for a block-scope
  declaration it is the node its row is in (a `decl -> node` index from the
  rows). Package 4.
- **A location with no written name** (inserting a name somewhere new): no
  context was recorded. A bounded form of (a) can answer it: find the
  nearest references before and after in the same holder; if both have the
  same node and no declaration of the queried name lies between their marks,
  that context is the position's. Otherwise `Unanswerable(NoReference)`. Not
  planned until a client asks.

### 3.6 Qualified and member positions

A reference after `::` is looked up in the scope its qualifier names
([basic.lookup.qual]); after `.` or `->` in the object's class
([basic.lookup.qual.general]/2, [class.member.lookup]). "Unqualified lookup
of `g` here" is the wrong question for them, so the query says
`NotUnqualified`. The right questions - "what does `g` find in namespace
`N` as of this position" ([namespace.qual], using-directives included) and
"what does `g` find in class `C`" - use the same as-of tables and the same
class member search, with no scope chain. They are a natural package 5
(`lookup_in(at, scope: DeclId, name, kind)`); renaming a member will need
it.

## 4. Rule table

What `lookup(at, name, Ordinary)` returns, with the rule. "clang" = checked
with clang++-19 `-std=c++26 -fsyntax-only` by writing the name at the
position. Paragraph numbers are the current working draft's; where the
request used the C++20 name it is given too.

| edge | at the position | lookup returns | rule | clang |
|---|---|---|---|---|
| block local, declared earlier | after `int q;` in the block or a nested block | the local; outer names of the same name are hidden | [basic.scope.block]/1, [basic.lookup.unqual]/1 | yes |
| block local, declared later | `{ int z = q; } int q;` | not the local: the outer `q` or nothing | [basic.scope.pdecl]/1 | `undeclared identifier 'q'` |
| own initializer | `int y = y;` | `y` itself (locus is after the declarator, before the initializer) | [basic.scope.pdecl]/1 | accepted |
| init-statement, condition | `if (int g = 1; g) {..} else {..}`, `while (int w = p)`, `switch (int s = p; s)`, `for (int i = 0, j = i; ...)` | the variable, in the condition, both sub-statements (the `else` too) and the rest of the `for` header; nothing after the statement | [stmt.pre]/2-3, [stmt.if]/3, [basic.scope.block]/1 | `g` after the `if`: undeclared |
| condition variable redeclared in the sub-statement's outermost block | | the query still returns the control scope's variable there; the redeclaration is ill-formed, which is the client's rule, not lookup's | [basic.scope.block]/2 | |
| range-based `for` | `for (auto e : arr)` body; `for (auto arr : arr)` | in the body: the loop variable; in the range-init: the outer `arr` (the declaration is made after the range) | [stmt.ranged]/1 | accepted |
| structured binding | `auto [b1, b2] = init;` | each binding from just after the identifier list, so also inside its own initializer (ill-formed to use there); the unnamed object is never found | [basic.scope.pdecl], [dcl.struct.bind]/1 | `binding 'c1' cannot appear in the initializer of its own decomposition declaration` |
| function parameter, in the declarator | later parameters' types and default arguments, `noexcept(...)`, trailing return type, requires-clause | the parameter | [basic.scope.param]/1 | accepted |
| function parameter, in the body | any block of the body, a function-try-block's handlers | the parameter; a declaration of the name in the outermost block or in a handler is ill-formed, in a nested block it hides | [basic.scope.param], [basic.scope.block]/2 | `redefinition of 'p'` in the body and in a function-try-block; nested block accepted |
| function parameter, after a declaration that is not a definition | | nothing: the prototype node is not on later chains | [basic.scope.param]/1 | |
| lambda parameter | in the lambda's later parameters, trailing return type, requires-clause, body | the parameter; it hides an enclosing local of the same name | [basic.scope.param], [basic.scope.lambda] | accepted |
| lambda capture | `[v]` body | the *enclosing* variable `v` (a simple capture declares nothing; the capture is how the entity is accessed) | [expr.prim.lambda.capture]/4 | |
| lambda init-capture | `[w = v](decltype(w) b) -> decltype(w) { w; }` | the init-capture's variable, from the end of the lambda-introducer: in the parameter-declaration-clause, the trailing return type and the body; in the init-capture's own initializer `v` is the enclosing one | [expr.prim.lambda.capture]/6, [basic.scope.lambda] | accepted |
| template parameter | the rest of the template-head and the templated declaration | the parameter; not in its own default argument, yes in a later parameter's | [basic.scope.temp]/1-2, [basic.scope.pdecl] (template parameter locus) | accepted (`template <class T, T d = T()>`) |
| template parameter versus a class member | in the class template: a member of the name hides the parameter; in an **out-of-line** definition of a member template, the member template's own parameter is found before the class's and its bases' members | [temp.local]/7-8 | accepted (`template <unsigned size> int P<T>::f() { return size; }` with a base `size()`) |
| template parameter renamed out of line | `template <class T1> int P<T1>::g(int x) { T1 y; }` | `T1`, the parameter of this declaration's head; the in-class name `T` is not in scope | [temp.local]/6, [basic.scope.temp] | accepted |
| complete-class context | member function body, default argument, default member initializer, `noexcept` operand, contract assertion | every member of the class, also later ones | [class.mem.general]/7, [basic.scope.class]/1 | accepted |
| class scope, not a complete-class context | a member's declared type, `decltype(later) m;`, a base-specifier, a member's template-head | earlier members only | [basic.scope.class]/1, [basic.scope.pdecl] | `undeclared identifier 'later'` |
| class scope, bases | a name not declared in the class | members of non-dependent base classes; a dependent base is not searched (flag `dependent_base_skipped`) | [basic.lookup.unqual]/2, [class.member.lookup], [temp.dep.general]/4 | |
| hidden friend | `friend int hf(S) {..}` / `friend struct HF;` with no other declaration | not found, before or after the class; found once a namespace-scope declaration precedes the position | [class.friend] (C++20 [namespace.memdef]/3), [basic.lookup.argdep]/4 | `undeclared identifier 'hf'`, `unknown type name 'HF'` |
| unscoped enumerator | `enum U { e1 };` then `e1` | the enumerator, at the level of the scope containing the enumeration, from after its enumerator-definition | [dcl.enum]/11, [basic.scope.pdecl] | accepted |
| scoped enumerator | `enum class Sc { s1 };` then `s1` | not found (inside the enum-specifier: found) | [basic.scope.enum] | `undeclared identifier 's1'` |
| `using enum` | `using enum N::C;` then `c1` | the enumerator through its using-shadow (`found` = the shadow), from the declaration to the end of its scope | [enum.udecl]/2 | accepted |
| using-declaration | block or namespace `using a::f;` | the target, `found` = the shadow; in a block a function joins the block's overload set and hides outer scopes | [namespace.udecl]/1, /10 | |
| using-directive | block or namespace `using namespace N;` | members of `N` (and of its inline namespaces, and transitively of what `N` nominates), at the level of the nearest namespace enclosing both, `Via::Directive`; only for positions after the directive; a nested namespace `N::d` is not opened | [namespace.udir]/2-4, [basic.lookup.unqual]/1 | `in1` accepted, `deep`: undeclared |
| the same name through two directives, or a directive and the namespace | | `Ambiguous` unless all are functions or one entity | [namespace.udir]/6, [basic.lookup.general]/1 | |
| inline namespace | a member of `N::v1` looked up in or through `N` | found as a member of `N` (`Via::Scope`, no directive) | [namespace.def]/7 ([namespace.inline]) | accepted |
| namespace alias | `namespace NA = N;` then `NA` | the alias (`Ordinary`, `Nested`, `Namespace`); `Type` skips it | [namespace.alias]/1, [basic.lookup.udir] | accepted |
| class name hidden by a function, variable or enumerator of the same scope | `struct stat {}; int stat(const char*);` | `Ordinary`: the function only; `Tag`: the class; `All`: both | [basic.lookup.general]/4 and [class.name]/2 (C++20 [basic.scope.hiding]/2), [basic.lookup.elab] | `sizeof(stat)`: function type; `struct stat s2;` accepted |
| inner declaration hides outer | | the innermost level's set only; `lookup_levels` lists the hidden ones | [basic.scope.scope], [basic.lookup.unqual]/1 (C++20 [basic.scope.hiding]/1) | |
| name-independent `_` | two `_` in one scope | `Ambiguous` when more than one is in scope | [basic.scope.scope]/5 | |
| elaborated-type-specifier that declares | `struct N *p;` with `N` undeclared | after it: `N` at the nearest enclosing namespace or block scope, not the class or prototype scope it was written in | [basic.scope.pdecl] (C++20 /7), [dcl.type.elab] | |
| injected-class-name | `S` inside `S` or a class derived from it | the injected-class-name, at the class level | [class.pre]/2, [temp.local]/1 | |
| dependent call's name in a template | `f(t)` | the definition-context set; ADL at instantiation is not part of this answer | [temp.dep.candidate]/1 | r1 / r1b / r1c / r1d above |
| a declaration after the template definition | `::g` declared after `call` | not found (ADL at instantiation may still find it in an associated namespace) | [temp.res.general], [temp.dep.candidate] | accepted, calls `m::g` |

The check files are plain C++ (eight files, about ninety lines); they become
the first conformance inputs of §6.2.

## 5. Capture detection in the repro

What the unit already records (written refs on):

- the entry of `f` in `call`: `DEPENDENT`, found set present, empty, flag
  `ADL` (§18.12.2 row 2: lookup ran and found nothing);
- the per-specialization row for `call<m::A>`: `how=adl`, selection `m::f`,
  ADL set `{namespaces: m, classes: m::A}` (§18.9.4, §18.7.4);
- `entries_finding(d)` / `specs_naming(d)`: the references a rename of
  `m::f` must edit, which include this entry.

The client's steps for "rename `m::f` to `g`":

1. **In the declaring scope**: `lookup_local(m, g)`. Exists today. Empty
   here.
2. **Forward capture**, for every reference `r` the rename edits:
   `q.lookup(Position::Ref(r), g, Ordinary)`.
   - `NotFound`: the name finds only what it found before, plus the renamed
     declaration: safe at `r`.
   - Found and `r` resolved by ordinary lookup: the renamed declaration is at
     level `visible_at(r, m::f)`; anything `lookup_levels` reports at that
     level or nearer is a conflict (hiding, a new overload, or an ambiguity).
   - Found and `r` is a dependent ADL call (this repro): `g` finds `::g` at
     the translation-unit level, so the definition-context set changes from
     `{}` to `{::g}`. If the set is all functions, each instantiation adds
     its ADL candidates to it (a changed overload set: report, or settle by
     re-parse); if it has a non-function, ADL is suppressed and the call
     breaks ([basic.lookup.argdep]/1). `FoundSet::is_overload_set()` and
     `category()` tell the two apart.
3. **Reverse capture**, for every existing reference `s` spelled `g` (the
   main table by name, plus dependent entries named `g`): would the renamed
   declaration now be found there?
   - by ordinary lookup: `visible_at(s, m::f)` is `Some(level)` at or nearer
     than the level `s` resolved at;
   - by ADL: `adl_set(s)` (or the per-specialization row's set) contains the
     namespace `m`, or a class of which the renamed function is a hidden
     friend. Exists today.
4. Whatever steps 2-3 flag as "set changed, outcome unknown" is settled by
   parsing the edited text and comparing tables (§1.3).

What else the client needs:

| need | exists? |
|---|---|
| the edit set, found sets, per-specialization rows, ADL sets | yes (§18.9, §18.12, §18.7.4) |
| `lookup` / `lookup_levels` / `visible_at` at a reference | **no: this package** |
| every reference spelled with a given identifier | yes, by scanning the table (an index by name is a client-side map) |
| candidates named `g` that ADL would add for a recorded associated set (functions and function templates of the set's namespaces, hidden friends of its classes) | no; a small helper over `lookup_local` and the `ADL_ONLY` entries: `adl_named(set: AdlSetId, name) -> Vec<DeclId>`, package 3 |
| the same questions for a member (`a.f` renamed) and for a qualified name | no; §3.6, package 5 |
| dependent calls in templates nobody instantiated: ADL at instantiation | cannot be known; the found set's `ADL` flag says so, the client reports "possible" |

## 6. Test plan

### 6.1 Self-check (the gate for the replay)

`crates/kiln_parse/tests/scope_query_selfcheck.rs`, beside the §18.8
accounting test and over the same corpus, plus `<bits/stdc++.h>` and one
LLVM unit as ignored-by-default heavy cases:

- every entry with `how` `Unqualified` or `Injected` and no qualifier:
  `lookup(Ref(id), name-of-entity, kind-of-role)` contains `entity`, with the
  same `found` shadow, and `Via::Directive` equal to `using_directive(id)`;
- every entry with `how` `Both`: the ordinary half likewise;
- every `DEPENDENT` entry whose found set has `how == Unqualified`:
  the query's set equals the found set element for element (also when
  empty);
- every `UNRESOLVED` unqualified identifier outside a template: `NotFound`;
- the role-to-kind map is a table in the test (`Type` and `Base` -> `Type`,
  `Nns` -> `Nested`, `Elaborated` -> `Tag`, `UsingDirective` and
  `NamespaceAlias` -> `Namespace`, operators -> `Operator`); a role with no
  unqualified lookup is asserted `NotUnqualified` or `NoContext`.

Exit: 100 % agreement on error-free units; every exception is a listed,
explained role.

### 6.2 Conformance shapes

`tests/conformance/scope_lookup/*.cpp`, read through a dump
(`-fkiln-dump-scope-lookup=<name>[,<name>...]`): for every written reference
in the main file and every listed name, one line
`<line>:<col> <spelling> ? <name> -> <result>` with the level's scope kind,
each declaration as `<entity>@<line>:<col>`, `shadow=`, `udir=` (§18.7.5's
form) and flags. One file per row of §4, each with the standard paragraph in
a comment, and these compounds: nested blocks with shadowing and a later
declaration; every control statement's init and condition, with `else`;
range-`for` and structured bindings (array, tuple-like, member); lambdas
(simple capture, init-capture used in the parameter list and trailing return
type, nested lambdas, a lambda in a default argument and in a default member
initializer); prototype scopes (nested function declarators, a declaration
without a body followed by a use); function-try-block and handlers; class
scope before and after a member, each complete-class context, nested and
local classes, out-of-line members of nested classes and of class templates
with [temp.local]/7; hidden friend function and class, before and after a
namespace-scope redeclaration; enumerators unscoped, scoped, `using enum` at
block, class and namespace scope; using-declarations at each scope;
using-directives at block, namespace and file scope, transitive, through an
inline namespace, two that collide; namespace aliases; `struct stat`
hiding under each `QueryKind`; `_`; the template cases of §5 including a
`::g` declared before, after, and as a non-function; expansion statements;
requires-expression parameters; names in macro arguments and macro bodies.

### 6.3 Substitution oracle

A property test with no hand-written expectations: take a corpus file, pick
a written reference `r` and an identifier `n` that occurs in the unit,
predict `lookup(Ref(r), n, kind)`, then replace `r`'s token with `n`, parse
the edited text, and compare the prediction with the entry now at that
position (`entity`, `found`, directive; `NotFound` against `UNRESOLVED`).
Cases where the substitution changes the parse (the entry's role differs)
are skipped and counted. This is the end-to-end statement of the feature;
run it over the conformance corpus in CI with a fixed seed and a few hundred
substitutions, and at release gates over larger inputs.

### 6.4 Client tests and cost

- Client: the §5 repro in three variants (function `::g`, `int g(int)`,
  variable `g`) and its mirror (reverse capture through an ADL set); a block
  rename that an inner block captures; a member rename caught by a
  complete-class reference.
- Unit: `size_of` of `ScopeNode` and `LocalRow`; truncation drops columns,
  rows and nodes; off records nothing; `ScopeQuery: Send + Sync` assertion.
- Cost, five interleaved rounds as §18.7.6: `<bits/stdc++.h>` and one LLVM
  unit, off against base (tracked memory byte-identical, time within noise)
  and on against base-on (bytes per entry, nodes, rows, wall time).

## 7. Phasing

| package | content | exit criteria |
|---|---|---|
| 1. Recording | `ScopeNode`, rows, per-reference node and watermark behind the option; lazy numbering; pseudo-scope nodes; truncation; `Ast::memory()` rows; a dump of the chain per reference; spec section | off: byte-identical tracked memory and noise-level time on `<bits/stdc++.h>`; on: measured bytes per entry reported and within the agreed budget; chain dump tests for every scope kind |
| 2. Query, non-class levels | `ScopeQuery`, `lookup` for local, template-parameter, enum, namespace and translation-unit levels; as-of admission; directive index and `Via`; `accept`/`filter` moved to `&Ast` functions shared with `Sema` | self-check §6.1 at 100 % for references whose walk stops outside a class; §6.2 shapes for those rows; `cargo xtask ci` unchanged elsewhere |
| 3. Class levels, levels API | class member search without a live `Sema`, [temp.local]/7, dependent-base flag, ambiguity kinds; `lookup_levels`, `visible_at`, `scopes`; `adl_named` | self-check 100 % over the whole corpus, `<bits/stdc++.h>` and the LLVM unit; client tests of §6.4 |
| 4. Oracle and positions | substitution oracle in CI; `Position::DeclName`; `Position::Loc`; snapshot carriage (or its explicit refusal), images `Imported` | oracle green with a fixed seed; skipped-case count reported; carriage round-trip test or documented refusal |
| 5. Qualified and member positions (optional) | `lookup_in(at, scope, name, kind)` for namespaces ([namespace.qual]) and classes | self-check for `how` `Qualified` and `Member` entries |

Packages 1 and 2 are serial; 3 can start once 2's shared helpers land; 4's
oracle can be written against 2. Package 1 is the only one that touches the
parse path.

## 8. Open questions

1. **Switch.** The same option as the written-reference table, or a
   sub-option that implies it? Estimated +8 bytes per reference and about
   +3 MB on `<bits/stdc++.h>` (unmeasured). Recommendation: a sub-option
   (`ParseOptions::lookup_contexts`), so existing table users pay nothing.
2. **Budget.** Is +50 % on the table (about +2 % on the on-profile peak)
   acceptable as measured, or should package 1 go straight to the run-length
   forms (2-4 bytes per reference, a binary search per query)?
3. **Two walks or one.** Recommendation: a separate replay walk held to
   sema's by the whole-corpus self-check, sharing only `accept`/`filter`.
   The alternative, one generic walk over live and frozen scopes, removes
   the drift risk but rewrites the hottest lookup path.
4. **Overload outcome.** The query reports sets, never the result of
   overload resolution for the hypothetical name; "set changed" cases are
   settled by parsing the edited text. Is that the contract the client
   wants, or does it expect a verdict?
5. **Qualified and member positions** (package 5): is renaming members and
   namespace members through `a.f` / `N::f` references needed in the first
   delivery? It reuses packages 2-3 but is separate work.
6. **Positions without a written name** (§3.5): needed? The first version
   answers only at written references and declaration names.
7. **Carriage.** Agree to `Unanswerable(Imported)` for positions inside
   imported module units, and to decide snapshot carriage in package 4?
8. **Names.** Identifiers and operator-function-ids in the first version;
   conversion-function-ids and literal operators on request?
9. **Module visibility as of a position** (§3.4): acceptable to use the
   end-of-unit visibility for now and record the dependency on eager import?
