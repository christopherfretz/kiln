# WP-5055 design addendum r1: class declaration extents, a narrowed read set, the nothrow-walk gate (binding)
Base: ext/wp-5055 @ 13cb8aa4da03 (PR #1613) over ext/wp-5033 @ 40cfa0976ab4. Evidence: a prototype
(wp-5055-addendum-r1-prototype.diff, each rule behind a `KILN_P` switch) measured on LLVM 19.1.7 lib/Support (151 TUs, c++17).
## 0. What this replaces in the original design (docs/design/wp-5055-trait-read-sets.md)
- 3.3 walk rule: amended by A4. 3.4 `note_type_read` peeling: replaced by N1. 3.4 G1: replaced by N2. 3.4 G2 "its
  return type": removed by N3. 3.4 gains G10 (section 3 here). Section 5 gains section 4 here. Section 6's sentence: section 5 here.
- WP-5033 "completion extent of a non-template class, opened at `}`": replaced by the declaration extent, A1 to A3.
  Everything else stands (decision B, drain, G3 to G9, audit, two nets, caching, carry).
## 1. Member declarations: a non-template class is accounted like a specialization with no arguments
Root cause: a charge made while no holder is open is dropped (`extent_holder()` = None), and every static proof treats
a non-template entity as proved. A read of a missed specialization by a member declaration of a non-template class
charges nobody; the class is not in `extent_miss` and its walk (bases, fields) does not reach the read.
- A1 Declaration extent. A class outside a dependent context with no open extent of its own gets ONE extent opened at
  its head (`act_on_start_record_definition`, before the base clause), kept in `ClassBuild`, continued through
  completion by `act_on_finish_record_definition`, ended where the completion extent ends today: same guards,
  `observed = true`, `MemberFact::Declaration` -> `extent_miss(class)`. A class with no start hook (lambda closure,
  synthesized and reflection-defined classes) keeps the open at `}`.
- A2 Late parts. The replay of a class's default arguments and exception specifications (`Phase::Method`) and default
  member initializers (`Phase::Nsdmi`) runs under the class's extent, re-opened per class. `Phase::Body` does not: a
  body is not a declaration (control: an inline body naming a missed specialization stays complete).
- A3 No new charge rule: everything an instantiation extent charges applies unchanged (X1 to X4, the closed walk H5).
- A4 Consult: nothing new. X3 at `link_completion` and the walk's own-bit test already read `extent_miss`, for trait
  keys (the drain) and non-trait keys alike. Walk amendment: a class with an open extent of its own reads as missed iff
  that extent has already recorded a miss (was: never). A read before the miss cannot depend on it.
- Order / PCH / BMI: the bit is computed at one program point (the class's definition) from reads whose targets' bits
  are final by then, and lives in `extent_miss`, already carried. No new set or field. Heaviest TU: 1.3 s, 93 MB, as before.
Measured (values agree with clang 19 both ways): the T6 / S5 / S8 shapes (converting-constructor parameter, conversion result, field) charge; so do `decltype(((T*)0)->f())` over a
member returning `TrB<long>::type`, a member typedef, a static member initialized from `noexcept(W<long>())`, an
enumerator, a base clause, an ADL friend, a nested class, a sibling class's typedef read by another class (the bit
propagates through X3), a local class, `Box<S>` (walk), and each late part. Live on main: YES for the non-trait forms:
on 31bad41e `Ret<S5b>`, the member-typedef, static-member and ADL forms read `unaccounted=0` while the value flips
(trait keys are not live there: main charges them all).
Residual family, NOT closed here and also live on main: reads made by a non-template declaration at namespace scope
(still complete while flipping: a function `TrB<long>::type adl(Tag)` found by ADL, an alias `using GT = TrB<long>::type`
used as a member's return type, a namespace-scope lambda's return type). A trait reaches it only through an ADL-found
free function. Own package: an extent per namespace-scope declaration head (placeholder entity, `set_extent_entity`),
bit in `extent_miss`, consulted where the entity is named (`probe_member_extent` does it for functions). Unmeasured.
WP-5058: NOT subsumed, and wider than filed. At head and with A1 to A4, `template <class T> constexpr typename T::Tgt
v{S()}` (S: `operator D6 *`) and `v{(D6 *)nullptr}` (no conversion function), read through an alias key, are complete
while the value flips: `concrete_init_is_proved` is a static proof over the built expression, and the choice of `X(Meta
*)` over `X(Other *)` is a base query nobody holds. Cure as in the original section 1: run that initialization under a
read scope and keep the drain's result as the variable's bit. A1 supplies D6's bit, not the consult.
## 2. Precision: attribution and narrowing
4033 trait evaluations at head charge where the WP-5033 operand rule did not (traced per gate site and class):
- 2532 G0 through pointer peeling (`is_empty<FileError *>`, `is_convertible<const char *const *, const std::string *>`).
  This is the `is_empty` rise; the "not COMPLETE" walk rule fires only 7 times, inside a class's own definition (now A4).
- 1309 G1 at `try_implicit_conversion` entry, 1267 of them `basic_string`: conversions computed with user-defined
  conversions suppressed (an `int` or `SmallString` argument against a `const std::string &` constructor parameter).
- 115 G4 (real completion requests of pointees), 74 G2 return types of conversion-function candidates, 9 G6.
Narrowing (binding); a class definition is still read only behind a gate:
- N1 `note_type_read` peels cv, references and arrays only; it stops at a pointer, member pointer or function type.
  A pointee or signature class is read by a base query (G5), a completion request (G4) or a formed call (N2, G2, G6).
- N2 G1 moves from `try_implicit_conversion` entry to `build_conversion_set` entry (both types): the one place that
  enumerates converting constructors and conversion functions. `try_implicit_conversion` keeps its note only for a
  braced-list argument. A standard conversion reads a class only through G4 / G5. The object-type notes stay.
- N3 `note_function_read` notes the function's semantic and lexical class, not its return type. A return class is read
  when the result is completed (G4, every prvalue call), bound (G6) or tested for a base (G5).
Census (`xtask written-refs census`), unaccounted keys over alias + base-clause + default + partial: 40cfa097 14346,
head 17242, final rule set 14423 = +77 (+0.54%): alias +41, base-clause +30, default +6; no
key falls against 40cfa097; 9 var-init keys withheld (head: 132). Steps in the per-TU key dump (same deltas): head
+2918, N1 +373, N1+N2 +122, N1+N2+N3 +18, then A1 +39, A2 +9, `observed` +11, G10 0. The +18 are real read-set charges
(`build_conversion_set` into `basic_string`, completions for `raw_fd_ostream *` -> `raw_ostream *`); the +59 are
classes whose declarations complete a missed specialization (`_State_baseV2::_Setter`, `json::Value`). Non-template
classes entering `extent_miss` on one heavy TU: 39 -> 78, none first charged by H5's unevaluated-operand default-deny.
Soundness evidence: `extent-trait-reads` (the original matrix) reads identical accounts under N1 to N3; the debug audit
(dev build, final rule set) reports nothing over 224 written-refs conformance inputs and the 151 TUs; dev = release totals.
## 3. Default arguments: G10, the nothrow walk
The read is real and the audit is right. The walks behind a nothrow answer, `trait_operation_walk` (M4) and `can_throw`
/ `delete_can_throw` (except.rs), descend into a default argument or default member initializer built outside the
trait and look up the destructor of each temporary's (or deleted object's) class through `Ast::definition`; no gate
saw that class. Gate: at those four lookups, `note_type_read` of the temporary's type (for a delete: the pointee's
element type); the function parts are covered by `reach_part` and `probe_member_extent`. Measured: the four default-argument
shapes (constructor, inherited constructor, operator(), converting constructor) pass the audit, `unaccounted=0` in debug and release. Twin: `const Nm<long> & = "d"` whose destructor's exception
specification follows `W<T>` reads `unaccounted=1` in both builds and flips; clean `Nc<long>` stays complete. Census: 0.
## 4. Tests (added to section 5 of the original; values valid on clang 19 and 22)
- `extent-class-declarations.cpp` + `.refs`: every shape of section 1 "Measured", each with a clean control; value-flip
  twins as Rust tests for T6, S5, S8, `Ret<S5b>`, the static-member and nested-class forms. Controls must be clean
  under H5 too: `sizeof(Cl<long>)` or `noexcept(Cl<long>())` in a constant-evaluated declaration charges the class.
- The three residual shapes and the two WP-5058 shapes as rows that expect `unaccounted=0`, marked as known gaps, so
  the fixes flip them visibly. Default arguments: the four shapes plus the `Nm<long>` twin, in release and under the audit.
- `extent-traits-walk.refs`: ONE expected change, `sat:CT<int>::CT<NM>` 0 -> 1 (A4: `NM`'s extent had already missed
  when the check walked `Holder<NM>`). `extent-trait-reads.refs` and `extent-traits.refs` must not move.
- Carry: a charged member declaration in a PCH prefix and in a module interface, key in the consumer. An ill-formed
  class body (parse abandoned before `}`) followed by a key. Sweeps as in the original plus the audit over lib/Support.
## 5. Spec changes (spec/ast.md 18.14.11), replacing the sentence of section 6 of the original
"The evaluation records the classes it reads: its operands (through cv, references and arrays, not through a pointer,
member pointer or function type); both types of every conversion whose user-defined conversions it enumerates or whose
argument is a braced list; the class of every function it considers; every class whose completion it requests, whose
bases it queries or whose special members or definition bits it reads; ADL's associated classes; the class of every
temporary or deleted object whose destructor a nothrow answer reads." Extents: the completion extent of a non-template
class becomes its declaration extent (A1, A2, A4). Amend the wp-5033 and wp-5055 design documents (design text only).
## 6. Risks and notes for the implementer
1. Extent stack balance: every exit of the class-body parse (error recovery, an abandoned `ClassBuild`) must end the
   extent it opened; a leaked extent mis-pairs every later pop. Tie the end to the `ClassBuild` teardown, not to `}`.
2. A2 sets the bit after `}`: `insert_extent_miss` invalidates the walk memo; no reader can sit in that window.
3. Precision is class-wide: a reader that never reads a default argument is charged with it (9 keys here), and
   `observed` charges an enclosing class for a nested one (11 keys). If a later census shows it, move exception
   specifications to `exc_spec_miss(function)` and static member initializers to a variable bit. Unmeasured elsewhere.
4. N1 to N3 rest on the primitive net: the dev-build audit sweep is an acceptance step. The reuse test waits for WP-5056.
   Size: A1/A2/A4 ~60 lines, N1 to N3 ~15, G10 ~12, tests ~350. Namespace-scope extents are separate work.
