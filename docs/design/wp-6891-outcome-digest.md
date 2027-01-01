# WP-6891 Outcome digest

A tooling client that edits a translation unit (moves declarations into
another namespace, renames a namespace) wants to know whether the edit
changed what the unit means. Today it parses the unit before the edit (P)
and after it (P') and compares records of *written* references, with an
account of every place where sema made a choice that no token shows. This
page designs a second, coarser and stronger answer: for every entity the
unit defines or instantiates, a digest of the *typed tree sema built*, with
every entity named by its identity key under the edit's name map. Equal
digests then mean that sema chose the same things, whatever the lookup sets,
candidate sets and searched namespaces were on the way.

The page is a design. Nothing in it is implemented. Every statement about
what kiln does today names the file and function it was read from, or says
"not read". The programs were reduced from real code by reading; none was
run. The harness of section 9 has to run each of them before any is taken
as a fact.

## 0. Where the idea fails, and what it needs that does not exist

The idea holds on its main point: no class of choices was found that is
made outside the tree and cannot be digested (section 5 lists every choice
code generation and the constant evaluator derive themselves, with the input
of each). It fails in four narrower ways. Each changes the design, so they
come first.

**0.1 A row's verdict does not stand alone.** A digest of one entity can
only say that the entity is the same function of what it refers to.

```cpp
// program 0.1
using Word = int;
namespace app { using Word = long; }
namespace old {
struct Frame { Word w; };                         // moves into app
int size() { return sizeof(Frame); }              // moves into app
}
```

After the move `Frame` holds a `long`. The body of `size` is the same tree
before and after (a `sizeof` of the class under its mapped name), and code
generation computes the number from the layout. So the row of `size` is
equal and its machine code differs. The claim "the unit means the same" is
therefore a claim about *all* rows of the unit (the class row of `Frame`
differs). A client that wants "which functions changed" takes the rows that
differ and everything that refers to them. Section 1 states the claim in
this form; it is weaker than "equal digest, equal code" for one entity and
cannot be made stronger without making every digest transitive, which would
hide where the change is.

**0.2 Today's identity keys cannot name what an ordinary source file
defines.** `kiln_sema::decl_identity_key_or_reason`
(`crates/kiln_sema/src/bmi_ast/inst/identity.rs`) refuses, by
`push_identity_decl` and `identity_decl_linkage`, every member of an unnamed
namespace, every function, type and variable template with internal linkage,
every block-scope entity, and every closure without a mangling number
(spec/ast.md §18.12.10; a lambda in the body of a function that is not
inline has `mangling.number == 0`).

```cpp
// program 0.2
namespace { int scale(int v) { return v * 2; } }       // unnamed namespace
static int bias(int v) { return v + 1; }               // internal linkage
int run(int v) {
  auto step = [](int x) { return bias(x); };           // closure, not numbered
  return scale(step(v));
}
```

With the keys as they are, all four functions of this file are unkeyable or
refer to something unkeyable, and the file is typical. The refusals are right
for keys that are compared between translation units. The digest compares one
unit with itself, where an unnamed namespace is one scope and a `static`
function is one entity. So the design needs two things that do not exist: a
unit-scope mode of the key encoder (section 3.3), and names for block-scope
entities and closures by their ordinal inside a keyed owner (section 6.4).
Both are part of the first unit of work. Without them the digest answers
"unknown" for most of a `.cpp` file.

**0.3 The set of instantiated entities is not an outcome as it stands.** A
candidate that is tried and dropped can leave an instantiation behind.

```cpp
// program 0.3 (also EQUAL case E4 of section 9)
namespace num {
struct Val { int x; };
inline int norm(Val v, int) { return v.x; }
}
namespace wide {                                   // moves into num
template<class T> struct Box { Box(T v) : held(v) {} T held; };
int norm(Box<num::Val> b, long);
}
namespace num {
inline int twice(Val v) { return norm(v, 0) * 2; }
int use(Val v) { return twice(v); }
}
```

After the move, `norm(v, 0)` has a second candidate. Deciding that it is
worse needs the conversion from `Val` to `Box<Val>`, and that needs
`Box<Val>` complete. So P' holds a complete class that P does not, and the
selected function, the tree of `twice` and the generated code are the same.
A comparison of "the set of defined and instantiated entities" would call
this pair different. The design therefore compares only *live* rows: those
reachable from what the unit must emit (section 1.4). An instantiation that
nothing live refers to is free, for the same reason an uninstantiated
pattern is free.

**0.4 A declaration rename cannot be expressed.** The map the key encoder
takes is a namespace prefix replacement (`NamespaceRename { from, to }`) or a
partial namespace move (`DeclIdentityMove`); `identity_name` writes a
declaration's own name as its text, and no form of the map changes it. A
rename of one function or class is outside the first five units. Section 3.2
says what the sixth would add.

## 1. The contract

This section stands alone. A client can write its code against it before the
rest is final.

### 1.1 What is computed

For one parsed unit and one name map, the *unit outcome*:

- `scheme`: a string that names the stream format. Digests are comparable
  only between outcomes of the same kiln build with the same `scheme`. They
  are never stored across builds.
- `config`: one digest of the target and of every option of the command line
  but those on a closed list of options that change no outcome (inputs and
  outputs, search directories and macros, diagnostics, recorded tables, debug
  information). A new option is read until it is put on the list. Two
  outcomes with different `config` are not comparable.
- `unit`: one digest of the unit's items that no row describes: file-scope
  `asm` strings, the symbols that an `alias` or `ifunc` attribute makes of a
  declaration without a row (key, attribute, target), and the ordered
  pragmas, in order. When the run did not record the pragmas, one that
  changed no declaration makes this digest unknown.
- `order`: the sequence of the unit's declarations, and a model of what the
  code takes from it (inferred `nounwind`, spec/sema.md 8c). The comparison
  counts the first with `unit`: where it differs, the unit is unknown. The
  model is held against the first by the tests, and decides nothing.
  An added declaration that writes an entry can make the unit unknown
  even with identical IR. Measured in `sequence-added-overload`, adding
  `inline void h(double) {}` beside `inline void h(int) {}` in a namespace
  does exactly that.
- `rows`: a map from *row key* to *row*.
- or, in place of all rows, one *unit-level unknown* with its reason.

A **row key** is a 128-bit hash of the row's kind and the identity key of its
entity under the name map (section 3.2). The unit before the edit is digested
with the edit's map, the unit after it with the identity map, so that the
same entity has the same row key on both sides.

A **row** has a kind, the declaration it belongs to in *this* parse (for the
client's own reporting; never compared), a `live` flag, and either a digest
or an unknown with a reason. The kinds:

| kind | one row per | what its digest covers |
|---|---|---|
| function | function definition that is not a template pattern: written, instantiated, or defined by sema (implicit and defaulted members) | declarator facts, constructor initializers, the body, the closures and local classes inside it |
| variable | variable definition that is not a pattern, with an initializer or without: namespace scope, static data member, variable template specialization | type, storage facts, whether any declaration of the variable in this unit is a definition and, for a specialization, whether any declaration of its template appears outside a class, the initializer tree, the stored evaluation state and value |
| member initializer | field with a default member initializer in a class that is not a pattern | the initializer tree |
| class | complete class that is not a pattern | bases, fields, the class's definition bits, the facts of its member functions that class-level code reads, the selected destructor, the override lists |
| enumeration | complete enumeration, one with a fixed underlying type also where it is only declared | underlying type, enumerators and values |
| declared | entity that a live row refers to and that has no definition row | the declaration facts a user of the entity reads: type, exception specification as stored, attributes, builtin identity |

A **digest** has four components:

- `core`: everything, with the sites of the other three replaced by a marker
  of the site's kind.
- `position`: the values at source-position sites (`__FILE__`, `__LINE__`,
  the file, line and column of a source-location builtin), in order.
- `name_text`: the values at sites where the compiler made a string from a
  name (`__func__`, `__PRETTY_FUNCTION__`, the function name of a
  source-location builtin, strings made by reflection name queries).
- `spelled_text`: strings the preprocessor made from written tokens (`#`,
  `##`).

Section 4 says which record makes each site exact. A site without a record
stays in `core`.

### 1.2 The comparison

Given the outcome of P under the map and the outcome of P' under the
identity map:

1. If either is a unit-level unknown, or `scheme` or `config` differ, the
   verdict is **unknown**.
2. Rows are paired by row key. A pair is
   - **equal** when both have digests and all four components are equal,
   - **equal in core** when both have digests, `core` is equal and a named
     component differs (the pair lists which),
   - **different** when `core` differs or the kinds differ,
   - **unknown** when either side is an unknown (the pair carries the
     reason),
   - **live on one side** when only one side is live: the other has no
     digest, and nothing is known of the entity itself. For the unit
     verdict the live keys are then not the same set,
   - **not compared** when neither side is live.
   A row with no partner is **removed** (only in P) or **added** (only in
   P').
3. The unit verdict looks only at live rows and at `unit`:
   - **equal** when `unit` is equal, the live row keys of both sides are the
     same set, and every live pair is equal;
   - **equal in core** when the same holds with some pairs equal in core;
   - **unknown** when no live pair is different, added or removed and at
     least one is unknown;
   - **different** otherwise.

Rows that are not live are reported and do not enter the unit verdict; the
comparison gives the number of those that are added, removed or of another
kind. The component `init_order` (section 10.2) is compared apart: when it
alone differs, the unit is equal in core.

Only "equal" and "equal in core" claim anything. "Different" means "not shown
equal": the digest over-approximates (it hashes facts that code generation
may not read), so two units with the same code can differ in a digest. They
cannot be equal in every live digest and differ in code, up to a hash
collision (section 8.2) and the non-claims of section 10.

### 1.3 What "equal" claims

For the unit verdict **equal**: the LLVM IR that kiln's code generator emits
for P' at any optimization level of the front end (kiln's own folding
included) is the IR it emits for P with every symbol and type name replaced
by the name of its counterpart under the map, as a set of global definitions
and declarations, apart from what section 5.5 names as outside the claim. At
`-O0` the definitions also come in the same order: that is what
`order.sequence` is for. The results of every constant evaluation the front end
stored are the same values under the same replacement.

For **equal in core** with `position`, `name_text` or `spelled_text`
differing: the same, except for the constants at the masked sites and
whatever the program computes from them at run time. Values the *compiler*
computed from a masked site are not masked: a `constexpr` variable
initialized from `__LINE__` holds a plain integer, the integer is in `core`,
and a changed line makes that row different.

For one **equal row**, alone: the entity is the same function of the
entities, classes and types it refers to (program 0.1). Nothing is claimed
about those.

Not claimed by any verdict (section 10 argues each): which written token
caused a difference and what an edit *would* do before it is applied; the
order of dynamic initialization between units; instantiation order
under stateful metaprogramming; the symbol names of the moved entities
themselves; what other translation units see; warnings; debug information.

### 1.4 Live rows

A row is live when it is a root or a live row refers to it. Roots are the
rows for which `kiln_abi::emission` answers `Emit::Always` or
`Emit::Unknown` for the entity (`crates/kiln_abi/src/emission.rs`; code
generation's own emission decisions are matches over the same answer), but
not a function whose declaration is invalid (a candidate that a failed
substitution left: it has no code), and
every class row whose vtable the unit must emit (`Emit::vtable`). Also every
variable that `alias` defines, which code generation emits whatever its
linkage, and a function without a body that emission answers so for (a
`cpu_dispatch` declaration), as a declared row. And the row that `holder`
gives for every block-scope entity that the unit emits, or whose symbol name
it takes, before anything uses it: the emission query's answer for the
function or for the vtable of the class, or code generation's own
early-emission filter for the attributes and symbol names of its members
(`kiln_abi::emission::early_local_class`, the one function that both sides
call). A block-scope entity is covered by a row only if that row's stream
recorded its definition; which row was expected to write it is never
evidence (6.4). References are:

- from a function, variable or member-initializer row: every entity and
  every class or enumeration type its stream names, outside unevaluated
  operands;
- from the row of a member function that is not static, with a body: its
  class. `this` points to an object of it, a constructor and a destructor
  store its vtables. The declared row of one without a body does not refer to
  its class. A reference through an object or a pointer to member writes
  that type and so refers to the class. For an explicit object member
  function such as `void f(this int)`, `&S::f` is a plain function pointer
  of type `void (*)(int)` and that type does not name `S`;
- from a class row: its bases, the classes its fields hold by value, every
  virtual member function, its selected destructor and that destructor's
  deallocation function. Not its other member functions: what calls one
  names it.
- from every row whose key or stream names a closure, local class or local
  enumeration that the stream does not define: the rows whose streams define
  it. Here a name in a discarded statement counts as well.
- from every row whose key or stream has a key with a value in it, as the key
  of `f<S{}>` or of a type `Box<S{}>`: what the symbol name of the value
  follows from and the key does not say. The key has the bytes of an object;
  its members and bases with their types are facts of its class, so the row
  refers to the class. For a pointer or reference it is the entity pointed
  to, whose type decides whether the name has a conversion or a path to a
  subobject. For a pointer to member that a conversion took to another class
  it is the classes on the way, whose layouts give the offset in the name. A
  value in a discarded statement counts here too.
- from a declared row: every class and enumeration in its type, for a
  function its return type and its parameter types. A call passes and
  returns objects of them.

What a row writes, it also refers to. The places that write only a key are
listed in `outcome/tables.rs` with the reason, which says what refers to the
entity instead; a test compares the list with the source.

The rule for values does not repeat which of these facts the mangler spells.
It is stricter for it. Measured: with `struct I { int x = 0; }; struct S { I
i; int y = 5; };` an edit of `int x` to `unsigned x` leaves the symbol of
`f<S{}>` as it is, since a trailing zero is not spelled, and the unit is
different by the row of `I`.

A class made live by a value brings its own row's limits with it. Measured,
each program against the same text: with `struct S { decltype([](int){}) l{};
int y = 5; };` the unit of `f<S{}>` is unknown, since the closure type has no
key; so is that of `f<&t>` for an object `t` of such a class; and with `struct
__attribute__((annotate("a"))) S { int x = 1; };` the unit of `f<S{}>` is equal
in core, by the position in the row of `S`.

The live rows are meant to hold every entity that code generation declares,
defines or lays out. That is not proved from these rules: the differential
test over the corpus (5.5) checks it. A larger live set only makes the
verdict stricter.

### 1.5 The closed list of unknown reasons

Unit level:

| reason | when |
|---|---|
| `UnitHasErrors` | the parse reported an error |
| `UnitCutShort` | the run's `UnitEnd` is not `Complete` (the parser stopped, or the end-of-unit instantiations did not run to completion) |
| `UnitImportsModule` | the unit imports a module or a header unit (section 6.3) |
| `CMode` | the unit is C (section 6.6) |
| `ReservedNamespace` | the map's source or target is `std` or inside it (section 5.4) |
| `NodePlaces` | the client says that the output has the places of nodes (section 4.1) |
| `MapRejected` | the key encoder refuses the map (`InvalidRename`, `RenameCollision`) |

Row level:

| reason | when |
|---|---|
| `Unkeyable(r)` | the entity has no identity key; `r` is the encoder's own `UnkeyableReason` |
| `RefersToUnkeyable(d, r)` | the stream, or an item of `unit`, names entity `d`, which has no key |
| `DuplicateKey` | two entities of one unit have the same row key |
| `Reflection` | the stream meets a reflection node, a reflection value or a string made by a reflection query (section 6.1) |
| `ErrorNode` | the stream meets a recovery node or a dependent-only node kind outside a pattern |
| `SymbolNameString` | a symbol cannot be resolved or compared by spelling, or a namespace edit makes a spelling unsafe (section 4.5) |
| `NotCovered(kind)` | the row's kind or a construct in it is not implemented yet; the first units use this for everything they leave out. For `unit`: a pragma that names a symbol changed no declaration and was not recorded |

A new reason is a change of this table. No code path turns a failure into an
equal digest: every place that cannot continue returns one of these.

### 1.6 Naming a difference

The comparison names the entity of every pair that is not equal, by the
declaration on each side. On request the entry computes the two streams of a
different pair again with a side index (stream offset to node) and returns
the first offset at which they differ, with the expression, statement or
declaration on each side. It is computed only for the pairs asked for, so it
costs nothing for equal units.

## 2. What a row's stream holds

A row's digest is a hash of a byte stream that a walk over the entity's
definition writes. The stream is self-delimiting (a tag before every item, a
count before every list), so two streams are equal only if the walks did the
same thing. The walk uses an explicit work stack and does not recurse on the
depth of the program. Both properties are those of the existing definition
hash, `kiln_abi::odr_def::DefHasher` (`crates/kiln_abi/src/odr_def/mod.rs`,
spec/abi.md "Definition hash"), which is the model for the walker (section
5.1 says why it is not reused).

**Every node.** The node kind, the node's flag bits under the kind's
`semantic` mask of `kiln_ast::roles::EXPR_ROLES`, for each bit of its
`conditional_abi` mask the answer of the ABI query that reads it at the place
where the node stands (never the stored bit), the node's type, then each
header word by its role in the table: an expression or statement is walked,
a declaration is an entity reference, a type is a type key, a symbol is its
text, a constant is a value, an enum discriminant, boolean or count is
written raw, a location is skipped. The radix of an integer literal is
skipped too: it is spelling. A word whose role is a side record or a
cold-map value goes to the function written for that record (section 5.2).

**Types.** A type is the key of its canonical type *and* the facts that code
generation reads from the type as it is written and that the canonical type
does not hold. The canonical type drops typedef-names, and these can carry
`aligned`, `may_alias` and `align_value`; before C++17 it also drops the
exception specification of a function type. An access through a pointer to
such a typedef-name has another alignment or another alias class, so two
bodies with the same canonical types can give different code. Each fact is
asked of the function that code generation itself calls, for the type and
for every type it is made of, and written only where it differs from the
canonical type's: a typedef-name that carries nothing changes no row. The
functions are named in spec/sema.md 8c. This holds at every place where the
text below says "type key" of a type in the tree. The keys of entities are
made of canonical types only.

**Entity references.** A local variable or parameter is the index of its
first appearance in the row (as `DefHasher::local` does). A block-scope
class, enumeration or closure is its ordinal in the row (section 6.4). A
field is its class's key and its name. An enumerator is its enumeration's
key, its name and its value. Everything else is the hash of its identity key
under the map, taken from a table that is filled once per entity and run
(section 8.3). An entity without a key makes the row
`RefersToUnkeyable`.

**What is not in the stream**, and why each is safe:

- locations, written forms and qualifiers (`DeclRefExtra::qualifier`, the
  written template arguments, `cast_written`, `syntactic_list` and the other
  maps that section 5.2 classes as spelling): two programs that differ only
  in these have the same typed tree. One qualifier is not spelling: a member
  access with a qualified name calls a virtual function without dispatch
  ([class.virtual]/16), and code generation and the evaluator read that from
  `DeclRefExtra::qualifier` (`crates/kiln_codegen/src/class.rs`,
  `crates/kiln_oven/src/compile/class.rs`). So a member access to a virtual
  function writes whether its name was qualified;
- lookup provenance: the using-declaration a name was found through
  (`DeclRefExtra::found_decl`), the operator lookup records of dependent
  expressions (`TemplateTables::oper_lookups`), the flags
  `HAD_MULTIPLE_CANDIDATES` and `ADL`, which `roles.rs` lists as
  `spelling_only`. A candidate set and the namespaces a lookup searched are
  not outcomes. The selected entity is, and it is the node's operand.
- the inside of an unevaluated operand (section 7.3).

**What is in the stream that the definition hash leaves out:** implicit
conversion nodes with their cast kind and type (the definition hash walks
through them); the cached value of a `ConstantExpr` and the stored state and
value of a variable (the definition hash never hashes a value); the type of
every node. Each is something code generation reads from the tree
(`crates/kiln_codegen/src/fold.rs`, `fold_var_init`, uses the stored value
when there is one), so each is an outcome.

**Default arguments and default member initializers** are walked at the use,
through `Ast::default_arg_expr` and `Ast::default_init_expr`
(`crates/kiln_ast/src/ast.rs`), which return the per-use rewritten tree when
sema made one. A default member initializer also has a row of its own, so
that a difference in it is named once.

**Values.** A stored `ConstValue` is written by an exhaustive match over
`Scalar` and `PtrBase` (`crates/kiln_ast/src/consts/value.rs`): integers,
booleans and floats raw with their type key; a pointer by its base (a
declaration or function as an entity reference, a string literal as its
bytes and never its id, a type-info as a type key, another constant by
walking it, with a memo) and its path; a member pointer by the member's
entity reference; an aggregate by its bytes, its relocations and the active
union members. A reflection value makes the row `Reflection`.

## 3. The entry

### 3.1 Signature and layering

The walker lives in `kiln_sema` (a new module `kiln_sema::outcome`), because
it needs the identity encoder, which is there, and `kiln_abi`'s emission
query, which is below. It reads the `Ast` and the source manager and writes
nothing to either.

```rust
// kiln_sema::outcome
pub enum OutcomeMap<'a> {
    Identity,
    Namespace(NamespaceRename<'a>),
    Move(&'a DeclIdentityMove<'a>),
}
pub fn unit_outcome(ast: &Ast, sm: &SourceManager, cfg: &OutcomeConfig,
                    map: OutcomeMap<'_>) -> UnitOutcome;
pub fn compare(before: &UnitOutcome, after: &UnitOutcome) -> Comparison;
pub fn row_stream(ast: &Ast, sm: &SourceManager, map: OutcomeMap<'_>, key: u128)
    -> Result<RowStream, NoRowStream>;
pub fn first_difference(before: &RowStream, after: &RowStream)
    -> Option<StreamDifference>;
```

The client's entry is in `kiln_driver` (a new module beside
`written_ref_keys` and `used_but_undefined`, which are the precedents for a
query that reads the final `Ast` of a front-end run):

```rust
// kiln_driver::outcome
pub fn unit_outcome(fe: &FrontEnd<'_, '_>, map: OutcomeMap<'_>) -> UnitOutcome;
pub fn row_stream(fe: &FrontEnd<'_, '_>, map: OutcomeMap<'_>, key: u128)
    -> Result<RowStream, NoRowStream>;
```

It is called inside the closure of `kiln_driver::front_end::run_front_end`.
It reads `fe.ast`, `fe.sm`, `fe.target`, `fe.lang`, `fe.args`,
`fe.ordered_pragmas`, `fe.error_diags` and `fe.unit_end`, builds `config`
and the unit-level unknowns of section 1.5, and calls the walker.
`UnitOutcome` owns its data and borrows nothing, so it leaves the closure as
the run's value. The two parses need not be alive at the same time unless
the client asks for a first difference and follows its node ids: a
`FrontEnd` cannot be shared with the closure of another run (the evaluator's
state is not `Sync`), so a first difference is taken from two owned row
streams, and only the ids in it need the parses.

### 3.2 The name map

The map is in the forms the key encoder takes today, so that row keys and
written-reference keys are the same entity names: `NamespaceRename` for a
whole-namespace prefix replacement, `DeclIdentityMove` for a move of some
declarations of a namespace (spec/driver.md "Declaration identities for
partial namespace moves"). As spec/ast.md §18.12.10 has it for keys, the
unit before the edit is encoded with the rule and the unit after it without.

A rename of one declaration is not expressible (0.4). The form it needs is a
list of (owner, old name, new name) applied where `identity_name` writes a
name's text, with the same collision rule as a namespace rename. It is a
sixth unit, by need, and nothing in the first five depends on it.

### 3.3 Unit-scope keys

`identity_decl_linkage` returns no linkage tag for an internal-linkage entity
(other than a named-namespace `const` variable), and the unnamed-namespace
check fails the key. The encoder gets a second mode, selected by the walker
and by nothing else: a member of an unnamed namespace is keyed with an
unnamed path component, an internal-linkage function, type or variable with
a linkage tag of its own. The first byte of a unit-scope key differs from
every cross-unit key, so the two kinds cannot be confused, and
`decl_identity_key` keeps refusing as it does. Within one translation unit an
unnamed namespace is one scope per enclosing scope and a `static` entity is
one entity, so the keys are unique where the cross-unit ones would not be.

### 3.4 What must be switched on at parse time

Nothing, for `core`. The walker reads only what every front-end run builds:
the trees, the side tables sema always fills (`ColdExprData::source_loc` and
`string_maker` among them), and the source manager. In particular it needs
neither declaration extents nor the lookup record, and it does not use the
`DeclMap` of the exact path: that map classes instantiated declarations as
synthesized (`is_synthesized_decl`, `crates/kiln_ast/src/exact_map.rs`) and
so has no counterpart for most rows.

One option sharpens a mask: with `FrontEndOptions::builtin_literals` the
table `Ast::literal_builtin` (spec/ast.md §22, off by default) tells a
`__LINE__` from a pasted token. Section 4.1 says what happens without it.

### 3.5 Units with errors, and units cut short

`UnitHasErrors` and `UnitCutShort` are whole-unit unknowns. A unit with an
error holds recovery nodes and instantiations that stopped at the error, and
a unit cut short did not run its end-of-unit instantiations, so in both the
set of definitions is not the set a complete run has. The library entry does
not call the closure for a unit cut short unless
`FrontEndOptions::call_on_cut_short` is set; the outcome entry checks
`fe.unit_end` itself, so that it is right in both cases.

The library entry refuses a precompiled header (`drv_front_end_unsupported`,
spec/driver.md "Front-end library entry"), so a restored prefix does not
arise through it.

## 4. Masks

A mask moves a value out of `core` into a named component. It never drops a
value, and it applies only at a site that a record of the compiler
identifies. Whatever has no such record stays in `core`, where a change makes
the row different.

### 4.1 Source positions

| site | record | read from |
|---|---|---|
| `__builtin_LINE`, `__builtin_FILE`, `__builtin_COLUMN`, `__builtin_source_location` and what the library builds on them | the node kind `SourceLocExpr`, its `SourceLocKind`, and `ColdExprData::source_loc` (`SourceLocValues`: file, file name, function, line, column, the location object) | `crates/kiln_ast/src/expr.rs` |
| a string the compiler made for a file name, wherever a pointer to it ends up (in a stored constant too) | `ColdExprData::string_maker` on the literal that is the pointer's origin: `StringMaker::SourceLoc` with role `File` or `FileName` | same |
| `__LINE__`, `__FILE__`, `__FILE_NAME__`, `__BASE_FILE__`, `__INCLUDE_LEVEL__` as tokens | `Ast::literal_builtin(e)`, when the unit was parsed with `builtin_literals` | spec/ast.md §22 |
| the file and line beside an `annotate` attribute | the attribute on the entity, and its latest declaration | `crates/kiln_codegen/src/annotate.rs` |
| the `!srcloc` of an `asm` statement | `AsmData::srclocs` | `crates/kiln_codegen/src/asm.rs` |
| the line and column of a contract assertion | `Ast::contract_sites` | `crates/kiln_codegen/src/contracts.rs` |
| the `!srcloc` of a call of a function with `error` or `warning` | the attribute on the callee | `crates/kiln_codegen/src/eh.rs`, `call_srcloc` |

The last four are written by code generation itself, without debug
information. The list is closed by a lint: every decoding of a position in
`kiln_codegen` and `kiln_oven` carries an `expect` with its reason
(`xtask/position-disallowed-expects.txt`), and the two that only take the
offset in the file are the `!srcloc`s. What is left there besides debug
information is written for any node or definition: the data of UBSan checks,
the coverage mapping and the link-time metadata. The `Ast` does not say that
they are on, so the client does (`OutcomeConfig::node_places`), and the unit
is `NodePlaces`. A sanitizer's ignorelist reads the name of a file, which a
shift does not change. The one position in `kiln_oven` is in the text of a
diagnostic.

Without the literal table, a literal token made by a builtin macro can still
be told from a written one: its spelling is in the source manager's scratch
space, which is the test `DefHasher::in_scratch` uses
(`crates/kiln_abi/src/odr_def/expr.rs`). That test does not tell `__LINE__`
from the result of `#` or `##`. So without the table every scratch-space
literal goes to `spelled_text`, and `position` holds only the builtin sites.
With the table each token goes by its own record: it is `position` only when
every byte of it is a function of one place value, and `core` holds which
function. That is the result of a place macro, the same as the only operand
of one `#`, or either with an encoding prefix pasted on. Any other token of
`#` is `spelled_text`, unless a counter, the clock or a value of the target is
in it; every other made token is `core`. The outcome records which of the two
modes it was computed in, and outcomes of different modes are not comparable
(the mode is part of `config`).

`__COUNTER__`, `__DATE__`, `__TIME__` and `__TIMESTAMP__` are not masked.
The counter's value is state (section 10.3). The clock is fixed by the
client for both parses or the rows differ.

The object that `__builtin_source_location` points to holds the line and the
column as integers. In a stored constant it is a `PtrBase::Const`, and it is
the object that `SourceLocValues::location` of the recorded use points to:
constants are interned, so the identity of the object is the record. Its line
and column go to `position`; its two strings have a `StringMaker`. One object
has no record: the one the evaluator makes for a builtin written directly in
an immediate invocation of a default argument. It is in `core`: a spurious
difference when a line moves, never a false equal.

### 4.2 Name text

A separate component, because a client may accept a changed position and
still want to know that a string in the binary now spells another name.

| site | record |
|---|---|
| `__func__`, `__FUNCTION__`, `__PRETTY_FUNCTION__` | the node kind `PredefinedExpr` and its `PredefinedKind` |
| the function name of a source-location builtin | `SourceLocKind::Function`; `SourceLocValues::function` |
| a string the compiler made for a function name, wherever a pointer to it ends up | `StringMaker::SourceLoc` with role `Function` or `PrettyFunction` |
| a string made by a reflection name query | `StringMaker::Reflection` (the row is `Reflection` until section 6.1's later step) |
| a string made for a contract site | `StringMaker::ContractSite` |

`typeid(T).name()` at run time is not a site: the string is the type's
mangled name in the type-info object, which follows from the type's key and
the map like every other symbol name (section 10.4). A type-name string a
library computes inside a constant evaluation from `__PRETTY_FUNCTION__` is
covered at its source, the `PredefinedExpr`; a constant *computed from* it
(its length, a hash of it) is a plain value in `core`.

### 4.3 The moved name itself

The map handles a moved name wherever it is an entity: in keys. In strings it
appears through 4.2 (the compiler made the string from the name) or through
4.4 (the preprocessor made it from the tokens). A written string literal
that happens to spell the name is `core`.

### 4.4 Spelled text

With the literal table: a token that `#` made and that is not a place (4.1),
with no counter, clock or value of the target in it. What `##` made is
`core`, because no record says which bytes came from where. Without the
table: every literal whose spelling is in the scratch space, the result of a
builtin macro, `#` or `##`. The usual source is an assertion macro's `#cond`.
Under a move that
rewrites a qualified name inside the condition, the string changes; a client
that accepts that ignores this component.

A string literal of several pieces keeps its written pieces in `core`; only
the made ones go to a component, each to that of its own token. `"cannot open A: " __FILE__` and
`"cannot open B: " __FILE__` differ in what the program says, not in where it
is. The tree holds the joined string only, so the walker decodes each piece
again at its spelling and checks that they give the stored string; where they
do not, the whole literal is `core`.

The array type of a masked string holds its length, which follows from the
parts and is not written where the string becomes a pointer; the element
type, and the bound everywhere else, are `core`. `__extension__` or a cast
that passes the string on has the same type, and a marker stands for it in
`core`: the usual assertion macro passes `__extension__
__PRETTY_FUNCTION__`. A cast to a
typedef-name with written facts (section 2) keeps its type in `core`.

### 4.5 Strings that name symbols

- A namespace move or rename can take away a definition or supply one.
  In `asm-name-weak`, moving `legacy::g` to `acme` leaves the weak reference
  to `_ZN6legacy1gEv` without its definition. In `asm-name-destination`,
  the reference to `_ZN4acme1gEv` gains one. Both give `SymbolNameString`
  on the row of `ref` on the mapped side.
- The walker checks an `asm` label that kiln applies to a declaration,
  a `#pragma redefine_extname` label, file-scope assembly and an assembly
  statement's template, clobbers and symbolic operand names where it
  writes them. Constraints keep their text and goto labels their
  declaration references. In `asm-name-specialization` (an explicit
  specialization at namespace scope) and `asm-name-friend` (a friend
  declaration), kiln does not apply the label. Both moves read equal.
- A function or variable identifier itself can name the old symbol.
  In `asm-name-identifier`, the weak C name `_ZN6legacy1gEv` loses its
  definition when `legacy::g` moves. The same check covers the identifiers
  of functions and variables where the walker writes their declarations,
  irrespective of scope and linkage, and both names in `#pragma weak`.
  The driver checks recorded names even when the pragma changed nothing.
- Under a move or rename, the row or unit item is unknown if the text
  contains `_Z` and spells every component of either the source path or
  the destination path. Each component is its decimal byte length followed
  by the identifier. An Itanium substitution refers back to an earlier
  spelling, including when a parameter type brings in the namespace
  (`asm-name-signature`). The walker searches the whole string for each
  component independently. Even a comment can supply one. If either path
  is empty, contains `std` (which can be abbreviated as `St`) or has a
  non-ASCII component, `_Z` alone suffices. The map currently rejects empty
  paths. The earlier refusal for a path starting in `std` still applies.
  With the identity map or no match the text keeps its ordinary encoding.
  In `order-iostream`, the file-scope assembly
  `.globl _ZSt21ios_base_library_initv` spells neither `3old` nor `3app`.
  Renaming `old` to `app` still reads equal.
- The live rule still applies. An unused extern without a row and an
  unused inline function with assembly in its body read equal in
  `asm-name-unused-extern` and `asm-name-unused-inline`. A pragma label
  is a unit item even if the declaration is unused.
- `alias("name")`, `ifunc("name")` and `weakref("name")` name *another*
  entity by its symbol. If an edit moves that entity, the same string can
  refer to a different target. The walker writes a reference to the entity
  that `kiln_abi::unit_symbols` finds for the symbol. For a missing entry,
  only a `weakref` can contribute its target bytes under a separate tag.
  The target must be an ASCII identifier outside the `_Z` prefix, pass the
  assembly text check and match no unmangled identifier or assembly
  label of a function or variable. A reference to the alias `T` in
  `weakref-alias-c` stays unknown even though the table omits it. Ambiguous
  symbols and all other unresolved targets give `SymbolNameString`.
  The entity defined by `alias` or `ifunc` has no body or initializer.
  It has a function or variable row and is a root.
  `cpu_dispatch` emits a resolver: the declared row is a root. `#pragma weak
  a = b` declares an alias of a function or variable. The same assembly
  text check applies to its target and to the target of an `alias` or
  `ifunc` written in `unit` when its entity has no row.

## 5. The closed-set proof

The claim of section 1.3 rests on one statement: *everything code generation
and the constant evaluator read is in some row's stream, or is computed from
what is*. This section says how that is kept true when the compiler changes.

### 5.1 Why a new walker, and what it takes from the definition hash

`kiln_abi::odr_def` already serializes whole function and variable
definitions for a link-time check, with a dispatch that "matches every
`ExprKind` and `StmtKind` with no wildcard arm" (its module comment). The
outcome walker is a second serializer and not a mode of that one, for these
reasons, each read from the code:

- it names an entity by the hash of its mangled name (`refs.rs`, `entity`)
  and a type by its mangled encoding (`ty`). A namespace move changes exactly
  those. The outcome walker names by identity key under a map, and the key
  encoder is in `kiln_sema`, above `kiln_abi`.
- it writes a placeholder for every entity local to the translation unit
  (`internal.rs`, `tu_local_entity`) and counts the definition as a miss.
  The outcome walker must name them (0.2).
- it walks through implicit conversions and never hashes a value (`expr.rs`,
  the first arm of `expr`; `mod.rs`, `variable`). The outcome walker hashes
  both (section 2).
- it writes one placeholder for every builtin-macro token and name string
  and drops the value. The outcome walker keeps the values in named
  components.
- its bytes are pinned by a golden file and a scheme string. A second
  consumer with other needs would have to leave them unchanged.

What is taken over as design: the tagged self-delimiting stream, the work
stack, locals by index of first appearance, closures and local classes
digested inside their owner with a memo, default arguments at the use, the
`last_stream` debugging access (which becomes section 1.6), and the rule that
the walker instantiates nothing.

### 5.2 Three mechanisms

**(1) Exhaustive matches and exhaustive patterns.** Inside
`crates/kiln_sema/src/outcome/`:

- every `match` over `ExprKind`, `StmtKind`, `DeclKind`, `TypeKind`,
  `AttrKind`, `Scalar`, `PtrBase`, `CastKind` and `StringMaker` names every
  variant: no `_` arm and no binding catch-all;
- every side record is read by a pattern that names every field and has no
  `..`: `let NewExtra { allocated_ty, array_size, init, placement,
  operator_new, operator_delete, type_loc: _ } = *extra;`. A field that is
  not hashed is bound to `_` with a comment that gives its class (location,
  spelling, lookup provenance). The same for `FunctionData`, `VarData`,
  `FieldData`, the record and enumeration data, `LambdaData`,
  `CoroutineBodyData`, `ConstructInfo`, `DeclRefExtra` and the statement
  side records.

A new node kind or a new field then does not compile until someone decides
how it is hashed.

**(2) The role tables.** `kiln_ast::roles` (spec/ast.md §20.1) describes
every header word of every expression, statement, type and attribute kind,
gives per expression kind the flag masks `semantic`, `spelling_only` and
`conditional_abi` (section 2 says how the bits of each are written), and
lists every cold side map in `COLD_MAPS`; its tests check that every kind has a row and that the listed maps are the maps that
exist. The walker uses them as data:

- header words and flags are handled by role (section 2), so there is no
  hand-written list of words per kind to keep complete;
- a table `OUTCOME_COLD` gives every entry of `COLD_MAPS` one policy:
  `Hashed` (with the function that writes it), `Unknown` (with the function
  that returns the reason), `Location`, `Spelling`, `LookupProvenance`,
  `ReadAtUse` (hashed where a node leads to it), `Pattern` (only a pattern or
  a dependent node has an entry), `SymbolName` (read for symbol names alone,
  section 10.4), `FrontEnd` (diagnostics and queries), `Derived` or `Setting`
  (the caller's command line). A test asserts that `OUTCOME_COLD` and `COLD_MAPS` have the same keys. A new
  cold map fails `roles`' own test until it is listed there, and then fails
  this one until it has a policy.
- the same for the fields of the `Ast` (the attribute and annotation arenas,
  `virtuals`, `vtables`, `layouts`, `static_init_facts` and the rest): a table
  `OUTCOME_TABLES` with a policy each, compared by a test with
  `kiln_ast::AST_FIELDS`, whose definition destructures `Ast` exhaustively so
  that a new field fails to compile there. `layouts`, `virtuals` and `vtables` have the policy
  `Derived`: they are computed from what the class row holds.

**(3) A source lint.** `xtask/src/outcome_lint.rs`, a test-side textual lint
of the kind of `xtask/src/layout_lint.rs`: in the files of the walker it
forbids an arm that takes the rest (`_`, `other`, `_other`, `n @ _`, as one
alternative too, and inside a tuple, a variant or a struct where another arm
names a variant), a `matches!` that does, and `..` unless an operand beside it
makes it a range, outside lines that carry an explicit marker with a reason.
It fails closed: what it cannot tell from an open pattern (`x[..]`, a pattern
that a macro's call gives) needs the marker. Lines that still owe one are in
`xtask/outcome-open-patterns.txt`. And it pins, as
`position_lint.rs` pins its expect sites, the list of places in
`kiln_codegen` and `kiln_oven` that derive a choice from a *name* or by a
*lookup* (section 5.4). A new such place is a visible change of the pinned
list and needs a line in the table of 5.4. Two more rules, on the options
the walker asks under and on visibility, are described in 5.3.

### 5.3 What code generation and the evaluator derive themselves

A choice is *read* when the node or a side record names the entity, and
*derived* when the consumer computes it. A derived choice is harmless when
its inputs are in the rows. This is the list, from a reading pass over
`crates/kiln_codegen/src`, `crates/kiln_abi/src` and
`crates/kiln_oven/src`; file and function names are as read.

| choice | where it is made | read or derived from | covered by |
|---|---|---|---|
| callee of a call, constructor of a construction, conversion function | the node's operand | read | the row of the body |
| `operator new` and `operator delete` of a new-expression | `NewExtra` | read | the row |
| `operator delete` of a delete-expression | the node (`operator_delete`) | read | the row |
| `operator delete` of a deleting destructor | `ColdDeclData::dtor_delete`, `dtor_delete_this`, filled by sema's `check_destructor_delete` | read | the destructor's row |
| constructor initializers, default member initializers, inherited-constructor calls | `Ast::ctor_inits`, `Ast::default_init_expr`, `inherited_ctor_info` | read | the constructor's row |
| default arguments | `Ast::default_arg_expr` | read | the caller at a use, subject to the checks in 6.4 |
| coroutine promise, awaiters, allocation, deallocation | `CoroutineBodyData`, `coawait_parts` | read | the row |
| range-for helpers, structured bindings, `cleanup` attribute function | nodes and side records | read | the row |
| lifetime extension, named return value optimization | `temporary_storage`, `lifetime_extended_temporary`, `is_nrvo`, `return_nrvo` | read | the row |
| body of an implicit or defaulted member, of a defaulted comparison | built by sema (`class/special/define.rs`, `define_implicit_special`; `class/compare/synth.rs`) | read | that member's row |
| destructor of a class at every destruction (scope exit, temporaries, `delete`, `throw`, members and bases) | `Ast::destructor(record)`, a by-name read of the class's members that takes the first not marked `not_selected` | derived from the class | the class row writes the selected destructor |
| which bases and members a destructor destroys, in which order | `emit_dtor_body` enumerates them | derived from the class | the class row (bases and fields in order) |
| final overriders, vtable slots, thunks, VTT, RTTI structure | `kiln_abi`'s `FinalOverriders::new`, from `ColdDeclData::overrides`; sema keeps a second table of its own (`Ast::virtuals`) for the evaluator | derived from the class | the class row: virtual members, override lists, bases |
| devirtualized callee (may differ from the node's) | `crates/kiln_codegen/src/vtable.rs`, `devirtualize` | derived from `final`, the object expression's form, the override lists | the row (the expression) and the class rows |
| trivial copy as `memcpy`; no call for a trivial constructor or destructor | `class.rs`, `memcpy_equivalent`, `special_of` | derived from `FnSpec::is_trivial` and the definition bits | the class row |
| array cookie; the argument form of a `delete` call | `new_delete.rs`, `needs_array_cookie`, `emit_delete_call_n` | derived from the element's destructor and the chosen function's parameter types | class row; the function's key |
| elidable copy | `Ast::elidable_copy_source`, from the tree's shape and the constructor's signature | derived from the tree | the row |
| whether a class is passed in registers | `kiln_abi`'s `can_pass_in_registers` enumerates the class's constructors | derived from the class | the class row (special members' facts) |
| a closure's static invoker's target | `Ast::closure_thunk`, by `find_spec` on the same arguments | derived from the closure | the closure's stream in its owner |
| constant or dynamic initialization of a static; constant destruction | `global_init.rs`, `static_needs_init`: sema's fact when `static_init_facts` is on, else the stored value or an evaluation | derived from the initializer tree | the variable's row; the rows of what the evaluation runs |
| folding in bodies | `fold.rs`, `prepass` | derived from the tree, `config`, class layouts | rows and `config` |
| layout: sizes, offsets, member pointers, `dynamic_cast` hints | `kiln_abi::record_layout(&Ast, ..)` | derived from classes | class rows |
| guards, thread-local wrappers | linkage and storage | derived from declaration facts | the variable's row |
| multiversion resolver | `multiversion.rs`, from `Ast::mv_versions` sorted by feature priority | derived from the versions' attributes | their rows |
| visibility of a symbol | `kiln_ast`'s `VisibilityQuery`, asked by `Cg::decl_visibility`, `class_visibility` and `type_visibility` | derived from attributes, enclosing scopes, template arguments and the command line's options | the entity's row: the answer for each of its declarations, under the command line's options; unknown where an undefined symbol's declarations differ |
| whether and where a function, a vtable or an explicit specialization is emitted; whether a destructor is registered | `kiln_abi`'s `Emit` and `startup`, with `emission_opts` and `StaticDestructors` | derived from declaration facts and the command line's options | the entity's row and the order of initialization, under the command line's options |
| evaluator: destructor, `delete`, trivial members, virtual dispatch | `kiln_oven` `compile/class.rs` `dtor_of`; `vm/virt.rs` `resolve` through `SemaBridge::final_overrider` | as code generation | as code generation |

The queries that depend on the command line are made in one place of the
walker (`Queries::new` in `crates/kiln_sema/src/outcome/queries.rs`), from
the options that the compile path gives to code generation. The source lint
refuses a second place and options of the walker's own, and it pins the
places of `kiln_codegen` that set a symbol's visibility, each with the query
that feeds it (`xtask/outcome-visibility-sites.txt`).

A default argument can contain a local class whose member is emitted
even when no call uses the argument. In
`void g(int x = [] { struct L { __attribute__((used)) static int k() { return 1; } }; return L::k(); }());`
changing the return value of `k` changes its code. There is no caller
to hold the definition. The unit is unknown (6.4).

Two properties make the "derived" rows safe. Code generation holds the tree
read-only while it emits (`Cg` holds `&Ast`; the only writes are the fold
prepass before, which stores what it computed from the tree), and its bridge
to the evaluator instantiates nothing (`fold.rs`, `ensure_body` reads the
existing definition's body). So its output is a function of the tree, the
class facts and `config`. That function was read for the choices above and
not proved for all of code generation: the differential test of 5.5 is the
check on the rest.

Whether the evaluator's memo state can change a folding result between two
runs over equal trees was **not read**. The design assumes it cannot (a
constant evaluation is deterministic in its inputs).

A closure or local class in a default argument is defined by the rows that
use the argument. With no live use it is defined by no row; if something of it
is emitted, the unit is unknown.

The references of 1.4 are meant to lead to every entity that code generation
declares, defines or lays out. The table is where they come from, and no
proof of that: the differential test over the corpus (5.5) checks it.

### 5.4 Choices by name and by lookup

These places decide by a name or a lookup that is not on any node.
`xtask/outcome-derived-choices.txt` lists every function of code generation
and of the evaluator that looks a name up or reads one, with what covers it,
and the lint of 5.2 holds the list to the sources; a choice there that
changes the output has a line here.

| place | what it does | rule |
|---|---|---|
| `crates/kiln_codegen/src/builtins.rs`, `is_std_builtin` | treats a call of `std::move`, `forward`, `addressof` and four more as a builtin when the callee is that function in `std` | a map that moves anything into or out of `std` is `ReservedNamespace`. The evaluator's hooks on `std` names (`std_allocator_elem`, `global_alloc_form`, `construct_at`) fall under the same rule. |
| same file, the `__builtin_operator_new` and `__builtin_operator_delete` arm | the global allocation function whose type equals the callee's; the only direct name lookup in code generation | the selection is `Ast::builtin_allocation_function` (`crates/kiln_ast/src/alloc_fn.rs`), which both code generation and the walker call; the walker writes the selected entity at such a call |
| the library-function recognition | by builtin identity stored on the declaration (`ColdDeclData::builtin_id`, `lib_builtin`, `gnu_lib_twin`) | the stored identities are declaration facts and are in the function and declared rows |
| same file, `returns_twice` | the `returns_twice` attribute, or for an `extern "C"` function its name (`setjmp`, `vfork` and five more) | the attribute is in the row; language linkage and name are in the identity key, and a namespace map changes neither |
| `crates/kiln_codegen/src/vtable.rs` | with the key function of `__cxxabiv1::__fundamental_type_info`, the type infos of the fundamental types are emitted | the test of the name is `Ast::is_cxxabi_fundamental_type_info` (`crates/kiln_ast/src/alloc_fn.rs`), which both code generation and the walker call; the class row writes the answer |
| other names of `std` in code generation: `align_val_t`, `type_identity` (`new_delete.rs`), `byte` (`tbaa.rs`) | the form of an allocation or deallocation call; the alias class of the enumeration | as `is_std_builtin`: a map into or out of `std` is `ReservedNamespace` |
| `crates/kiln_codegen/src/func.rs`, `gen_body`; `class.rs`, `special_of`; `recursion.rs`, `is_trivially_recursive` | `main` in the global namespace; `operator=`; a function without a mangled name that calls its own symbol | name, scope and label are in the identity key |
| `crates/kiln_codegen/src/module.rs`, `no_builtin_here`; `alias.rs`, `deferred_named` | a callee named by the caller's `no_builtin` attribute; the target of an `alias` attribute | the attribute's text is in the row of its function |

Mangling of dependent expressions also looks names up
(`crates/kiln_abi/src/mangle/dep.rs`); that affects symbol names only
(section 10.4).

### 5.5 The differential test

The test checks the claim of 1.3 directly, over generated pairs, and it is
the only check on the parts of code generation that were not read.

**What is compared.** For a pair (P, P', map): the outcome comparison, and
the LLVM IR text kiln emits for both at `-O0` without debug information,
split into top-level items (one global variable, function definition,
declaration, alias or type definition each).

**How names are mapped.** The generators below produce only pairs for which
the name map on the IR is a byte substitution, so that no symbol has to be
demangled or re-mangled:

- *shift*: P' is P with lines inserted before the first token. No name
  changes. The IR must be textually equal.
- *namespace rename, same length*: P' is P with one namespace identifier
  replaced by a fresh identifier of the same length, in every token that is
  that identifier; only namespaces declared in the unit's own text whose
  identifier occurs nowhere else as a substring are used. A mangled name
  holds an identifier as its length and its bytes, so the IR of P' must be
  the IR of P with that byte string replaced.
- *swap*: P' is P with two adjacent namespace-scope declarations exchanged.
  No name changes; lookup results may. If `order.sequence` has an entry for
  both and the two entries are not the same (two declarations of one entity
  can write the same one), it differs, so no such unit is equal.
- *literal*: P' is P with one integer literal changed.
- *wrap*: P' is P with one namespace-scope declaration wrapped in a new
  namespace, a using-directive for it after, and the map a move of that one
  declaration. The moved entity's own symbols are excluded from the
  comparison by their key (their names are section 10.4's).

**What is outside the claim**, and so is not compared:

- *Numbers in internal names.* A symbol that is `private` or `internal` and
  whose name the compiler made by counting (`.str.3`, `__cxx_global_var_init.2`,
  the `$_1` of a closure) is compared without the number, and a use of it by
  what it is: the bytes of the string, the body of the function. Two uses that
  exchange two such symbols with other contents differ. A number in an external
  symbol, as the ABI counts closures and the statics and classes of an inline
  function, is part of the claim.
- *The order of the elements* of `llvm.used`, `llvm.compiler.used` and
  `llvm.global.annotations`. The sequence holds the declarations that lead to
  them. The model in `order.rs` still writes the order of the `used` functions,
  which says more than the claim does.

**The assertions.** For every pair in which both parses are complete and
without errors:

1. unit verdict **equal** implies that the item sets are equal after the
   substitution (for *shift* and *rename*: the whole text). For the pairs of
   `tests/outcome` whose `order.sequence` is equal, the functions that the
   text defines, and the variables, also come in the same order;
2. for every function row that is **equal** and whose references are all
   equal rows, in units whose `unit` is equal: the item of that function is
   equal after the substitution;
3. the reverse sanity check: for *shift* and *rename* pairs the verdict must
   be equal or equal in core. A different or unknown verdict there is a
   reported miss (an unstable ordinal, a fact hashed that should not be). The
   share of such pairs is tracked as a number, and the pinned list of them
   may only shrink.
4. for *swap*, *literal* and *wrap* pairs whose IR differs, the verdict is
   not equal. This is assertion 1 read the other way; it is counted
   separately so that the run shows how many pairs really tested it.
5. every function and variable that code generation created and that is
   written inside another definition has its closure or local class among the
   recorded definitions of a live row with a digest, or the unit verdict is
   unknown;
6. for every equal row whose references are all equal, every closure and
   local type its keys mention is defined by that row or by one of its
   references.

Assertions 5 and 6 are not in the test yet (section 11).

A pair with a parse error on either side is skipped and counted.

The corpus is `tests/conformance`. The run is sharded like the other corpus
sweeps (docs/VALIDATION.md) and does not belong in the per-change checks;
the pairs of section 9 do.

## 6. Language scope

The first target is C++23 against libstdc++ 13. For everything else the rule
is the same: unknown with a reason now, and a stated way to cover it.

### 6.1 Reflection

A splice that sema resolved is an ordinary node afterwards. What remains
reflection-specific: `CXXReflectExpr` and `CXXSpliceExpr` nodes,
`Scalar::Reflection` in a stored value, strings with
`StringMaker::Reflection`, annotations, and a class completed by
`define_aggregate`. A row that meets any of them is `Reflection`. The later
step writes a reflection value as what it reflects (an entity reference, a
type key, a value), which is the projection the exact path's map makes for
`Scalar::Reflection` today, and treats a class completed by
`define_aggregate` as any complete class: its fields are in the `Ast`
whoever declared them. Reflection values exist only during constant
evaluation, so they reach the program only through the constants they
produce, and those are hashed as values already.

### 6.2 Coroutines

Covered from the first unit. Every choice of a coroutine is a node sema built
(`CoroutineBodyData`: promise, initial and final suspend, exception and
fall-through handling, allocation, deallocation, return object, parameter
moves; `crates/kiln_ast/src/stmt.rs`), "built only for a coroutine that is
not a template pattern". The record is read by an exhaustive pattern.

### 6.3 Modules and precompiled headers

A unit that imports a module or a header unit is `UnitImportsModule`. The
reason is a fact of the importer: an imported function that is not inline
gets an *empty* body in the importing `Ast` (`FnBody::Braces`,
`crates/kiln_sema/src/bmi_image.rs`: the image does not carry the body and
the import sets an empty compound statement), and no flag was found that
marks it. A walker that took such a body for the definition would digest an
empty function. Covering imports needs a reliable test for "owned by an
imported module unit" (`modules.is_imported_named_unit_decl` is a candidate,
not verified) and a decision that such entities are declared rows.

A precompiled header cannot be used through the library entry (3.5). The
snapshot restores the `Ast` whole, with unchanged ids (`snap_restore_split`),
so the trees would be there; the builtin-literal table would not (spec/ast.md
§22: not carried).

### 6.4 Lambdas, local classes and other block-scope entities

A block-scope entity needs no separate key for uses within a stream
that writes its definition. A closure, local class or local
enumeration is written where its declaration appears, once, with its members'
bodies, and is referred to afterwards by its ordinal among the block-scope
types of the row. All call-operator specializations of a generic lambda that
have a body are part of the closure's stream, ordered by the hash of their
arguments.

A block-scope type can leave its owner (a function with a deduced return
type returns a closure or a local class, and another function calls a member
of it). A reference from another row is then (the owner's key, the ordinal
of the type inside the owner, the member's name and signature). The ordinal
is taken from a walk of the owner's body that only counts type declarations,
cached per owner. If the owner's body changed so that the ordinals shift, the
owner's row differs, and rows that refer into it may differ spuriously; no
row can be falsely equal. An ordinal names a type only together with a stream
that wrote its definition. That stream is recorded, not assumed: a row that
names a block-scope type refers to a row whose stream wrote the definition,
and is unknown when no row did. The stream is the owner's for a body or an
initializer, and a user's for a default argument.

The owner is the lexical one (`Ast::closure_owner`), up to the first entity
with a key: a function, a variable (a lambda in a namespace-scope
initializer), a field (a lambda in a default member initializer), or a
function and a parameter slot (a lambda in a default argument, which the key
encoder already keys that way). This covers lambdas in header code: in an
inline function, in a template instantiation (each instantiated body has its
own closure, inside its own row), in a class body. An owner with no key (a
namespace, a class, an alias, a template parameter, a signature) gives no key;
a row that names such a type is unknown.

### 6.5 Anonymous entities

Members of an anonymous union or struct are reached by their path of field
ordinals in the enclosing class, whose definition holds the direct fields. A
constructor initializer that names the injected member writes each field on
the way. The implicit field has a unit key, with the ordinal of its record
among the enclosing class's unnamed member tags.
An unnamed namespace is a unit-scope key
(3.3). A class without a name that has a typedef name for linkage, and an
unnamed enumeration with an enumerator, have keys today
(`identity/written.rs`, `step_written_name`). For other unnamed types at
namespace scope the unit key can use the first variable declared with
the type, including a pointer or an array (spec/ast.md §18.12.10).
A namespace-scope anonymous union without a declarator still has no
key (`Unkeyable(UnnamedClass)`).

### 6.6 C

`CMode`, for the whole unit. C has rules the key encoder and this design did
not look at (tentative definitions, compatible and composite types,
declarations without prototypes), and it is not on the first path.

## 7. Patterns, discarded statements, unevaluated operands

### 7.1 A pattern has no row

A template that nothing instantiates produces nothing in this unit. Its
digest covers nothing: not the dependent part, which has no outcome before
substitution, and not the non-dependent part either. The argument for
leaving out the non-dependent part:

- a non-dependent call in a pattern is resolved when the pattern is parsed,
  and an edit can change that choice. If the unit instantiates the pattern,
  the instantiated body is a row and shows the changed choice. If no unit
  does, no program is affected. If another unit does, that unit's own
  outcome shows it (section 10.5).
- patterns are most of every header. Walking them would multiply the cost of
  every unit to make a claim about code that is not generated.
- the trees of patterns hold the dependent-only node kinds, for which the key
  encoder has a long list of refusals (spec/ast.md §18.12.10). Rows for
  patterns would be mostly unknown.

What "is a pattern" means is asked of the definition, not of the first
declaration (a block-scope declaration in a template can name an entity of
the namespace). The test is `kiln_abi::odr::is_templated`
(`crates/kiln_abi/src/odr.rs`: the declaration or an enclosing one is a
partial specialization or has a pattern link), or that the definition is or
is in a function with the flag `DEPENDENT_CTX`: a friend that a class
template defines has no pattern link. The flag on other declarations is not
that test.

An edit that makes a pattern ill-formed gives P' an error, and the unit is
`UnitHasErrors`.

### 7.2 Members instantiated only as declarations

Instantiating a class instantiates the declarations of its member functions
and not their definitions. Such a member has no function row. If a live row
refers to it without it ever being defined in the unit, it has a declared
row. Its facts are hashed as they are stored, including a state such as "the
exception specification is not instantiated yet": code generation cannot
instantiate, so the stored state is what it reads.

A class row does not hash the lazily completed facts of its members: no
exception specification, of a special member or a virtual function neither,
and the deduced return type only of a virtual function. Otherwise a dropped
candidate that made sema complete one of them in P' only would change a
class row for nothing. A call reads the exception specification of the
function it names, and that function's own row, a function row or a declared
row, holds it as it is stored.

The limit: a class that is complete in one parse only, or a function whose
exception specification is computed in one parse only and which a live row
refers to, is still a difference, although no code depends on it.

### 7.3 Unevaluated operands

The value or the type of an unevaluated operand is the outcome; what is
inside is not. The walker writes the result and does not walk the operand
for this closed list of kinds:

| kind | written |
|---|---|
| `UnaryExprOrTypeTraitExpr` (`sizeof`, `alignof`) | the trait and the operand's *type* (section 2: with the alignment that a typedef-name carries). The number is computed from the type and the class's layout, which is the class row's. `alignof` and `__alignof__` of an expression that names a variable or a member have that declaration's alignment, which the type does not show: then also a reference to the declaration, its type, and the alignment attributes on it and on the declarations of the entity before it. |
| `CXXNoexceptExpr` | the stored boolean (`noexcept_value`) |
| `RequiresExpr`, `ConceptSpecializationExpr` | the stored satisfaction (`ExprArena::satisfied`). Not the concept's arguments, not the requirement bodies. |
| `TypeTraitExpr`, `ArrayTypeTraitExpr` | the stored result |
| `CXXTypeidExpr` with an unevaluated operand | the operand's type |
| `decltype` | nothing: the type it names is written with its written facts (section 2), its operand is not |

A reference inside such an operand is no reference for the live set. The
declaration that an `alignof` names is one: its alignment is the value.

A class in an unevaluated operand can still have a member that is emitted
when unused. Then the row that holds the operand is a root, and it is unknown
unless it wrote the class.

A `static_assert` stores no result (`StaticAssertData`,
`crates/kiln_ast/src/decl.rs`) and has no row: when it fails the unit has an
error.

### 7.4 Discarded statements

The branch of an `if constexpr` that is not taken is not instantiated in an
instantiated body, and in a non-template body it is a tree that produces no
code: `emit_if` in `crates/kiln_codegen/src/stmt.rs` emits only the branch
that the folded condition takes, also when the other one holds a label. The
rule: the condition's stored value is written; the taken branch is walked; a
discarded branch that is present in the tree is walked too (it is cheap and
never wrong to include), and references inside it do not count for the live
set. Both branches of a plain `if` and of an `if consteval` count: the dead
branch of the first is emitted when it holds a label, and the evaluator can
run the branch of the second that code generation leaves out.

## 8. Cost

### 8.1 What is walked

Only live rows are digested. The walk starts at the roots of 1.4 and digests
a row when a reference first reaches it, so an inline function, a class or an
instantiation that nothing live uses costs one table lookup. The non-live
rows the comparison reports are listed by key and kind without a digest;
their keys are computed only when the client asks for the full list.

For each live row the walk visits every node of the definition once. Per
node it writes a few bytes and, for the node's type and each entity operand,
one table lookup.

### 8.2 Hash function and width

FNV-1a with 128 bits, the function kiln already uses for the definition hash
and the module cache (`kiln_abi::odr::fnv1a_128`). A row key and each
component is 128 bits.

The collision argument is not adversarial: the client compares a unit with
its own edited form. A false "equal" needs two different streams under the
same row key with the same hash, about 2^-128 per pair for a hash that
spreads; with 10^6 rows in a unit the chance that any pair collides, or that
two row keys of one side do, is below 10^-20. FNV-1a is not a cryptographic
hash, and nothing here defends against a program written to collide. If the
measurement of 8.4 shows the byte-at-a-time multiply as a cost, the function
is replaced behind the `scheme` string; the contract does not name it.

### 8.3 Caches inside one run

- entity to key hash, per first declaration: an entity's identity key is
  encoded once per run, however many nodes name it;
- type to key hash, per canonical type: the node type of most nodes is one
  of a few thousand types;
- constant to value hash, per `ConstValueId`;
- closure to stream, as the definition hash has it;
- owner to block-scope ordinals (6.4).

Each key is encoded by the existing encoder, which starts every key with an
empty table of sub-encodings (spec/ast.md §18.12.10). For deeply nested
specializations that repeats the encoding of shared arguments in every key
that contains them. Whether that matters is the first open measurement. If
it does, the encoder writes the *hash* of a specialization's argument list
where it now writes the list (a unit-scope-only form, so cross-unit keys do
not change), and the type and entity caches then share all sub-encodings.

The encoder's budgets (`MAX_CLIENT_KEY_BYTES`, `MAX_CLIENT_WORK_STEPS`) make
a very large key `Unkeyable(OverBudget)`. The walker only hashes key bytes
and keeps none, so in unit-scope mode the byte budget can be lifted. How
many keys of real units exceed it is the second open measurement.

### 8.4 Laziness across edits, and the measurement

A client that tries many edits against one P pays one walk of P per *map*,
not per edit, and no parse: the walk depends on the map only through the
key table, and the outcome of P for a given map can be kept. Restricting the
walk to "entities the edit could have affected" is not offered: which those
are is what the digest finds out.

The cost is measured by kiln's own harness for the library entry,
`bench/entry-cost` (spec/bench.md "Entry cost"), which already measures one
parse per recording option over a local command list: a new row `outcome`
(the `plain` parse plus one `unit_outcome` with the identity map) beside
`plain`, with wall time, CPU time and peak memory, the count of live rows
and of rows per unknown reason, and the total stream bytes. The same row is
added to the tracked digest inputs of that harness
(`bench/entry-cost/Inputs`), where the counts are pinned.

The budget that decides the open choices: the `outcome` row costs at most
one tenth more wall time than `plain` and at most one twentieth more peak
memory on the harness's units. The definition hash is the only comparable
walk kiln has, and its documented limit is 3% of the front end's cost,
measured in instructions, for the definitions code generation emits
(spec/codegen.md §5.5, "Cost"); the outcome walk covers more per node
(types, values, keys under a map), so a looser bound is set and the
measurement is what corrects it.

## 9. The mutation set and the tests

The harness is a test of `kiln_driver` that takes a directory of pairs. Each
pair is a directory:

```
tests/outcome/<name>/before.cpp
tests/outcome/<name>/after.cpp
tests/outcome/<name>/expect
```

or, for a program of several files, two directories with the same layout:

```
tests/outcome/<name>/before/...
tests/outcome/<name>/after/...
tests/outcome/<name>/main       the main file in each, `src/a.cpp`
tests/outcome/<name>/args       optional: the command line, `-std=c++23 -I ro`
tests/outcome/<name>/expect
```

Relative paths are those of the side's directory. A pair whose system
headers the host lacks is skipped with a printed line.

`expect` holds the map (`rename old -> app`, or `move old -> app: Name,
Name`, or `move old -> app` for all of the namespace, or `identity`; with a
move, `stay Name, detail::Name, Name<int>` for the declarations and
specializations that do not move), the command-line additions, the expected
unit verdict and, per named entity, the expected row verdict (`different
old::emit<int>`, `equal-in-core old::half position name_text`, `added ...`,
`removed ...`, `unknown NotCovered(class) app::Key`, `not-live ...`;
`equal ...` asserts that there is such a row).
The harness parses both files through `run_front_end`, computes both
outcomes, compares, and checks every line of `expect`; an entity that is not
listed must be equal. For every pair whose expected verdict is equal it also
runs assertion 1 of section 5.5 on the pair's IR. A client's reduced cases
are added as further directories with no change to the harness.

In every program below, "before" is as written, and "after" is the text with
the stated declarations moved and the qualified names in the rest of the
file rewritten to match. All were reduced from real code by reading. E1, E2,
E3, E4, E5, D1 to D9 and programs 0.1 and 0.2 are pairs of the harness and
behave as described, as far as their rows are covered (each `expect` file
says which are not). E6 was not run: a program that does not behave as
described is corrected here before its pair is trusted.

Where the text below says "rename `old` to `app`" and `app` exists already,
the map is not a `NamespaceRename`: the key encoder refuses one whose target
holds an entity (`RenameCollision`, so the unit is `MapRejected`). The map is
the move of every member of `old`, `move old -> app: put, emit`.

### 9.1 EQUAL cases

**E1. A moved binary `operator&` joins the candidates of a unary `&`.**

```cpp
namespace ext {
enum class Mode { None = 0, Read = 1 };
constexpr Mode operator&(Mode a, Mode b) { return Mode(int(a) & int(b)); }
}
namespace app { struct Key { int id; }; }
namespace core {
template<class K, class V> struct Bucket {
  K first; V second;
  K& getFirst() { return first; }
};
template<class K, class V> struct Table {
  Bucket<K, V>* slot;
  K* keyAt() { Bucket<K, V>* b = slot; return &b->getFirst(); }
};
}
app::Key* use(core::Table<app::Key, int>& t) { return t.keyAt(); }
ext::Mode both(ext::Mode a, ext::Mode b) { return a & b; }
```

The edit moves `Mode` and `operator&` from `ext` into `core`, before the
templates. In `Table::keyAt` the operand of `&` is type-dependent, so the
operator name is looked up where the template is defined: nothing before the
edit, `core::operator&(Mode, Mode)` after. For `Table<app::Key, int>` the
operand is a class, the moved function is in the candidate set and is not
viable for one argument, and the builtin address-of is selected, before and
after.

Equal, by these parts of the design: the pattern of `keyAt` has no row
(7.1), so the lookup result recorded for the dependent operator
(`TemplateTables::oper_lookups`) is in no stream. The row of
`Table<app::Key, int>::keyAt` holds a builtin unary operator node on the
member call; the node has no callee and no trace of the candidates. The row
of `both` names `operator&` and the type `Mode` by key under the map
`ext -> core`, which is where the move itself is absorbed.

**E2. Five moved comparison templates of an optional-like class join the
candidates of `a < b`.**

```cpp
namespace base {
struct Str { const char* p; unsigned n; };
bool operator<(Str a, Str b);
}
namespace util {
struct None {};
template<class T> struct Opt { T v; bool has; };
template<class T, class U> bool operator<(const Opt<T>&, const Opt<U>&);
template<class T> bool operator<(const Opt<T>&, None);
template<class T> bool operator<(None, const Opt<T>&);
template<class T, class U> bool operator<(const Opt<T>&, const U&);
template<class T, class U> bool operator<(const U&, const Opt<T>&);
}
namespace base {
inline bool less(Str a, Str b) { return a < b; }
}
bool use(base::Str a, base::Str b) { return base::less(a, b); }
```

The edit moves everything in `util` into `base`, before `less`. Before it,
`a < b` finds `base::operator<(Str, Str)` alone. After it, the five
templates are found too; for each, deduction against `Str` fails, so none
becomes a viable candidate and nothing is instantiated. The selected function
is `base::operator<(Str, Str)` both times.

Equal, because the row of `less` writes the call's callee as the selected
entity's key and its arguments, and nothing else of the resolution: failed
deductions leave no node, and the flag that says a name had several
candidates is `spelling_only` in the role table and is masked out.

**E3. A requirement finds no candidate before and after, while the searched
namespaces differ.**

```cpp
namespace hashing {
struct Builder { unsigned long h = 0; };
template<class T>
concept HasAddHash = requires(Builder& hb, const T& v) { addHash(hb, v); };
template<class T> unsigned long hashOf(const T& v) requires HasAddHash<T> {
  Builder hb; addHash(hb, v); return hb.h;
}
template<class T> unsigned long hashOf(const T&) { return sizeof(T); }
}
namespace model { struct Point { int x, y; }; }
unsigned long use(const model::Point& p) { return hashing::hashOf(p); }
bool probe() { return hashing::HasAddHash<model::Point>; }
```

The edit moves `Point` from `model` into another namespace `geo` that has no
`addHash`. The requirement `addHash(hb, v)` is looked up by
argument-dependent lookup in `hashing` and in the namespace of `Point`:
`model` before, `geo` after. It finds nothing both times, the concept is not
satisfied, the constrained `hashOf` is not viable, and the unconstrained one
is selected.

Equal: the concept and both `hashOf` templates are patterns and have no
rows. The row of `use` writes the selected specialization by key (the
unconstrained template's key and the argument `Point` under the map). The
row of `probe` writes the stored satisfaction of the concept-id, `false`,
and not its arguments or the requirement (7.3). The namespaces the lookup
searched are in no node.

**E4. A candidate is tried and dropped and leaves a complete class behind.**
Program 0.3. Equal: the row of `twice` names the same callee; `Box<Val>` is
complete only after the edit and is not live, so it is reported and does not
enter the verdict.

**E5. A satisfaction result flips and changes nothing selected.** E3 with
two changes: `geo` holds `template<class T> void addHash(hashing::Builder&,
const T&);`, and the overloads are

```cpp
template<class T> unsigned long cost(const T& v, long) requires HasAddHash<T>;
template<class T> unsigned long cost(const T&, int) { return sizeof(T); }
unsigned long use(const model::Point& p) { return hashing::cost(p, 0); }
```

without `probe`. After the move the concept is satisfied and the constrained
overload is viable; it loses on the second argument. Equal: no live row holds
the satisfaction result, and the selected callee is the same. (With `probe`
in the file its row is different, rightly: the function returns another
value.)

**E6. Moved text that contains an assertion.**

```cpp
void fail(const char* cond, const char* file, int line, const char* fn);
#define CHECK(c) ((c) ? (void)0 : fail(#c, __FILE__, __LINE__, __PRETTY_FUNCTION__))
namespace old {
inline int half(int v) { CHECK(v % 2 == 0); return v / 2; }
}
int use(int v) { return old::half(v); }
```

The edit moves `half` into `app`, some lines further down. The row of `half`
is **equal in core**: `position` differs (the line), `name_text` differs (the
function's printed name), `spelled_text` is equal (the condition's text did
not change). Parsed without the literal table, `__LINE__` and `__FILE__`
are scratch-space literals and land in `spelled_text` with `#c`; the pair has
an `expect` line for each mode (after `plain` or `table`). The pair sets the
file's name with `#line`, so that only the line differs.

### 9.2 DIFFERENT cases

**D1. A namespace rename into a populated namespace makes a call in a
template instantiation pick another overload.**

```cpp
namespace app { void put(int); }
namespace old {
void put(double);
template<class T> void emit(T v) { put(v); }
}
void use() { old::emit(1); }
```

Rename `old` to `app`. In `emit<int>` the call finds `put(double)` before and
both functions after, and `put(int)` is the better match. The row of
`emit<int>` (the same key under the map) is different: the callee's key, and
the conversion node on the argument. The declared rows of the two callees are
a removed and an added row.

**D2. A move changes argument-dependent lookup in an instantiation.**

```cpp
namespace draw { template<class T> void show(const T&) {} }
namespace geo { struct Pt { int x; }; void show(Pt) {} }
namespace ui { template<class T> void render(T v) { show(v); } }
void use(geo::Pt p) { ui::render(p); }
```

Move `Pt` from `geo` into `draw`. `render<Pt>` calls `geo::show(Pt)` before
and `draw::show<Pt>` after. The row of `render<Pt>` is different;
`draw::show<Pt>` is an added live row.

**D3. A hidden friend loses to a moved function.**

```cpp
namespace lib {
struct Id { int v; friend int rank(Id a, long) { return a.v; } };
}
namespace tools { int rank(lib::Id a, int) { return -a.v; } }
namespace app { template<class T> int order(T a) { return rank(a, 0); } }
int use(lib::Id i) { return app::order(i); }
```

Move `tools::rank` into `lib`. Before, only the hidden friend is found;
after, `lib::rank(Id, int)` is found too and is the better match. The row of
`order<Id>` is different.

**D4. A conversion function is chosen differently.**

```cpp
using Scalar = int;
namespace calc { using Scalar = double; }
struct Reading { operator int() const; operator double() const; };
namespace units {
template<class T> auto read(const T& r) { Scalar s = r; return s; }
}
auto use(const Reading& r) { return units::read(r); }
```

Move `read` from `units` into `calc`. The unqualified `Scalar` in the moved
text names `double` afterwards. The row of `read<Reading>` has the same key
and is different: the conversion function named in the initializer, the
local's type, the return statement. The row of `use` is different too (the
type of the call).

**D5. Another constructor is chosen for a braced list under a default
template argument.**

```cpp
using Count = int;
namespace app { using Count = double; }
struct Box { Box(int, int); Box(double, int); };
namespace old {
template<class T = Count> struct Unit { T v; };
inline Box build() { return Box{Unit<>{1}.v, 2}; }
}
Box use() { return old::build(); }
```

Rename `old` to `app`. `Unit<>` is `Unit<int>` before and `Unit<double>`
after, and the braced list selects `Box(int, int)` and then
`Box(double, int)`. The row of `build` is different. When the default
argument belongs to the *function* whose body holds the list, the
specialization itself has another key: the caller's row differs and the two
specializations are a removed and an added row; that form is a second pair.

**D6. Another partial specialization is chosen.**

```cpp
using Handle = int*;
namespace app { using Handle = int; }
template<class T> struct Traits { static constexpr int width = 1; };
template<class T> struct Traits<T*> { static constexpr int width = 8; };
namespace old { inline int width() { return Traits<Handle>::width; } }
int use() { return old::width(); }
```

Rename `old` to `app`. The row of `width` is different: it names a member of
`Traits<int*>` and then of `Traits<int>`.

**D7. A satisfaction result flips a constrained overload.** E3 where `geo`
holds `template<class T> void addHash(hashing::Builder&, const T&) {}`. After
the move the requirement is satisfied and the constrained `hashOf` is
selected. The row of `use` is different (the callee), the row of `probe` is
different (the stored result), the constrained specialization and the
`addHash` specialization it calls are added live rows, and the unconstrained
specialization is a removed one.

**D8. A constant's value changes while its tree does not.**

```cpp
using Word = int;
namespace app { using Word = long; }
namespace old {
constexpr int bytes() { return sizeof(Word); }
inline constexpr int kBytes = bytes() * 2;
struct Frame { char pad[kBytes]; };
int size() { return sizeof(Frame); }
const int* limit() { return &kBytes; }
}
```

Rename `old` to `app`. `limit` makes `kBytes` and `bytes` live: an array bound
is a number in the field's type and refers to nothing. The row of `bytes` is different (the operand type).
The row of `kBytes` has the same initializer tree and is different by its
stored value alone: this pair is why stored values are in the stream. The
class row of `Frame` is different (the field's type). The row of `size` is
equal, which is program 0.1's point, and the `expect` file says so.

**D9. A final overrider changes.**

```cpp
using Arg = long;
namespace app { using Arg = int; }
namespace old {
struct Base { virtual int id(long) { return 0; } };
struct Derived : Base { int id(Arg) { return 1; } };
int call(Base& b) { return b.id(0L); }
int run() { Derived d; return call(d); }
}
```

Rename `old` to `app`. Before, `Derived::id(long)` overrides; after,
`Derived::id(int)` hides. The class row of `Derived` is different (the
member's key and its override list). The rows of `call` and `run` are equal.

### 9.3 What else the harness checks

- For every pair, both orders: (P, P') and (P', P) with the inverse map give
  the mirrored verdict. A move that leaves a specialization behind has no
  inverse that `expect` can state, and is compared in one order.
- For every `before.cpp`, the pair (P, P) with the identity map is equal, and
  the outcome of two runs is the same bytes. This is the test for anything
  that depends on allocation order or ids.
- For every pair with an equal verdict, assertion 1 of 5.5 on the IR: the
  items as a set, and then the order of the definitions.
- For every pair with equal rows and equal sequences, the model
  `order.effects`: where it is known on both sides, it is equal too. A pair
  that breaks this fails, unless it is on the list of known alarms, which is
  empty. This checks the model and the sequence against each other. No verdict
  depends on it.

## 10. Non-claims

**10.1 Attribution and prediction.** The digest says that an entity's tree
differs, and where in the tree. It does not say which written token of the
edit caused it, and it says nothing about an edit that was not applied: it
needs P'. The written-reference records answer the first question for the
places they cover; they stay.

**10.2 The order of dynamic initialization between units.** Rows are a set,
and no row shows that a variable moved past another. Within the unit the
component `init_order` does: the keys of the variables that need code at the
start of the program, in the order the unit starts them, and then every
function with a body that has a `constructor` or `destructor` attribute, in
the order of the definitions, each with its kind and priority. That is the
order they run in only if code generation emits each of them at its
definition, which the emission query answers (`Emit::emitted_at_definition`,
spec/abi.md "Emission query"). With one for which it does not say so,
`init_order` is unknown: the place in the list can then follow the uses, and
no row holds the order of those. An example is a friend that is defined in its
class. With

```cpp
struct T {
  __attribute__((constructor)) friend void fa(T *) {}
  __attribute__((constructor)) friend void fb(T *) {}
};
void f(T *t) { fa(t); }
void k(T *t) { fb(t); }
```

`llvm.global_ctors` lists `fa` first, and `fb` first when the lines of `f` and
`k` change places. Which variables need code
is read from the tree and errs on the side of code. When two of these change
places, so do their declarations, and the unit is unknown for its order (1.2);
`init_order` then says whether the start-up order is another one, too. The
order in which the variables of several units start is the linker's and is not claimed.

**10.3 Stateful metaprogramming.** A program whose meaning depends on the
order of instantiations (friend injection that later lookups observe, a
counter built on overload sets) or on `__COUNTER__` can change under an edit
that reorders its text. The effect, where there is one, shows in the rows:
the changed value or the changed callee is in a tree. What is not claimed is
that the *order* itself is the same, and a `__COUNTER__` value is in `core`,
so that a shifted counter is a difference and not a mask.

**10.4 Names of the moved entities.** A moved entity has another mangled
name, another type-info name and, through them, other symbols for its
vtable, guard variables and thread-local wrappers. That is the edit, not a
finding. The digest compares everything *modulo* the map and does not check
that the new names are what the client intended, that a linker script
was updated, or that the symbol's linkage or visibility suits its new
namespace. The entity's own declaration facts (linkage, visibility
attributes, `inline`) are in its row and are compared. For assembly text,
labels that kiln applies, function and variable identifiers and names in
`#pragma weak`, section 4.5 checks the mangling prefix and the components
of either path. The walker does not parse assembly or follow references
in it.

**10.5 Other translation units.** The outcome is of one unit. A header edit
is checked by computing the outcome of every unit that includes the header.
A pattern that only another unit instantiates shows there (7.1).

**10.6 Warnings.** A warning is not in any tree. Two units with equal
outcomes can warn differently.

**10.7 Alignment on variable redeclarations.** Moving an alignment
attribute between redeclarations of one variable is outside the claim of
unit equality. The alignment of a load or store comes from the declaration
the use names. In `alignment_moves_between_variable_redeclarations` the
digest reads equal although the store to `x` and, in the second program,
the load of `S::x` each change alignment.

## 11. Not read, and open measurements

Not read, each named where it matters: whether the evaluator's
memo state can affect a result (5.3); the covariant-return details of `kiln_abi`'s vtable builder; the
bodies of most of `kiln_abi::odr_def` beyond its dispatch, naming and
variable paths; `kiln_abi::unit_symbols` beyond its existence; the driver's
linkage-name code; `exact_map_equiv.rs`; how the ordered pragmas reach
declarations (5.2 puts them in `unit` whole).

Open measurements, each with what it decides:

1. Time of key encoding for all entities and types a live walk meets, on the
   `bench/entry-cost` units: above the budget of 8.4, sub-encodings are
   hashed (8.3).
2. The count of rows per unknown reason on the same units, with
   `Unkeyable(OverBudget)` and `Unkeyable(UnnamedClass)` named: decides
   whether the byte budget is lifted in unit-scope mode and whether unnamed
   classes need ordinals.
3. The share of *shift* and *rename* pairs of the conformance corpus that are
   not equal (5.5, assertion 3): the measure of spurious differences.
4. The `outcome` row of `bench/entry-cost` against `plain`: decides the hash
   function (8.2) and whether non-live rows are listed by default (8.1).
5. The size of the live set against the set of all defined entities on the
   same units: says how much 1.4 saves and how often a non-live row is
   one-sided.
6. Whether code generation emits something for a block-scope entity only
   while it emits an entity whose live row defines or names it, or because the
   entity is emitted unused (1.4). This was read in code generation and is not
   proved. Assertions 5 and 6 of 5.5 measure it: 'inside a live row' is tested
   against the recorded definitions, never against `holder`.

## 12. Order of work

1. Function-body rows: the walker for statements, expressions and values,
   unit-scope keys, block-scope ordinals, the comparison with all of section
   1.5's reasons, and `NotCovered` for every other row kind. Tested through
   the existing library entry.
2. Class, enumeration, variable, member-initializer and declared rows, the
   live set, and the tables `OUTCOME_COLD` and `OUTCOME_TABLES` complete.
3. The entry in `kiln_driver`, `config`, `unit`, the unit-level unknowns, the
   first-difference query, the spec text.
4. Masks: the three components, the literal-table mode, symbol-name strings.
5. The differential test over the corpus, the lint, and the cost row.

A sixth, by need: the declaration-rename form of the map (3.2).
