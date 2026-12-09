# WP-4977 round 4 design: escalation of defaulted functions and "immediate function used before it is defined"

Base = main 80a47145b929, head = 37ac0f23b4c6. Line numbers are at the head. Oracles: clang 19 and 22 (identical on
every probe below), GCC 14. `sq` is `consteval int sq(int x) { return x * x; }`, `g` a non-const `int`. "Reading"
member comparison: `consteval bool operator==(const M& o) const { return v == o.v; }`; "non-reading": returns `true`.

## 1. The escalation rule

### 1.1 Text and implementations
- [expr.const]/18: an immediate-escalating function is (18.1) a lambda call operator, (18.2) a defaulted special
  member function not declared `consteval`, (18.3) a function that results from the instantiation of a templated
  entity defined with `constexpr`. /19: an immediate-escalating expression shall appear only in an
  immediate-escalating function. /20.3: such a function containing one is an immediate function.
- 18.2 does not say "defaulted on its first declaration" and does not require `constexpr`: `A::A() = default;` outside
  the class is immediate-escalating. A comparison operator is not a special member ([special]/1), so by the letter a
  defaulted comparison escalates only through 18.3.
- clang (`FunctionDecl::isImmediateEscalating`): lambda call operator; `isDefaulted()` (any defaulted function, so
  comparisons too); templated and `isConstexprSpecified()`. `isDefaulted()` and the "body contains an
  immediate-escalating expression" bit are per declaration. For a function defaulted after its first declaration they
  sit on the defining declaration, while calls name the first one. Result: the definition escalates (clang's
  used-before-defined error fires, section 4), but every later call is accepted and compiled as a run-time call: a
  defect (the first repro of 1.3 emits `call @_Z2sqi`, a `consteval` function with no definition).
- GCC 14: defaulted special members and defaulted comparisons both escalate, in class or out of line; a later
  non-constant call is rejected. GCC evaluates a non-reading subobject comparison of a defaulted `operator==` as a
  constant (the implicit object parameter is treated as a reference of unknown value, [class.compare.default]/1), so a
  non-reading member comparison never escalates there.

### 1.2 kiln's rule: three classes
One function decides, `Sema::escalation_class(g) -> EscClass { No, Promote, Tolerate }` (consteval.rs, replaces
`defaulted_promotes_to_immediate`, 2144). Evaluated in this order:

1. `constexpr_kind == Consteval` -> No.
2. lambda call operator -> Promote (18.1).
3. `is_defaulted_cmp(g)` (class/compare/default.rs:73; true also for an out-of-line or instantiated one through
   `special.cmp.default_loc`):
   - declared `constexpr`, or defaulted on its first declaration (`fn_spec(first(g)).defaulted() != Defaulted::No`;
     an instantiated in-class one carries the pattern's state) -> Promote. clang and GCC agree; base behaviour.
   - otherwise (not `constexpr` and defaulted after its first declaration: a member defaulted outside the class, a
     friend defaulted outside the class, and the instantiation of either from a class template) -> Tolerate.
4. `spec.defaulted() != Defaulted::No` (a defaulted special member: implicit, in-class `= default`, or the out-of-line
   `= default` definition of a non-template class; `constexpr` or not) -> Promote (18.2). Base behaviour.
5. `constexpr` and templated (the existing `ConstexprKind::Constexpr` arm, consteval.rs:237-251, unchanged) -> Promote (18.3). This is
   where the instantiation of a `constexpr` out-of-line defaulted member of a class template lands.
6. anything else -> No. This includes the instantiation of a non-`constexpr` out-of-line defaulted special member of a
   class template: its specialization keeps `Defaulted::No` (section 2), exactly as on base.

Semantics of the classes:
- Promote: as today. `escalate(g)` marks `g` and `first(g)` escalated and records the reason.
- Tolerate: `is_immediate_escalating(g)` is true, so its six call sites (consteval.rs:943, 985, 1016, 1550, 1761,
  class/special/define.rs:804) take the escalating branch unchanged (wrapper elided, no error). `escalate(g)` records the reason in `imm.reasons` (for section 4) but does NOT set the
  `escalated` bit: the function is never an immediate function, later calls are ordinary calls. This is exactly
  clang 19/22's observable behaviour for this class and nothing more.
- No: a failed immediate invocation in the body is the hard error (/19), as on base.

`is_immediate_escalating(g)` becomes `escalation_class(g) != EscClass::No`. Nothing else reads the class.

### 1.3 Result per case (clang / GCC 14 / base / round 4)
- Special member, non-template class, defaulted out of line, non-`constexpr`, later run-time use (`struct A { int x =
  sq(g); A(); }; A::A() = default; A a;` and the nested-member form with `P make() { return P(); }`): accept / reject /
  reject / reject (Promote). Fixes F10. Same with `constexpr` on both declarations: accept / reject / reject / reject.
- Same, in-class `= default`: all reject, same text.
- Special member of a class template, defaulted out of line, non-`constexpr`, `A<int> a;` before or after the
  definition: accept / reject / reject / reject (class No: base's "call to consteval function 'sq' is not a constant
  expression" in the instantiated body). Fixes F10's template repro. With `constexpr`: all reject (Promote, 18.3).
- Comparison, in class (plain or template, `constexpr` or not), reading: all reject. Unchanged.
- Comparison, `constexpr`, defaulted out of line, reading, use after the definition: accept / reject / reject / reject
  (Promote). Use before the definition: clang's used-before-defined error / accept / accept / clang's error (section 4).
- Comparison, non-`constexpr`, defaulted out of line (member, friend, or instantiated), non-reading, use before or
  after: accept / accept / (base rejects the plain use-after form: r2 F5) / accept (Tolerate). These are the r2 F4/F5
  cases and section 6 of the existing `-ok.cpp` test; they stay accepted.
- Same, reading, use after: accept / reject / reject / accept (Tolerate; see 7.1). Use before with a use clang tracks
  (inline or internal linkage): clang's used-before-defined error / accept or reject / accept / clang's error.

### 1.4 Deviation rows (docs/status/deviations.md)
- Row D1, table "Deliberate deviations from the oracle": [expr.const]/18.2, /20: a function defaulted after its first
  declaration in a non-template class (a special member, `constexpr` or not; a `constexpr` comparison) that contains
  an immediate-escalating expression is an immediate function, so a later call that is not a constant expression is
  ill-formed. clang 19/22 accept and emit a run-time call to the `consteval` function; GCC 14 rejects. Tests carry
  `skip(clang)`.
- Row D2, table "Kept with clang against GCC or the text": the Tolerate class. By /19 the non-constant immediate
  invocation in such a comparison's body is ill-formed; kiln, like clang, accepts it and does not make the function
  immediate. GCC accepts the non-reading form (it is a constant there) and rejects a later call of the reading form.
- The class-template special-member case needs no row for the rejected programs (GCC and the text agree). The spec
  states the remaining gap: such a specialization instantiated but never called (`template struct A<int>;`) is
  rejected by kiln and accepted by clang and GCC; by 18.2 it is well-formed. Pre-existing, unchanged (7.2).

## 2. Representation of an instantiated out-of-line defaulted member (F9)

Decision: the specialization is NOT marked `Defaulted::Explicit`. Delete both `mark_function(f,
FnSpec::new().with_defaulted(Explicit))` calls in `instantiate_out_of_line_defaulted` (templ/class.rs:2405-2408 and
2416-2419). The specialization's state is then bit-identical to base.

Why not "mark it and make `is_user_provided` consult the pattern" (clang's model): a class-template member
specialization has one `DeclId`, its own first declaration and (after `relocate_to_pattern_definition`) its
definition. Every reader of `spec.defaulted()` takes that state on a first declaration to mean "defaulted on its
first declaration", so the mark flips all of them once the definition is instantiated: the order dependence F9
found. The readers (none changes under this design, because the state they read is base's):
- user-provided / triviality / ABI: kiln_sema class/special/mod.rs:358, 433 (`is_user_provided`), kiln_abi
  call.rs:2043 (its copy), layout/props.rs:299, 313, emission.rs:278, 392, 395, 480, odr_def/decl.rs:60, 73;
  class/special/deletion.rs:218, implicit.rs:907, define.rs:299, 1388, 1399; class/virtual/complete.rs:289, 418;
  class/temporary.rs:243, 277; templ/builtins/traits/special.rs:204 (`__builtin_is_implicit_lifetime` and the
  triviality traits); meta/query/pred.rs:79 (`std::meta::is_user_provided`, `is_defaulted`).
- overloading and diagnostics: overload/best.rs:23, oper.rs:684-685, diag.rs:326-327; contracts.rs:493;
  after_def.rs:131; oven_bridge.rs:672; decl.rs:5868, 9510; undefined_used.rs:87.
- templates and serialization: templ/funcs.rs:2415, spec.rs:1828, subst/decls.rs:1500, class.rs:2392 (reads the
  PATTERN's redeclarations, unaffected); bmi_image.rs:5018, 6093, 6707, 6710, bmi_image/outside.rs:201,
  declocs.rs:65, 120, members.rs:132.
- codegen and tooling: kiln_codegen func.rs:552, class.rs:261, coverage/mapping.rs:868, 879, pgo.rs:191,
  records.rs:211; kiln_ast stmt_extent.rs:74, 80, 330, exact_map_equiv.rs:425, 3997, 4004, templates.rs:1498,
  ast.rs:2464, ns_lookup.rs:7427, dump/mod.rs:169, 1732; kiln_driver used_undefined.rs:46.
- comparisons: class/compare/default.rs:74 (`is_defaulted_cmp`: true through `default_loc`, which
  `instantiate_out_of_line_defaulted` fills at 2429 on base and head), 123, 452, 610.

What round 3 used the mark for, and how each still works without it:
- Reaching the non-error path for an instantiated non-`constexpr` out-of-line defaulted comparison (r2 F4 template
  cases): now `escalation_class` rule 3, through `is_defaulted_cmp`. No pattern lookup is needed: the unmarked
  specialization has `fn_spec(first(g)).defaulted() == No`, which is what "defaulted after its first declaration" means.
- `first_defaulted` in `check_defaulted_comparison` (default.rs:452) already consults the pattern
  (`instantiated_from(f)` -> `fn_spec(first(p)).defaulted()`), not the specialization. Keep it as written.
- `entity_defined` (undefined_used.rs:72) uses the body and the instantiation stack; the synthesized-body location
  uses `declarator_end` of the pattern (synth.rs). Neither reads the mark.

To verify: explicit instantiation emits `G<int>::G()` and `~G()` `weak_odr` again; `is_user_provided`, the call ABI,
`__builtin_is_implicit_lifetime` and `std::meta::is_user_provided` answer the same before and after the member's
definition is instantiated.

## 3. F11: an instantiated out-of-line defaulted comparison that would be deleted

Decision: keep the round 3 behaviour. kiln reports `sema_defaulted_cmp_non_first_deletes` ("defaulting this equality
comparison operator would delete it after its first declaration") at the out-of-line definition, with the
"implicitly deleted because ..." note and the "in instantiation of member function 'F<N>::operator==' requested
here" note. No change to class/compare/default.rs.

- [dcl.fct.def.default]/5: a function explicitly defaulted after its first declaration is user-provided, and "if it
  is implicitly defined as deleted, the program is ill-formed". That is the rule violated, and the message is clang's
  own for it in the non-template case (kiln and clang agree there character for character).
- clang's "invalid operands to binary expression" is an artifact. `CheckExplicitlyDefaultedComparison` computes
  `First = FD == FD->getCanonicalDecl()`; an instantiated specialization has a single declaration, so the
  after-first-declaration check is skipped and the function is silently marked deleted; `SetDeclDefaulted` then calls
  `DefineDefaultedComparison` on a deleted function (its `assert(!FD->isDeleted())` is violated in release builds) and
  the error comes from building the body. Where the body happens to build, clang accepts the ill-formed program:
  `template<class T> struct F { T& r; bool operator==(const F&) const; }; template<class T> bool
  F<T>::operator==(const F&) const = default;` used with `F<int>` is accepted by clang 19/22 (deleted by
  [class.compare.default]/2: reference member), rejected by GCC 14, accepted by base kiln.
- Row D3, table "Deliberate deviations from the oracle": [dcl.fct.def.default]/5 for the instantiation of a comparison
  defaulted out of line in a class template; kiln: the non-first-declaration error at the definition with the
  instantiation note; clang: an error from inside the synthesized body, or none (reference member); GCC: "use of
  deleted function" at the call.
- Tests pin kiln's text for the original repro (member without `operator==`) and for the reference-member form, both
  `skip(clang)`. The same gating also stops the implicit-`constexpr` marking of such a specialization
  ([dcl.fct.def.default]/3 applies only to a function defaulted on its first declaration); pin with a both-oracle test:
  `static_assert(F<int>{1} == F<int>{1})` after an out-of-line non-`constexpr` default is "static assertion expression
  is not an integral constant expression" + "non-constexpr function 'operator==' cannot be used in a constant
  expression" + "declared here".

## 4. The used-before-defined check

`check_escalated_used_before_defined(g)` (consteval.rs:2178; called at decl.rs:12090, class/special/define.rs:441,
class/compare/synth.rs:107). New condition, all of:
1. `fn_spec(g).escalated()` (Promote, escalated), or `escalation_class(g) == Tolerate` and `imm.reasons` has `g`
   (clang escalates the defining declaration of that class too; see below).
2. not a described template; `undefined_used_seen` has `first(g)` (unchanged).
3. NEW: the use is one clang tracks. clang's check looks the function up in `UndefinedButUsed`, and
   `MarkFunctionReferenced` only enters a function there if it is inline, or might not have external linkage, or is
   external with a type without linkage. kiln's `undefined_used` records every undefined function and classifies at the
   end of the TU. Extract the tail of `undefined_used_kind` (undefined_used.rs, from `let inline =` to the final
   `match`) into `fn undefined_use_tracked(&self, first: DeclId) -> bool` (inline per the existing expression, or the
   `NoLinkageType` condition, or `mangle::is_internal_symbol`), call it from both places, and require it here.

Why 3 is required: with section 1's rule, `struct A { int x = sq(g); A(); }; A make() { return A(); } A::A() =
default;` has a Promote function used before its definition. clang, GCC and base accept it (external, not inline: not
tracked). Without 3 round 4 would reject it: the r2 F4 mistake again, for special members. With `inline A();` in the
class, or the class in an unnamed namespace, clang reports the error and so must kiln.

Why the Tolerate arm of 1: `struct S { M m; inline bool operator==(const S&) const; }; bool u(S a, S b) { return a ==
b; } inline bool S::operator==(const S&) const = default;` (also: class in an unnamed namespace; class template with
the member declared `inline`) is "immediate function 'operator==' used before it is defined" in clang 19/22, with
"'operator==' defined here" and "'operator==' is an immediate function because its body evaluates the address of a
consteval function 'operator=='" (template form: plus "in instantiation of member function 'S<int>::operator=='
requested here" after the error). The program is ill-formed under every reading of /18-/19. The external non-inline
forms (r2 F4) are not tracked and stay accepted.

Every use kind reaches the check through the same two facts (an `undefined_used` entry and condition 1), so it fires
only for a function the rule escalates:
- non-type template argument (pointer, reference, member of a class-type argument), `constexpr` and ordinary variable
  initializers, calls, operator calls: `note_undefined_use` at the use.
- default argument and default member initializer: recorded with the argument (`defer_default_use`) and entered only
  when a call or an aggregate/constructor initialization uses it (`queue_default_arg_uses`, now also for fields). An
  unused default argument or initializer is no use, as in clang.
- unevaluated operands, discarded statements, template definitions: `note_undefined_use` returns early. Recursion
  inside the function's own instantiation: `entity_defined`'s instantiation-stack test.
- PCH: `undefined_used`, `undefined_used_seen` and `imm.reasons` are snapshot state and `escalated` is in `FnSpec`, so
  a use in the header and a definition in the consumer is diagnosed exactly as with a textual include. clang 19/22
  do not diagnose that split (entries from an AST file are loaded into `UndefinedButUsed` only at the end of the TU);
  the test is kiln-only. Mention it in D1's row or the spec bullet; no separate row.

Not to be pinned at both oracles: when only the out-of-line definition is `inline` (`A();` in class, `inline A::A() =
default;`), clang's error has no source location (the entry is added at the redeclaration merge); kiln reports the
first use.

## 5. Change list for round 4

crates/kiln_sema/src/consteval.rs
- Add `EscClass` and `escalation_class` (1.2); delete `defaulted_promotes_to_immediate`.
- `is_immediate_escalating` (231): body becomes `self.escalation_class(f) != EscClass::No`; rules 2, 4, 5 are its
  current arms moved, rule 3 is new and precedes rule 4. Update the doc comment.
- `escalate` (2158): `Tolerate` -> record `imm.reasons` for `g` (and `first(g)`) and return without `with_escalated`;
  `Promote` -> as today. `No` cannot reach it.
- `check_escalated_used_before_defined` (2178): conditions 1 and 3 of section 4.
crates/kiln_sema/src/undefined_used.rs
- Extract `undefined_use_tracked`; `undefined_used_kind` keeps its early returns and its three-way result.
crates/kiln_sema/src/templ/class.rs
- `instantiate_out_of_line_defaulted`: delete the two `Defaulted::Explicit` marks. Nothing else.
class/compare/default.rs, synth.rs, class/special/define.rs, decl.rs, kiln_parse, builtins.rs: no change from head.
spec/sema.md, "Escalation (P2564, [expr.const]/18-20)" bullet
- Replace "out-of-line non-`constexpr` defaulted functions do not promote to immediate functions" with the three
  classes of 1.2, the class-template special-member note of 1.4, the tracked-use condition and the PCH statement of
  section 4, and the F11 rule of section 3 (in the defaulted-comparison bullet if that is where the deletes-check is
  specified).
docs/status/deviations.md: rows D1, D2, D3. changelog.d/wp-4977.md: rewrite to the final behaviour.
PCH snapshot format: no further bump (no new field or diagnostic id).

## 6. Tests (tests/conformance; clang text above is the expectation wherever both oracles run)

Keep from head: `expr.const/immediate-escalating-used-before-defined-neg.cpp`, `-ok.cpp` (its section 6 is the r2
F4/F5 set and stays `compile-ok`), `escalation-reason-operator-calls.cpp`, `basic.def.odr/undefined-but-used-nsdmi.cpp`.

Add:
1. F10, `skip(clang)`, strict-diags, row D1: (a) `A::A() = default; A a;`: "call to immediate function 'A::A' is not a
   constant expression" at the variable, notes "'A' is an immediate constructor because the default initializer of
   'x' contains a call to a consteval function 'sq' and that call is not a constant expression" (at the definition),
   "non-constexpr constructor 'A' cannot be used in a constant expression", "declared here"; (b) the nested-member
   form (reason: "... contains a call to an immediate constructor 'M' ..."); (c) both with `constexpr`; (d) a
   `constexpr` out-of-line defaulted `operator==`, reading, used after its definition.
2. F10 template, `skip(clang)`: `template<class T> A<T>::A() = default;` with `A<int> a;` after it, and with the use
   before it: "call to consteval function 'sq' is not a constant expression" with base's four notes.
3. Used before defined, both oracles: `inline A();` + use + `inline A::A() = default;`; the class in an unnamed
   namespace with a non-inline out-of-line default; reading comparisons: `constexpr` plain and template forms, and
   the three Tolerate forms of section 4 (inline plain, unnamed namespace, inline template member).
4. Not used before defined, `compile-ok`, both oracles: `struct A { int x = sq(g); A(); }; A make() { return A(); }
   A::A() = default;` (external, not inline: the use is not tracked).
5. F9: `temp.explicit/emission-explicit-instantiation-defaulted-members-ir.cpp` and `-ir-19.cpp` pass unchanged. New
   `compile-ok` (clang 22 only; clang 19 lacks the builtin): the original `D<int>` test with
   `!__builtin_is_implicit_lifetime(D<int>)` asserted before and after `f()`; the same shape with
   `!__is_trivially_destructible(D<int>)` for both oracles; a reflection test of `std::meta::is_user_provided` on the
   destructor before and after a use, if the reflection test set-up allows. New IR test, both oracles: `template
   struct G<int>;` with out-of-line defaulted non-`constexpr` `operator==`, `G()`, `~G()`: three `define weak_odr`.
6. F11, `skip(clang)`, row D3: the original repro and the reference-member form (section 3); both-oracle
   `static_assert` test of section 3; the existing non-template test unchanged.
7. PCH: a `pch:` test, kiln-only: header declares `template <class T> constexpr int fwd(T);` and `inline
   Y<&fwd<int>> y;`, the consumer defines `fwd` with `sq(g)`; same three diagnostics as the textual form.
8. Default argument / default member initializer, both oracles (clang: error at the default argument or initializer,
   then "in instantiation of function template specialization ... requested here"): used default argument, unused
   default argument (no error), initializer used by a variable before the definition, initializer in a class never
   constructed (no error). Add any of these the `-neg.cpp` file lacks.

## 7. Known limits that round 4 must not hide

7.1 Tolerate is a stopgap that reproduces clang, and it is not link-sound in kiln. The emitted out-of-line
`operator==` keeps a run-time call to the `consteval` member comparison, and kiln never emits an immediate function
(kiln_codegen module.rs, class.rs; kiln_abi emission.rs `NoSymbol::Immediate`); clang emits it `linkonce_odr`. So the
r2 F5 programs compile but fail to link if the operator is emitted. On base they did not compile. It also accepts the
reading use-after form that base and GCC reject. Tests for this class are `compile-ok`, never `run`. The sound fix is
a separate package: in constant evaluation treat `*this` of a synthesized defaulted comparison body as an object of
unknown value ([class.compare.default]/1: the implicit object parameter is the first parameter; today
`Compiler::member_object`, kiln_oven compile/class.rs:127, does this only for `this->m`, while the synthesized body is
`(*this).m`, synth.rs:394). Then a non-reading subobject comparison is a constant, never reaches escalation, and
rule 3 can drop Tolerate (all defaulted comparisons Promote: GCC's behaviour, base's rule). `escalation_class` is
written so that this is a one-line change.
7.2 Pre-existing, unchanged: the never-called instantiation of 1.4 is rejected (a fix defers the body error of a
non-`constexpr` instantiated defaulted special member to its uses); an external, non-inline function used before
the definition that escalates it (test 4) is accepted by every compiler, and kiln then calls a function it does not
emit.
