WP-5656, WP-5658: An evaluated `typeid` instantiates and captures what its operand names

Lands after WP-5599 (this branch is on its head).

```cpp
struct P { virtual ~P() {} }; struct Q : P {};
template<class T> P &vr = *new Q;
template<class T> struct A { static P &r; };  template<class T> P &A<T>::r = *new Q;
P p; P &g(int) { return p; }
struct C : P { bool f() { return [&] { return typeid(*this) == typeid(C); }(); } };
int main() {
  int n = 1;
  if (typeid(vr<int>) != typeid(Q)) return 1;                       // was: null reference, SIGSEGV
  if (typeid(A<int>::r) != typeid(Q)) return 2;                     // was: undefined reference to A<int>::r
  if (![&] { return typeid(g(n)) == typeid(P); }()) return 3;       // was: "reference to an unemitted local variable"
  return C().f() ? 0 : 4;                                           // was: SIGSEGV
}
```
An object (`template<class T> P vo = mk();`) kept zeroed storage and its initializer never ran; an initializer that is ill-formed for the argument was accepted.

### Cause
[expr.typeid]/3: the operand is evaluated only if it is a glvalue of polymorphic class type, which is known only after it is parsed, so it is parsed as an unevaluated operand. clang then transforms it again as an evaluated one. kiln keeps the nodes, and `mark_typeid_operand_evaluated` repeated only what the end of a full-expression does (functions, temporaries, the odr-use of variables). What happens *at the name* (instantiating the variable's definition, capturing it or `this`) was lost. The non-template case works because nothing is left to instantiate; the same `typeid` inside a function template worked where the substitution rebuilds the names.

### Change
| part | where | without it these fail |
|---|---|---|
| 1. Each name that loses `non_odr_use_unevaluated`, and each `this`, is named again in the order written: instantiate or queue the definition, capture, mark a parameter used | `name_in_evaluated_typeid` (`rtti.rs`) | `variable-definition-{ir,in-template-run,default-arg-run}.cpp`, `variable-ill-formed-initializer.cpp` (instantiation); `typeid-operand-{ir,run,not-capturable}.cpp` (captures); `ast/expr.typeid/unevaluated-typeid.cpp` (parameter) |
| 2. Nothing is repeated for a `typeid` that is itself unevaluated; its names keep the flag for an evaluated `typeid` around it | `mark_typeid_operand_evaluated` | `ast/expr.typeid/unevaluated-typeid.cpp` |
| 3. The "will be evaluated" warning comes after the naming, as in clang | `build_typeid` | `typeid-operand-diagnostic-order.cpp` |
| 4. A variable the template definition only queued is instantiated by the instantiations that share the operand | `mark_shared_expr_referenced` | `variable-definition-{run,in-template-run,order-run,ir,pch-run,module-run}.cpp` |
| 5. In a default argument it waits for a call that uses the argument; and what an instantiation made inside the argument uses belongs to the instantiation | `queue_default_arg_uses`, `SavedState` (`templ/class.rs`) | `variable-definition-default-arg-run.cpp`; `dcl.fct.default/{variable-template,member}-initializer-uses-run.cpp` |
| 6. A lambda rebuilt by an instantiation captures from an evaluated `typeid` it shares with its pattern | `note_shared_captures` (`templ/subst/lambda.rs`) | `typeid-operand-{ir,run}.cpp` |

The last column is measured: one build with a switch per part, 15 mutants; each makes at least one new test fail.

The second half of part 5 fixes two link errors that need no `typeid`. `void f(int *p = &vr<int>)` with `template<class T> int &vr = mk<T>();` left `mk<int>` undefined if no call used the argument; without this part every uncalled `typeid(vr<int>)` default argument would have started to fail to link. And `void f(H<int> h = {})`, not called, with `template<class T> struct H { R<T> r{}; };` left `R<int>::R()` undefined for every other `H<int> h = {};` of the unit (`dcl.fct.default/member-initializer-uses-run.cpp`).

A reference named in a discarded statement is instantiated, as clang 19 does; clang 22 instantiates the reference but not the function its initializer calls, and does not link its own program (`variable-discarded-run.cpp`).

### Measured
"Main" is 301d44dbb, "the base" WP-5599's head (1ec210356). Against main and the base: the 500 pairs, the empty copies below and the conformance failures. Against the base only: the corpus comparison, the all-headers counts, the cost and the keys counts.

- **500 generated program pairs** (variable template, member variable template, static data member, inline static member, local static; reference or object; polymorphic or not; 28 ways to name it). Each pair is observed twice: by linking and running, and by an initializer that is ill-formed when instantiated. Against clang 22 at C++20 main differs in 172 and this branch in 28, at C++17 and C++23 the same 28:

  | rows | what |
  |---|---|
  | 12 | a reference named in a discarded statement, `typeid` or not (4 + 8): as clang 19; clang 22 does not link |
  | 16 | an object named without `typeid` in an uncalled default argument or template (WP-5672) |

  No row that was right on main is wrong now.
- **Unevaluated stays unevaluated**: 5118 generated programs ({polymorphic, not} x {evaluated, unevaluated} x form x place), a `static_assert` in the initializer and the closure size as observers, C++17/20/23 against clang 22 and 19. 400 instantiate, none for a non-polymorphic operand. 26 differ, only in the messages after a correct first error: 21 in a lambda without a capture-default in a template (kiln reports the missing capture once, clang once per instantiation; the same for a plain name on main), 5 where kiln adds "not an integral constant expression" after a failed instantiation in a `static_assert`. At C++17 against clang 22 there are 16 more: clang 22 rejects the evaluated `typeid` in a constant expression before C++20, kiln accepts it, on main too.
- **WP-5599's matrix** (5481 rows, C++17/20/23, levels 22 and 19): no verdict differs, and the output is identical to that branch's own at the four combinations it recorded.
- **All headers** of libstdc++ and libc++, C++17/20/23, levels 22 and 19: diagnostics identical, instantiation counts identical in each of the seven kinds.
- **Corpus against the base** (IR, written references, keys, odr-use / extent / name dumps, AST; every test with its own arguments): @@NFILES@@ files at level 22. IR differs in no existing test beyond the checkout path in debug info and crash backtraces. The odr-use dump differs in one, `dcl.fct.default/nested-class-of-template.cpp`: `Res::Res()`, named by a member initializer that a default argument instantiates, is recorded as `default-member-init` without a holder, as it is when anything else instantiates it first (spec/sema.md says so). The AST differs in six: a parameter named in an evaluated `typeid` is `used`, not `referenced` (`codegen/{eh_rtti,tbaa_vptr_o1,virtual_dynamic_cast,virtual_typeid}.cpp`, `expr.typeid/ir-polymorphic-operand-odr-use.cpp`), and a name in `noexcept(typeid(...))` keeps `non_odr_use_unevaluated` (`written_refs/subst-var-init-and-constexpr-body-charge-consults.cpp`); both as clang. Written references and keys differ in none.
- **Cost**: instructions with `-fsyntax-only` over the 49 benchmark units and the 6 all-headers units change by -0.09% to +0.18%, all headers by at most +0.02%.
- **On main alone** (without WP-5599) 15 of the first 16 new tests pass; `variable-not-instantiated.cpp` needs its evaluation contexts, and the table then differs in 28 more rows: `sizeof` and `noexcept` of the `typeid` in a `static_assert`, and dependent operands.

- **A `typeid` in a constant-expression that is itself inside an unevaluated operand** (31 places: bounds, template arguments, `noexcept`-specifiers, constraints, lambda parameters, braced lists, ...; namespace scope, instantiated and never instantiated templates; closure size as the observer for captures), 3990 rows at C++20 and 3090 at C++17: @@NESTED@@

### Found on the way, on main as well, not changed here
- A variable template specialization that is named but never instantiated is emitted with an empty guarded initializer if its class has a non-trivial destructor: with `int k = sizeof(vo<4>);` in one translation unit and `vo<4>.id` read in another, the linker can keep the empty copy (0 instead of 4). WP-5674. This change does not add any: of 500 generated programs (C++20) 44 emit such a copy on main and on the base, 20 on this branch, and none emits one here that main or the base does not.
- `noexcept(typeid(g(n)))` is true; clang 19, clang 22 and GCC say false. WP-5675.
- WP-5671: `[&](auto x) { return typeid(g(n + x)) == typeid(P); }` is still an internal error (GCC accepts it, clang 19 and 22 reject it).
- WP-5672: an object named by `&x<int>` in a default argument no call uses, or in a template nobody instantiates, is instantiated (clang: not).
- clang marks the class's vtable used at an evaluated `typeid`, so the virtual members of a class template are instantiated there; kiln and GCC do not.
- clang 19 and 22 compare `typeid(q)` unequal to `typeid(P)` for the `const` copy `q` of a `P` in a non-mutable lambda (they emit the type_info of `const P`); kiln and GCC compare equal ([expr.typeid]/5). The IR test uses `mutable` lambdas for that reason.

### Checks
@@HEAD@@

| what | result |
|---|---|
| new tests, 17 | pass at level 22, and at 19 all but the module test, which needs clang 22; clang 22 and 19 pass every one they can run (`variable-discarded-run.cpp` is skipped for clang, clang 19 passes it by hand); 16 of 17 fail on the base |
| conformance, level 22 | 10279 passed, 2 failed: `lto-two-tu-{full,thin}-lld-run.cpp`, no `lld` on this host; both fail the same way with main (301d44dbb) and the base |
| conformance, level 19 | 10072 passed, 6 failed, 4 errors; the same ten with main and with the base: the two above, three IR tests and one AArch64 IR test, and four `import std` tests without libc++ 19 modules |
| `written_refs` | 683 passed against each clang; `--bmi-kind` 1 and 2: 51 and 52 passed. No golden moves |
| `--written-ref-keys-sweep`, libc++ 19 headers | 9838 passed, 683 skipped; every ratcheted count of the corpus equals the base (`unrecorded-selection` 44212, `unswept:spec-replay` 433, `unswept:hook` 3), so no new ceiling line |
| `kiln_sema --lib` | 251 passed |
| `kiln_driver --lib` (with `format_record`: no format step) | 348 passed, 4 ignored |
| `written_refs_carry`, `pch_snapshot`, `modules_bmi` | 171, 54, 142 passed |
@@LATE@@
| fmt, changelog | clean |

x86_64 host only: the aarch64 lanes, their goldens and their per-test keys ceilings did not run here.

🤖 Generated with [Claude Code](https://claude.com/claude-code)
