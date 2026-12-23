# WP-5619, step 1: variables of a function body that no statement holds

Base: main 15068a2d8. Nothing here is product code: every form below was measured with a throwaway build that switches between them at run time.

## 0. Answers

1. **Confirmed, and there are more of them than reported.** The iterating form leaves `__end` once per statement, plus one or more counting `__iter`. A failed first attempt of the destructuring form leaves its structured binding declaration, and its `__u` for a tuple-like object. All are in instantiations or plain functions, none in a pattern; levels 22 and 19 are the same. Lists, packs (8 forms) and members of an object with static storage leave nothing.
2. **The standard no longer declares `end`.** CWG3140 (accepted March 2026, status C++26) removed it from the rewrite. The brief's premise for (a) was true of N5014 and N5032, not of N5046 or later.
3. **I propose against (a) for `__end`.** (a) changes IR in every iterating form, adds a run-time call of `end()` that the current draft does not make and GCC 16.1 does not make either, and is visible in the AST dump. Proposed instead, **form (c)**: a variable that was only needed to count, or that belongs to an abandoned attempt, loses its initializer once it has served. It stays as an implicit, uninitialized, undeclared variable, as kiln's `__b` and `__idx` already do. Measured: IR, all dumps, evaluation steps and diagnostics are byte-identical to main.
4. **Part B (reflection range thunk): the same mechanism fits**, applied one step later (after the evaluator has compiled the body). 72 variables, 12 thunks, as reported.
5. **Corpus:** in programs without errors my check reports 219 that are kiln's: 134 from expansion statements, 72 from the thunk, and **13 from a source not reported yet** (defaulted `<=>`, section 6). The target was 209.
6. (a) closes **no part** of the related draft on operator lookups without written rows; nor does (c).

## 1. Evidence

The walker starts at every function body (plus constructor initializers and contracts), follows statements, expressions, statement expressions, lambda bodies, init-captures, coroutine bodies and structured bindings, and reports each block variable that has an initializer and was not reached. Flags: `-std=c++26 --target=x86_64-unknown-linux-gnu -fsyntax-only -fclang-compat=22` (or `19`). `xN` is a count; `<unnamed>` is a structured binding declaration.

| # | shape | main, 22 | main, 19 | (a), 22 / 19 | (c), 22 / 19 |
|---|---|---|---|---|---|
| 00 | CONTROL: ordinary statements, every variable held | none | same | none / none | none / none |
| 01 | the brief's program: `constexpr` element, in a template | instantiation:__end x1 | same | none / none | none / none |
| 02 | `auto` element | instantiation:__end x1 | same | none / none | none / none |
| 03 | run-time range | function:__end x1 | same | none / none | none / none |
| 04 | not in a template | function:__end x1 | same | none / none | none / none |
| 05 | dependent range (two templates) | instantiation:__end x2 | same | none / none | none / none |
| 06 | empty range | instantiation:__end x1 | same | none / none | none / none |
| 07 | class iterator, ADL begin/end | instantiation:__end x1; instantiation:__iter x1 | same | none / none | none / none |
| 08 | LIST (4 statements) | none | same | none / none | none / none |
| 09 | MEMBERS / array, static or non-`constexpr` (5 statements) | none | same | none / none | none / none |
| 10 | PACK in a list (2 forms) | none | same | none / none | none / none |
| 11 | members of a LOCAL `constexpr` struct | function:<unnamed> x1; instantiation:<unnamed> x1 | same | none / none | none / none |
| 12 | class iterator, run-time range | instantiation:__end x1 | same | none / none | none / none |
| 13 | class iterator, empty | instantiation:__end x1 | same | none / none | none / none |
| 14 | prvalue range (2 statements) | instantiation:__end x2 | same | none / none | none / none |
| 15 | nested, init-statement, break, continue | instantiation:__end x3; instantiation:__iter x2 | same | none / none | none / none |
| 16 | in a generic lambda | instantiation:__end x1 | same | none / none | none / none |
| 17 | tuple-like, static storage | none | same | none / none | none / none |
| 18 | one-pass count fails, separate count used | instantiation:__end x1; instantiation:__iter x2 | same | none / none | none / none |
| 19 | empty struct | none | same | none / none | none / none |
| 20 | LOCAL `constexpr` tuple-like (the third variable) | function:<unnamed> x1; function:__u x2; instantiation:<unnamed> x1; instantiation:__u x2 | same | none / none | none / none |
| 21 | the same with static storage | none | same | none / none | none / none |
| 22 | PACK, 6 more forms | none | same | none / none | none / none |
| 23 | LOCAL `constexpr` array, and a run-time array | instantiation:<unnamed> x1 | same | none / none | none / none |

- The control reports nothing over 48 block variables in 6 bodies. (My first version reported its init-capture; that was the walker's error and is fixed. All numbers here are from the fixed one.)
- **The cause of `__u` is confirmed**, not only read: `expansion_fallback` first tries a `static` reference, then an automatic one. A build that retires exactly the variables created by a failed attempt removes exactly these rows (20: 6 to 0; 11: 2 to 0; 23: 1 to 0), and with static storage (21), where the first attempt succeeds, there are none.
- Shape 18 leaves **two** `__iter`: the one-pass count is abandoned at the first element and a second count takes over.

## 2. What the standard declares

Source: `source/statements.tex`, [stmt.expand], in the public C++ draft repository, at the tags named; CWG text from the published issue page.

| draft | iterating form declares | N is counted on |
|---|---|---|
| N5014 (P1306R5 wording) | `static constexpr auto&& range`, `static constexpr auto begin`, **`static constexpr auto end = end-expr;`** | the variables `begin`, `end` |
| N5032 | `constexpr auto&& range`, `constexpr auto begin`, **`constexpr auto end = end-expr;`** | the variables `begin`, `end` |
| N5046, N5050, current main | `constexpr`(opt) `decltype(auto) range = (expansion-initializer);`, `constexpr`(opt) `auto begin = begin-expr;` and **no `end`** | `begin-expr`, `end-expr` again, inside a lambda |

Current draft, iterating:
```
{ init-statement
  constexpr(opt) decltype(auto) range = (expansion-initializer);
  constexpr(opt) auto begin = begin-expr;     // see [stmt.ranged]
  S0 ... SN-1 }
N:   [&] consteval { std::ptrdiff_t result = 0; auto b = begin-expr; auto e = end-expr;
                     for (; b != e; ++b) ++result; return result; }()
S_i: { constexpr(opt) auto iter = begin + decltype(begin - begin){i};
       for-range-declaration = *iter;  compound-statement }
```
"The variables range, begin, and iter are defined for exposition only." There is an `iter` for i = 0 ... N-1 only, so **no draft declares kiln's extra `__iter` for i == N**.

- CWG3140 ("Allowing expansion over non-constant std::array") strikes `constexpr auto end = end-expr;` in its proposed resolution, "Accepted at the March, 2026 meeting".
- Enumerating (list, and a pack inside a list): only `for-range-declaration = E_i;` per element, after the init-statement.
- Destructuring: `constexpr(opt) auto&& [u0, ..., uN-1] = expansion-initializer;`, or for N == 0 `constexpr(opt) auto&& range = expansion-initializer;`. One declaration, so an abandoned attempt has no counterpart.

kiln's own spec and the comment in `expansion.rs` already follow the current draft and say `__end` "is not part of the rewrite".

## 3. Proposed form

**(c): retire.** A variable that no statement will ever declare loses its initializer when it is no longer needed:

1. `__end`, and the `__iter` of i == N, right after N is known.
2. Every variable of an abandoned attempt, by one rule used at every place that can abandon one: note the next declaration id on entry; on failure retire what the current function gained since.

Places that can abandon an attempt (1 to 3 shown by a probe; 4 by the corpus rows of failing programs):

| | place | leaves |
|---|---|---|
| 1 | `expansion_iterating`, always | `__end` |
| 2 | `expansion_count_elements`: i == N; or the whole one-pass count | one or more `__iter` |
| 3 | `expansion_fallback`: `static` attempt, and the automatic one if it fails too | the binding declaration, `__u` |
| 4 | error exits of the statement | `__range`, `__begin`, `__end`, `__iter`, and the element variable itself |

The throwaway build covers 1 to 3, not 4: in failing programs it still leaves 45 `__...` / binding variables. Step 2 would cover 4 with the same rule.

**Costs of (c), stated plainly.** (i) The declarations stay in the arena without an initializer; a client that counts *uninitialized* undeclared variables sees `__end` move there, next to `__b` and `__idx`, which are there today. (ii) `end-expr` is no longer reachable from any declaration; it joins the class "counting probes" that spec/ast.md 5.1 already describes (by reading). (iii) An initializer is write-once today, so this needs one new, narrow operation on the declaration arena.

**Alternatives.** (a) see section 4. (b) a mark: works, but adds a field that every consumer must learn, and a snapshot format change. (t) count in a second pass, so that no extra `__iter` is ever made: also byte-identical IR, with less memory but more evaluation (section 4), and it does nothing for `__end` or `__u`.

## 4. What each form changes

Over the shapes above, at both levels (the same at 22 and 19):

| | (a) | (c) |
|---|---|---|
| AST dump | +1 `DeclStmt` line per iterating statement (13 files of 14 iterating) | none |
| AST dump with implicit nodes | +5 to +8 lines per statement (`VarDecl implicit used __end ...` and its initializer) | none |
| written-reference rows with keys | none | none |
| odr-use records | none | none |
| CFG dump | every iterating shape | none |
| IR, -O0 | **every iterating shape** | **none** |

IR and diagnostics over all 126 existing tests that contain `template for` (`-S -emit-llvm`, test's own arguments):

| target | tests that give IR | (a) -O0 differ | (a) -O2 differ | (c) | diagnostics, any form |
|---|---|---|---|---|---|
| x86_64-unknown-linux-gnu, 22 and 19 | 80 | 11 | 2 | 0 | identical |
| aarch64-unknown-linux-gnu, 22 and 19 | 62 | 8 | 2 | 0 | identical |

- **(a) adds a run-time call.** With a non-`constexpr` element, the declared `__end` is initialized at run time:

| program C (appendix) | non-`constexpr` range | `constexpr` range |
|---|---|---|
| GCC 16.1 | begin=1 **end=0** dtor=3 | begin=0 end=0 dtor=0 |
| kiln main, and (c) | begin=1 **end=0** dtor=3 | begin=0 end=0 dtor=3 |
| kiln (a) | begin=1 **end=1** dtor=4 | begin=0 end=0 dtor=4 |

- **Written rows of `end()`:** there are none today, on any node, for either `begin()` or `end()`; nor for `+`, `-`, `!=`, `*`. An ordinary range-based `for` writes range-begin, range-end, range-ne, range-inc and range-deref at the colon. (a) adds none, because rows come from explicit recording and not from a `DeclStmt`.
- **Odr-uses:** `begin`, `end`, `operator+`, `operator!=`, `operator*` are recorded as implicit uses with a witness at the colon; unchanged by both.
- **Evaluation** (the 10,000-element stress test, whole program):

| | evaluations | steps | calls | memory, total live |
|---|---|---|---|---|
| main | 30008 | 120019 | 30006 | 28030693 |
| (a) | 30008 | 120020 | 30006 | 28030890 |
| (c) | 30008 | 120019 | 30006 | 28030693 |
| (t) | 30007 | 140017 | 40005 | 21301283 |

  `end-expr` is not evaluated again by (a) or (c). For shape 20, (c) saves about 1 KB: the evaluator no longer compiles the abandoned constants.
- **Failing `end()`** (program D: non-`constexpr`, past the end, `void`, private, dependent): the diagnostics of all forms are identical to main's. Today's text names the internal variable: "constexpr variable '__end' must be initialized by a constant expression".
- (c) also passes kiln's odr-use, written-reference and declaration-order verifiers on all shapes at both levels, and gives the same IR through a PCH as textually (4 shapes).

## 5. Part B: the reflection range thunk

| file (`meta.define.static/`) | thunks built | variables held by nothing | with (c) |
|---|---|---|---|
| array-from-ranges | 2 | 10 | 0 |
| iterated-range-budget | 1 | 5 | 0 |
| iterated-ranges | 5 | 25 | 0 |
| iterated-ranges-packed | 4 | 32 | 0 |
| **total** | **12** | **72** | **0** |

- **Does the body outlive the evaluation?** Its declarations do; its use does not. The evaluator reads the body once, to compile it, and later calls run the compiled code. Dropping the initializers right after compilation changed no result.
- **Cached and re-used?** Yes, as compiled code per function specialization, not as a body: 12 builds for 12 distinct functions, and a second failing evaluation of the same call did not build again (4 builds for 5 evaluations). So dropping it costs no rebuild. By reading, one caller asks for a body without compiling it; step 2 must check that case.
- **PCH:** carries the compiled code *and*, on main, the 5 variables of the thunk; the consumer builds 0 thunks and sees 5 unheld variables, 0 with (c). **Module image:** does not carry it; the importer builds its own (1 build, 5 unheld on main, 0 with (c)).
- **Memory:** none of the choices changes it. Steps, code size and total memory are equal to the byte on the four files for main, (c) and holding.
- **How common:** of 518 conformance tests that use reflection only these four build a thunk; the 12,000-line reflection stress test, the 2,000-member one, the 100,000-element one and the names workload build none.

| choice | what it changes | verdict |
|---|---|---|
| drop after the evaluator compiled it, as (c) | no dump, IR or diagnostic changed (4 files, and a 5-evaluation failure test) | **fits** |
| the function declaration holds the body | the specialization disappears from the used-but-undefined list (12 rows): the record then says that a library function which the library only declares is defined | not recommended |
| mark | as (b) in part A | possible, no advantage |

**One PR is enough**: the same operation, plus one callback from the evaluator to sema ("this body is compiled").

## 6. The conformance corpus

All 10,554 `.cpp` files, each with its own standard, arguments and modules, `-fsyntax-only`: 6,432 without errors, 4,053 with errors, 69 that ended before the check (mostly tests for another target).

**Programs without errors: 316 rows.**

| cause | rows | files | with (c) |
|---|---|---|---|
| expansion: `__end` | 108 | 25 | 0 |
| expansion: counting `__iter` | 12 | 6 | 0 |
| expansion: binding declaration of the failed attempt | 12 | 5 | 0 |
| expansion: its `__u` | 2 | 1 | 0 |
| reflection range thunk | 72 | 4 | 0 |
| **defaulted `<=>`: `cmp`** | **13** | **7** | 13 |
| not a loss: held by a lambda or a statement expression *outside* a function body | 97 | 16 | 97 |

**Against the reported numbers.** 72 agrees exactly. Expansion statements: 134 here, 137 reported; I cannot account for the 3. The file sets differ (10,554 against 10,534) and I do not have the other list. Kiln's own total is **219, not 209**: +13 for `cmp`, -3 for the difference above. The level-19 sweep gives the same numbers in every row.

**The third source.** To compute the exception specification of a defaulted comparison that has no body yet, sema builds the body and discards it (`resolve_cmp_exc`; its own comment says so). An array member leaves its loop variable `i0` the same way:
```cpp
#include <compare>
struct A { int x; constexpr auto operator<=>(const A &) const = default; };
constexpr bool n = noexcept(A{1} <=> A{2});      // the exception specification first
static_assert((A{1} <=> A{2}) < 0);              // then the definition
struct B { int x[2]; bool operator==(const B &) const = default; };
constexpr bool m = noexcept(B{} == B{});         // an array member: a loop variable
```
reports `cmp` (line 2) and `i0` (line 5), at levels 22 and 19. The retiring rule would fit in one place; not prototyped.

**The 97** are the walker's scope, not lost statements. Each is reached from a lambda or statement expression that sits in a namespace-scope initializer, a default argument, a default member initializer or a requires-clause:
```cpp
auto l = [n = 1] { return n; };                      // init-capture at namespace scope
void f() { struct S { int m = ({ int t = 1; t; }); }; }   // default member initializer of a local class
```
A check that starts only at function bodies must also start there.

**Programs with errors: 199 rows**, where the failed statement is dropped with its variables. By cause, one test each: expansion statement (`stmt.expand/iterating-constant-increment-neg.cpp`); range-based `for` whose range is invalid (`stmt.ranged/invalid-range.cpp`); coroutine whose body cannot be built: `__promise`, parameter copies (`dcl.fct.def.coroutine/promise-delete-ambiguous.cpp`); structured binding whose `get` fails (`dcl.struct.bind/tuple-get-errors.cpp`); lambda with an invalid init-capture (`expr.prim.lambda/errors-init-capture-unexpanded-pack.cpp`).

## 7. Oracles

| compiler | `template for` (`-std=c++26 -fsyntax-only`) |
|---|---|
| GCC 16.1 | accepts the shapes, except those that destructure a **local** `constexpr` object or array (11, 20, 23): "'t' is not a constant expression" |
| clang 22, clang 19 | reject every shape (clang 22: "expected '<' after 'template'") |
| GCC 14.2 | rejects every shape |

So GCC 16.1 is the only oracle here, and there is none for the form that leaves `__u`. No oracle can show the record itself; they were used for acceptance and run-time behaviour.

## 8. The related draft (`begin + i`, `-`, `!=`, `*` without written rows)

No part of it is closed, by (a) or by (c): the written-reference dump with keys is byte-identical to main's over all shapes at both levels. `begin()` and `end()` have no rows either, so that draft could be widened to them.

## 9. Found on the way, not part of this package

1. **kiln rejects a valid program.** kiln compares `begin + i` with `end`; the current draft compares only a copy of `begin`. When `begin + i` has another type without `!=`, kiln says "invalid operands to binary expression ('Plus' and 'const End')", GCC 16.1 accepts and the program returns 0:
```cpp
struct End {};
struct Plus { const int *p; constexpr const int &operator*() const { return *p; } };
struct It { const int *p; constexpr It &operator++() { ++p; return *this; } constexpr bool operator!=(End) const { return *p != 0; } constexpr long operator-(It o) const { return p - o.p; }
            constexpr Plus operator+(long n) const { return {p + n}; } constexpr const int &operator*() const { return *p; } };
struct R { int d[3]; constexpr It begin() const { return {d}; } constexpr It end_() const { return {d + 2}; } constexpr End end() const { return {}; } };
constexpr R gr{{3, 4, 0}};
int f() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }   // begin + i is a Plus, with no operator!=
int g() { int r = 0; template for (int v : gr) { r += v; } return r; }
int main() { return f() == 7 && g() == 7 ? 0 : 1; }
```
2. **A local `constexpr` variable's `constexpr` destructor runs at run time**, visible as dtor=3 against 0 in program C:
```cpp
extern "C" int printf(const char *, ...); int nd;
struct It { int p; constexpr It(int q):p(q){} constexpr ~It(){ if(!__builtin_is_constant_evaluated()) ++nd; } };
void f(){ constexpr It a(1); } void g(){ static constexpr It a(1);} int main(){ f(); printf("%d\n",nd); g(); printf("%d\n",nd);}
```
kiln prints `1 1` at levels 22 and 19; GCC 16.1 and clang 22 print `0 0` in C++26.

## 10. Not proved, not run

- No test suite was run; no golden was refreshed. The effect on goldens is inferred from the dumps above.
- IR was compared for x86_64 and aarch64 Linux on an x86_64 host. No run on aarch64.
- Error exits (section 3, row 4), the `cmp` source and a mark are not prototyped.
- Module replay was checked for the thunk only. That a module image does not carry expansion statements is a reading.
- The sweep covers the main file of each `.cpp` test: no `.c` tests, no extra units, no PCH mode.

## 11. Rulings needed

1. (c) instead of (a) for `__end`, on the evidence of sections 2 and 4?
2. Is it enough that the variable has no initializer, or must the client also be able to recognise it (a mark)?
3. Part B in the same PR, with the same operation?
4. The defaulted `<=>` source: into this package (one more call of the same rule), or filed?
5. Failing programs: the rule for the error exits of expansion statements only (my default), leaving range-based `for`, coroutines and bindings to be filed?

## Appendix: programs

**C** (run-time calls)
```cpp
// How often begin-expr, end-expr and the iterator's copy/destructor run at RUN TIME.
extern "C" int printf(const char *, ...);
int nb, ne, nd;
struct It {
  const int *p; bool live = true;
  constexpr It(const int *q) : p(q) {}
  constexpr It(const It &o) : p(o.p) {}
  constexpr ~It() { if (!__builtin_is_constant_evaluated()) ++nd; }
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
  constexpr It operator+(long n) const { return It(p + n); }
  constexpr long operator-(const It &o) const { return p - o.p; }
  constexpr bool operator!=(const It &o) const { return p != o.p; }
};
struct R {
  int d[2];
  constexpr It begin() const { if (!__builtin_is_constant_evaluated()) ++nb; return It(d); }
  constexpr It end() const { if (!__builtin_is_constant_evaluated()) ++ne; return It(d + 2); }
};
constexpr R gr{{3, 4}};
int rt() { R p{{1, 2}}; int r = 0; template for (auto v : p) { r += v; } return r; }
int ct() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }
int main() {
  int a = rt(); printf("auto:      sum=%d begin=%d end=%d dtor=%d\n", a, nb, ne, nd); nb = ne = nd = 0;
  int b = ct(); printf("constexpr: sum=%d begin=%d end=%d dtor=%d\n", b, nb, ne, nd);
}
```
**D** (failing `end()`)
```cpp
struct N1 { int d[2]; constexpr const int *begin() const { return d; } const int *end() const { return d + 2; } }; constexpr N1 n1{{1, 2}};
int f1() { int r = 0; template for (constexpr int v : n1) r += v; return r; }
int f2() { int r = 0; template for (auto v : n1) r += v; return r; }
struct N2 { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 3; } }; constexpr N2 n2{{1, 2}};
int f3() { int r = 0; template for (constexpr int v : n2) r += v; return r; }
struct N3 { int d[2]; constexpr const int *begin() const { return d; } void end() const {} }; constexpr N3 n3{{1, 2}};
int f4() { int r = 0; template for (constexpr int v : n3) r += v; return r; }
struct N4 { int d[2]; constexpr const int *begin() const { return d; } private: constexpr const int *end() const { return d + 2; } }; constexpr N4 n4{{1, 2}};
int f5() { int r = 0; template for (constexpr int v : n4) r += v; return r; }
template <class T> int g() { int r = 0; template for (constexpr int v : T{{1, 2}}) r += v; return r; }
int u = g<N1>() + g<N2>();
```
**Shapes**

**00-all-held**
```cpp
// control: every initialised variable is held by a statement
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
struct T2 { int x, y; };
template <class T> int f(int n) {
  int r = 0; static int s = 4; auto [p, q] = T2{1, 2};
  if (int k = n; int j = k + 1) r += j;
  switch (int k = n) { case 1: { int z = k; r += z; } }
  while (int w = n--) { int z = w; r += z; }
  for (int i = 0, m = 2; int c = i < m; ++i) r += c;
  for (int b = 1; int v : gr) r += v + b;
  try { int t = 1; r += t; } catch (int e) { int u = e; r += u; }
  auto l = [cap = n](int a) { int in = a + cap; return in; };
  r += ({ int se = 5; se; });
  return r + p + q + s + l(1);
}
int u = f<int>(1);
```
**01-constexpr**
```cpp
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
template <class T> int f() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }
int u = f<int>();
```
**02-auto**
```cpp
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
template <class T> int f() { int r = 0; template for (auto v : gr) { r += v; } return r; }
int u = f<int>();
```
**03-runtime**
```cpp
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
int f(R p) { int r = 0; template for (auto v : p) { r += v; } return r; }
int u = f(gr);
```
**04-plain**
```cpp
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
int f() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }
int u = f();
```
**05-dependent-range**
```cpp
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
template <class T> int f(const T &p) { int r = 0; template for (auto v : p) { r += v; } return r; }
int u = f(gr);
template <const auto &G> int g() { int r = 0; template for (constexpr int v : G) { r += v; } return r; }
int u2 = g<gr>();
```
**06-empty-range**
```cpp
struct E { constexpr const int *begin() const { return nullptr; } constexpr const int *end() const { return nullptr; } }; constexpr E ge{};
template <class T> int f() { int r = 0; template for (constexpr int v : ge) { r += v; } return r; }
int u = f<int>();
```
**07-user-iterator**
```cpp
// class iterator: not a pointer, so N is not counted by end - begin (ADL begin/end)
namespace q {
struct It {
  const int *p;
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
};
constexpr It operator+(It a, long n) { return {a.p + n}; }
constexpr long operator-(It a, It b) { return a.p - b.p; }
constexpr bool operator!=(It a, It b) { return a.p != b.p; }
struct R { int d[2]; };
constexpr It begin(const R &r) { return {r.d}; }
constexpr It end(const R &r) { return {r.d + 2}; }
struct Z {};
constexpr It begin(const Z &) { return {nullptr}; }
constexpr It end(const Z &) { return {nullptr}; }
}
constexpr q::R qr{{1, 2}}; constexpr q::Z qz{};
template <class T> int f() { int r = 0; template for (constexpr int v : qr) { r += v; } return r; }
int u = f<int>();
```
**08-list**
```cpp
struct P { int a, b; };
template <class T> int f() { int r = 0; template for (auto v : {1, 2, 3}) { r += v; } template for (auto [a, b] : {P{1, 2}, P{3, 4}}) { r += a + b; } return r; }
int u = f<int>();
int g() { int r = 0; template for (constexpr int v : {1, 2, 3}) { r += v; } return r; }
```
**09-members**
```cpp
struct P { int a, b; }; P gp{1, 2}; constexpr P cp{1, 2}; constexpr int arr[2] = {1, 2};
template <class T> int f() { int r = 0; P p{1, 2}; template for (auto v : p) { r += v; } template for (auto v : gp) { r += v; } return r; }
int u = f<int>();
template <class T> int g() { int r = 0; template for (constexpr auto v : cp) { r += v; } template for (constexpr auto v : arr) { r += v; } return r; }
int u2 = g<int>();
int h() { int r = 0; template for (constexpr auto v : cp) { r += v; } return r; }
```
**10-pack**
```cpp
template <class... Ts> int f(Ts... ts) { int r = 0; template for (auto v : {ts...}) { r += v; } return r; }
int u = f(1, 2L, 'c');
template <int... Is> int g() { int r = 0; template for (constexpr int v : {Is...}) { r += v; } return r; }
int u2 = g<1, 2, 3>();
```
**11-members-constexpr-local**
```cpp
// constexpr destructuring over an automatic constexpr object (C++26, P2686): 'static' is tried first
struct P { int a, b; };
template <class T> int f() { int r = 0; constexpr P p{1, 2}; template for (constexpr auto v : p) { r += v; } return r; }
int u = f<int>();
int g() { int r = 0; constexpr P p{1, 2}; template for (constexpr auto v : p) { r += v; } return r; }
```
**12-user-iterator-auto**
```cpp
namespace q {
struct It {
  const int *p;
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
};
constexpr It operator+(It a, long n) { return {a.p + n}; }
constexpr long operator-(It a, It b) { return a.p - b.p; }
constexpr bool operator!=(It a, It b) { return a.p != b.p; }
struct R { int d[2]; };
constexpr It begin(const R &r) { return {r.d}; }
constexpr It end(const R &r) { return {r.d + 2}; }
struct Z {};
constexpr It begin(const Z &) { return {nullptr}; }
constexpr It end(const Z &) { return {nullptr}; }
}
constexpr q::R qr{{1, 2}}; constexpr q::Z qz{};
template <class T> int f(q::R p) { int r = 0; template for (auto v : p) { r += v; } return r; }
int u = f<int>(qr);
```
**13-user-iterator-empty**
```cpp
namespace q {
struct It {
  const int *p;
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
};
constexpr It operator+(It a, long n) { return {a.p + n}; }
constexpr long operator-(It a, It b) { return a.p - b.p; }
constexpr bool operator!=(It a, It b) { return a.p != b.p; }
struct R { int d[2]; };
constexpr It begin(const R &r) { return {r.d}; }
constexpr It end(const R &r) { return {r.d + 2}; }
struct Z {};
constexpr It begin(const Z &) { return {nullptr}; }
constexpr It end(const Z &) { return {nullptr}; }
}
constexpr q::R qr{{1, 2}}; constexpr q::Z qz{};
template <class T> int f() { int r = 0; template for (constexpr int v : qz) { r += v; } return r; }
int u = f<int>();
```
**14-prvalue-range**
```cpp
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
constexpr R mk() { return {{5, 6}}; }
template <class T> int f() { int r = 0; template for (constexpr int v : mk()) { r += v; } template for (auto v : mk()) { r += v; } return r; }
int u = f<int>();
```
**15-nested-init-break**
```cpp
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
namespace q {
struct It {
  const int *p;
  constexpr int operator*() const { return *p; }
  constexpr It &operator++() { ++p; return *this; }
};
constexpr It operator+(It a, long n) { return {a.p + n}; }
constexpr long operator-(It a, It b) { return a.p - b.p; }
constexpr bool operator!=(It a, It b) { return a.p != b.p; }
struct R { int d[2]; };
constexpr It begin(const R &r) { return {r.d}; }
constexpr It end(const R &r) { return {r.d + 2}; }
struct Z {};
constexpr It begin(const Z &) { return {nullptr}; }
constexpr It end(const Z &) { return {nullptr}; }
}
constexpr q::R qr{{1, 2}}; constexpr q::Z qz{};
template <class T> int f() { int r = 0; template for (int b = 1; constexpr int v : gr) { template for (constexpr int w : qr) { if (w == 2) break; if (v == 3) continue; r += v * w + b; } } return r; }
int u = f<int>();
```
**16-lambda**
```cpp
struct R { int d[2]; constexpr const int *begin() const { return d; } constexpr const int *end() const { return d + 2; } }; constexpr R gr{{3, 4}};
template <class T> int f() { auto l = [](auto x) { int r = x; template for (constexpr int v : gr) { r += v; } return r; }; return l(1); }
int u = f<int>();
```
**17-tuple-like**
```cpp
namespace std { template <class T> struct tuple_size; template <unsigned long I, class T> struct tuple_element; }
struct T { int x, y; template <unsigned long I> constexpr int get() const { return I ? y : x; } };
template <> struct std::tuple_size<T> { static constexpr unsigned long value = 2; };
template <unsigned long I> struct std::tuple_element<I, T> { using type = int; };
constexpr T gt{1, 2};
template <class U> int f() { int r = 0; template for (auto v : gt) { r += v; } return r; }
int u = f<int>();
template <class U> int g() { int r = 0; constexpr T t{1, 2}; template for (constexpr auto v : t) { r += v; } return r; }
```
**18-one-pass-falls-back**
```cpp
// begin + i has another type (It2) whose != takes only an rvalue: the one-pass count fails on the named __iter, the separate count works
struct It2 { const int *p; constexpr int operator*() const { return *p; } };
struct It {
  const int *p;
  constexpr It &operator++() { ++p; return *this; }
  constexpr It2 operator+(long n) const { return {p + n}; }
  constexpr long operator-(It o) const { return p - o.p; }
  constexpr bool operator!=(It o) const { return p != o.p; }
};
constexpr bool operator!=(It2 &&a, It b) { return a.p != b.p; }
struct R { int d[2]; constexpr It begin() const { return {d}; } constexpr It end() const { return {d + 2}; } }; constexpr R gr{{3, 4}};
template <class T> int f() { int r = 0; template for (constexpr int v : gr) { r += v; } return r; }
int u = f<int>();
```
**19-empty-struct**
```cpp
struct S {}; constexpr S gs{};
template <class T> int f() { int r = 0; S s; template for (auto v : s) { r += v; } template for (constexpr auto v : gs) { r += v; } return r; }
int u = f<int>();
```
**20-local-constexpr-tuple**
```cpp
// the coordinator's third variable: a LOCAL constexpr tuple-like object, constexpr elements
namespace std { template <class T> struct tuple_size; template <unsigned long I, class T> struct tuple_element; }
struct P { int x, y; template <unsigned long I> constexpr const int &get() const { return I ? y : x; } };
template <> struct std::tuple_size<P> { static constexpr unsigned long value = 2; };
template <> struct std::tuple_size<const P> { static constexpr unsigned long value = 2; };
template <unsigned long I> struct std::tuple_element<I, P> { using type = int; };
template <unsigned long I> struct std::tuple_element<I, const P> { using type = const int; };
int f() { int r = 0; constexpr P t{3, 4}; template for (constexpr auto x : t) { r += x; } return r; }
template <class T> int g() { int r = 0; constexpr P t{3, 4}; template for (constexpr auto x : t) { r += x; } return r; }
int u = g<int>();
```
**21-static-constexpr-tuple**
```cpp
// the same object with static storage: the first attempt binds
namespace std { template <class T> struct tuple_size; template <unsigned long I, class T> struct tuple_element; }
struct P { int x, y; template <unsigned long I> constexpr const int &get() const { return I ? y : x; } };
template <> struct std::tuple_size<P> { static constexpr unsigned long value = 2; };
template <> struct std::tuple_size<const P> { static constexpr unsigned long value = 2; };
template <unsigned long I> struct std::tuple_element<I, P> { using type = int; };
template <unsigned long I> struct std::tuple_element<I, const P> { using type = const int; };
constexpr P gt{3, 4};
int f() { int r = 0; template for (constexpr auto x : gt) { r += x; } return r; }
template <class T> int g() { int r = 0; static constexpr P t{3, 4}; template for (constexpr auto x : t) { r += x; } return r; }
int u = g<int>();
```
**22-pack-forms**
```cpp
// packs: auto, constexpr, empty, types' sizes, braced, in a lambda
struct S { int a; constexpr S(int x) : a(x) {} };
template <class... T> int a(T... t) { int r = 0; template for (auto v : {t...}) { r += v; } return r; }
template <int... I> int b() { int r = 0; template for (constexpr auto v : {I...}) { r += v; } return r; }
template <class... T> int c(const T &...t) { int r = 0; template for (const auto &v : {t...}) { r += v; } return r; }
template <class... T> int d() { int r = 0; template for (auto v : {sizeof(T)...}) { r += (int)v; } return r; }
template <class... T> int e(T... t) { int r = 0; template for (S v : {{t}...}) { r += v.a; } return r; }
template <class... T> int g(T... t) { return [&](auto... q) { int r = 0; template for (auto v : {q..., t...}) { r += v; } return r; }(1, 2); }
int u = a() + a(1, 2) + b<>() + b<1, 2>() + c(1, 2) + d<int, char>() + e(1, 2) + g(3, 4);
```
**23-array**
```cpp
// a local constexpr array (destructured), and a run-time one
template <class T> int f() { int r = 0; constexpr int a[2] = {1, 2}; template for (constexpr auto x : a) { r += x; } int b[2] = {1, 2}; template for (auto &x : b) { r += x; } return r; }
int u = f<int>();
```
