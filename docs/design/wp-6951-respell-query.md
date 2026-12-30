# Design: the spelling query on an edited parse

Status: a design. Nothing in it is implemented.

Every statement about what kiln does today names the file and the function
it was read from, or says "not read". The tree read is revision
`4b8604b0e164` (the front end with the outcome digest and the identity-key
work). Costs are stated in terms of the data structures that were read; no
figure on this page was measured for it. The one measured figure it quotes
is the specification's own and is marked so. What needs a run to know is
listed in part 6.

## 0. The question

A tooling client rewrites source: its main edit moves declarations from one
namespace into another one, which may already hold declarations, with a list
of declarations that stay. Every written name the edit affects has to be
spelled again. The client then parses the edited source (below: the image)
and checks, per written name, the identity key of what the name binds, and
for the unit the outcome digest.

Today the spelling comes from a lookup model in the client, helped by
certificates that kiln answers on the original source under a counterfactual
view of the namespaces. A name the model cannot answer is refused before any
image exists.

The query designed here turns the order around. The client writes a
candidate image, parses it, and for each name that binds the wrong entity
asks kiln, on that parse:

> At this written name in this parse, under which spelling does kiln's own
> lookup find the entity with key K here?

The answer is the shortest spelling that does, or a refusal from a closed
list. The client writes the answers, parses again, and validates as before.

The words used below:

- **image**: the edited source, and its parse.
- **site**: one written name of the image; one row of the written-reference
  table.
- **K**: the entity the client wants the site to bind, named by the key the
  image has for it (after a move: the moved key).
- **replay**: a lookup re-run after the parse, from the finished unit's
  tables, at the position and in the scope of a site.
- **confirm step**: the client's parse of the next image and its check of
  keys and of the outcome digest. It is the only judge (2.8).

## 1. What exists

### 1.1 Queries close to this one

"Original" in the column "parse" means: the query is given the parse of the
unedited source and a description of the edit (`NsCounterfactual`: new
namespaces, re-homed namespaces, renames, declarations added to and removed
from a namespace), and answers what the edited program's lookup would do.
"Actual" means it reads the parse it is given as it is.

| Query (file, function) | Input | Answers | Parse | Reads | Refusals |
|---|---|---|---|---|---|
| `crates/kiln_driver/src/requal.rs`, `requal_admissible(session, row, target: NsRef, rooted) -> Result<Vec<Symbol>, RequalReason>` | a written-reference row of an unqualified name; a target namespace | whether a qualifier naming `target` may be inserted before the name; the components to insert | original, under the session's counterfactual | the row, the declaration extents, the namespace layout, the lookup tables through `NamespaceLookupAt`, the preprocessing record | `RequalReason` (closed, about 35 kinds; declarator-ids refuse as `DeclarativeRow`) |
| same file, `respell_admissible(session, row, replaced: u8, target, rooted)` | a row; how many leading qualifier components to replace; a target namespace | whether those components may be replaced by `target`'s path; the path. A zero-component unrooted replacement with the translation unit as target tests the spelling as written | original, counterfactual | as above | `RequalReason`, with `Unchanged` when nothing would change |
| same file, `respell_admissible_projected(session, row, replaced, rooted)` | a row | `projected_respell_target` followed by `respell_admissible`; for `Operator` and `UdSuffix` rows only the as-written check | original, counterfactual | as above | `RequalReason` |
| same file, `respell_admissible_written(session, row, replaced, target, written: &[Symbol], rooted) -> Result<(), RequalReason>` | a row; a target namespace; a spelling the caller proposes | whether the proposed components, which need not be the full path (a path that starts at an enclosing namespace of the site, omits an inline namespace, or keeps a written alias), resolve to `target` at the site in the edited program and the name keeps its meaning. This is the "relative path" answer: a verification of a proposal, not a computed spelling | original, counterfactual | as above | `RequalReason` |
| same file, `projected_respell_target(session, row, replaced) -> Result<NsRef, RequalReason>` | a row | the namespace the projected query aims at: for a namespace nomination that is replaced whole, the projected target of the namespace (all recorded routes must agree, else `QualifierUnstable`); otherwise the projected semantic namespace of the row's entity. A namespace, not a spelling; membership at the end of the unit, not visibility at the row | original, counterfactual | the row, its routes, the counterfactual | `InjectedClassName`, `NotNamespaceMember`, `DependentName`, `QualifierUnstable`, others of `RequalReason` |
| same file, `RequalSession::projected_owner(decl)`, `projected_ref_owner(row)`, `projected_namespace(target)` | a declaration or a row | the namespace that owns it in the edited program | original, counterfactual | lookup tables, counterfactual | `RequalReason` |
| `crates/kiln_driver/src/requal/landing.rs`, `placement_certificate(session, row, replaced, target, rooted) -> Result<PlacementCertificate, RequalReason>` | a row whose name is written in macro argument text or in a replacement list | certifies the edit at the written site and at every landing of those bytes, or refuses whole | original, counterfactual | the preprocessing record, the rows at the landings | `Landing(LandingReason)`: 16 kinds (stringized, pasted, dropped, redefined, landings differ, ...) |
| `crates/kiln_driver/src/requal/dependent_site.rs`, `dependent_site_admissible` (signature not copied here) | an unqualified dependent call or operator site in a template | whether the site can stay as written | original, counterfactual | rows recorded per specialization, found sets at the definition | `DependentSiteRefusal` |
| `crates/kiln_driver/src/requal/dependent_site_respell.rs`, `dependent_site_respell_admissible` (signature not copied here) | an unqualified dependent named call | whether it can be rewritten to a planned qualified spelling; operators never | original, counterfactual | as above | refuses when the qualified lookup changes shape or gains candidates, when the recorded selection is not in the qualified set, when no specialization was recorded |
| `crates/kiln_driver/src/requal/template_id.rs`, `template_id_parse_admissible` (signature not copied here) | a written template-id | whether it still parses as a template-id after the edit | original, counterfactual | rows, lookup tables | not read in full |
| `crates/kiln_driver/src/lib.rs`, `using_decl_admissible`, `forwarder_admissible` (names and doc lines read; bodies not read) | a place and a name | whether a new `using ::path::name;` or a forwarding declaration may be inserted | original, counterfactual | not read | not read |
| `crates/kiln_ast/src/ns_lookup_exact.rs`, `NamespaceLookupAt::lookup(at: Loc, enclosing: DeclId, qualifier: &[Symbol], rooted: bool, name: DeclName, kind: LookupKind) -> Result<Option<PositionedLookup>, NsViewError>` | a file position, the innermost enclosing declaration, a spelling | the found set of `qualifier::name` at that position in that scope; `None` when a qualifier component did not name one namespace | any finished unit, under any counterfactual; with `NsCounterfactual::NONE` it reads the actual parse | global lookup tables, using-directives, inline namespace sets, declaration order, a per-function index of locals built after the parse | `NsViewError`; a local declaration, a class member or a template parameter of the first component's name gives `Unanswerable` |
| `crates/kiln_driver/src/designator.rs`, `with_designator_session`, `DesignatorSession::lookup(text, options) -> Result<Vec<DeclId>, DesignatorError>` | the text of a qualified declarator-id | the declarations it would redeclare | actual; at the end of the unit, file scope | a scratch `Sema` restored from a snapshot of the whole finished unit | `DesignatorError` |
| `crates/kiln_driver/src/lib.rs`, `definition_candidate_row(ast, range: Span)` | a token range | the `Expr` row with exactly that range; `AmbiguousRange` when several | actual | the written-reference table | `AmbiguousRange` |
| `crates/kiln_driver/src/written_ref_keys.rs`, `written_ref_keys(ast, sm, rename) -> WrittenRefKeys` | the unit | per row the identity key of `entity` and of `found`, or a `NoKeyReason` | actual | rows; one encoder run per distinct declaration identity; no lookup, no instantiation | `NoKeyReason` (about two dozen kinds) |
| `crates/kiln_sema/src/written_refs.rs`, `Sema::written_walk(&self, r, name, kind) -> Option<(Found, WalkProvenance)>` | a row being recorded | the lookup of the row's name re-run at the recording site (unqualified scope walk, or qualified walk in the scope the qualifier names) | during the parse only: it needs the live scope stack | the scope stack, the lookup tables | none |
| `crates/kiln_driver/src/outcome.rs`, `unit_outcome(fe, map)`, `compare` | a finished unit | the unit's outcome digest | actual | not read beyond the entry | an outcome with an `unknown` reason (a unit with an error, C, a module import, ...) |
| `crates/kiln_sema/src/bmi_ast/inst/identity/movement.rs`, `DeclIdentityMove` | a partial namespace correspondence | whether the moved entities can take their destination keys: collisions with destination entities, inline-set refusals | original | identity keys | `DeclIdentityMoveError`; its doc says acceptance "does not say that the edited unit is well-formed or that its uses of names mean what they meant" |

### 1.2 The gap

Four things are missing between this table and the query of part 0.

1. **No query starts from an entity.** The spelling queries take a target
   *namespace* (`NsRef`). The client must already know which namespace to
   aim at (`projected_respell_target` tells it, for the edited program) and
   it asks whether a path to that namespace is admissible. None takes a key
   or a declaration and asks how to reach it.
2. **No query computes a short spelling.** `requal.rs`, `spelling_path`,
   returns "the caller's proposal when supplied, or `target`'s full path
   from the translation unit" (`NamespaceLookupAt::path`; no path when an
   unnamed namespace is on it, which refuses as `UnsupportedForm`). kiln
   returns the full path or verifies a proposal. The search for the shortest
   form that binds is the client's.
3. **Every spelling query is a certificate on the original parse.** It is
   "exact or refused": it must prove, from the original unit and a
   description of the edit, what a program that was never parsed would do.
   That is why the refusal list is long and why local declarations, class
   members and template parameters of the same name refuse
   (`ns_lookup_exact.rs`, `local_scope_check`: any such declaration makes the
   first component `Unanswerable`). A query on the image has the edited
   program's own tables and rows, and the confirm step behind it; it can be
   advice.
4. **Nothing answers for what is not a namespace member.** Rows found as
   members refuse `NotNamespaceMember`, rows found through an
   injected-class-name refuse `InjectedClassName`, rows found by
   argument-dependent lookup refuse `HiddenEntity` (`requal.rs`,
   `lookup_kind`).

What is *not* missing is the replay engine. `NamespaceLookupAt` with
`NsCounterfactual::NONE` on the image's unit is a positioned lookup on the
actual parse, and `requal.rs`, `lookup_kind`, already maps a row's role to
the `LookupKind` of its lookup. Part 3 builds on both.

## 2. The contract

### 2.1 The parse the query runs on

A finished unit of the image, as `run_front_end` hands it to its callback
(`spec/driver.md`, "Front-end library entry": `FrontEnd` with the source
manager, the AST, the preprocessor record and the finished semantic state),
parsed with these `FrontEndOptions` on: `written_refs`, `ns_layout`,
`decl_extents`, `pp_record`, `written_ref_marks`. Without them the session
is not created (2.10, `UnitNotUsable`).

The unit may hold errors. A wrong spelling is often an error (a name not
found), and the site whose spelling is wrong is exactly the site that is
asked about. So an error in the unit does not refuse by itself; 2.9 says
what an error at the site does.

### 2.2 Input

```rust
pub struct SpellingSession<'a> { /* borrows the FrontEnd; caches of 3.4 */ }

impl<'a> SpellingSession<'a> {
    pub fn new(fe: &'a FrontEnd) -> Result<Self, SpellingRefusal>;

    /// The next candidate spelling for `site` that the replay does not
    /// disprove and that is not in `tried`.
    pub fn spelling_at(&self, site: &Site, wanted: &Wanted<'_>,
                       tried: &[SpellingText]) -> Result<Spelling, SpellingRefusal>;

    /// The replay's verdict on one given spelling (2.11).
    pub fn spelling_binds(&self, site: &Site, wanted: &Wanted<'_>,
                          spelling: &SpellingText) -> Result<Binding, SpellingRefusal>;
}

pub struct Site {
    /// The terminal name as written: first token to last token, the range a
    /// written-reference row carries.
    pub range: Span,
    /// The role the client means the name to have. `None`: the role of the
    /// image's row.
    pub role: Option<RefRole>,
}

pub enum Wanted<'k> {
    /// A declaration of this unit (any declaration of the entity).
    Decl(DeclId),
    /// The identity key the image has for the entity.
    Key(&'k [u8]),
}
```

**The site** is named by the token range of the *terminal name*: `f` in
`legacy::f`, `I` in `legacy::I::size`, `operator+` in `legacy::operator+`.
This is the `range` of a written-reference row (`crates/kiln_ast/src/
written_refs.rs`, `WrittenRef::range`: "the name as written: start of its
first token to the end of its last token"). The qualifier is not part of the
range; the row links to it (`WrittenRef::qualifier`). A range names a row
through the table, as `definition_candidate_row` does for `Expr` rows today;
the role disambiguates rows that share a range.

The query never changes the terminal name. It chooses what stands to its
left. A site whose terminal name should change (a use through an alias that
the edit removes) is an edit of another kind.

**The site must be a leader.** In `legacy::inner::I::size` the lookups are:
`legacy` unqualified, `inner` in `legacy`, `I` in `inner`, `size` in `I`.
After a move the namespace components themselves change (`acme::I::size`),
so the site that is asked about is the leftmost name that is not a namespace
component of a longer qualifier: `I`, with K the class. The answer replaces
the whole namespace prefix of `I`. Asked at `size`, the query refuses
`NotLeader` and names the leader's range. A namespace name is a site of its
own only where it is terminal: `using namespace legacy::inner;`,
`namespace n = legacy::inner;`.

**K** is named by a declaration of the image's unit or by key bytes. Keys
are opaque byte strings (`written_ref_keys.rs`: a pool of `Box<[u8]>`); no
decoder was found. So a key is resolved through the terminal name: the
declarations of the unit that the terminal name can denote are collected,
their keys are formed with the encoder `written_ref_keys` uses, and the one
whose key is K is the wanted entity (3.4 for the cost). No such declaration:
`NoSuchEntity`.

### 2.3 Output

```rust
pub struct SpellingText {
    /// How many leading namespace components of the written qualifier the
    /// answer replaces (with a written leading `::`): all of them.
    pub replaced: u8,
    /// `::` in front.
    pub rooted: bool,
    /// The namespace components (and, 2.6, a class component for a static
    /// member), outermost first. Empty and not rooted: the bare name.
    pub components: Vec<Symbol>,
}

pub struct Spelling {
    pub text: SpellingText,
    pub form: Form,          // Unchanged | Bare | Relative | Full | RootedFull
    pub via: Via,            // Direct | UsingDeclaration(DeclId) | UsingDirective
    pub proved: Proved,      // Entity | LookupSetOnly   (2.5, calls)
    /// False when a shorter candidate was passed over because the replay
    /// could not decide it (not because it found something else).
    pub minimal: bool,
    /// True for sites of 2.7, rule T3: an answer here can change what other
    /// sites bind.
    pub introduces: bool,
    /// True when the written call had argument-dependent candidates that
    /// this spelling's lookup does not find (2.7, rule T1).
    pub ends_adl: bool,
}

/// What `spelling_binds` returns: the replay's result for one spelling.
pub struct Binding {
    pub set: Vec<DeclId>,    // what the lookup found, after hiding
    pub via: Via,
    pub proved: Proved,
    pub ends_adl: bool,
}
```

`(replaced, rooted, components)` is the shape `respell_admissible` already
uses for its answer, so a client that applies that answer today applies this
one with the same code. `Unchanged` means: the spelling as written binds K
according to the replay (the client asked about a site that is not refuted,
as the differential test of part 5 does).

### 2.4 "Binds K": the definition, and the candidates

**Definition.** A spelling `s` binds K at site `p` of image `I` when, in the
parse of `I` with `s` written at `p`:

1. there is a row at `p` with the role the client means,
2. the row is not flagged `UNRESOLVED`,
3. the identity key of the row's `entity` is K (and, when the client
   constrains it, the key of its `found` is the one given),
4. the name is used as before: nothing of 2.7 (same key, another program)
   applies.

Points 1 to 3 are what the confirm step observes. The replay approximates
them without a parse; 2.5 says for each site kind whether the approximation
is exact. Point 4 is not observable by keys and is the query's own duty.

**Candidates.** Let P(K) be the names of the scopes that enclose K,
outermost first, with unnamed namespaces left out (they have no name) and
inline namespaces marked. For a namespace-scope K these are namespace names.
The candidate spellings of a site are, in this order:

1. the bare name (not for a using-declaration, which needs a qualifier);
2. for k = 1 to |P|: the last k components of P, not rooted;
3. `::` and all of P.

Where P holds inline namespaces, each step is tried first with every inline
component left out, then with none left out. The order is by length:
component count, plus one for `::`; at equal length the form without inline
components first. The list is finite: at most 2·(|P| + 1) + 1 entries.

**The answer** is the first candidate, not in `tried`, that the replay does
not disprove. So:

- **Shortest** means first in this order. `minimal` says whether every
  earlier candidate was disproved (found something else, found nothing) or
  whether one was only undecided.
- **Aliases and using-names as components: never introduced.** Components
  come from P(K) only. A namespace alias or a typedef-name that is written
  at the site stays where the client keeps it, but the query does not write
  one: the spelling would depend on a declaration the same edit may move,
  and for a class named through a typedef the row's `found` differs.
- **Inline namespaces are left out** when the replay binds K without them,
  and named when it does not (two inline siblings that both declare the
  name).
- **Unnamed namespaces are always left out**; whether K is reachable past
  one is the replay's answer (2.7).
- **A using-directive or using-declaration in scope may make the bare name
  the answer.** That is the lookup's own result. The route is reported in
  `via`. A client that checks the `found` key passes its constraint through
  `spelling_binds` or rejects `via: UsingDeclaration`.
- **A typedef or alias template is never the answer for a class or template
  K**, and K is never reached "through" one: the terminal name is K's own
  name or the site is refused `NoSuchEntity`.

**Calibration.** Before any candidate, the query replays the spelling *as
written* and compares the result with what the row records (`entity`,
`found`, `how`). If the replay of the written spelling does not give the
row's own binding, the replay is not trusted at this site and the query
refuses `Undecided(ReplayDisagrees)`. This costs one replay per site and
ties every answer to a site where replay and parser agreed on the one
spelling both have seen. It is skipped for a row flagged `UNRESOLVED` (2.9).

### 2.5 The seven site kinds

The `LookupKind` per role is the mapping `requal.rs`, `lookup_kind`, uses:
`Expr`, `Type`, `Template`, `Concept` → `Ordinary`; `Base` → `Type`; `Nns` →
`Nested`; `Elaborated` → `Tag` (`Ordinary` for a friend function);
`UsingDecl` → `All`; `UsingDirective`, `NamespaceAlias` → `Namespace`.

Below, S(s) is the found set of the replay of spelling `s` at the site,
after the hiding rules of the lookup kind.

**(1) A plain or qualified name in an expression** (`Expr`).

- K is not a function (variable, enumerator, static data member): `s` binds
  K iff S(s) = {K}. Exact.
- K is a function or function template and the name is not called
  (`&legacy::f`, `g(legacy::f)`): which overload is taken depends on the
  target type. `s` is a candidate iff K ∈ S(s). `proved: LookupSetOnly`.
- K is a function and the name is called: `s` is a candidate iff K ∈ S(s),
  under the rules of 2.7 for argument-dependent lookup and default
  arguments. `proved: LookupSetOnly`: overload resolution is not replayed
  (part 6). The confirm step sees the selected function's key.

**(2) A type name** (`Type`, `Base`, `Elaborated`).

`s` binds K iff S(s) = {K} and K is a type. Ordinary lookup that meets a
variable or function of the same name in K's scope does not find the class
([basic.scope.hiding]); the replay with `Ordinary` shows it, and the site is
refused `HiddenInOwnScope` unless it is written with a class-key
(`Elaborated`: `Tag` lookup). For an elaborated name the bare candidate
binds K only when the tag lookup finds K at the site; a bare elaborated name
that finds nothing declares a new class, which the replay reports as "found
nothing". Exact.

**(3) A template name** (`Template`, `Concept`).

Class, alias and variable templates and concepts: S(s) = {K}. Function
templates: K ∈ S(s), as in (1). A written `template` keyword stays. Whether
`<` after the name is parsed as a template argument list depends on this
same lookup, so a spelling that binds K also parses as a template-id. Exact
for the non-function templates.

**(4) A nested-name-specifier** (`Nns`).

The site is the leader of 2.2: a class, enum, or terminal namespace name
followed by `::`. `Nested` lookup considers only namespaces, types and
templates whose specializations are types ([basic.lookup.qual]/1), so
S(s) = {K} among those. This holds in a declarator-id too
(`void legacy::I::run() {}`: the leader `I` is an ordinary lookup; that the
definition is in a namespace that encloses K is judged by the confirm
parse). Exact.

**(5) The name in a using-declaration** (`UsingDecl`).

A using-declaration names every declaration its qualified lookup finds, not
one entity. `s` binds iff S(s) is exactly the set of declarations that have
K's name in K's scope, and the answer carries that set
(`Binding::set`). The bare form is not a candidate. The client compares the
set with what it wants: after a move of two of three overloads no single
using-declaration names the right set, the client sees it in the set, and
the repair is a second using-declaration, which is an insertion and outside
this query. A member using-declaration (`using Base::f;`) has a class
qualifier and is asked at its leader. The answer is marked `introduces`.

**(6) A dependent call's unqualified name.**

`template <class T> void run(T t) { step(t); }`: `step` is looked up in the
definition context (the row's found set at the definition, `spec/ast.md`
§18.12) and again by argument-dependent lookup at each instantiation. K is a
member of the definition-context set.

- The bare name is the answer iff K ∈ S(bare) at the definition.
- A qualified spelling ends argument-dependent lookup in every
  instantiation. It is offered only when the image's rows for the recorded
  specializations of the enclosing template show that argument-dependent
  lookup added nothing the qualified lookup does not also find (the row's
  candidate sets, `spec/ast.md` §18.13.11, with nothing unsearched), and at
  least one specialization is recorded. Otherwise `DependentAdl`.

This is the rule of `dependent_site_respell_admissible`, read from the
image's rows instead of projected from the original's. `proved:
LookupSetOnly`.

**(7) An operator's function named explicitly.**

`operator+(a, b)`, `legacy::operator+(a, b)`: a function name whose
`DeclName` is an operator; the rules of (1) for a call. `a + b` writes no
name: `NoNameWritten`. `a.operator+(b)` is a member access: `MemberAccess`.

### 2.6 Names that are not a lookup of one entity

| Name | Rule |
|---|---|
| member of an overload set | (1): K ∈ S(s); the set is the unit of hiding, so a candidate either finds the whole set of K's scope or none of it |
| using-declaration naming a set | (5) |
| constructor name (`I::I`), destructor name (`~I`, `p->~I()`), conversion-function-id | `SpecialName`. Their leader (`I` before `::`) and the type named in `operator T` are ordinary sites |
| template-id | the template name is the site (3); the arguments are sites of their own |
| injected-class-name | inside `I`, the bare `I` finds the injected-class-name. For a non-template class it binds K as a type and is an answer for roles `Type` and `Nns`. For a class template it names the template or the current specialization depending on the context, so the bare form is offered only as `Unchanged`; otherwise the next candidate is taken |
| unscoped enumerator | a member of the scope that holds the enum: candidates from P(K) without the enum's name. A written `Color::` stays: the site is then asked at `Color` |
| scoped enumerator | always behind its enum: `NotLeader`, asked at the enum |
| static member, member type, member template of these | K's P ends in a class. The class component is written only for these (the paragraph below the table says why). If the class is a template specialization the query does not write template arguments: the site must already be written `…::Box<int>::name` and is asked at `Box` |
| non-static member, bare, through implicit `this` | `MemberAccess` |
| name after `.` or `->` | `MemberAccess`. A qualifier inside a member access (`p->legacy::I::run()`) has its first name looked up in the object's class as well as in the context; its leader is refused `MemberAccess` until a unit handles it |
| dependent name (`T::x`, `t.run()`, a member of an unknown specialization) | `Dependent` |
| name of a template parameter, a local, a lambda's capture | K has P = none; only the bare form exists (2.7) |

A class component in front of a non-static member is never written.
`Base::run()` for `run()` turns off virtual dispatch and
`&Base::value` for `&value` makes a pointer to member out of a pointer; both
bind the same key.

### 2.7 Lookup at a point; hiding; same key, another program

**The point.** The replay is positioned. `NamespaceLookupAt` limits the
found set by source order (`ns_lookup_exact.rs`, `unqualified_exact` with
`LookupLimit::Site`, order from `SiteSourceOrder`).

- *Later declarations.* A declaration of K after the site is not found. If
  every declaration of K in the unit is after the site, no spelling binds:
  `DeclaredLater`. A move can cause exactly this (the destination namespace
  is opened below the use).
- *Complete-class contexts* (member function bodies, default arguments,
  default member initializers, noexcept-specifiers). Class members declared
  later are visible; namespace members are still limited by the position of
  the site. Class-scope visibility is read by `local_scope_check`
  (`Ast::lookup_in_class_core`, complete bases required) on the finished
  class, which is right for a complete-class context and too generous in
  the member-declaration part of the class body before the member; there
  the existing code blocks (`before_class_body`), and so does the query
  (undecided, next candidate). When the row has a lookup-time mark
  (`spec/ast.md` §18.17: the declaration count when the row's lookup ran)
  the mark is the parser's own statement of the point; whether it and the
  source order ever disagree is an open measurement.
- *Default arguments* are looked up where they are written; the site's
  position is right. See T2 below for the other default-argument rule.
- *Friends.* `friend void run();` and `friend class I;` declare; their name
  is not a site (`Declarative`). The leader of a qualified friend
  declaration is.
- *Templates.* A non-dependent name binds at the definition: one row, the
  ordinary rules. A dependent name: (6) or `Dependent`. The query is asked
  at the definition's row; rows recorded per specialization
  (`spec/ast.md` §18.9) are evidence for (6), not sites.

**Hiding.**

- *A qualified candidate that finds something else.* Its first component is
  an unqualified lookup at the site. A nearer `acme` (a namespace, a
  variable, a class member) makes `acme::f` find another entity or nothing;
  the replay shows it and the next candidate is taken. `::acme::f` cannot be
  hidden this way.
- *When even the rooted full form is wrong.*
  - K is in an unnamed namespace. P(K) leaves it out, and `legacy::f`
    reaches K through the implicit using-directive only if `legacy` itself
    declares no `f` ([namespace.qual]/2). If it does: `Unnameable`.
  - K is local to a block or a function, or a template parameter: only the
    bare form; hidden by a nearer declaration: `Unnameable`.
  - K is a friend declared only in a class (found by argument-dependent
    lookup only): only the bare form at a call whose arguments associate
    the class: `Unnameable` elsewhere.
  - K is a class hidden by a non-type of its own scope (`struct stat` and
    `int stat(...)`): `HiddenInOwnScope` unless the site has a class-key.
  - K's namespace and an inline namespace inside it both declare the name.
    `acme::v` then finds both ([namespace.def]: the inline namespace set),
    the inner one has a longer name of its own, and the outer one has
    none: `Ambiguous`. (Two inline siblings are not this case: each is
    named with its inline component, which the candidates of 2.4 try.)

**Same key, another program.** The confirm step compares keys. These
spellings bind the same key and mean something else; the query never
answers them, and this is what keeps the loop from accepting a wrong
spelling where keys are blind (2.8, S2).

- **T1, argument-dependent lookup.** A qualifier ends it
  ([basic.lookup.argdep]/1).
  - Bare is offered for a call when ordinary lookup alone finds K
    (K ∈ S(bare)), or as `Unchanged` when the row says the name was found
    by argument-dependent lookup (`how` = `Adl` or `Both`) and binds K. The
    query does not move from a qualified spelling to a bare one that would
    find K by argument-dependent lookup only: it does not compute associated
    namespaces.
  - A qualified candidate is offered for a non-dependent call whatever the
    written call's lookup was: the selected function is K or the confirm
    step refutes it. What changes silently is the set of candidates that
    were tried, and trying a candidate can instantiate
    (`spec/ast.md` §18.13.11 gives the program). The answer carries
    `ends_adl: true` when the image's row has an argument-dependent
    candidate set that is not contained in S(s); a client that requires the
    candidate set to stay treats it as a refusal.
  - A dependent call: (6).
- **T2, default arguments of a function declared in several scopes.**
  Declarations of one function in different scopes have different default
  arguments ([dcl.fct.default]/4, /9); two spellings that find the same
  function can call it with different arguments
  (`crates/kiln_driver/src/requal/default_args.rs`, module text). When K is
  a function with declarations in more than one scope: `SeveralScopes`,
  unless the candidate reaches only declarations of the scope the written
  call reached (the existing rule, on the image's routes).
- **T3, introducing sites.** A using-declaration, a using-directive, a
  namespace alias, and the qualifier of a declarator-id decide what *other*
  sites find. The answer is marked `introduces`; 2.8 says what the client
  does with it.
- **T4, class components** in front of non-static members: never (2.6).
- **T5, the injected-class-name of a class template** (2.6).
- **T6, a spelling inside a mangled type.** Two declarations of a function
  template whose signatures name a dependent type through different
  qualifiers can be functionally equivalent and not equivalent
  ([temp.over.link]). `requal.rs` refuses a change of spelling inside a
  mangled type as `DependentName` today. The query keeps the rule: a site
  inside the signature of a function template whose type is dependent is
  refused `Dependent` unless every declaration of that template in the unit
  is asked in one batch and gets the same answer.

### 2.8 The soundness statement

**S1. The answer is advice.** A spelling returned by the query is accepted
only when the confirm step accepts the image that holds it: the row at the
site binds key K, with the role the client means, and the unit's outcome
digest compares equal. Nothing the query returns weakens the confirm step,
and a client must not skip it for "proved" answers.

**S2. The query refuses where the confirm step is blind.** The confirm step
compares identity keys per site and one digest per unit. A spelling can
pass the per-site key and change the program: T1 to T6. For each of them
the query refuses, or returns the fact in the answer (`ends_adl`,
`introduces`, `Binding::set`) so that the client's rule decides. Whether the
outcome digest would catch any of them by itself was not read and is not
relied on. This list is closed in the same sense as the refusal list: a
seventh case found later is a defect of this contract, not of a client.

**S3. The loop ends.** Per site the candidate list is finite and ordered,
and the query is a function of (image, site, K, `tried`): it never returns a
member of `tried`. The client adds each refuted answer to the site's
`tried`. When every candidate that survives the replay is in `tried`, the
query refuses `Exhausted`, and the site is refused by the client as it would
have been before any image existed. So:

- with no introducing site among the refuted ones, the number of confirm
  parses is at most the longest candidate list, at most 2·(|P| + 1) + 1, and
  one more to confirm;
- a changed answer at an introducing site (T3) can make earlier answers
  elsewhere stale. The client settles the introducing sites first (they are
  few: using-declarations, directives, aliases, declarator qualifiers) and
  clears `tried` of the other sites whenever one of them changes. The bound
  is then (candidates summed over introducing sites + 1) × the bound above.

**Should the query replay before it answers? Yes.** The alternative is to
compute K's path and return it. Against that:

- The shortest spelling cannot be chosen without a lookup; the replay that
  chooses it is the verification.
- Without replay a shadowed first component is found only by the confirm
  parse, one parse per wrong candidate. With replay, a refuted answer means
  the replay and the parser disagree, which is rare by construction
  (calibration, 2.4) and is a defect worth a report.
- Replay gives the differential test of part 5 a property that needs no
  second compiler: the answer, written back, binds the same entity.

What replay does not do is make the answer a certificate. `proved: Entity`
means "the replayed lookup's set is {K}", within the replay's domain (part
3); `LookupSetOnly` means "K is in the set and overload resolution was not
run".

### 2.9 Errors at the site

A wrong candidate spelling can leave the site in one of three states:

1. *A row that binds another entity.* The ordinary case; everything above
   applies.
2. *A row flagged `UNRESOLVED`* (the name was not found). The row has a
   range, a role and an `enclosing`; the replay needs nothing else.
   Calibration is skipped: there is no recorded binding to compare with,
   and the replay of the written spelling must find nothing, else
   `Undecided(ReplayDisagrees)`.
3. *No row, or a row of another role* (the parser took another path: a
   declaration read as an expression). The client passes the role it means
   in `Site::role`. If a row with the range exists under another role, the
   query uses its position and `enclosing` with the client's role and marks
   the answer `minimal: false`. If no row exists: `NoSuchSite`. The client's
   remedy is a first image whose spelling parses: the rooted full form
   where it has no better guess.

How often a refuted site is in state 2 or 3 is an open measurement.

### 2.10 The closed refusal list

Each refusal is final for (image, site, K) unless marked "undecided". The
examples ask about the name marked `/*here*/`.

**`UnitNotUsable`** (session). The parse lacks a table of 2.1, declined the
namespace layout, is C, or imports a module.

**`NoSuchSite`**. No written-reference row has this range (and no row of any
role, 2.9).

```cpp
namespace acme { int f(); }
int x = acme :: /*here: the range covers `::`*/ f();
```

**`NoSuchEntity`**. No declaration of the image that the terminal name can
denote has key K, or its key cannot be formed.

```cpp
namespace acme { int g(); }
int x = f /*here*/ ();        // K is the key of acme::f; the image has none
```

**`NotLeader { leader }`**. The name is looked up in a class, an enum or a
dependent scope that its qualifier names. Ask at the leader.

```cpp
namespace legacy { struct I { static int size; }; }
int x = legacy::I::size /*here*/;   // ask at `I`
```

**`Declarative`**. The name declares or redeclares; it is not a lookup of
one entity that a qualifier could redirect.

```cpp
namespace acme { struct I; }
namespace acme { struct I /*here*/ { }; }
struct Entry { friend void run /*here*/ (); };
```

**`MemberAccess`**. The name follows `.` or `->`, is the first name of a
qualifier inside a member access, or is a bare name that binds a non-static
member through the implicit object.

```cpp
struct I { virtual int run(); int go() { return run /*here*/ (); } };
```

**`SpecialName`**. A constructor name, a destructor name, a
conversion-function-id, a deduction guide's name, a literal suffix.

```cpp
namespace legacy { struct I { I(); }; }
legacy::I::I /*here*/ () { }
```

**`NoNameWritten`**. The entity is used without a name at this range: an
operator expression, an implicit conversion, a range-for's `begin`.

```cpp
namespace acme { struct I { }; I operator+(I, I); }
acme::I a, b, c = a + /*here*/ b;
```

**`MacroBody`**. The name's tokens are spelled in a macro's replacement
list.

```cpp
namespace acme { int f(); }
#define CALL() legacy::f /*here*/ ()
```

**`MacroLandings`**. The name is spelled in a macro argument, and the
argument's bytes land more than once with different answers, or are
stringized or pasted.

```cpp
#define BOTH(x) x; namespace old { int y = x; }
namespace old { int f(); }  namespace acme { int f(); }
int z = BOTH(f /*here*/ ());   // the two landings need different spellings
```

**`Dependent`**. A dependent name with no lookup in the definition context,
or a site inside a dependent type of a function template's signature (T6).

```cpp
template <class T> int get(T t) { return T::value /*here*/; }
```

**`DependentAdl`**. A dependent call for which only a qualified spelling
finds K in the definition context, and the recorded specializations do not
show that argument-dependent lookup is unused, or none is recorded.

```cpp
namespace acme { struct I { }; void step(I); }   // step moved here
namespace legacy {
  template <class T> void run(T t) { step /*here*/ (t); }
}
```

**`Unnameable(why)`**. No qualified name for K exists and the bare name does
not find it here. `why` is `Local`, `TemplateParameter`,
`UnnamedNamespace`, `HiddenFriend`, `Unnamed`.

```cpp
namespace legacy { namespace { int f(); } int f(int); }
int x = legacy::f /*here*/ ();      // K is the f of the unnamed namespace

void g() { int v = 0; { int v = 1; int w = v /*here*/; } }   // K: the outer v
```

**`DeclaredLater`**. Every declaration of K is after the site.

```cpp
int x = f /*here*/ ();
namespace acme { int f(); }
```

**`HiddenInOwnScope`**. K is a class or enum hidden by a non-type declared
in the same scope, and the site has no class-key.

```cpp
namespace acme { struct stat { }; int stat(const char *); }
acme::stat /*here*/ s;              // `struct acme::stat s;` is another edit
```

**`Ambiguous`**. Every candidate that finds K finds another entity with it.

```cpp
namespace acme { int v; inline namespace old { int v; } }
int x = acme::v /*here*/;     // K is the outer v: `acme::v` and `::acme::v`
                              // find both; `acme::old::v` is the other one
```

**`SeveralScopes`**. K is a function declared in more than one scope and
the candidate reaches declarations of a scope the written call did not
(T2).

```cpp
extern "C" int kf(int = 1);
namespace acme { extern "C" int kf(int = 2); }
int x = acme::kf /*here*/ ();        // `::kf()` calls with another argument
```

**`Exhausted { tried }`**. Every candidate the replay does not disprove is
in `tried`. The loop's stop.

**`Undecided(why)`** (not a proof). The replay could not decide any
candidate: `ReplayDisagrees` (2.4), `LocalScope` (a local declaration, a
class member or a template parameter with the name of every candidate's
first component, and no probe of 3.3 for the site), `View` (an
`NsViewError` of the replay engine: a placement that is uncertain). A client
may refuse the site or parse again with a probe.

A coarser list of four refusals maps onto this one as follows: "inside
a macro body the client may not edit" = `MacroBody`, `MacroLandings`; "K not
nameable here: unnamed, local, injected" = `Unnameable`, `DeclaredLater`,
`HiddenInOwnScope`; "an ambiguity no qualification removes" = `Ambiguous`;
"dependent with no answer" = `Dependent`, `DependentAdl`. The others are
what "is not a lookup of one entity" needs (`NotLeader`, `Declarative`,
`MemberAccess`, `SpecialName`, `NoNameWritten`), the same-key cases
(`SeveralScopes`), input errors, and the loop's stop.

### 2.11 One site, several units

A name in a header is one site in many units. The query answers per unit.
`spelling_binds(site, wanted, spelling)` returns the replay's verdict on a
given spelling, so a client can take the longest of the units' answers (the
rooted full form at the limit) and verify it in each unit without a parse.
`Binding` (2.3) carries the set found, `via`, `proved` and `ends_adl`.

## 3. Cost and mechanism

### 3.1 What kiln keeps after the parse, and what it loses

Kept (read):

- **The lookup tables of namespaces and classes.** `spec/ast.md` §4.3: one
  hash map keyed by (context declaration, name), the using-directives per
  namespace and for the translation unit, the inline children per namespace.
- **The written-reference table.** `crates/kiln_ast/src/written_refs.rs`,
  `WrittenRef`: 28 bytes a row: range, entity, found, enclosing, qualifier
  link, role, flags, how.
- **Lookup-time marks**, when asked for: one `u32` per row, the declaration
  count when the row's lookup ran (`spec/ast.md` §18.17).
- **The declaration-extent table** (`spec/ast.md` §19: 48 bytes a row) and
  the declaration order (§4.6).
- **Call candidate sets** per row (`spec/ast.md` §18.13.11) and the found
  set at the definition for dependent rows (§18.12).
- **The preprocessing record** and the source manager.
- **The finished semantic state** (`crates/kiln_sema/src/snap.rs`,
  `FinishedSema`), with its scope stack reduced to the translation-unit
  scope (the snapshot code requires a stack of length one; that line was
  only glimpsed).

Lost (read):

- **Block scopes as scopes.** `crates/kiln_sema/src/scope.rs`, module text:
  "function-local names have no table and live in the `Scope` that declared
  them"; `spec/ast.md` §4.3: "Function-local scopes are not tables: ...
  afterwards function bodies are reached only through ids." A `Scope` holds
  `locals: Vec<(Symbol, DeclId, Ns)>`, `local_names`, `using_dirs`, and is
  popped at its closing brace.
- **Template-parameter scopes, prototype scopes, requires-expression
  scopes**: the same stack.
- **The state of a class at a point of its body** (which members were
  declared when a name in a member declaration was looked up).
- **The parser's own lookup result** beyond what the row keeps (`entity`,
  `found`, `how`): for a row that found one thing, the hidden alternatives
  are not recorded.

What exists to bridge the loss (read, `ns_lookup_exact.rs`):

- `SourceIndex`: built after the parse from the AST, per function the list
  of its local declarations. `check_function_locals` blocks the lookup when
  *any* local of the name is declared in the function at or before the
  position, whatever block it is in.
- `collect_block_directives`: walks the braces of a function body's compound
  statements to find the block-scope using-directives before a position
  (with a cap of 65,536 statements).
- `local_scope_check`: template parameter of the name → blocked; class
  scope → `lookup_in_class_core` on the finished class, any member blocks
  except a sole accessible injected-class-name.
- `resolve_edit_scope`: needs a file location with a known offset; a
  position inside a macro expansion is not a scope it resolves.

A live semantic state after the parse exists only at the end of the unit, at
file scope, and at the price of writing the whole unit to a snapshot and
restoring it (`crates/kiln_parse/src/designator.rs`,
`with_designator_session`). It cannot stand at a site inside a function.

### 3.2 (a) Answered from the finished unit alone

Mechanism: for each candidate of 2.4, one call of

```rust
NamespaceLookupAt::new(ast, sm, &NsCounterfactual::NONE)
    .lookup(at, enclosing, &components, rooted, name, kind)
```

with `at` the site's file position, `enclosing` the row's `enclosing`
corrected for declarator frames as `crates/kiln_driver/src/requal/scopes.rs`,
`scope_set`, does today (before a qualified declarator's name the lexical
scope, after it the nominated one), and `kind` from `lookup_kind`. The found
set is compared with K.

In its domain:

- K a member of a namespace: variable, function, class, enum, unscoped
  enumerator, typedef, alias, template, concept, namespace. (That an
  unscoped enumerator is entered in the namespace's table was not read.)
- The site at namespace scope, in a class body after the point where
  `local_scope_check` can decide, or in a function body.
- Site kinds (1) to (5), and (7).

What the finished unit decides less well than the parser did:

- *A local of the candidate's first component's name anywhere earlier in
  the function* blocks the candidate, also when the local is in a sibling
  block and does not hide anything. The query passes to the next candidate.
  The rooted full form has no unqualified first component and is never
  blocked, so the site still gets an answer that binds; it is longer than
  needed and `minimal` is false.
- *A class member of the first component's name* blocks likewise.
- *K itself a local or a template parameter*: not in the domain
  (`Undecided(LocalScope)`).

Static members, member types and class-scope enumerators (2.6) add
`Ast::lookup_in_class_core` for the last step; its signature was read only
at its call in `local_scope_check`.

Cost per site, from the structures:

- candidates: at most 2·(|P| + 1) + 1, and one calibration replay;
- one replay: `unqualified_exact` walks the site's namespace and its
  parents; at each level one hash probe per namespace of the level's set
  (the namespace, its inline children, the namespaces its using-directives
  nominate at that level). With L the nesting depth of the site and U the
  number of nominated and inline namespaces met: O(L + U) probes for the
  first component, one probe per further component. The position limit is a
  comparison per found declaration against a cached order.
- per function body that holds a site: the block-directive walk, linear in
  the body's compound statements, once per (function, position) unless
  cached.

Cost per session (once, shared by a batch):

- `SourceIndex`: one pass over the unit's declarations; memory one `DeclId`
  per local declaration.
- the source-order cache (`SiteSourceOrder`): not read beyond its use.
- no copy of the unit (unlike the designator session).

### 3.3 (b) What needs a record written during the parse

The finished unit cannot say exactly which local, class member or template
parameter a bare name or a first component finds at a site. Two records
could carry it.

**Option 1, a scope dump.** At the site, copy the open scopes: per scope
its kind and entity (two small fields; 8 bytes if packed as a byte and a
32-bit id), per local of a block, prototype, control or template-parameter
scope one `(Symbol, DeclId, Ns)` (12 bytes if the two ids are 32 bits and
`Ns` is a byte, with padding; the field widths were not read), per block
using-directive a `DeclId`. Size per
site: 8 bytes × open scopes + 12 bytes × locals visible in the function.
A walk over the dump then has to be written: a second implementation of the
scope walk, with the class-scope and hiding rules of the first.

**Option 2, a probe at the site (recommended).** The client knows, before
the parse, which sites it edited and which first components its candidates
have (it knows K's path; it made the edit). It passes, per site, the token
range and a short list of names: the terminal name and the candidates'
first components. When the parser records the row of a listed site, sema
runs its own unqualified lookup for each listed name, with the scope stack
as it is, and stores the result:

```rust
pub struct SiteProbe { pub range: Span, pub names: Vec<Symbol> }  // input
pub struct ProbeAnswer {                                           // per name
    pub name: Symbol,
    pub found: SmallVec<[DeclId; 1]>,   // the set, after hiding
    pub scope: ProbeScope,              // Block | Class | TemplateParams | Namespace
    pub ambiguous: bool,
}
```

The lookup is the one `crates/kiln_sema/src/lookup.rs` already has for this
purpose (`lookup_name_unrecorded`, documented as free of side effects; its
body was not read), and the place is the one where
`written_refs.rs`, `written_walk`, re-runs a row's lookup today. The
qualified rest of a candidate (components after the first) is a lookup in
namespace tables and stays with 3.2.

- Size per site: per listed name 8 bytes and 4 bytes per found
  declaration. With |P| + 1 names: about 12·(|P| + 1) bytes.
- Time per site: one scope walk per listed name.
- Cost when no site is listed: one test per recorded row (the list is
  empty), as the lookup-time marks cost one branch
  (`crates/kiln_sema/src/written_marks.rs`, `records_ref_marks`).
- It is exact for every scope kind, for the point inside a class body, for
  delayed member bodies and for template parameters, because it is the
  parser's lookup at the parser's moment. No second scope walk is written.
- It needs the list before the parse. The loop parses anyway: the client
  lists every site it edited in the first image's parse, so probes cost no
  extra parse. A site that turns out to need a probe it does not have
  (`Undecided(LocalScope)`) gets it with the next image.
- With a probe, K may be a local or a template parameter: the bare name's
  probe answers directly.

The probe list is input to the parse, so it is part of what a snapshot or a
cache of the parse must be keyed by. Any table added to the unit also
changes the pinned table digests of the front-end tests; the unit that adds
it re-takes them.

### 3.4 Resolving K from a key

Keys are opaque. The index is by terminal name: one pass over the keys of
the lookup-table map collects, for the names asked in a batch, the contexts
that declare them (time linear in the map's entries, memory proportional to
the matches). Each match's entity gets one encoder run, cached per
declaration identity, as `written_ref_keys` caches. An entity already keyed
by the unit's `written_ref_keys` result costs nothing more. Locals have no
cross-unit key (`NoKeyReason::Local`); a client that wants a local passes
`Wanted::Decl`. How many encoder runs a batch costs on a large unit is an
open measurement.

### 3.5 (c) What cannot be answered

- A dependent name with no lookup in the definition context.
- A name spelled in a replacement list (the bytes are shared by every
  expansion, in this unit and in others); a macro argument whose landings
  disagree.
- The first name of a qualifier inside a member access when the object's
  class is dependent (it is looked up per specialization).
- Overload resolution for a spelling that was not parsed: the replay gives
  the candidate set, the confirm parse the selection.
- Associated namespaces of a call's arguments: not computed; hence no
  move from a qualified name to a bare one found only by argument-dependent
  lookup.
- Anything about other units: the answer is for this unit's parse.

## 4. What the query makes unnecessary

Conservative reading: "unnecessary" only where the image loop covers every
check the query makes today. "Optimisation" means: no longer needed for
correctness, still useful to save a parse or to write a better first image.

| Existing query | Verdict | Why |
|---|---|---|
| `projected_respell_target` | unnecessary | it predicts the namespace an entity will be in; the image has the entity where it is, and K's path is read from the image |
| `respell_admissible_written` as the judge of a relative spelling | unnecessary for lookup; see the next row for the rest | `spelling_binds` replays the proposed spelling on the image, and the confirm step judges |
| `requal_admissible`, `respell_admissible`, `respell_admissible_projected`: as the *source* of the spelling | unnecessary | the spelling comes from the image |
| the same four: their checks that are not a comparison of found sets (default arguments of several scopes, argument-dependent candidates of a call, a spelling inside a mangled type, tag hazards, glued or macro-named qualifier tokens, trivia in the replaced extent) | still needed, in a new home | T1, T2, T6 and `HiddenInOwnScope` re-home the semantic ones into this query. The textual ones (`QualifierGlues`, `QualifierIsMacro`, `TriviaInExtent`) are about writing bytes and stay with whoever writes the image |
| the same four: as a filter before any image | optimisation | a site they certify needs no loop iteration |
| `RequalSession::projected_owner`, `projected_ref_owner`, `projected_namespace` | optimisation | a first image written from the projection is refuted at fewer sites |
| `check_kept_qualified_refs_in_file` | unnecessary | a kept qualified name that now binds something else is a refuted site of the image |
| `tag_refusal_at` (`DeclaresTag`, `FindsMovedTag`) | optimisation | a bare elaborated name that now declares a new class binds another key in the image; the query's rule for `Elaborated` covers the answer side |
| `template_id_parse_admissible` | unnecessary, on one condition | the image's parse shows whether the name parsed as a template-id; the condition is that the client compares the row's role as well as its key |
| `placement_certificate` | still needed | bytes written once land in several places, and a replacement list may never be expanded in this unit: the confirm step cannot see those landings. The same code can run on the image with the empty counterfactual (part 5, unit 8) |
| `dependent_site_admissible` | still needed | a dependent site left as written binds at instantiation; its refusal for a site with no recorded specialization has no counterpart in a parse of one unit |
| `dependent_site_respell_admissible` | still needed until site kind (6) lands; then unnecessary for the units that record a specialization | (6) is the same rule on the image |
| `using_decl_admissible`, `forwarder_admissible` | still needed | they are about inserting a declaration, not about spelling a name; an inserted declaration changes lookups that write no name (operators, range-for, conversions) |
| the splitting, re-opening, in-place and directive functions of `requal.rs`, `namespace_introductions`, `rename_rule_plan`, the stringized-argument certificates, `qualified_name_gaps`, `definition_candidates` | not classified | they concern where text goes and what a macro does with it; they were read by name only |

Checks that are not about spelling and stay whatever happens:

- **The destination merge check** (`DeclIdentityMove`): whether a moved
  entity meets an entity of the destination and what the merged entity is.
  No spelling can repair a collision.
- **The outcome digest** (`unit_outcome`, `compare`): the unit-level
  statement that the image is the same program.
- **The identity keys per site** (`written_ref_keys`): the per-site
  statement. The query makes the keys *more* load-bearing: they are the
  judge of every answer.
- **The preprocessing checks** of a cut and a paste (the text of a
  declaration is a plain run; a macro has the same state at the paste).

## 5. Unit split

Each unit is one change of about one working pass for an implementer who
has not seen the code. Each adds its sentences to `spec/driver.md`
("Spelling query") as it lands. Sizes: S below 300 lines with tests, M up to
about 900, L more or with a change of the parser's path.

**Unit 1. The query for a namespace-scope entity.** M.
Adds `crates/kiln_driver/src/spelling.rs` (session, site resolution by
range and role, `Wanted::Decl`, the candidate list of 2.4, the replay
through `NamespaceLookupAt` with the empty counterfactual, calibration,
`tried`, the complete refusal enum) and its export in
`crates/kiln_driver/src/lib.rs`. Domain: K a namespace member; roles
`Expr` (not a call: exact; a call: `LookupSetOnly`), `Type`, `Base`,
`Template`, `Concept`, `Nns` at a leader, `UsingDirective`,
`NamespaceAlias`; sites at namespace scope and in function bodies. Every
site outside the domain returns the refusal of 2.10 that names it, or
`Undecided` with a reason that later units remove; no site returns an
answer outside the domain.
Done when `crates/kiln_driver/tests/spelling_query.rs` holds, as a table of
small programs with the expected answer or refusal: bare found by a
using-directive; a relative form; a first component shadowed by a nested
namespace, by a variable, by a local (answer rooted, `minimal: false`);
inline namespace left out and needed; unnamed namespace left out and
blocked; `DeclaredLater`; `NotLeader`; `Exhausted` after the list is tried.
Size: the engine exists; the unit is the candidate order, the mapping of
replay outcomes to answers, and the table.
Depends on nothing. Not parallel with units 3 to 6 (same file).

**Unit 2. The differential test.** M.
Adds `crates/kiln_driver/tests/spelling_differential.rs`. For every program
of the written-reference and namespace test directories that parses without
error, and for every row in unit 1's domain:

1. ask the query for `Wanted::Decl(row.entity)`;
2. the answer is no longer than the spelling as written (components, plus
   one for `::`), or `minimal` is false;
3. write every answer of the file into a copy, parse it, and require that
   the row at each site has the same entity key (`written_ref_keys`) and
   that the outcome digests compare equal;
4. the other direction: write the rooted full form at every site first,
   parse, ask, and require that the answer is no longer than the original
   program's spelling, or `minimal` is false.

It prints, per role, the counts: answered, each refusal, not minimal,
calibration failures. A calibration failure or a failure of 3 is a test
failure; the counts are the measurement of part 6.
Size: text substitution by token range and a second parse in the test
process.
Depends on unit 1. Parallel with units 3 to 9 (own file); each later unit
widens the domain the test asks about.

**Unit 3. K by key, the verifying entry, batches.** S.
`Wanted::Key` (3.4), `spelling_binds`, a batch entry that shares the
session's caches, `NoSuchEntity`.
Done when a test forms keys with `written_ref_keys` on one parse, resolves
each through the index and gets the row's entity back; and when a pair of
programs (before and after a move, the moved key computed with the existing
move interface) resolves the moved key in the second.
Depends on unit 1.

**Unit 4. The same-key rules.** M.
T1 (`ends_adl` from the row's candidate sets, the bare-by-ADL rule), T2
(`SeveralScopes`, reusing the enumeration of
`requal/default_args.rs`), T5, T6, `HiddenInOwnScope` and the elaborated
rule, `Declarative`, `SpecialName`, `NoNameWritten`.
Done when each rule has a program in which the forbidden spelling binds the
same key, the test shows that it does (by parsing it), and the query does
not return it.
Size: several small rules, each needing a reading of how the existing
certificate decides it.
Depends on unit 1. Parallel with unit 3 only by agreement on the file.

**Unit 5. Class-scope entities.** M.
Static members, member types, class-scope enumerators and their templates
through `lookup_in_class_core`; the class component rule of 2.6;
`MemberAccess`; the injected-class-name of a non-template class.
Done when the table of unit 1 has their rows and the differential test asks
about them.
Depends on units 1 and 4.

**Unit 6. Using-declarations and introducing sites.** M.
Site kind (5) with `Binding::set`; `introduces` on using-declarations,
directives, aliases, declarator qualifiers; the leader of a declarator-id.
Done when a test moves two of three overloads, asks at the
using-declaration, and reads the split in the set; and when a test with a
using-declaration and a use that depends on it reaches a fixed point in the
order of 2.8.
Depends on unit 1.

**Unit 7. The probe at a site.** L.
`FrontEndOptions::site_probes`, the hook where a row is recorded
(`crates/kiln_sema/src/written_refs.rs`), the answers stored beside the
table (`crates/kiln_ast/src/written_refs.rs`), their place in the snapshot,
the query's use of a probe in place of `local_scope_check` and
`check_function_locals`; K a local or a template parameter.
Done when the programs of unit 1 whose answers were `minimal: false` for a
local or a class member give the shortest form with a probe; when a
conformance directory in the style of the lookup-time-mark tests pins the
probe answers for blocks, classes before and after a member, template
parameters, lambdas and delayed member bodies; when a parse with an empty
probe list produces the same tables byte for byte as before (the pinned
table digests are re-taken only for the added, empty field); and when the
step count of a parse with no probes is unchanged.
Size: it touches the parser's recording path and the snapshot format.
Depends on unit 1. Parallel with units 3 to 6 and 8.

**Unit 8. Names in macro arguments.** M.
`MacroBody`; for an argument, the landings from the preprocessing record
with the code of `requal/landing.rs` run on the image; one answer when all
landings agree, `MacroLandings` otherwise.
Done when the landing tests' programs, edited, give the same verdicts here.
Size: depends on how much of `landing.rs` assumes a counterfactual; not
read to that depth.
Depends on unit 1.

**Unit 9. Dependent calls.** L.
Site kind (6): the definition-context set, the recorded specializations'
candidate sets, `DependentAdl`.
Done when the programs of the existing dependent-site tests, edited, give
on the image the verdicts the existing certificate gives on the original,
with each difference explained in the test.
Size: the evidence model (which specialization rows exist, what "nothing
unsearched" means) has to be read first.
Depends on units 1 and 4.

Order of landing: 1; then 2, 3, 4 (2 beside the others); then 5, 6, 7, 8
(7 and 8 beside the others); 9 last. A tooling client can use the query
after unit 3 for the commonest site: a namespace member named in an
expression or as a type, from namespace scope or a function body, by key.

## 6. Open measurements and non-claims

Open measurements (each needs a run):

1. The share of the sites of a real move that unit 1 answers, per role; the
   share with `minimal: false`; the share that needs a probe.
2. How often a refuted site of a first image is a row that binds another
   entity, a row flagged `UNRESOLVED`, or no row (2.9).
3. Calibration failures on the test corpus and on large headers: every one
   is either a defect of the replay engine or a site kind this page does
   not know.
4. Whether the source-order limit of the replay and the lookup-time mark of
   the row ever disagree (delayed member bodies, default arguments, template
   definitions).
5. Time of one replay and of the session's set-up on a large unit; the
   block-directive walk on long function bodies.
6. Encoder runs per batch for `Wanted::Key` (3.4).
7. The parse-time cost of N probes, and of none.
8. The number of loop iterations to a fixed point on a real edit, with and
   without introducing sites among the refuted ones.
9. Whether the outcome digest distinguishes any of T1 to T6. If it does,
   the rule can become a flag; until measured, each stays a refusal.
10. The specification gives the lookup-time marks as 4 bytes a row,
    1,004,892 bytes for 229,285 rows on one large standard header
    (`spec/ast.md` §18.17, the specification's measurement). The probe
    record's size on the same input is not known.

Non-claims:

- The query does not certify. An answer with `proved: Entity` says what the
  replayed lookup found, in the replay's domain.
- It does not run overload resolution, template argument deduction or
  instantiation, and does not compute associated namespaces.
- It says nothing about other translation units, about instantiations this
  unit does not make, or about a replacement list this unit does not
  expand.
- "Shortest" is shortest among the candidates of 2.4. A spelling through an
  alias, through a using-directive of another namespace, or through a
  typedef can be shorter and is not looked for.
- It does not insert declarations (a using-declaration, a forward
  declaration, a class-key) and does not change a terminal name.
- The refusal examples of 2.10 were written from the standard's rules and
  were not run through kiln.
- Not read, and so not relied on: `crates/kiln_ast/src/ns_lookup.rs`
  beyond its error enum; the split and synthetic lookup modules; the
  member, operator, object-lookup and in-place modules of `requal`; the
  identity-key encoder; the outcome digest beyond its entry; the bodies of
  `lookup_name_unrecorded`, `using_decl_admissible`, `forwarder_admissible`;
  every test file's contents.
