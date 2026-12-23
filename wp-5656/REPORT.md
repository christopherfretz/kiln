# WP-5656 (with WP-5658): an evaluated `typeid` instantiates and captures what its operand names

Branch `ext/wp-5656`, three commits on WP-5599's head (1ec210356): 2b067c566 (fix, tests, spec, changelog),
415c9885a (one more test, spec and changelog text) and d5e3f994c (a function split for lints, no change in output).
Not pushed. WP-5599's new head has still to be merged; the numbers below are of 415c9885a on the old base and are
taken again on the merge, unless marked.
"Main" is 301d44dbb, "the base" 1ec210356. Everything was run on x86_64 unless marked as a reading.
The PR body draft (`pr-body.md`) holds the full tables; this report has the facts a reader needs without it.

## Cause
The operand of `typeid` is parsed as unevaluated, because only its type says whether it is evaluated. When it is a
glvalue of polymorphic class type, `mark_typeid_operand_evaluated` (rtti.rs) repeated what the end of a
full-expression does, but not what happens at the name: instantiating or queueing a variable's definition, and
capturing a variable, structured binding or `this`.
- Reference: null at run time or undefined at link time. Object: zeroed storage, its initializer never ran.
- Capture (WP-5658): "reference to an unemitted local variable", or a crash for `typeid(*this)`.
- A second place dropped captures: a lambda rebuilt by an instantiation skipped every `typeid` it shares with its
  pattern (`note_shared_captures`, templ/subst/lambda.rs), so lambdas in generic lambdas and member templates failed.

## Fix (four files in kiln_sema, 115 lines added)
1. rtti.rs: the names of an evaluated operand are named again, in the order written.
2. rtti.rs: nothing is repeated for a `typeid` that is itself unevaluated.
3. rtti.rs: the "will be evaluated" warning comes after the naming, as in clang.
4. templ/subst/shared.rs: a variable a template definition only queued is instantiated by the instantiations that share it.
5. templ/class.rs: in a default argument it waits for a call. And what an instantiation made inside a default argument
   uses belongs to the instantiation. This repairs two link errors that need no `typeid`; the second was found while
   comparing the corpus: `void f(H<int> h = {})`, never called, with `R<T> r{};` in `H`, left `R<int>::R()` undefined
   for every other `H<int> h = {};`.
6. templ/subst/lambda.rs: a rebuilt lambda captures from an evaluated `typeid`.

Mutants: one build with a switch per part, 15 switches; each makes at least one new test fail.
No PCH or image format step (`format_record` passes).

## Conditions
| condition | result |
|---|---|
| (a) nothing instantiated or captured when unevaluated or not polymorphic | 5118 generated programs x C++17/20/23 x levels 22/19: 400 instantiate with clang, none non-polymorphic. 26 differ, only in messages after a correct first error; 42 at C++17 against clang 22, where main accepts a constant `typeid` that clang 22 rejects before C++20 |
| (b) initializer runs exactly once, two uses, PCH, module | `variable-definition-{run,pch-run,module-run}.cpp` |
| (c) ill-formed initializer has clang's text | `variable-ill-formed-initializer.cpp`; clang's extra "will be evaluated" warning for the variable that became invalid is not copied |
| (d) IR and closure layout of the capture forms | `typeid-operand-{ir,run}.cpp`: equal IR and `sizeof` at levels 22 and 19 |
| (e) all headers | libstdc++ and libc++, C++17/20/23, levels 22/19: diagnostics and all instantiation counts equal the base |
| (f) written references | no golden moves (683 tests against each clang; 51 and 52 with `--bmi-kind` 1 and 2); ratcheted keys counts equal the base; no row of an existing test changes, so no census step |
| (g) levels and standards | above, and the 500 pairs at C++17/20/23 |

## Results
- 500 program pairs against clang 22: main differs in 172, this branch in 28: 12 discarded references (as clang 19;
  clang 22 does not link its own program) and 16 objects named without `typeid` (WP-5672). No row right on main is wrong now.
- WP-5599's matrix: 5481 rows x C++17/20/23 x levels 22/19, 0 verdict differences.
- Empty guarded copies: of the 500 programs 44 emit one on main, 44 on the base, 20 here, 0 with clang. None emits one
  here that main or the base does not, so that bug does not get worse.
- On main alone: 15 of the first 16 new tests pass; `variable-not-instantiated.cpp` needs WP-5599; 28 more rows differ.
- Conformance: 10279 passed, 2 failed at level 22; 10072 passed, 6 failed, 4 errors at level 19. The same tests fail
  with main and with the base (no `lld`, no libc++ 19 modules, four IR tests at level 19).
- Corpus comparison against the base: @@CORPUSR@@
- Cost (instructions, -fsyntax-only, 55 units): between -0.09% and +0.18%; all headers at most +0.02%.
- Gates: @@GATESR@@

## The split d5e3f994c against 415c9885a
IR (with diagnostics and exit code) and written references of 11929 test files, level 22 and level 19: 12 and 14 runs
differ, all in 8 files that end in an internal compiler error (6 crash tests, 2 others): only the commit id and the
names of the crash files in the text. No run is missing. `tests/stress`, IR only: 36 equal (one of them on
a rerun alone, after a timeout) and 1 missing: `using-virtual-lattice-deep.cpp` does not finish emitting IR in 8 minutes
with either binary; with `-fsyntax-only`, as its test runs it, both accept it.

## `typeid` in a constant-expression inside an unevaluated operand (WP-5599's review, F1)
Generated: 31 places x 5 variables x polymorphic or not x namespace scope, instantiated template, never instantiated
template, plus captures; 3990 rows at C++20, 3090 at C++17. The change depends on WP-5599's answer in three places:
- `decltype(static_cast<int(*)[N]>(nullptr))`, the same in `noexcept(...)`, and the bound of a lambda parameter in
  `sizeof`: clang instantiates and captures, d5e3f994c does not, because `in_unevaluated()` counts the operand around
  the bound. The fresh context that WP-5599 gives these places should repair both (reading).
- a requires-clause: clang does not instantiate a reference named there, d5e3f994c does (main too, the base not). The
  rule that a constraint waits must also hold for the names an evaluated `typeid` names again.
- `sizeof(int{(true || &typeid(vr<int>) != nullptr)})`: clang instantiates in an instantiated template and not at
  namespace scope; kiln in neither.
Four test drafts hold these programs; clang 22 and 19 give the same answers. d5e3f994c fails three of them, as described.

## Found on the way, on main as well, not changed
- `ext.gnu.compound.literal/namespace-scope-diagnostics.cpp` ends in an internal error at level 19 (the test asks for
  clang 22, so no gate runs it there).
- The empty guarded copy: WP-5674. `noexcept(typeid(g(n)))` being true: WP-5675.
- `[&](auto x) { ... typeid(g(n + x)) ... }`: WP-5671. An object named by `&x<int>` in an uncalled default argument: WP-5672.
- clang marks the class's vtable used at an evaluated `typeid`, so virtual members of a class template are instantiated
  there; kiln and GCC do not. No package yet.
- clang 19 and 22 emit the type_info of `const P` for a by-copy capture in a non-mutable lambda; kiln and GCC do not.

## Not run
- The aarch64 lanes, their goldens and their per-test keys ceilings. No new test has a non-zero count here (libc++ 19).
- The dump comparison on `tests/stress` (memory).
- Wall time: only instruction counts were compared.
