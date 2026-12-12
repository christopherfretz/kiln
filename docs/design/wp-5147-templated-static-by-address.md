# Design: template arguments that designate a templated entity (WP-5147)

Status: design with a prototype. `wp-5147-probes/probe.diff` (against
`1d10df359`) holds the prototype, the script of the route matrix and
the three tests it generates. Everything marked *measured* was run on
the prototype; everything marked *to verify* is left to the
implementation.

```cpp
template <int *> struct X { static int *get(); };
template <class T> int *f() { static int s; return X<&s>::get(); }
int *a = f<int>(), *b = f<long>();
```

`f<int>` and `f<long>` each have their own `s` ([temp.inst]), so they
name two specializations of `X`: `X<&f<int>()::s>` and
`X<&f<long>()::s>`. A template argument that designates a *templated
entity* ([temp.pre]/8: a local static of a function template, a static
data member or member function of a class template, anything declared
in a templated entity) is a different argument in every specialization
of the enclosing template. Kiln on `main` resolves `X<&s>` once, in the
definition, to a specialization keyed by the *pattern's* `s`, and every
instantiation shares it.

## 1. Summary

- **One verdict, taken where the argument is converted.** A non-type
  argument is by-address when its *converted value* designates a
  templated entity: a pointer or reference to (a subobject of) one, a
  pointer to a templated member, or a class or array value holding one
  of those. `Sema::convert_nttp_arg` is the only place that produces a
  converted value, so the test sits at its exit (§4.2). A by-address
  argument is not a value: it stays an expression, dependent, and the
  template-id it belongs to is dependent ([temp.dep.temp]/3).
- **Nothing predicts the parameter.** The verdict is read off the
  result of the conversion that already runs, so it is right for every
  parameter type the conversion handles (reference, pointer,
  `auto`, `decltype(auto)`, a type named by an earlier argument, a class
  type, a pack) and for every argument form that evaluates to such a
  value (`s`, `arr`, `p` with `constexpr int *p = arr`, `id(arr)`,
  `S{arr}`, `arr + 1`, `st.b`). No route can disagree with the
  conversion, because no route decides.
- **Two supporting rules.** (A) `&e` designating a templated entity is
  value-dependent ([temp.dep.constexpr]/5), which the non-template
  constant expressions need (§4.1). (C) Substitution rebuilds an
  expression argument that names a template-local declaration even when
  it is not dependent, so a template-id whose template was unknown in
  the definition (`T::template RR<s>`, `TT<s>`) converts the
  specialization's entity (§4.4).
- **Function template-ids** convert their explicit arguments only when
  a template is chosen, too late to make the expression dependent. The
  same conversion is therefore run once more, earlier, at the points
  where the overload set of a template-id is formed (§4.5). A point that
  is missed fails loudly (§5), never by sharing.
- **Route matrix** (§7; 267 rows, clang 19 and 22 as the oracle):
  `main` 31, operand marking (`46a6b2871`) 226, formation-time
  prediction (`1d10df359`) 216, prototype 266. The one row left is a
  separate, older gap (§9.1).

## 2. Root cause

Types carry no local dependence. `ExprDeps::LOCAL` marks an expression
that names a template-local declaration and must be rebuilt at
instantiation; `TypeFlags` has no such bit, and `deps_type_flags` drops
`LOCAL`. Two consequences, both *read* in the tree:

1. A template-id formed in a definition from arguments that are not
   value-dependent is converted there (`Sema::check_template_arg` →
   `convert_nttp_arg`) against the pattern's entity, and names a
   specialization keyed by it. The resulting type is not dependent, so
   `Substituter::ty_with_use` returns it unchanged in every
   instantiation.
2. `Substituter::template_arg` returns an argument unchanged unless its
   type flags are dependent, so even inside a dependent template-id an
   argument with only `LOCAL` dependence keeps naming the pattern's
   declaration.

## 3. What the oracle does, and where kiln differs

clang converts every argument that is not value-dependent in the
definition. The converted argument is a `Declaration` when it is the
address of, or a reference to, a complete object or function (also the
decayed first element of an array), and a `Declaration` is dependent
when its declaration's context is. A dependent converted argument makes
the template-id dependent, and the instantiation converts again. `&e`
is value-dependent by [temp.dep.constexpr]/5, so `X<&s>` never reaches
the conversion in the definition.

Three places where clang shares one specialization among all
instantiations, each a consequence of *its* representation, not of the
standard, and each decided the other way in kiln:

| Form | clang 19/22 | kiln |
|---|---|---|
| a subobject by reference, `R<arr[1]>`, `R<st.b>` | one (a structural value is never dependent) | per instantiation |
| pointer arithmetic or a class value holding a decayed array, `P<arr + 1>`, `XS<S{arr}>` | one | per instantiation |
| an explicit argument of a function template naming a local static (or a `const` static member initialized in its class) without `&`, `f<s>()` with `template <int &> void f()` | one; on some of these clang 19 and 22 crash or report "cannot compile this l-value expression yet" | per instantiation |

In each, the shared specialization refers to an object of the template
*definition*, which is never emitted. The rule "the converted value
designates a templated entity" covers all three with the test that
covers the ones clang gets right; they are not special cases in kiln.

## 4. The mechanism

### 4.1 Rule A: `&e` is value-dependent ([temp.dep.constexpr]/5)

Kept as on the branch: `AstBuilder::unary` gives `&e` value- and
instantiation-dependence when `designates_templated_static(e)`. It is
needed for constant expressions that are not template arguments (an
array bound `int n[&s ? 1 : 2]`, a `static_assert`, a warning that must
be issued once per specialization), and it makes `X<&s>` dependent
before any conversion.

The address the conversion builds itself (`convert_ref_nttp_arg`'s
internal `&c` for a reference parameter) is not such an expression: it
keeps the branch's `clear_value_dependent`, so the conversion evaluates
it and Rule B sees the value.

### 4.2 Rule B: the converted value decides

At the single exit of `Sema::convert_nttp_arg` (it wraps
`convert_nttp_arg_inner`, whose three paths, class, reference and
scalar, all return `TemplateArg::value`):

```rust
if let Ok(a) = r
    && let ArgView::Value { value, .. } = a.view()
    && self.const_designates_templated(value)
{
    return Ok(self.builder().template_arg_by_address(e));
}
```

`const_designates_templated(v)`: for a scalar, `Scalar::Pointer` with
base `PtrBase::Decl(d)` or `PtrBase::Function(d)`, or
`Scalar::MemberPtr { member: d }`, where `d` has
`DeclFlags::DEPENDENT_CTX`; for an aggregate, any of its `relocs`. This
is clang's "a `Declaration` whose context is dependent", extended to
every value that holds an address, which is what makes subobjects and
class values per instantiation with no extra rule. O(1) for a scalar,
O(relocations) for a class value; a value without an address (every
integer, enumerator, `nullptr`, floating value) answers `false` after
one match.

Properties that follow by construction:

- **The conversion still runs in the definition.** Its diagnostics are
  issued there, as clang's are: a `thread_local`, an automatic variable,
  a temporary, a type mismatch (`R<s>` with `static long s`) are errors
  in the uninstantiated template.
- **A by-value use is never deferred.** `V<cs>` with `template <int>`
  and `static const int cs = 1` converts to the integer `1`: the value
  holds no address. The same `cs` for `template <const int &>` converts
  to a reference to `cs` and is by-address. The argument's syntax is the
  same; only the conversion can tell.
- **No specialization is keyed by a pattern entity,** so nothing refers
  to one at link time (§6.3).
- **The verdict cannot go stale.** It is recomputed by every conversion
  from the value in hand. After substitution the argument designates
  the specialization's entity, whose declaration is not in a dependent
  context, and the same code returns the value.

`template_arg_by_address(e)` (kept from the branch) marks `e`
value-dependent and gives the argument a dependent profile (§4.6). It
is the only writer of that mark.

### 4.3 Consumers of a conversion that turned dependent

A template-id whose written arguments were not dependent can now come
back from `check_template_args` with a dependent converted list. Each
kind of template takes its existing dependent path:

| Template-id | Was | With a by-address verdict |
|---|---|---|
| class template | `class_template_type` → `get_class_spec` | `dependent_class_spec_type(name, tmpl, args, Some(converted), loc)` |
| alias template | `alias_template_type_with_availability` computes dependence from the converted list | unchanged: already right |
| variable template | `get_var_spec` | the dependent `UnresolvedLookupExpr` the arm already builds for dependent arguments |
| concept-id | `build_concept_id` | unchanged: a dependent converted list is not checked for satisfaction (*measured*: rows `type.concept_id.R`, `type.constrained_fn.R`) |
| unknown template (`TT<s>`, `T::template RR<s>`) | kept as written, no conversion | unchanged; Rule C makes the instantiation right |

The prototype signals the class and variable cases through a transient
flag and lets `Sema::template_id` form the template-id a second time
with the marked arguments. That converts twice. The implementation
should not: `class_template_type` and the variable arm have the
converted list in hand and can branch on it (§11, step 4). The direct
callers of `get_class_spec` and `get_var_spec` outside `template_id`
(explicit specializations and instantiations, module images, a member
variable template-id) either cannot name a templated entity or already
pass dependent lists on purpose (an in-class explicit specialization
`template <> struct T<Y>` of a member template); the branch must
therefore key on "this conversion returned a by-address argument", not
on "the converted list is dependent".

### 4.4 Rule C: substitution rebuilds a local argument

`Substituter::template_arg`, in its early exit for an argument that is
not dependent:

```rust
match a.view() {
    ArgView::Expr { expr, .. } if self.needs_rebuild(expr) => {
        return self.expr_template_arg(expr);
    }
    ArgView::Profile(p) => { /* the same for its first expression */ }
    _ => {}
}
```

`needs_rebuild` already includes `ExprDeps::LOCAL`; this is the rule
bodies follow, applied to arguments. It is what makes the routes with
no conversion in the definition right: in `T::template RR<s>` the
argument `s` reaches the instantiation naming the specialization's `s`,
`RR` resolves, and the ordinary conversion produces the value. It also
closes consequence 2 of §2 for every other dependent template-id that
carries a local, by-value or not.

### 4.5 Function template-ids

`f<s>` names an overload set; its explicit arguments are converted per
candidate inside deduction ([temp.deduct]), when the enclosing
expression has already been built as not dependent. The verdict is
needed when the set is formed. `Sema::by_address_fn_args(decls, list)`
does that:

1. Filter, O(arguments): some argument is an expression that is not
   value-dependent, not type-dependent, and has `LOCAL` or
   `INSTANTIATION` dependence (it names a templated entity at all).
   Almost every template-id stops here.
2. For each function (or variable) template of the set, convert the
   explicit arguments against its parameters in order, as deduction
   does, with diagnostics trapped. Rule B marks what it finds.
3. Arguments that came back marked get their dependent profile; the
   list is dependent and so is the `UnresolvedLookupExpr` or dependent
   member access built over it.

Any template of the set suffices: the argument is by-address if it is
for *some* candidate. That is deliberately not order-sensitive
(*measured*: rows `mach.overloaded_fn*`; the formation-time prediction
of `1d10df359` shared when a type-parameter overload was declared
first).

The set is formed in four places, and each calls the function:

| Point | Where |
|---|---|
| the template-id is parsed | `template_id`, `DeclKind::FunctionTemplate` arm |
| lookup widens it to the whole overload set | `widen_function_template_id_with_found` |
| a member template-id `o.f<s>`, `o.template f<s>`, implicit `this` | `act_on_member_template_args` |
| argument-dependent lookup completes it at the call ([temp.names]/3) | `act_on_call`, before the callee is resolved (prototype: `by_address_adl_callee`; better inside `resolve_unresolved_call_inner`, where the lookup already runs) |

This is the one part of the design that is a list of points and not a
single exit. It is bounded by what can form an overload set with
explicit template arguments, and §5 states what happens if the list is
incomplete.

### 4.6 Profile identity

`template_arg_by_address` marks an expression value-dependent whose
structural profile may already be interned as not dependent (the same
`cs` used by value a line earlier), and every expression built over it
later inherits the mark (the substituted alias parameter
`SubstNonTypeTemplateParmExpr(s)`, `&r` in an alias body). The profile
table records dependence once per profile, so the two must not share
one. Rule, in `Ast::profile_expr_with`: when the profile found for the
words has the other dependence than the expression, the profile is the
one for the same words after `BY_ADDRESS`. A profile is thereby keyed
by (words, dependent or not), `template_arg_expr` is right for every
expression that inherits the mark, and `profile_expr_by_address` is no
longer a separate entry point. Without this the alias routes form a
"non-dependent" specialization of the aliased template whose argument
is an unconverted expression (*measured*: all `*.alias.*` rows shared).

## 5. Invariants

**I1.** A specialization that is not itself a templated entity has
only values as non-type arguments, and none of them designates a
templated entity (`const_designates_templated` is false for each).

**I2.** No emitted body contains a dependent expression.

**I3.** A template argument designating a templated entity, written in
template `P`, designates in every specialization `S` of `P` the entity
of `S`.

How each is checked:

- I1 is assertable where specializations are created
  (`get_class_spec`, `find_or_create_var_spec`, `get_function_spec`):
  one call of the O(1) test per non-type argument. The exception in its
  wording is the explicit specialization of a member template declared
  inside a class template, whose arguments may be dependent. The
  mangler is a second witness: no mangled name contains an entity of a
  template definition (`_ZZ1fvE1s` for the example; an instantiation's
  is `_ZZ1fIiEPivE1s`). The matrix script reports such a symbol as
  `SHARED`.
- I2 is already an internal error in codegen
  (`kiln_codegen/src/expr.rs`, "dependent or erroneous, never in an
  emitted body").
- I3 is what the matrix measures: per row, two instantiations of the
  enclosing template must name two specializations, with clang's
  symbols.

**Failure mode of a missed route.** Because Rule B is in the
conversion, a function template-id that reaches deduction without
having passed §4.5 gets a by-address argument back in the explicit
argument step and produces a specialization with a dependent argument:
I1 and then I2 fail with an internal error. *Measured*: before the
argument-dependent lookup point was added, rows `mach.adl_only_fn.*`
were an internal error, not shared objects. A hole in the list of §4.5
is a crash with a reproducer, not wrong code. The deduction step should
turn this into its own internal error naming the template-id (§11, step 6).

## 6. Interactions

### 6.1 Const statics, `constexpr`, subobjects

The rows that operand marking rejected or shared are decided by the
value: `RC<cs>` (a `const int &` to a templated `const` static:
by-address), `V<cs>` (the same expression by value: the integer),
`R<arr[1]>`, `R<st.b>`, `RC<st.b>` (subobjects: by-address, kiln's
decision), `R<rr>` with `static constexpr int &rr = s` or
`static int &rr = s`, `P<p>` with `static constexpr int *p = arr`,
`P<id(arr)>`, `XS<S{arr}>`. None needs a rule of its own.

A `const` static data member with no initializer in the class
(`template <class T> const int C<T>::cs = 1;`, used as `V<cs>`) is
value-dependent by [temp.dep.constexpr]/2 and kiln does not implement
that: it is rejected on `main` and on every revision (§9.1). It is not
part of this design.

### 6.2 Diagnostics in the definition

The conversion runs before the verdict, so everything it diagnoses is
diagnosed in the definition, once. Warnings that the *instantiation's*
conversion issues are issued per instantiation, as for any dependent
argument. The prototype's second formation (§4.3) converts twice in the
definition; no duplicate was observed in the corpus, but the
implementation removes the second conversion.

### 6.3 `-Wundefined-internal` and emission

On `main` the shared specialization keeps a reference to the pattern's
entity, which is never defined: a spurious `-Wundefined-internal` for a
templated function, an undefined symbol for an object. With I1 no such
reference exists. The branch's test
`address-of-templated-static-undefined-internal.cpp` passes on the
prototype (*measured*).

### 6.4 The odr-use contract (`kiln_sema/src/odr_uses.rs` on `main`)

The definition-time conversion names the pattern's entity exactly as
any other expression in the definition does. Each instantiation
converts its own argument and records the use of the specialization's
entity through the single writer, which also records
`ViaSpecialization` on the pattern chain. On `main` the instantiation
did not convert, so the specialization's entity had no record from this
use. `note_template_arg_use` (the replay list for arguments converted
only in the definition) is unaffected: it records only functions
outside a dependent context, which never get a by-address verdict.
*To verify* after merging `main` into the branch: the odr-use dump of
`template <class T> void *c() { static int s; return P<&s>::sink(); }`
has one named use of `c<int>()::s` in `c<int>` and none of the
pattern's `s` from an instantiation.

### 6.5 PCH and modules

A by-address argument is an ordinary dependent expression argument with
a profile; its words start with `BY_ADDRESS`, a word like any other.
Nothing new is carried. The branch's PCH and module tests
(`template_local_static_type_arg_pch.cpp`, `..._module.cpp`) pass on
the prototype (*measured*). The value-dependent mark is a bit of the
expression node and is carried with it.

### 6.6 Declaration matching

A type that was not dependent in a definition now is. In-class
`R<s> *c();` and the out-of-class `R<C<T>::s> *C<T>::c()` still match,
as do `P<&s>` and `P<&C<T>::s>` (*measured*: row
`mach.declaration_matching.R`). By-value template-ids are untouched
(`ctl.value.declaration_matching`, `ctl.value.same_type_in_definition`).

### 6.7 Cost

| Added work | Where | Cost |
|---|---|---|
| `const_designates_templated` | every successful non-type conversion | one match on the value; a walk of the relocations for a class value |
| the filter of `by_address_fn_args` | every function template-id with explicit arguments, at the points of §4.5 | O(arguments), reads `ExprDeps` |
| the trial conversion | only when the filter passes: an explicit argument that is not value-dependent and names a templated entity | the conversion deduction would run anyway, once more per candidate template |
| Rule C | every non-dependent expression argument inside a dependent template-id | one `ExprDeps` test; a rebuild only for a local |
| profile keying | every `profile_expr` | one flag comparison |

*Measured* on the prototype, a debug build, against `1d10df359`:

- `<bits/stdc++.h>` (C++23, syntax only): 5191 function template-ids
  with explicit arguments reach the filter, 2 pass it and run a trial
  conversion. A translation unit using containers, `<regex>`,
  `<format>`, ranges pipelines and deep recursive class templates: 4570
  and 2.
- The same translation unit, five alternating runs each: user time
  13.7 to 16.9 s without and 13.2 to 18.5 s with the mechanism (minimum
  13.73 against 13.17, median 15.32 against 14.99), peak memory 117 to
  120 MB for both. No difference outside the noise of the machine.
- The corpus (11552 tests: conformance, codegen, mangling, stress,
  layout, debug information, extents, differential) passes unchanged.

The trial conversion is the only part that is not a constant per
template-id, and it runs only for an argument that names a templated
entity without being value-dependent, which headers almost never
write. A release-build measurement on a template-heavy benchmark is
*to verify* with the implementation; nothing here predicts a cost.

## 7. Route matrix

One translation unit per row. The enclosing template is instantiated
twice (`<int>`, `<long>`); the row passes when kiln declares the same
`sink` specializations as clang 22 (clang 19 agrees on every row), or,
for a row that is kiln's own decision (§3), one per instantiation with
no symbol naming an entity of the definition. Negative rows pass when
the compiler rejects. Eight of the rows that are kiln's decision are
function rows neither clang version compiles (§3).

**Columns** (the template named × its parameter and the argument):

| | `int &` `s` | `const int &` `cs` | `int *` `&s` | `int *` `arr` | `auto` `&s` | `auto` `arr` | `auto &` `s` | `decltype(auto)` `(s)` | `decltype(auto)` `arr` | `int &...` `s, s2` | `auto...` `&s, arr` |
|---|---|---|---|---|---|---|---|---|---|---|---|
| class template | × | × | × | × | × | × | × | × | × | × | × |
| alias template | × | × | × | × | × | × | × | × | × | × | × |
| variable template | × | × | × | × | × | × | × | × | × | × | × |
| function template | × | × | × | × | × | × | × | × | × | × | × |

**Rows** (how the argument reaches the template-id):

| Family | Rows | What varies |
|---|---|---|
| `local` | 44 | a local static of a function template; the full grid |
| `member` | 47 | a static data member of a class template, named unqualified, `C::s`, `C<T>::s`, `&C::s`; the full grid |
| `member_inclass` | 4 | a `const` static data member initialized in the class |
| `depname` | 44 | a dependent member template `M::template X<...>`; the full grid |
| `ttp` | 22 | a template template parameter bound to a class or an alias template; all eleven argument forms |
| `nest` | 12 | generic and plain lambdas, a lambda in a lambda, local classes (member function, base, default member initializer, own static), member templates |
| `type` | 14 | `typedef`, `using`, `decltype`, `sizeof`, a trailing return type, a type argument, a requires-expression, a concept-id, a constrained function, an array bound, `new` |
| `mach` | 33 | partial specialization (class and variable) and deduction from one, a later default argument, a parameter type named by an earlier argument, a mixed dependent argument list, CTAD, deduction from a call, explicit arguments on member, static member, operator, overloaded (both orders) and ADL-only calls, the address of a function template-id, implicit-`this` and base-class member calls, alias of alias, alias with a template template parameter, alias taking the address, pack expansions, a template template parameter substituted before the enclosing template, out-of-line declaration matching |
| `arg` | 31 | what the argument is: `constexpr` pointer and reference variables, a reference variable, subobjects by reference and by address, pointer arithmetic, class values, through a `constexpr` call, parentheses, a block-scope `extern`, a namespace-scope object (control), `thread_local` (negative), static and non-static member functions, functions of a local class |
| `ctl` | 15 | by-value controls (one specialization for all instantiations: `constexpr` and `const` locals for `int`, `auto`, `decltype(auto)`, through an alias; the type is the same type inside the definition), and the negative rows: not a constant, wrong type, a temporary, an automatic variable, each also in an uninstantiated template |
| `gap` | 1 | §9.1 |

**Results** (rows passing):

| Family | Rows | `main` `9efb3e35a` | operand marking `46a6b2871` | formation-time prediction `1d10df359` | prototype |
|---|---|---|---|---|---|
| `local` | 44 | 0 | 40 | 43 | 44 |
| `member` | 47 | 0 | 43 | 46 | 47 |
| `member_inclass` | 4 | 0 | 0 | 4 | 4 |
| `depname` | 44 | 0 | 40 | 8 | 44 |
| `ttp` | 22 | 0 | 20 | 22 | 22 |
| `nest` | 12 | 0 | 10 | 12 | 12 |
| `type` | 14 | 0 | 13 | 14 | 14 |
| `mach` | 33 | 2 | 25 | 26 | 33 |
| `arg` | 31 | 14 | 21 | 26 | 31 |
| `ctl` | 15 | 15 | 14 | 15 | 15 |
| `gap` | 1 | 0 | 0 | 0 | 0 |
| **all** | **267** | **31** | **226** | **216** | **266** |

What fails where:

- `main`: shares in every by-address row (234), one internal error
  (`mach.base_member_call.R`).
- Operand marking: rejects every `const int &` row and the reference
  rows whose argument is not a plain name (34: `RC<cs>` through every
  route, `R<rr>`, `R<arr[1]>`, `R<st.b>`); shares the five rows whose
  value reaches the entity without naming it by address
  (`P<p>`, `P<id(arr)>`, `P<arr + 1>`, `AV<arr + 1>`, `XS<S{arr}>`);
  accepts `V<s>` with a non-constant `s` in an uninstantiated template.
- Formation-time prediction: internal error in every dependent member
  template row not written with `&` (36) and in the member, operator
  and ADL-only explicit-argument calls (5); shares `aDA<(s)>` (2), the
  overloaded function with the type-parameter overload first (2), and
  the same five value rows.
- Prototype: none of the above.

**As tests.** The script that holds the rows
(`scripts/gen-templated-entity-argument-matrix.py` in the probe; given
`name=path` pairs it prints this matrix for those kiln binaries) writes
them with `--emit` as three corpus files, one namespace per row:

- `tests/mangle/templated_entity_template_arguments.cpp`: the 225 rows
  clang decides the same way; the mangling differential checks every
  symbol clang 19 defines (3076 functions and variables; *measured*:
  the prototype defines each of them).
- `tests/conformance/temp.dep.constexpr/templated-entity-argument-matrix-run.cpp`:
  the same rows as a `run` test. Each `sink` returns an object of its
  specialization, so "two instantiations name two specializations" is
  `u1 != u2`; the expected answer per row is clang's, and a failing row
  prints its name.
- `tests/conformance/temp.dep.constexpr/templated-entity-argument-matrix-per-specialization-run.cpp`:
  the 32 rows that are kiln's decision, `oracle: none`, `xfail(clang)`.

The negative rows stay single `compile-fail` tests with their exact
diagnostics (the branch has the `thread_local` one; add the wrong-type
and not-a-constant rows in an uninstantiated template).

Both `run` files pass on the prototype and fail on the three other
revisions (*measured*).

## 8. Candidates considered

**(a) Value-dependence of the operand, the conversion check taught to
accept a dependent entity-designating argument.** The syntactic half is
`46a6b2871`: `&e` is value-dependent, and a bare name is marked when it
*looks* by-address (a function, an array, a non-`const` object). Routes
are covered by construction, because a value-dependent argument is
deferred everywhere (226 rows without a single route-specific line).
What it cannot do is decide from syntax: `cs` is by-value for `int` and
by-address for `const int &`; `p`, `id(arr)` and `S{arr}` name no
templated entity by address at all. Teaching the conversion to accept
the internal `&cs` instead of rejecting it gives back a *value* that
designates the pattern, which is the original bug for those rows. The
check has to answer "dependent", and once it does, the syntactic
marking of bare names is redundant. That is Rule B: (a) with the
decision moved from the argument's spelling to the conversion's result.
Rule A is the part of (a) that stays. Cost: none beyond §6.7.

**(b) Decide while instantiating the argument expression.** Right for
every template-id that is formed again at instantiation, and for those
only: a template-id that was not dependent in the definition is a
finished type that substitution returns unchanged (§2). (b) needs
something else to make the template-id dependent, and is then no longer
a decision. Its kernel is Rule C, which by itself fixes the routes
where the definition converts nothing (`depname`, `ttp`: 66 rows).

**(c) A local-dependence bit on types.** A type `X<&s>` with the bit
would be rebuilt at instantiation. But the definition would still
resolve it to a specialization keyed by the pattern's entity, look up
members in it and bind them (`X<&s>::get` is a `DeclRefExpr` to a
member of that specialization), so every expression and declaration
that used the type would have to be found again at instantiation: the
machinery of dependent names, re-implemented for a second kind of
dependence, with the pattern-keyed specialization still created (I1
false). It also diverges from the oracle, where such a type is simply
dependent. The standard's own term for these arguments is dependent
([temp.dep.temp]/3). Rejected; its kernel is again Rule C. Cost if
built: a flag test on every type substitution, and a second
instantiation path for every construct that can hold a type.

**(d) Formation-time decision through one function.** `1d10df359`
(`by_address_template_args`, `address_after_prior_args`). It must
predict, before the conversion, whether the parameter will bind the
argument by address: from the parameter's type when it is known, from a
prior argument when the type names one, from the argument's form for a
placeholder, and it cannot for an unknown template or an overload set
(it takes the first template). Each prediction is a second
implementation of a part of the conversion, and each disagreement is a
route: the matrix finds 50 rows where the guess is wrong or cannot be
made. One function does not help when what it computes is a guess.
Rejected.

## 9. What stays out

### 9.1 `V<cs>` with an out-of-class initializer

[temp.dep.constexpr]/2: a static data member of the current
instantiation that is not initialized in its class is value-dependent.
Kiln evaluates it in the definition and fails ("not a constant
expression") on `main` and every revision; clang defers. Row
`gap.value.member_const_out_of_class`. A package of its own.

### 9.2 Reflections

`XI<^^s>` with `template <std::meta::info>`: the converted value is a
reflection of a templated entity. `const_designates_templated` is the
place to answer for `Scalar::Reflection` too; whether `^^s` in a
template is per instantiation is P2996 wording to read first. Not
decided here.

## 10. Keep and revert on the branch (`1d10df359`)

Keep:

- `AstBuilder::unary`'s rule for `&e`, `designates_templated_static`
  (including its look through `SubstNonTypeTemplateParmExpr`),
  `is_templated_static` (Rule A).
- `AstBuilder::template_arg_by_address`, `ExprTable::clear_value_dependent`,
  the `BY_ADDRESS` profile word.
- `convert_ref_nttp_arg` clearing the value-dependence of its internal
  `&c`.
- Every test, the changelog entry, the subobject decision.

Revert:

- `Sema::by_address_template_args` and `address_after_prior_args`
  (`templ/actions.rs`) and their call at the top of `template_id`,
  with the per-route handling inside them (aliases, template template
  parameters, placeholders, prior arguments).
- `Ast::profile_expr_by_address` as a separate walk (folded into
  `profile_expr_with`, §4.6).
- The row of `spec/sema-templates.md` describing the formation-time
  decision; replace it with §4 and §5.

## 11. Implementation plan

1. Revert the formation-time prediction (§10). Add
   `Sema::const_designates_templated` and the exit test in
   `convert_nttp_arg` (§4.2).
2. Key profiles by dependence in `Ast::profile_expr_with` (§4.6);
   `template_arg_by_address` calls `profile_expr`.
3. Rule C in `Substituter::template_arg` (§4.4).
4. Consumers (§4.3), without the prototype's flag and second formation:
   split `get_class_spec` and `get_var_spec` into "convert" and "the
   specialization for a converted list"; `class_template_type` and the
   `VarTemplate` arm of `template_id` take the dependent path when the
   conversion returned a by-address argument (have `convert_nttp_arg`
   report it through `ConvertedArgs`, one bit), passing the converted
   list on. The other callers of the two functions treat that bit as an
   internal error.
5. `Sema::by_address_fn_args` and its four call points (§4.5). Put the
   argument-dependent-lookup point inside
   `resolve_unresolved_call_inner`, after its lookup, returning "form
   the call as dependent" to `act_on_call`, so the lookup is not run
   twice.
6. Assertions for I1 (§5): at specialization creation, and in the
   explicit-argument step of deduction (a by-address argument there is
   an internal error naming the template-id and the argument).
7. Tests: `scripts/gen-templated-entity-argument-matrix.py --emit`
   gives the three files of §7; add the
   negative rows as `compile-fail` tests. Keep the branch's tests
   unchanged; they pass on the prototype.
8. Spec: `spec/sema-templates.md` gets Rules A, B, C, the function
   points and I1 to I3; the three kiln decisions of §3 stay listed as
   differences from clang.
9. Merge `main`, then check §6.4 against the odr-use dump and run the
   module and PCH carry tests.
