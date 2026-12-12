# WP-5133 design: a per-entity odr-use contract

Reference tree: main at e2a3738f8. Spec touched: spec/sema.md §5.2 (the `DeclFlags::USED` contract), spec/ast.md
§29 (semantic queries on the finished unit), spec/pch.md (snapshot identity), spec/modules.md (use marks in a
declaration image), spec/driver.md (flags). Standard paragraph numbers are those of N4950 [basic.def.odr].
A prototype of steps 1, 4, 5 and part of 2 and 6 of §9 is in `wp-5133-odr-use-contract.prototype.diff`; every
measured number in this document comes from it. It turns recording on with the environment variable
`KILN_ODR_USES` and prints the answer for every function and variable of the unit.

## 1. The question

Downstream refactoring tooling asks, for one declaration: does this translation unit contain a
potentially-evaluated use, explicit or implicit, of the entity it declares? That is an odr-use
([basic.def.odr]/3-11). When the answer is no, moving or respelling the declaration cannot change what this unit's
object file refers to. So the two answers are not symmetric:

- **"Not used" must be sound.** It is given only when kiln can show that no use was missed.
- **"Used" may over-approximate.** Every over-approximation is listed in §3.8 with its reason.

The pinned example:

```c++
struct H {
  template<class U> static char test(U*);
  static long test(...);
  static const bool v = sizeof(test<int>(nullptr)) == 1;
};
```

Both `test` overloads and the specialization `test<int>` are not odr-used: the only naming is in the operand of
`sizeof` ([expr.context]/1).

## 2. What kiln records today

- **`DeclFlags::USED`** (spec/sema.md §5.2). One bit on the first declaration, monotone, for the whole unit. It is
  clang's `used` bit, not the standard's odr-use, and it has no location, no reason and no holder.
- **`Sema::undefined_used`**: the first use location of an entity that is used and not defined, the input of
  `-fkiln-dump-used-but-undefined`. Entities that are defined have no location.
- **The written-reference table and token-less selections** (spec/ast.md §18, §18.15). They record what the
  source spells and what a spelling selects. They carry no evaluation context, and a row in the operand of
  `sizeof` looks like any other.
- **Code generation** never reads `USED`. It asks for a function where an expression needs one (`Cg::get_fn`).
  The definition hash walk of kiln_abi (`odr_def`, the `USES_INTERNAL` pass) derives the odr-uses of one
  definition from its AST with the same exclusions sema applies.

`USED` differs from [basic.def.odr] in both directions. Each line is a probe row of §4.

| direction | case | clang 19 | clang 22 | kiln `USED` |
|---|---|---|---|---|
| bit set, no odr-use | default member initializer that no initialization consumes | not set | not set | set |
| | operand of a requires-clause | set | not set | set |
| | `x;` or `(void)x;` on a variable that is not a constant (/5, discarded-value bullet) | set | set | set |
| | the same on a constant | set | set | not set |
| | constraint-expression of a concept definition | set | set | not set |
| | non-dependent default template argument that is never used | set | set | not set |
| | constexpr special member defined for constant evaluation in a template definition or a discarded statement | set | set | set |
| odr-use, bit not set | virtual member function that is not pure and that nothing names (/8) | not set | not set | not set |
| | class allocation or deallocation function, by a constructor or destructor definition (/8) | not set | not set | not set |
| | trivial destructor that is potentially invoked (/9) | not set | not set | not set |
| | function named only by its own body | not set | not set | not set |
| | non-dependent name kept in a type or attribute of an instantiated template (array bound, template argument of a local's type, `cleanup`) | not set | not set | not set |
| | non-dependent default template argument that is used; operand of a `noexcept`-specifier that is needed | set | set | not set |

The last line is a difference between kiln and clang that the `USED` contract does not list. §9 step 8 closes it.

## 3. The contract

### 3.1 Entities

The query takes any declaration of a function or a variable and answers for the entity (`Ast::first`). Functions
include member functions, constructors, destructors, conversion functions, operator functions, literal operators,
the members of closure types, implicitly declared members, and specializations. Variables include static data
members, variable template specializations and block-scope variables.

Any other declaration has no answer (`None`): types, templates as such, non-static data members, enumerators,
parameters, labels and structured bindings. A structured binding is odr-used by naming it ([basic.def.odr]/6) but
has no linkage and no definition of its own; the variable it is bound to is answered.

A templated entity is answered through its specializations (§3.5).

### 3.2 The answer

```rust
// kiln_ast::odr_uses, re-exported from kiln_parse.
pub enum OdrUseState {
    /// No odr-use in this unit. Sound (§5.3).
    NotUsed,
    /// An odr-use, or one of the over-approximations of §3.8.
    Used,
    /// kiln cannot say. The consumer treats it as used.
    Unknown(OdrUnknown),
}
pub enum OdrUnknown {
    /// Recording was off, or part of the unit came from a PCH or module image made without it (§6).
    NotRecorded,
    /// Uses of a trivial destructor are not recorded (§3.8).
    TrivialDestructor,
    /// The unit has errors and the entity has no record.
    InvalidUnit,
}
pub struct OdrWitness {
    pub loc: Loc,
    /// The function or variable whose definition holds the use; `None` at class or namespace scope outside
    /// an initializer, and in a template-head.
    pub holder: Option<DeclId>,
    pub kind: OdrUseKind,
}
pub struct OdrUse {
    pub state: OdrUseState,
    /// The union of the kinds of every record of the entity.
    pub kinds: OdrUseKinds,
    /// The first record that makes the entity used.
    pub witness: Option<OdrWitness>,
    /// The first naming in a template definition (§3.5). Present with either state.
    pub pattern: Option<OdrWitness>,
}
impl Ast {
    pub fn odr_use(&self, d: DeclId) -> Option<OdrUse>;
}
```

The answer is read on the finished unit, after end-of-unit instantiation, as `USED` is. One witness is kept per
entity, not every use: the consumer needs a yes or no and one place to look at. `kinds`
says whether any use was explicit, and of which sort the others were. The holder follows the holder rule of
token-less selections (spec/ast.md §18.15): the innermost function whose body, mem-initializers or default
arguments contain the use; for a lambda body its call operator; for an implicitly defined member that member, with
the location that caused the definition; for a namespace-scope or static member initializer the variable.

### 3.3 When an entity is used

`Used` is the union of recorded marks and three derived clauses.

**Recorded marks.** Every mark sema makes at its one mark-used site (§5.1) while recording is on, with one of the
odr kinds of §3.4. A mark is never retracted.

**D1, virtual member functions.** A virtual member function that is not pure is used ([basic.def.odr]/8), whether
or not anything names it. The witness is its declaration. No compiler sets a bit for this, and it is the case that
matters most for linkage: the vtable refers to the function by name.

**D2, class allocation functions.** A non-placement allocation or deallocation function for a class is used by
the definition of a constructor of that class, and a non-placement deallocation function also by the definition
of its destructor ([basic.def.odr]/8). The function for a class may be a member of a base, so the clause is: a
member `operator new` or `operator delete` of `C` is used when this unit defines a constructor (for a
deallocation function: or the destructor) of `C` or of a class derived from `C`. A replaceable global allocation
or deallocation function is used when the unit defines any constructor (or destructor). The clause does not run
the lookup, so a derived class that declares its own form over-approximates the base's. The witness is the
constructor or destructor definition. Implicitly defined and instantiated definitions count. (The deallocation
function selected at the definition of a virtual destructor is a recorded mark already.)

**D3, names kept by an instantiated template.** A name resolved in a potentially-evaluated position of a template
definition is a pattern witness (§3.5). When the definition that holds it was instantiated in this unit, the
entity is used. This covers the positions where the instantiation shares the pattern's node and marks nothing: a
non-dependent array bound, a template argument inside the type of a local, the argument of an attribute.

### 3.4 Kinds

Odr kinds. Any of them makes the entity used.

| kind | meaning |
|---|---|
| `Named` | an id-expression, qualified name or class member access names the entity: a call, an address, a reference binding, an odr-use of a variable |
| `Implicit` | selected with no name of its own: an overloaded operator, a conversion function or converting constructor, a literal operator, a constructor or destructor of an object, temporary, base, member, array element, by-value argument, thrown or caught object, an assignment operator used by a defaulted one, an allocation or deallocation function of `new`/`delete`, `begin`/`end`/`operator*`/`operator++`/`operator!=` of a range-based `for`, `get` of a structured binding, the coroutine protocol functions, a `cleanup` function, a member selected for a defaulted comparison, an inherited constructor |
| `DefaultArg` | named in a default argument that a call uses |
| `DefaultMemberInit` | named in a default member initializer that an initialization uses |
| `Reflection` | a reflection operation that takes the address or the value (spec/reflection.md) |
| `Recursive` | named by the entity's own definition and by nothing else at that mark |
| `Imported` | replayed from the use marks of a module or header-unit image (§6) |
| `ViaSpecialization` | a specialization or member of a specialization instantiated from this templated entity has an odr kind |
| `Virtual`, `ClassAllocation`, `PatternInstantiated`, `PatternUnheld` | the derived clauses D1, D2 and the two cases of D3 |

Kinds that are not odr-uses. They are reported so that the consumer can see why `USED` is set or what the unit
contains, and they leave the state at `NotUsed`.

| kind | meaning |
|---|---|
| `Pattern` | named in a template definition that this unit never instantiated |
| `UnconsumedDefault` | named in a default member initializer that no initialization uses |
| `ConstEvalDefinition` | a constexpr special member defined because constant evaluation may need it, in a template definition or a discarded statement |
| `DefinitionOnly` | `USED` set by a definition and not by a use: an explicit instantiation definition, a synthesized defaulted comparison, a deduction guide that deduced |

`Explicit` in the question's sense is `Named`; every other odr kind is an implicit use.

### 3.5 Templates

A template definition odr-uses nothing: [basic.def.odr] applies to the definitions the unit has, and a templated
function, default argument, default member initializer, exception specification or initializer is defined only
by instantiation ([temp.inst]). The four cases:

1. **A use that only instantiations have** (a dependent name resolved by substitution). The mark is made while the
   specialization's definition is instantiated. Its holder is the specialization and its location is the token in
   the template definition.
2. **A non-dependent name in a template that is instantiated.** The instantiation keeps the pattern's expression.
   For an expression, sema walks the kept node again and marks what it names
   (`Sema::mark_shared_expr_referenced`), so the record is the same as in case 1. For the positions that walk does
   not reach, clause D3 applies.
3. **A non-dependent name in a template that is never instantiated.** Not an odr-use. The entity keeps a pattern
   witness: `pattern` is set, the state stays `NotUsed`, the kind is `Pattern`. The consumer that owns a header
   read by units it does not compile uses this to see that a later instantiation would use the entity.
4. **A dependent name that no instantiation resolves** (`t.m()`, `T::f()`, `adl(t)`). It names no entity, so no
   per-entity answer can mention it. It is reported by name in the pattern-uses report
   (`docs/design/pattern-uses.md`). In a closed world, where every unit that will be linked is compiled, the union
   of this contract over the units is sound without it: a use that no unit instantiates is in no object file.

**Roll-up.** A use of `C<int>::f` or `g<long>` is also recorded on the entity it was instantiated from, following
`Ast::instantiated_from` to its end, with kind `ViaSpecialization`. A query on the declaration the source wrote
(the member of the class template, the function template's pattern) is then one lookup. An explicit specialization
has no such link and is its own entity.

**Pattern witnesses and their units.** A pattern witness is formed at the same site as a mark, in the branch that
today only sets `REFERENCED` because the context is a template definition. It is formed for a function and for a
variable that is not local to a function, in a potentially-evaluated context, outside a statement already known to
be discarded. For a variable it is formed at the end of the full-expression, after the same decision a
non-template full-expression gets ([basic.def.odr]/5): a constant that is only read leaves no witness. It records
the *unit*: the definition that is instantiated as a whole and that holds the naming. Stage 1 tracks one kind of
unit, a function body (with its mem-initializers, local classes and lambdas), and records its instantiation in
`Sema::instantiate_function_definition_inner` once a body is known to be instantiated. A witness with a tracked
unit that was instantiated gives `PatternInstantiated`. A witness with no tracked unit (a template-head, a
class-scope constant expression, an exception specification, a default argument, a default member initializer or
variable initializer of a template) gives `PatternUnheld`: used, fail-closed. §9 step 11 tracks more unit kinds.

### 3.6 Default arguments and default member initializers

Both are used only when used ([basic.def.odr]/8 through [dcl.fct.default] and [class.base.init]/9).

- **Default arguments.** kiln already defers the marks made in a default argument and replays them where a call
  uses it (`begin_default_arg_uses`, `queue_default_arg_uses`). The replay is the recorded mark, kind `DefaultArg`,
  holder the calling function. A default argument that no call uses leaves nothing.
- **Default member initializers.** kiln sets `USED` when it checks the initializer; clang defers the mark until an
  initialization consumes it (spec/sema.md §5.2). The `USED` rule is not changed. While recording, a mark made
  directly in a default member initializer (not in the body of a lambda written there, which is a definition of
  its own) is kept in a per-field list instead of a record. `Builder::default_init`, the one function that creates
  a `CXXDefaultInitExpr`, adds the field to a consumed set. At the query the entity is used through the field
  when the field is consumed, kind `DefaultMemberInit`, and otherwise carries `UnconsumedDefault`. Constructors
  that initialize the member themselves, aggregate initialization that gives the member, and a class that is never
  constructed all leave the field unconsumed. A default member initializer of a class template specialization is
  instantiated only when it is needed, so its marks are made at the use already.

### 3.7 Contexts

- **Unevaluated operands** ([expr.context]/1: `sizeof`, `alignof`, `decltype`, `noexcept`, `typeid` of anything
  but a polymorphic glvalue, requires-expressions, concept-ids). No mark, no witness. A lambda body or a constant
  expression written inside an unevaluated operand is potentially evaluated again and is recorded: a lambda's
  body in `decltype`, an array bound or template argument in the type-id of `sizeof`, a function body instantiated
  to deduce a return type inside `decltype`. An unevaluated operand inside an evaluated context stays unevaluated:
  `sizeof` in a constexpr function, or in a default argument that is used.
- **Discarded statements.** A name in a discarded statement is formally odr-used when potentially evaluated, but
  no definition is required ([basic.def.odr]/11, [stmt.if]/2). The contract answers "odr-used outside a discarded
  statement". No record is made; in a template the discarded branch is not instantiated.
- **Constant evaluation.** A potentially-evaluated expression that is only ever constant-evaluated is an odr-use:
  a constexpr variable initializer, `static_assert`, an array bound, a template argument, an enumerator value, a
  bit-field width, `alignas`, an immediate invocation, the body of an immediate function. The consteval branch of
  `if consteval` is not a discarded statement.
- **Potential results** ([basic.def.odr]/3, /5). A variable is not odr-used when it is a reference usable in
  constant expressions, or when the lvalue-to-rvalue conversion is applied to a potential result that is a
  non-volatile non-class constant, or in a discarded-value expression. kiln applies the discarded-value bullet to
  constants only (spec/sema.md §5.2, "Recording references").

### 3.8 Where the answer is not the standard's

Over-approximations (`Used` where the standard has no odr-use). All are safe for the consumer.

| case | why |
|---|---|
| `x;` or `(void)x;` on a variable that is not a constant | kiln marks it, as clang does; the bullet is applied to constants only |
| operand of a requires-clause | marked at the same site as an evaluated operand, as clang 19 does (§12, question 4) |
| D3, a name in a branch that every instantiation of the unit discards, when the condition is dependent | the definition does not say which branch an instantiation takes |
| D3, `PatternUnheld` | the unit kind is not tracked yet |
| D3, a variable named in a type-dependent full-expression of an instantiated unit | the conversion that would decide it is built only by the instantiation |
| D3, a generic lambda's body counted with the function that contains it | the lambda may never be called |
| D2, a base's allocation function when the derived class that defines the constructor declares its own | the clause does not run the lookup |
| a speculative mark (a tentative parse or a trial that is rolled back after a potentially-evaluated mark) | marks are never retracted |
| `Imported` | §6 |

`Unknown`:

| case | why |
|---|---|
| a trivial destructor | sema returns before the mark for a trivial destructor; recording one would cost a mark on every object of class type. A trivial destructor is never called by generated code, so the consumer may treat it as it treats the class |
| recording off for part of the unit; errors in the unit | §5.3, §6 |

There is no known under-approximation. §5 says how that is kept true.

### 3.9 What the answer does not say

It does not say whether the unit emits a definition (that is the emission query, spec/abi.md), whether another
unit uses the entity, or whether a unit that is not compiled would. It has one witness and no attribution of the
other uses to files.

## 4. Clauses and probes

268 probe rows in seven groups. Each row is one entity in a small program; the columns are the standard's answer,
the `used` bit of clang 19.1 and 22 (`-Xclang -ast-dump`), kiln's `USED` at the reference tree, and the
prototype's answer. clang 19 and 22 differ on one row (the requires-clause operand). kiln's `USED` and the
prototype's answer are the same at compatibility levels 19 and 22 on every row.

| group | rows | clang 19 = standard | kiln `USED` = clang 19 | kiln `USED` = standard | prototype = standard |
|---|---|---|---|---|---|
| variables: potential results, constants, captures, discarded-value, default initializers ([basic.def.odr]/3, /5) | 36 | 33 | 33 | 34 | 34 |
| functions and contexts: calls, addresses, overloads, virtual, unevaluated operands, constant evaluation, discarded statements, default arguments, patterns (/4, /8, /11) | 62 | 57 | 58 | 55 | 57 |
| implicit uses: special members, `new`/`delete`, assignment, range-`for`, structured bindings, closures, inherited constructors, `cleanup`, class allocation (/8, /9) | 75 | 71 | 75 | 71 | 74 |
| coroutine machinery | 16 | 16 | 16 | 16 | 16 |
| templated entities: specializations, SFINAE, default template arguments, the pinned example | 21 | 20 | 18 | 19 | 20 |
| non-dependent constructs in an instantiated template | 49 | 46 | 45 | 42 | 48 |
| recursion and definitions nothing names | 9 | 7 | 9 | 7 | 9 |
| **all** | **268** | **250** | **254** | **244** | **258** |

Of the 10 rows where the prototype is not the standard: 9 are over-approximations and 1 is `Unknown`. None is an
under-approximation. The design answers 5 of the 9 exactly where the prototype does not yet (the four default
member initializer rows, §3.6, and the constant read in an instantiated body, §3.5), which leaves 263 exact, 4
over-approximate, 1 unknown.

Every row where two columns differ. `Y`/`N` is the standard; `u` is the used bit, `r` referenced only, `-` neither.

| row | std | clang 19 | clang 22 | kiln | contract |
|---|---|---|---|---|---|
| `const int a = 1; a; (void)a;` | N | u | u | r | not used |
| `return (a, a);` on a constant, left operand | N | u | u | r | not used |
| `int a; a;` | N | u | u | u | used (over) |
| default member initializer, class never constructed (2 rows) | N | r | r | u | not used; prototype: used |
| default member initializer overridden by every constructor | N | r | r | u | not used; prototype: used |
| default member initializer, aggregate initialization gives the member | N | r | r | u | not used; prototype: used |
| operand of a requires-clause | N | u | r | u | used (over) |
| constraint-expression of a concept definition | N | u | u | r | not used |
| virtual, not pure, class never used | Y | - | - | - | used, `Virtual` |
| virtual, key function elsewhere, object created (2 rows) | Y | - | - | - | used, `Virtual` |
| trivial defaulted destructor of a local | Y | - | - | - | unknown |
| class `operator new` and `operator delete`, constructor defined (2 rows) | Y | - | - | - | used, `ClassAllocation` |
| class `operator delete`, destructor defined | Y | - | - | - | used, `ClassAllocation` |
| non-dependent call in a branch that the only instantiation discards | N | r | r | r | used (over), `PatternInstantiated` |
| non-dependent default template argument, never used | N | u | u | r | used (over), `PatternUnheld` |
| default template argument that is used (5 rows: function and class templates, a call and an address) | Y | u | u | r | used, `PatternUnheld` |
| operand of a `noexcept`-specifier of an instantiated function | Y | u | u | r | used, `PatternUnheld` |
| array bound in an instantiated body | Y | r | r | r | used, `PatternInstantiated` |
| `cleanup` attribute in an instantiated body | Y | r | r | r | used, `PatternInstantiated` |
| template argument of a local's type in an instantiated body | Y | r | r | r | used, `PatternInstantiated` |
| constant read in an instantiated body | N | r | r | r | not used; prototype: used |
| function named only by its own body (2 rows) | Y | r | r | r | used, `Recursive` |

Rows that agree everywhere, by clause: a call evaluated only in constant evaluation is used (11
rows); a lambda body in `decltype` is used; `sizeof` inside a constexpr function is not; a default argument is
used only by a call that omits the argument; a discarded statement, in and out of a template, is not a use; the
selected overload is used and the other candidates are not; a prvalue initializer names no copy or move
constructor; all 15 coroutine protocol functions, range-`for` `begin`/`end` and the iterator operators, the
structured-binding `get`, the closure call operator and conversion, by-copy capture construction, and base, member,
temporary, array, thrown and caught object constructors and destructors are used.

## 5. Trigger sites and completeness

### 5.1 The site

`USED` on a function or variable gets one writer:

```rust
impl Sema {
    /// Sets `USED` on the first declaration and, while recording, records the use.
    pub(crate) fn mark_used_as(&mut self, d: DeclId, loc: Option<Loc>, kind: OdrUseKind);
}
```

Everything reaches it through the paths that exist today. Call counts are those of the reference tree.

| path | callers | what it is | kind |
|---|---|---|---|
| `mark_function_referenced` → `mark_used_at` (crates/kiln_sema/src/class/temporary.rs, expr.rs) | 42 call sites | every use of a function: it skips unevaluated operands and discarded statements, queues the instantiation or implicit definition, records the first use of an undefined entity | `Implicit` by default; `Named` from the naming sites (`build_decl_ref`, the four in class/member_expr.rs, address-of-overload resolution, address template arguments) through a wrapper `mark_function_named` |
| `queue_var_odr_use` → `pending_odr` → `act_on_full_expr_in` (expr.rs) | 1 decision site | every use of a variable, decided at the end of its full-expression after potential results | `Named` |
| `queue_default_arg_uses` (templ/class.rs) | 1 | replay of a default argument's deferred marks | `DefaultArg` |
| `mark_shared_expr_referenced` (templ/subst/shared.rs) | 4 | the instantiation's walk of a kept expression; it ends in the two paths above | as above |
| module image load (bmi_image.rs, bmi_image/spec.rs) | 2 | replay of an image's use marks | `Imported` |
| `Sema::mark_used` | 10 | reflection (2, meta/value.rs): `Reflection`; a library function called through its builtin (builtins.rs) and the copy helper of a defaulted assignment (class/special/define.rs): `Implicit`; explicit instantiation definitions of variables (2, templ/var.rs), a synthesized comparison (class/compare/synth.rs), a deduction guide (templ/ctad.rs): `DefinitionOnly`; a parameter of a defaulted member (class/special/define.rs): not an entity; the image replay of a variable: `Imported` |
| direct `set_flags(USED)` | 3 | two labels (stmt.rs) and the implicit range variable (range_for.rs): not entities of the contract; they move to `mark_used_as` so that the writer is single |

Record-only sites, which make a record and leave `USED` alone:

- the recursion return in `mark_function_referenced` (a use from the function's own body): `Recursive`;
- the template-definition branch of `mark_function_referenced` and `build_decl_ref`: a pattern witness (§3.5);
- the two constexpr-special-member definitions (`define_constexpr_special_in_template` and the discarded-statement
  branch): they set `USED` with `ConstEvalDefinition`;
- a mark made directly in a default member initializer: the per-field list (§3.6).

### 5.2 Why this site is complete

The mark site is not bookkeeping. `mark_function_referenced` is the only path that queues the instantiation of a
function template specialization or member function, defines an implicitly defined or defaulted member, and
resolves a deferred exception specification; the variable path is the only one that instantiates the definition of
a static data member or variable template specialization. A use that skipped it would leave a template
uninstantiated or a special member undefined, which is a link failure or a crash in code generation, and the
conformance and libc++ suites exercise that for every construct. So for every entity that needs sema to produce a
definition, a missed mark is already a visible bug.

What that argument does not cover is a use of an entity that needs nothing from sema: a non-template function or
variable that is defined or external. A missed mark there has no symptom today. §5.4 closes it by checking.

Where sema shares a pattern's node with an instantiation, the mark comes from the walk
`mark_shared_expr_referenced`. Its dispatch handles names, constructions, temporaries, `new`, `delete` and
inherited constructors and descends into every child; it skips only unevaluated operands and lambda bodies, which
are instantiated as functions of their own. The 49 probe rows of non-dependent constructs in instantiated
templates found no expression it misses. The positions outside expressions are clause D3.

### 5.3 The fail-closed rule

`NotUsed` is returned only when all of these hold:

1. recording was on from the first token of the unit, including a PCH prefix (§6);
2. the entity has no record with an odr kind;
3. no derived clause applies (D1, D2, D3);
4. the entity is not in an `Unknown` class (a trivial destructor; an entity owned by a module image that has no
   records, §6);
5. the unit has no errors. With errors, an entity without a record is `Unknown(InvalidUnit)`: error recovery may
   drop the expression that held a use.

Nothing else can produce `NotUsed`. In particular a `REFERENCED` bit, a written-reference row or a pattern witness
never produces `Used` by itself except through D3, and never suppresses it.

### 5.4 Verification

`KILN_VERIFY_ODR_USES=1` (`ParseOptions::verify_odr_uses`) turns recording on and checks the finished unit. Each
fault is the error `drv_verify_odr_uses` with the entity, the location and the holder. As with
`KILN_VERIFY_WRITTEN_REFS`, every compile under a test runner inherits the variable, so a lane over
`tests/conformance`, `tests/codegen` and the libc++ gate runs it on the whole corpus. `-fkiln-dump-odr-uses`
always verifies.

- **V1, the definitions.** A closed visitor over every function body, mem-initializer list and variable
  initializer that is a definition of this unit: not a template pattern; instantiated and implicitly defined ones
  included. It skips the unevaluated operands of [expr.context], statically discarded branches, references sema
  marked as not an odr-use, and the operands the operand-role table (spec/ast.md §20.1) calls unevaluated. For
  every function or variable a node carries (a name, a callee, a constructor, the destructor of a bound temporary,
  the operator functions of `new` and `delete`, a conversion function, the functions of a range-based `for`, a
  coroutine or a structured binding, the shared initializer behind a default argument or default member
  initializer node), the answer must not be `NotUsed`. The visitor is the definition walk kiln_abi already has for
  the definition hash, with a second sink: its `match` over expression and statement kinds has no wildcard arm, so
  a new node kind does not compile until it is classified.
- **V2, the module.** When the compile lowers IR: every function or global variable the module declares without
  defining, and every definition emitted because it was used (`linkonce_odr`, internal, `available_externally`),
  must belong to an entity whose answer is not `NotUsed`. The hook is `Cg::get_fn`, the one function that creates
  an LLVM function for a declaration, and its counterpart for globals. The exemptions are a closed list: runtime
  and builtin library functions, guard variables, vtables, type information and VTTs (not entities of the
  contract; their function entries are D1), thunks (answered by their target), and definitions the emission query
  says are emitted whether used or not. V2 is the consumer's claim checked literally: if this unit's object file
  refers to a symbol, the contract must not say the entity is unused.
- **V3, the writer.** A lint in `cargo xtask lint`: `DeclFlags::USED` is written only in `Sema::mark_used_as`.

V1 finds a use the mark site missed that code generation would also find; V2 finds one that only code generation
knows (a call it synthesizes). Either finding is fixed at the mark site, never by an exemption.

## 6. Carry: PCH and modules

**PCH.** A prefix header is part of this unit's text, so a use in it is this unit's use, with no flag. The records
live on `Ast` next to the written-reference table and are saved in the snapshot with it. Instantiations the prefix
queued run at the end of the consuming unit and are recorded then. The snapshot identity gains a component
"odr-use records" (off, or the record version). A consumer that records and finds a snapshot made without records
does not use it: `-Wpch-snapshot-unused` (`odr-use records differ`) and replay of the header as text, which
records everything. A consumer that does not record accepts either.

**Modules and header units.** An odr-use in an imported unit **counts for the importing unit**, with kind
`Imported`, and the consumer can tell: `kinds` is `Imported` alone.

- Why it counts. kiln replays an image's use marks on import because the importer may have to act on them: a
  specialization an imported inline body uses is instantiated and emitted by the importer (spec/modules.md,
  "Definitions are not carried ... marked used again"). At the mark kiln cannot tell which replayed uses end in
  the importer's object file. Dropping them could miss one; counting them cannot.
- Why nothing is lost. The unit that built the image reports the same use as its own. Over the set of compiled
  units the union is unchanged, and the `Imported` bit gives the per-unit attribution to a consumer that wants it.
- A header unit is a header: a use in an inline function of an imported header unit is one every importer may
  carry, as with textual inclusion.

Stage 1 adds nothing to the image format. The derived clauses D1 and D2 read declarations and hold for imported
classes. D3 needs the pattern witnesses of an imported template definition, which stage 1 does not carry: an
entity owned by a module image answers `Unknown(NotRecorded)` instead of `NotUsed`. That is exact as a fail-closed
rule, because a template definition in an image can only name entities the image owns or imports. Stage 2 (§9
step 11) carries the pattern witnesses in the image, with the image's record version in its identity, and the
answer becomes `NotUsed`.

## 7. Cost

Recording is opt-in (`ParseOptions::odr_uses`, `-fkiln-odr-uses`), like the written-reference table. Off, the cost
is one branch on a field of `Ast` in `mark_used_as` and in the two pattern branches. On, a mark is one hash-map
insertion or update of a row of about 16 bytes (`loc`, `holder`, `pattern_loc`, `kinds`), plus the roll-up walk
for a specialization; a pattern witness is one more set insertion. The query is a lookup. The sets behind D2 (the
classes with a constructor or destructor definition, closed over their bases) and D3 (the pattern witnesses whose
unit was instantiated) are computed once per unit on the first query, linear in the classes and in the pattern
witnesses.

Measured with the prototype, debug build, `#include <bits/stdc++.h>` (libstdc++ 14) plus a small `main`,
`-std=c++20 -fsyntax-only`, lowest user time and lowest peak RSS of 7 to 13 runs per build on a shared host:

| build | user time | max RSS |
|---|---|---|
| reference tree | 13.12 s | 112.5 MB |
| prototype, recording off | 13.17 s | 114.3 MB |
| prototype, recording on | 13.25 s | 114.4 MB |

Run-to-run spread on that host (13.1 to 17.3 s and ±2 MB for the reference tree) is larger than any of the
differences. With recording on
the unit makes 47,481 marks into 14,280 rows and 4,227 pattern witnesses. Of its 44,696 function and variable
entities, 8,508 are used (6,840 by a recorded mark of their own, 950 through a specialization, 549 virtual, 27 by
an instantiated pattern, 142 by an untracked one), 770 are trivial destructors, and 35,418 are not used, 498 of
them with a pattern witness.

## 8. Tests

**Golden dumps.** `-fkiln-dump-odr-uses` prints, for each function and variable entity declared in the main file,
`odr-use <state> <kinds> "<entity key>" [witness <line>:<col> in "<holder key>"] [pattern <line>:<col>]`, in
declaration order, and is checked by a directive of the same shape as `written-refs:`. Tests live in
`tests/conformance/basic.def.odr/odr-use/`.

**Conformance matrix.** One file per row of the matrix, in two twins. The *used* twin contains the use; the
*clean* twin declares the same entities with the use removed or moved to where it is not an odr-use, and every
entity of the row answers `NotUsed`. Both twins run at `-fclang-compat=19` and `-fclang-compat=22` with the same
golden file: the answer is the standard's and must not depend on the level. The oracle column says what pins the
expected answer.

| # | clause | used twin | clean twin | oracle |
|---|---|---|---|---|
| M1 | /4 named function | call, address, reference binding, selected overload, ADL, rewritten `!=`, literal operator, contextual conversion | the same in `sizeof`, `decltype`, `noexcept`, `typeid` of a prvalue, a requires-expression; the overload not selected | clang |
| M2 | /5 variables | address, reference binding, non-constant read, class-type copy, mutable or volatile subobject, by-copy capture | constant read; reference usable in constant expressions; both arms of `?:`; member access; subscript; discarded-value on a constant | clang, and the standard for the discarded-value rows |
| M3 | /8 virtual | virtual not pure, never named; key function elsewhere | pure virtual with a virtual call or a pointer to member | standard |
| M4 | /8 class allocation | constructor defined; destructor defined; virtual destructor | class with the operators and no constructor or destructor definition | standard |
| M5 | /9 constructors and destructors | local, temporary, member, base, array, by-value argument, thrown, caught, static local, namespace-scope object, delegating and inherited constructor | prvalue initializer; constructor not selected; value-initialization through a trivial default constructor; `new` without `delete` | clang; `Unknown` for the trivial destructor |
| M6 | /9 assignment | implicitly defined assignment used | implicit assignment never defined | clang |
| M7 | `new` and `delete` | allocation, matching deallocation, array forms, destructor potentially invoked | the same in `sizeof` | clang |
| M8 | protocols | range-`for` members and ADL, structured-binding `get`, coroutine promise and awaiter functions, `cleanup` | a coroutine or range-`for` in a template never instantiated | clang |
| M9 | closures | call operator, conversion to function pointer, capture construction and destruction, the body of a lambda that is never called | generic lambda never called | clang |
| M10 | unevaluated in evaluated | `sizeof` in a constexpr function; unevaluated operand in a used default argument | (the rows are the clean ones) | clang |
| M11 | evaluated in unevaluated | lambda body in `decltype`; array bound in `sizeof`'s type-id; template argument in `decltype`; body instantiated to deduce a return type | function named only in `decltype` | clang |
| M12 | constant evaluation | constexpr initializer, `static_assert`, array bound, template argument, enumerator, bit-field width, `alignas`, `noexcept`-specifier, immediate invocation, `if consteval` | — | clang |
| M13 | discarded statements | — | `if constexpr (false)` outside a template; the discarded branch of an instantiation; a non-dependent condition in a template | clang |
| M14 | default arguments | call that omits the argument | never called; call that gives the argument | clang |
| M15 | default member initializers | implicit constructor; aggregate initialization that omits the member | never constructed; every constructor initializes the member; aggregate gives the member | clang (kiln's `USED` differs) |
| M16 | specializations | member of a specialization called; variable template address; explicit instantiation's body; local class of an instantiated function; generic lambda called | member never called; generic lambda never called; name in a failed substitution | clang, and `ViaSpecialization` on the pattern |
| M17 | patterns | — | non-dependent name in a template never instantiated: `NotUsed` with `pattern` | clang `referenced` |
| M18 | D3 | array bound, template argument of a local's type, `cleanup`, default template argument, `noexcept`-specifier, each in an instantiated template | the same templates never instantiated | standard |
| M19 | recursion | function named only by its body; mutual recursion | function defined and never named | standard |
| M20 | the pinned example | `H::test` called in an initializer | the example as written | clang |

**Carry.** `odr-use/pch-*.cpp`: a use in the prefix; a template in the prefix instantiated by the main file; the
same header as text gives the same golden file; a snapshot made without records is replayed. `odr-use/module-*.cpp`
and a header-unit pair: a use in the interface is `Imported` in the importer and plain in the interface unit; an
entity owned by an image without records is `Unknown`.

**Invariance.** With recording on and off, `-fdump-ast` (every `used` and `referenced` bit), diagnostics and IR
are byte-identical over `tests/conformance/basic.def.odr` and the existing `USED` cases
(`crates/kiln_parse/tests/odr_used`).

**Verification lanes.** `KILN_VERIFY_ODR_USES=1` over `tests/conformance` and `tests/codegen`, and the libc++
gate, with no fault.

## 9. Implementation plan

Steps 1 to 5 answer the pinned example and every row of §4 except D3 and the default member initializers; they
can land as one change. Steps 6, 7, 8 and 9 are independent of each other.

1. **Table, option, single writer.** `kiln_ast::odr_uses` (`OdrUses` on `Ast`, off by default, transient until
   step 9), `ParseOptions::odr_uses`, `-fkiln-odr-uses`. `Sema::mark_used_as`; `Sema::mark_used` and the three
   direct writers go through it. Lint V3.
2. **Kinds.** `mark_function_referenced` takes the kind through `mark_function_named` at the naming sites and
   defaults to `Implicit`; the variable path gives `Named`; the default-argument replay `DefaultArg`; the kinds of
   the ten `mark_used` callers as in §5.1; the record-only `Recursive` and `ConstEvalDefinition` sites.
3. **Holder.** The witness holder from `Sema::func`, from the variable whose initializer is being checked, or
   none, by the rule of spec/ast.md §18.15.
4. **Roll-up.** `ViaSpecialization` on the end of the `instantiated_from` chain.
5. **Query.** `Ast::odr_use` with D1, D2, `Unknown(TrivialDestructor)`, `Unknown(InvalidUnit)`; the dump flag and
   its test directive; matrix rows M1 to M14, M16, M19, M20.
6. **Pattern witnesses and D3.** The witness in the template branches of `mark_function_referenced` and
   `build_decl_ref`; for variables a record-only queue decided in `act_on_full_expr_in`; the unit (outermost
   enclosing function) and its instantiation record; `PatternInstantiated`, `PatternUnheld`. Rows M17, M18.
7. **Default member initializers.** The per-field list around the initializer check (the same bracket shape as
   `begin_default_arg_uses`), the consumed set in `Builder::default_init`, `DefaultMemberInit` and
   `UnconsumedDefault`. Row M15.
8. **Verification.** `KILN_VERIFY_ODR_USES`, V1 on the kiln_abi definition walk, V2 at `Cg::get_fn`, the lanes.
   Fix what they find at the mark site. Known before it runs: a default template argument that is used and an
   exception specification that is instantiated are not marked through `mark_shared_expr_referenced`
   (`default_template_arg_in`, `instantiate_exception_spec`); clang marks both, so this is a `USED` fix with its
   own cases in `crates/kiln_parse/tests/odr_used`.
9. **Carry.** Records in the PCH snapshot and the identity component; `Imported` at the image replay; the
   `Unknown(NotRecorded)` rule for image-owned entities; the carry tests.
10. **Spec and status.** §10; the list of §3.8 in `docs/status/deviations.md`.
11. **Later, by need.** More unit kinds for D3 (variable and default member initializers, default arguments,
    exception specifications, template-heads, class definitions), each replacing `PatternUnheld` by a tracked
    unit; pattern witnesses in the module image; the requires-clause operand (§12, question 4).

## 10. Spec text to write

- **spec/ast.md §29.6, "Is an entity odr-used by this unit (WP-5133)".** The entities, the answer type, the
  definition of `Used` (recorded marks, D1, D2, D3), the kinds, the template rules, the list of §3.8, the
  fail-closed rule, what the answer does not say. It refers to §18.15 for the holder and to §29.3-29.4 and the
  emission query for linkage and emission.
- **spec/sema.md §5.2, new subsection "Odr-use records (WP-5133)".** The single writer, the table of §5.1 as the
  normative list of mark sites and kinds, the record-only sites, pattern witnesses and units, the default member
  initializer rule, and the sentence that `USED` is unchanged by recording.
- **spec/pch.md**: the identity component and its row in the mismatch table. **spec/modules.md**: `Imported` and
  the image-owned rule. **spec/driver.md**: `-fkiln-odr-uses`, `-fkiln-dump-odr-uses`, `KILN_VERIFY_ODR_USES`,
  `drv_verify_odr_uses`.

## 11. Alternatives not taken

- **Answer with `DeclFlags::USED`.** Wrong in both directions (§2): it would call a virtual function that nothing
  names unused, and a function named by an unconsumed default member initializer used.
- **Change `USED` to the standard's notion.** `USED` is clang's bit by contract; warnings, the used-but-undefined
  inventory and the clang-exact dumps depend on it.
- **Tag written-reference rows with their evaluation context.** That table is syntactic. Implicit uses have no
  row, and the context where a name is written is not the context of its use: a default argument is written once
  and used per call, a pattern is written once and used per instantiation.
- **Derive the answer at the query by walking the finished AST.** Linear in every body of the unit at the first
  query, it reads back every definition of a PCH snapshot, and it cannot see uses whose definitions the unit does
  not keep. It is the right verifier (V1) and the wrong source.
- **Derive it from the emitted module.** Needs lowering, which a syntax-only client does not do, and answers what
  was emitted, not what was used. It is the second verifier (V2).
- **Keep every use.** One row per mark instead of one per entity is about three times the rows on the measured
  unit and nothing the question needs. The site can feed a full list later under its own option.

## 12. Open questions

1. **Untracked D3 units.** Until step 11, an entity named in a template-head, a class-scope constant expression
   or an initializer of a template is `Used` whether or not that template is instantiated: 142 entities on the
   measured unit, 140 of them static data member constants. Is that precision needed before step 11?
2. **Trivial destructors.** `Unknown` now. The alternative is a derived clause (used when the unit destroys an
   object of the class), which needs a mark per object of class type.
3. **Imported uses.** They count, flagged. A consumer that never wants them could be given a query option instead
   of filtering on `kinds`.
4. **Requires-clause operands.** The standard and clang 22 do not treat the operand as a use; clang 19 and kiln at
   both levels mark it. Entering an unevaluated context there at level 22 is a `USED` change with its own
   decision; the contract over-approximates until then.
5. **`x;` on a variable that is not a constant.** The discarded-value bullet covers it; kiln and clang mark it.
   Left as an over-approximation.
6. **Recursion.** A function named only by its own body is `Used` with kind `Recursive`, as the standard says. A
   consumer that moves the whole definition can treat `kinds == {Recursive}` as unused.
7. **Structured bindings** are outside the contract. They can be added as entities with the mark kiln already
   makes when one is named.
8. **One witness.** The first use only. Attribution of every use to its file would be the full-list mode of §11.
