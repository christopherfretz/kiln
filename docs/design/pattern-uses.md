# Dependent uses that no instantiation resolves (WP-4518, WP-4520)

Status: design, no code. WP-4518 is settled by this document. Dependent uses
set `USED` after instantiation. The "pattern uses" report (section 2 onward)
is deferred as WP-4520.
Probes: 49 member rows checked with clang++-19 and clang++-22 `-Xclang -ast-dump` against kiln `-fdump-ast`; all three agree on every row.

## 1. Semantics

**Standard.** A template pattern odr-uses nothing. [basic.def.odr] applies to
potentially-evaluated expressions of a function that is itself defined, and a
templated function's definition exists only as an instantiation
([temp.inst]/5, /11: a member function, default argument, default member
initializer, `noexcept` operand or static data member initializer is
instantiated only when needed; [temp.spec]). So `t.m()`, `T::f()`,
`this->g()` through a dependent base, `x.template h<U>()`, `adl(t)`, `t + t`,
`T local;` name no entity until substituted. An uninstantiated pattern
produces no code and no undefined symbol.

**clang (19 and 22 agree on every row; kiln at main agrees on every row).**

| shape in the TU | bit on the member of `C` |
|---|---|
| dependent name in a never-instantiated pattern (`t.m()`, `T::s()`, `adl(t)`, `t + t`, `int i = t`, `T local`) | none |
| `this->m()` in `D<T> : C, T`, `D<C>` named but not completed | none |
| non-dependent name in a never-instantiated pattern (`c.m()`, unqualified `m()` found in a non-dependent base, `~C` of a local `C x(t)`) | `referenced`, not `used` |
| known class, dependent arguments (`c.over(t)`, `C::sover(t)`, `C x(t)` constructors, `c - t`) | **none** (not even `referenced`) |
| member function of an instantiated class, body never needed (`W<C>::f`), partial specialization never chosen | none |
| discarded `if constexpr` branch of an instantiation; unevaluated operand (`sizeof`, `noexcept(...)`, requires-expression); default argument never used; variable template named only in `sizeof` | none or `referenced` |
| instantiated body (call, explicit instantiation definition, virtual member via the vtable, generic lambda that is called, local class of an instantiated function, default member initializer used by aggregate init, `auto` return type deduced inside `decltype`) | `used` |
| non-template inline function never called | `used` |
| inline member of an `extern template` class, called | `used` (clang instantiates the inline body) |
| out-of-class member of an `extern template` class, called | `used` on the member's declaration. Uses solely in its body belong to the TU with the explicit instantiation definition. |

The candidate-set row leaves no `REFERENCED` bit, so that bit cannot
cover all possible dependent uses. The full `USED` contract in
spec/sema.md §5.2 also covers concrete uses needed for constant
evaluation, including non-dependent constexpr defaulted special members.

**What downstream refactoring tooling needs.** Its question is a link
question. Two readings:

- *Closed world* (every TU that will be linked is compiled and read): the
  union of `USED` over those TUs is already sound. A dependent use that no TU
  instantiates is in no object file. A use another TU instantiates is `USED`
  in that TU. No extra report is needed, and "not used" for the unresolved
  dependent access is the right answer.
- *Open world* (owned headers are consumed by TUs that are not compiled:
  another configuration, tests that are not built, a later user): a later TU
  may instantiate the pattern with `T = C`, and then needs `C::m`. `USED`
  cannot answer this and must not be bent to: any answer here is a may-use,
  by name, and making `USED` over-approximate would break the clang-identical
  contract, the WP-4517 list and `-Wundefined-internal`.

Three limits to state in the contract even for the closed world: (a) `USED`
is TU-wide and has no attribution to the header that caused it; (b) a PCH or
module interface is not a final state, since body instantiations it queued
run at the end of the importing TU (spec/modules.md "Definitions are not
carried ... marked used again"), so the bit is read at the end of a real
compile; (c) the out-of-class `extern template` row: the need sits in the TU
with the explicit instantiation definition.

## 2. Recommendation

**Keep dependent `USED` marking tied to instantiation and matched to clang.
Add a separate, opt-in, explicitly over-approximate report: *pattern uses*.**
The report covers dependent names that no instantiation resolves.

### Data shape

Computed on demand by a read-only walk of retained pattern ASTs. No sema
state is added, nothing is recorded during normal compiles.

A *pattern* is a templated definition: a function template or member function
of a class template or partial specialization (body, mem-initializers), a
generic lambda's call operator, a default argument or default member
initializer of a templated entity, a variable template or static data member
initializer. Key: the pattern's first declaration (`DeclId`; in dumps its
qualified name and location). Patterns are listed in declaration order,
entries in source order, duplicates dropped keeping the first location.

Entries are for potentially-evaluated sub-expressions only (operands of
`sizeof`, `decltype`, `noexcept`, `typeid` of non-polymorphic form and
requires-expressions are skipped). Both branches of a value-dependent
`if constexpr` are included. Entities are functions and variables;
non-static data members are not listed (nothing to link).

| tier | when | payload |
|---|---|---|
| `R` resolved | the pattern names a non-dependent entity (`c.m()`, `&C::m`, `C x;` constructor and destructor, base and member destructors of a non-dependent subobject) | first declaration, loc |
| `S` candidate set | lookup done, overload resolution deferred (`c.over(t)`, `C::sover(t)`, `C x(t)`, `C(t)`, `new C(t)`, unqualified call with dependent arguments: the set ordinary lookup found) | every candidate's first declaration, loc |
| `N` name only | lookup deferred: `t.m()`, `p->m()`, `T::f`, `this->g()` and `Base<T>::g()` with a dependent base, `x.template h<U>()`, ADL-capable call `f(t)`, operator on a dependent operand | name (identifier, operator kind, literal suffix), form (`member`, `qualified`, `adl-call`, `operator`), `template` flag, call arity if a call, loc |
| `I` implicit | an operation on a dependent type with no written name | one bitset per pattern: default-construct, copy/move, destroy, convert (incl. contextual `bool`), `new`/`delete`, range-for (`begin`/`end`), structured binding (`get`), coroutine protocol |

An `adl-call` and an operator yield both an `S` entry (what ordinary lookup
found) and an `N` entry (what ADL or member lookup may add; hidden friends
match here).

### Query and soundness rule

`may_use(X)` for a function or variable `X` returns the patterns where: `X`
is in an `R` or `S` entry; or an `N` entry has `X`'s name and a compatible
form (a `template` entry matches only templates; an operator entry also
matches its [over.match.oper] rewrites, `!=` to `operator==`, relational to
`operator<=>`); or `X` is a constructor, destructor, assignment operator,
conversion function, `begin`/`end`/`get`, `operator new`/`delete` or a
promise/awaiter member and the pattern's `I` bitset has the matching bit.
The answer is `No` only when none applies. It never looks at template
arguments, so it holds for any future instantiation.

Honest limit: tier `I` is coarse. Nearly every pattern destroys or copies a
`T`, so in the open world a class's special members are may-used by almost
any pattern it could be an argument of. The consumer should answer special
members from the closed-world `USED` union, or keep such classes in place.
Trial instantiation of the uninstantiated members of existing
specializations (a counterfactual query) would sharpen this for
`Vec<C>::push_back`-like cases but can hard-error on members that are
legitimately ill-formed for `T`, is costly, and is still closed-world. Not
proposed.

### Interaction with WP-4517

The WP-4517 list stays exact: `USED` and not defined, nothing from this
report is merged in. Pattern uses is a second list with its own flag and API.
`R` and `S` entries carry `defined_in_tu` from the same predicate WP-4517
uses (`entity_defined`), so a consumer filters both lists alike. Sound
open-world set = WP-4517 list plus `may_use` hits that are not defined.

### Cost

Off by default: zero. On: one walk over the requested pattern bodies, no
lookup, no instantiation, no allocation beyond the output. The API is per
pattern (`pattern_uses(decl)`) plus `may_use(X)`, which builds a name index
once over the patterns in scope. Scope defaults to patterns outside system
headers (a path-prefix filter may narrow it), so a `<bits/stdc++.h>` TU
walks only user patterns; `all` is available and is linear in the pattern
AST size. Dump flag (`-fdump-pattern-uses[=all]`) for tests and scripts.

### PCH and modules

Nothing new is serialized. Pattern bodies are already carried (they must be
instantiable in the importer), so the walk runs the same on an imported
pattern, and ownership is by the pattern's source location. With the
snapshot PCH a walk faults in the bodies it visits, which is why the default
scope is not `all`. `USED`/`REFERENCED` carriage is unchanged (kind-18
records, `fsuses`): the importer re-marks and queues instantiations, and
final `USED` is read at the end of the importing TU.

## 3. Conformance test shapes

`USED` contract (each vs clang 19 and 22 `used`, both compats):

1. Never-instantiated pattern with `t.m()`, `T::s()`, `adl(t)`, `t + t`,
   `T local`: no bit; with `c.m()`: `referenced` only; with `c.over(t)`,
   `C x(t)`: no bit.
2. Same pattern instantiated: `used` on exactly the selected members.
3. Class instantiated, member body not (`W<C> w; w.k();`): the member that `f`
   names stays unused; partial specialization not chosen stays unused.
4. `D<T> : C, T` with `this->m()`: unused when `D<C>` is only named, `used`
   after `D<C>().g()`.
5. Discarded `if constexpr` branch, `sizeof`/`noexcept`/requires operands,
   unused default argument: not `used`; `auto` return type deduced inside
   `decltype`: `used`.
6. `extern template`: inline member called `used`, out-of-class member not;
   explicit instantiation definition marks every member's uses.
7. Virtual member of an implicitly instantiated class (vtable), generic
   lambda called and uncalled, local class in an instantiated function.
8. PCH and module variants of 2 and 3: template in the PCH/interface,
   instantiation in the importer; `used` at the end of the importer equals
   the textual-include result.

Pattern uses (dump golden files):

9. One pattern with one entry per tier and form; order and deduplication.
10. `adl-call` and operator yield `S` plus `N`; `==`/`<=>` rewrite matching
    in `may_use`.
11. Unevaluated operands skipped; both `if constexpr` branches listed.
12. `may_use` is `No` for a member whose name appears in no owned pattern,
    and stays non-`No` when the pattern is instantiated with another type.
13. System-header patterns absent by default, present with `=all`; flag off
    leaves `-fdump-ast` and diagnostics byte-identical.
14. PCH/module: the report for an imported pattern equals the report from
    the textual include.
