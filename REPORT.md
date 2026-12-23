# WP-5799 step 1: what a default member initializer starts with g++ and not with clang

Base: kiln main 391fc8439. No code of this package exists yet. Compilers: g++ 13, 14, 16.1; clang 19, 22; kiln at levels 22 and 19.
Every matrix row was compiled to an object file with `-O0|-O2 -std=c++17|20|23 -c`, no other option for g++ and clang; kiln also got `--target=x86_64-unknown-linux-gnu -fclang-compat=22|19`. The object files were read with `nm -C --defined-only` (is `X<int>::m` defined, with its guard variable) and `readelf -S` (is there an `.init_array`).

**Warning options.** The programs were first compiled with `-w`, then all again without it, with all seven compiler configurations, both optimization levels and all three standards: the 222 programs of the matrix (9170 compiles, the error rows included) and the 63 other programs of sections 2, 3, 5 and 7, the reverse form and the rejected programs included (2646 compiles, or compile and run). **0 rows changed**, and the text of every error is the same. The module and precompiled-header rows (C++20) and the check of option C on the matrix were repeated without `-w` too: no change. Only the counts over the 429 units and the cost table still rest on runs with `-w`; section 5 says so there.

## 1. Answer in short

- g++ instantiates what a default member initializer names **at the class**, when the class is not inside a template. clang (and kiln) do it only where a constructor or an aggregate initialization uses the initializer. All three g++ versions agree with each other in every row, at both optimization levels and in all three standards.
- **The same difference exists for default arguments.** The request said there is none. That holds for `void h(F f = 1)`, but not for `void h(F f = F(1))`, `void h(int a = g<int>())` or `void h(int *a = &X<int>::m)`: g++ starts the variable there although no call takes the argument.
- The standard ([temp.inst]) sides with clang. kiln should not change what it instantiates and should not diagnose anything new.
- kiln **already keeps** the list that is needed: for every default member initializer and default argument, the functions and variables it names whose use is held back. The list is kept today in precompiled headers, header units and modules. The record is one scan of that list at the end of the unit.
- The literal flag "a non-template class has a default member initializer that nothing used" would be set in **403 of 429** real units. The flag proposed here is set in **23 of 429** and in none of the 8 all-headers units.
- In **none** of the 429 units does g++'s behaviour really start one more variable (kiln made to instantiate at the class, compared with kiln as it is). So every one of the 23 is a false alarm; a second, separate run can clear them (section 5, option D).

## 2. The program that decides a result

Header `h.h`:

```cpp
inline int n = 0; inline int next() { return ++n; }
template <class T> struct X { static int m; }; template <class T> int X<T>::m = next();
struct F { int *p; template <class T> F(T) : p(&X<T>::m) {} };
template <class T> int g2() { return X<T>::m; } template <class T> int g1() { return g2<T>(); }
template <class T> auto af() { return X<T>::m; } template <class T> struct C { decltype(af<T>()) k; };
struct B {}; template <class U, class V> int hit(const U &, const V &) { return 0; }
namespace legacy {} namespace acme { int hit(const B &, C<long>); }
```

Unit ("after" = `legacy` replaced by `acme` in both places):

```cpp
#include "h.h"
namespace legacy { struct E : B {}; }
using U = decltype(hit(legacy::E{}, 0));
struct S { F f = 1; };
int main() { return g1<long>(); }
```

Exit codes, the same at C++17, 20 and 23, `-O0` and `-O2`:

| program | g++ 13 / 14 / 16.1 | clang 19 / 22 | kiln 22 / 19 |
|---|---|---|---|
| as above, before -> after | 2 -> 1 | 1 -> 1 | 1 -> 1 |
| without `struct S` | 1 -> 1 | 1 -> 1 | 1 -> 1 |
| `int *p = &X<int>::m;` instead of `S` | 2 -> 1 | 2 -> 1 | 2 -> 1 |
| `S` local in an ordinary function nobody calls | 2 -> 1 | 1 -> 1 | 1 -> 1 |

**What a reader sees for this unit today** (WP-5604's summary, both before and after): `instantiated_startup=1 two_startup_actions=0`, one start-up action, `X<long>::m`. That reads as "one start, so no order", which is wrong for g++. The per-variable facts hold `X<long>::m` only; `X<int>::m` is not defined in kiln's tree, so there is no variable to put a fact on.

**With the proposed flag**, before and after: the same two bits, plus `may_start_more=1`. A reader must then treat the unit as having a further start in an unknown place: an instantiated start exists, and there may be two. (Checked with a throwaway build: the flag is set for both forms of this unit and not set without `struct S`.)

### The reverse form

Header as above, with these lines instead of `af`, `C`, `acme::hit`:

```cpp
template <class T> auto k() { struct S { F f = 1; }; return 0; }
template <class T> struct C { decltype(k<T>()) v; };
namespace legacy {} namespace acme { int hit(const B &, C<int>); }
```

Unit: `namespace legacy { struct E : B {}; } using U = decltype(hit(legacy::E{}, 0L)); int main() { return X<long>::m; }`. Before -> after: g++ 13 / 14 / 16.1 give 1 -> 1, clang 19 / 22 and kiln 22 / 19 give 1 -> 2. After the move both sides define `X<int>::m`; clang starts it before `X<long>::m`, g++ after it. **kiln follows clang here and its own facts already show it**: the summary goes from one start to two (`two_startup_actions=1`). No new record is needed for clang's side.

So the record says "an instantiation that some supported compiler performs and this level does not". It must not be called "g++ only".

## 3. The matrix (a)

The full table is in the appendix. In short, "g++ more" = g++ starts the variable and clang does not:

| | g++ more | no difference |
|---|---|---|
| constructor of `S` | none; declared only; defaulted, unused; deleted; defined with another value for the member (g++ starts both, clang one); aggregate given another value; only `sizeof(S)` or `noexcept(S())` | defined and using the initializer (also inline and never called) |
| member | class type, array, reference, scalar, bit-field, pointer, aggregate | static inline member |
| initializer | `= 1`, `{1}`, `= {1}`, `= F(1)`, a call, a function's address or name, a variable template or its address, `new`, `false ? g<int>() : 0`, comma, a function name or a string converted through a constructor template | a lambda (all start); `sizeof`, `decltype`, `noexcept`, `requires` (none start); a constexpr function or a function with a deduced return type (instantiated at once by all) |
| place | nested, private nested, anonymous namespace, unnamed, local in an ordinary function or a lambda, union, anonymous union member, base class, class with virtual functions, explicit specialization, explicitly specialized member class | |

**Where g++'s behaviour stops:** a class template and everything inside one (also when it is complete, explicitly instantiated or a partial specialization, and also when the initializer does not depend on the parameter), and the pattern of a function template. An explicit specialization is an ordinary class.

**Default arguments:** g++ starts what the argument's own expression names, and does not start what only the conversion to the parameter needs. Not started: `F f = 1`, `F f = {1}`, `const F &f = 1`, `A a = {1}` with `struct A { F f; }`, `int (*p)() = &g<int>`, `int a = R()` through a conversion function template. Started: `F f = F(1)`, `F f = {F(1)}`, `int a = k(1)` with `int k(F)`. Default arguments of function templates and of class template members are not started.

**Modules and precompiled headers** (`struct S { F f = 1; };` in the header or interface): g++ 16.1 starts `X<int>::m` in the object of the module interface and not in the importer's; for a header unit in the object of the importer, even one that does not use `S`; for a precompiled header in the object of the user. With kiln, a throwaway build finds the held-back entry in all of them: text, precompiled header, header unit, module interface, importer.

### Initializers that are wrong for the specialization

Does g++ reject a program that clang accepts? **Yes.** All rows at C++17 / 20 / 23 unless noted:

| program | g++ 13 / 14 / 16.1 | clang 19 / 22 | kiln 22 / 19 |
|---|---|---|---|
| `struct F { template <class T> F(T) { T::nope; } }; struct S { F f = 1; };` | error | accepted | accepted |
| `template <class T> int g() { return T::nope; } struct S { int a = g<int>(); };` | error | accepted | accepted |
| the same with `void h(int a = g<int>());` | error | accepted | accepted |
| a failing `static_assert` in `g`, and `S() : a(0) {}` | error | accepted | accepted |
| `struct Inc; struct S { std::unique_ptr<Inc> p = nullptr; S(); ~S(); };` | error | accepted at 17 and 20, error at 23 | as clang |
| the same with `p{}` | accepted | accepted | accepted |
| `auto g()` or `constexpr int g()` instead of `int g()` | error | error | error |

At C++23 `std::unique_ptr`'s destructor is constexpr, so clang instantiates it too.

## 4. What the standard says (b)

[basic.def.odr]/3 and /8 alone would favour g++: the initializer is not an unevaluated operand, so the functions it names are odr-used. But [temp.inst] rules on exactly this case. C++23 (N4950) [temp.inst]/11:

> The use of a template specialization in a default argument or default member initializer shall not cause the template to be implicitly instantiated except where needed to determine the correctness of the default argument or default member initializer. The use of a default argument in a function call causes specializations in the default argument to be implicitly instantiated. Similarly, the use of a default member initializer in a constructor definition or an aggregate initialization causes specializations in the default member initializer to be instantiated.

- N4659 (C++17), N4861 and N4868 (C++20) have the sentence for default **arguments** only. The words on default member initializers came with CWG 2631. For C++17 and C++20 read literally, the member initializer case is therefore not ruled; for default arguments g++ is outside the rule in every standard checked.
- "Needed to determine the correctness" covers a class that must be complete and a deduced return type. It does not cover the body of a constructor template or the initializer of a static data member. So clang is right for `F f = 1`, and g++ rejects valid programs in the table above.
- **Recommendation: no diagnostic at any level.** kiln accepts what clang accepts. (A reader who wants to know whether g++ would reject the unit can use option D below.)

## 5. How kiln can record it (c)

The list exists: `deferred_default_uses`, keyed by the initializer's expression. It is always filled, in every compile.

| option | what it says | set in 429 units | all-headers units (8) | cost |
|---|---|---|---|---|
| A. "a non-template class has a default member initializer nothing used" | nothing about templates | 403 | 8 | not measured apart |
| B. the held-back list of an initializer or argument written outside templates names a template instance that this unit did not instantiate | names the entity | 400 | 4 | see C |
| **C. as B, but for a default argument only what its own expression names** | names the entity | **23** (12 by a member initializer) | **0** | below the noise |
| D. a **separate** run that instantiates at the class, as g++ does | the variables themselves | 0 | 0 | one more run, only for flagged units |

- **Why B is useless and C is not:** one declaration in the C++ library, the constructor `std::ios_base::failure(const std::string &, const std::error_code & = std::io_errc::stream)`, sets B in all 400 units. It is a pure conversion, which g++ does not instantiate (section 3).
- **C is right on the matrix**, with two conditions named below: of the 66 rows where g++ starts more than kiln, C flags 65. The one it does not flag is `void h(G<int> a = {})` with `template <class T> struct G { F f = 1; };`. There **all five** compilers start the variable and only kiln does not: a fault of kiln today (section 7, fault 1), not a difference between compilers. C is set without need in 3 of the 136 rows where g++ and kiln start the same number. In the remaining 12 rows kiln starts more than g++ (fault 5 of section 7, and classes nested in a local class of an instantiated function template, where kiln follows clang). Rows that g++ rejects are left out.
- **Every count and check on the 429 units in this section, g++ 14's included, was taken with `-w`** (it is in the units' own command lines). The rerun without it belongs to step 2, together with the full run of C.
- **How the 23 was counted:** B was counted on all 429 units, each compiled whole. Its hits come from 33 different pairs of (declaration, named instance). C was then decided for each of the 33 pairs, in 9 units that together contain all of them, plus the 8 all-headers units, and carried over to the other units with the same pair. A full run of C over the 429 units was not made.
- **D reproduces g++:** on the matrix it starts everything g++ starts, in every row, and more only in 6 default-argument rows (pure conversions, which D as tried does not leave out). On the 429 units it starts the same variables as the normal run, with no new error. As an independent check, the same 429 units give 212 start-up actions in 73 units, none from a template, which is what WP-5604's sweep found. g++ 14 itself was run on 13 of the 17 units above (all but the four with libc++): no object has a guard variable of a template's variable.
- **D must be a separate run.** In the same run it would create instances, change the tree and the diagnostics, and so break "kiln's own answer stays clang's". Undoing it in the same run was not tried.
- **Not proposed: a walk over the patterns** ("could this constructor template reach a variable?"). A dependent call in the pattern has no answer without instantiating. The most frequent instance, `std::error_code`'s constructor template, has one (`make_error_code(e)`), so the walk would have to answer "unknown" there.

**Cost**, instructions in user mode, whole run with `-fsyntax-only`. These runs also had `-w`; the rerun without it belongs to step 2:

| | C++23 all headers, libstdc++ | C++23 all headers, libc++ |
|---|---|---|
| main, facts off | 10 826 305 124 (-0.087%) | 10 081 947 776 (-0.051%) |
| main, facts on | 10 835 733 892 (0) | 10 087 101 246 (0) |
| main, facts on, run again | +0.019% | +0.002% |
| throwaway build with C's recording, facts on | +0.002% | +0.022% |
| option D | +0.017% | +0.003% |

The scan itself is not in these figures. It was timed apart, on a loaded host: 20 and 9 microseconds for these two units, at most 76 for the largest of the 17. Wall time of whole runs was not measured. Off costs nothing if the recording is behind the switch of the start-up facts.

**A format change is needed.** The held-back list itself is carried in precompiled headers and module images. Two things C needs are not: where a default argument's own expression ends in the list, and that an entry was written outside templates (for an explicitly specialized member class the tree alone did not tell the probe). Both have to go into the snapshot and the image, so both version numbers rise. An entry that comes without them must count as flagged.

### Two conditions for C to be fail-closed

1. **Instances under `extern template` count too.** The probe left them out and that was wrong: with `template <class T> struct G { static int s() { return X<T>::m; } }; extern template struct G<int>; struct S { int a = G<int>::s(); };` all g++ versions start `X<int>::m`, and clang and kiln do not. Counting them changes no unit's flag: the units hold no such pair.
2. **Implicitly defined functions count too.** `struct M { G<int> g; }; struct S { M m = M(); };`, with a constructor of `G` that uses `X<T>::m`: g++ starts, clang does not. kiln today defines `M::M` at once and starts the variable, so its own facts show it. The day kiln follows clang there, the flag has to carry it. The same holds for a variable named directly (`int *a = &X<int>::m`). Both belong in the rule and in the tests now.

**The rule in one sentence:** the flag is set when a default member initializer, or the own expression of a default argument, written outside every template, names a function or variable that is a template instance or is implicitly defined, that has a definition to instantiate, and that this unit has not defined at its end.

## 6. Where it fits (d), and the recommendation (e)

- **A bit of its own in WP-5604's summary**, not the two existing bits. The two bits are kiln's own answer; the new one must never be read as that. The specification states the reader's rule: *with `may_start_more` set, a reader that does not know the compiler must treat both other bits as set.* No reader exists yet, so nobody can be left reading the old two bits alone.
- **The per-variable facts of WP-5584 / WP-5687: nothing.** The variable is not defined in the tree. If a reader needs to say why, the unit record can carry the first few (class or function, named instance, place); the probe printed exactly that.
- **From WP-5584's new head** nothing is needed. From WP-5604 the place where the summary is made. The package should therefore be built on WP-5604.
- **Recommendation: option C now, option D only on demand** (a switch for a separate run on flagged units), decided after the tooling client has counted C on its code. 23 of 429 units are LLVM code of one style; its code may differ.
- **Modules:** an importer also sees the entries of a named module's interface, though g++ starts those only in the interface's object. Flagging importers too is safe and simple; leaving them out is a later refinement.

**Hours to a gated head.** Measured here: the throwaway build, printing and option D included, is one file of about 170 lines and calls at three places of the parser; one release build took 4 min 39 s to 5 min 22 s on the loaded host; a unit took about 5 s with one worker, so one run over the 429 units takes about 36 minutes. Not known, and so not estimated: the time of the long gates and of the review rounds, and when WP-5604 leaves its wait for WP-5584.

## 7. Faults of kiln found on the way (main 391fc8439, both levels; not part of this package)

Missing starts; all five other compilers start `X<int>::m`:

1. A class template whose default member initializer is used inside another one: `template <class T> struct G { F f = 1; }; struct S { G<int> a{}; };`, also `= {}`, `= G<int>()` and `void h(G<int> a = {})`.
2. A dependent default argument used inside a default member initializer or default argument: `template <class T> int gd(T, int = g<T>()) { return 0; } struct S { int a = gd(1); };`, also for a constructor template and in `void h(int a = gd(1))`. With `int gn(int, int = g<int>())` kiln is right. (Other compilers tested at C++20, kiln at C++17, 20 and 23.)

These two are omissions in kiln's own facts and code, and C leans on them: until they are fixed, C must also count what a default argument's conversion takes from a nested default.

Valid programs rejected (clang 19 and 22 accept; g++ rejects, see section 4):

3. `template <class T> struct X { static int m; }; template <class T> int X<T>::m = T::nope; struct S { int *a = &X<int>::m; };`
4. At C++17 `struct Inc; struct S { std::vector<Inc> v = {}; S(); ~S(); };`. Reduced, at C++17 and 20:
   ```cpp
   struct I { I() {} };
   template <class T> struct B { I i; T *a, *b; ~B() { long n = a - b; } };
   template <class T> struct V : B<T> { V() = default; V(const V &) {} ~V() {} };
   struct Inc;
   struct S { V<Inc> v = {}; S(); ~S(); };
   ```

More starts than clang:

5. A variable named directly in an unused initializer or default argument, or not dependently in an uninstantiated template (`&X<int>::m`, `v<int>`); an implicitly defined function named there (condition 2 above). 3 and 4 look like the same cause; this was not checked in the code.
6. `struct S { F f = 1; }; struct Q { S s{}; };` at level 19: clang 19 does not start it, clang 22 and kiln at both levels do.
7. `template <class T> auto k() { struct S { F f = T(1); S() : f(0L) {} }; return 0; }` in the reverse program: clang 1 -> 1, kiln 1 -> 2.

The other way, clang starts and kiln (like g++) does not:

8. `template <class T> constexpr int ce(bool b) { return b ? 1 : X<T>::m; } template <int N = ce<int>(true)> struct S;`

## 8. Decisions needed

1. Scope: default member initializers **and** default arguments (recommended), or member initializers only? With members only, g++'s starts from default arguments stay unrecorded.
2. A bit of its own with the reader's rule (recommended), or the two existing bits set?
3. Option C now, D later on demand?
4. The name: `may_start_more` is a working name.
5. Faults 1 and 2: a package of their own before this one (recommended, they are omissions), and 3 to 8 after it?

## Appendix: the matrix

Every program starts with this prelude:

```cpp
int e();
template <class T> struct X { static int m; };
template <class T> int X<T>::m = e();
struct F { int *p; template <class T> F(T) : p(&X<T>::m) {} };
template <class T> int g() { return X<T>::m; }
template <class T> int v = e();
```

A cell names the variables that the object file defines; "none" = none. The cells hold for `-O0` and `-O2` and for C++17, 20 and 23 unless a standard is named. kiln's two levels agree in every row. The six rows where g++ reports an error use a lambda with a local class inside `sizeof`, which g++ does not allow.

| program after the prelude | g++ 13 / 14 / 16.1 | clang 19 | clang 22 | kiln |
|---|---|---|---|---|
| `struct S { F f = 1; }; S s;` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `inline void k() { F f = 1; }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `static void k() { F f = 1; }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { F f = 1; };` | X<int>::m | none | none | none |
| `struct S { F f = 1; S(); }; S::S() : f(2L) {}` | X<int>::m,X<long>::m | X<long>::m | X<long>::m | X<long>::m |
| `struct S { F f = 1; S(); }; S::S() {}` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { F f = 1; S(); };` | X<int>::m | none | none | none |
| `struct S { F f = 1; S() {} };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { F f = 1; S() : f(2L) {} };` | X<int>::m,X<long>::m | X<long>::m | X<long>::m | X<long>::m |
| `struct S { int a = g<int>(); constexpr S() {} };` | X<int>::m | error (20); X<int>::m (23) | error (20); X<int>::m (23) | error (20); X<int>::m (23) |
| `struct S { F f = 1; S() = default; };` | X<int>::m | none | none | none |
| `struct S { F f = 1; S() = default; }; void k() { S s; }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { F f = 1; S(); }; S::S() = default;` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { F f = 1; S() = delete; };` | X<int>::m | none | none | none |
| `class S { F f = 1; S() {} };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { F f = 1; }; S s{F(2L)};` | X<int>::m,X<long>::m | X<long>::m | X<long>::m | X<long>::m |
| `struct S { F f = 1; }; S s{};` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { F f = 1; }; int n = sizeof(S);` | X<int>::m | none | none | none |
| `struct S { F f = 1; }; int n = sizeof(S{});` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { F f = 1; }; bool n = noexcept(S());` | X<int>::m | none | none | none |
| `struct S { F f[2] = {1, 2L}; };` | X<int>::m,X<long>::m | none | none | none |
| `struct S { const F &f = 1; };` | X<int>::m | none | none | none |
| `struct S { int a = X<int>::m; };` | X<int>::m | none | none | X<int>::m |
| `struct S { int a : 4 = X<int>::m; };` | X<int>::m | none | none | X<int>::m |
| `struct S { int *a = &X<int>::m; };` | X<int>::m | none | none | X<int>::m |
| `struct S { static inline F f = 1; };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct A { F a; F b; }; struct S { A a = {1, 2L}; };` | X<int>::m,X<long>::m | none | none | none |
| `struct S { F f = 1; }; struct Q { S s = S(); };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { F f = 1; }; struct Q { S s{}; };` | X<int>::m | none | X<int>::m | X<int>::m |
| `struct S { F f = 1; }; struct Q { S s; };` | X<int>::m | none | none | none |
| `struct S { F f{1}; };` | X<int>::m | none | none | none |
| `struct S { F f = {1}; };` | X<int>::m | none | none | none |
| `struct S { F f = F(1); };` | X<int>::m | none | none | none |
| `struct S { int a = g<int>(); };` | X<int>::m | none | none | none |
| `int h(F); struct S { int a = h(1); };` | X<int>::m | none | none | none |
| `struct S { int (*a)() = &g<int>; };` | X<int>::m | none | none | none |
| `struct S { int (*a)() = g<int>; };` | X<int>::m | none | none | none |
| `struct S { int *a = &v<int>; };` | v<int> | none | none | v<int> |
| `struct S { int a = v<int>; };` | v<int> | none | none | v<int> |
| `struct S { int a = [] { return X<int>::m; }(); };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { int (*a)() = [] { return X<int>::m; }; };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { int (*a)(int) = [](auto x) { return X<decltype(x)>::m; }; };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { int a = [](auto x) { return X<decltype(x)>::m; }(1); };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int h(int a = g<int>()); struct S { int a = h(); };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { F *a = new F(1); };` | X<int>::m | none | none | none |
| `struct S { int a = false ? g<int>() : 0; };` | X<int>::m | none | none | none |
| `struct S { int a = sizeof(X<int>::m); };` | none | none | none | none |
| `struct S { int a = sizeof(g<int>()); };` | none | none | none | none |
| `struct S { bool a = noexcept(g<int>()); };` | none | none | none | none |
| `struct S { decltype(g<int>()) a = 0; };` | none | none | none | none |
| `struct S { int a = (X<int>::m, 0); };` | X<int>::m | none | none | X<int>::m |
| `int fn(int); struct S { F f = fn; };` | X<int (*)(int)>::m | none | none | none |
| `struct S { F f = "x"; };` | X<char const*>::m | none | none | none |
| `template <class T> struct Y { static const int c = 3; static int n; }; template <class T> const int Y<T>::c; struct S { int a = Y<int>::c; };` | none | none | none | none |
| `struct O { struct S { F f = 1; }; };` | X<int>::m | none | none | none |
| `class O { struct S { F f = 1; }; };` | X<int>::m | none | none | none |
| `namespace { struct S { F f = 1; }; }` | X<int>::m | none | none | none |
| `struct { F f = 1; } *q;` | X<int>::m | none | none | none |
| `typedef struct { F f = 1; } S;` | X<int>::m | none | none | none |
| `void k() { struct S { F f = 1; }; }` | X<int>::m | none | none | none |
| `inline void k() { struct S { F f = 1; }; }` | X<int>::m | none | none | none |
| `static void k() { struct S { F f = 1; }; }` | X<int>::m | none | none | none |
| `int n = [] { struct S { F f = 1; }; return 0; }();` | X<int>::m | none | none | none |
| `template <class T> void k() { struct S { F f = 1; }; }` | none | none | none | none |
| `template <class T> void k() { struct S { F f = 1; }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `extern "C++" { struct S { F f = 1; }; }` | X<int>::m | none | none | none |
| `union U { F f = 1; };` | X<int>::m | none | none | none |
| `union U { int i; F f = 1; };` | X<int>::m | none | none | none |
| `struct S { union { int i; F f = 1; }; };` | X<int>::m | none | none | none |
| `struct S { union { int i; F f = 1; }; S() : i(0) {} }; S s;` | X<int>::m | none | none | none |
| `struct B { F f = 1; }; struct D : B { D(int); };` | X<int>::m | none | none | none |
| `struct S { F f = 1; virtual void h(); };` | X<int>::m | none | none | none |
| `template <class T> struct S { F f = 1; };` | none | none | none | none |
| `template <class T> struct S { F f = 1; }; S<int> *q;` | none | none | none | none |
| `template <class T> struct S { F f = 1; }; int n = sizeof(S<int>);` | none | none | none | none |
| `template <class T> struct S { F f = 1; }; template struct S<int>;` | none | none | none | none |
| `template <class T> struct S; template <> struct S<int> { F f = 1; };` | X<int>::m | none | none | none |
| `template <class T> struct S; template <class T> struct S<T *> { F f = 1; }; int n = sizeof(S<int *>);` | none | none | none | none |
| `template <class T> struct O { struct S { F f = 1; }; }; int n = sizeof(O<int>::S);` | none | none | none | none |
| `template <class T> struct O { struct S; }; template <> struct O<int>::S { F f = 1; };` | X<int>::m | none | none | none |
| `template <class T> struct S { F f = T(1); }; int n = sizeof(S<int>);` | none | none | none | none |
| `template <class T> struct S { F f = 1; }; struct Q { S<int> s; };` | none | none | none | none |
| `template <class T> struct S { F f = 1; }; struct Q { S<int> s = {}; };` | X<int>::m | X<int>::m | X<int>::m | none |
| `void h(F f = 1);` | none | none | none | none |
| `struct S { void h(F f = 1); };` | none | none | none | none |
| `struct S { S(F f = 1); };` | none | none | none | none |
| `void h(F f = 1); void u() { h(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `void h(int a = g<int>());` | X<int>::m | none | none | none |
| `struct S { int h() { return X<int>::m; } };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { void h() noexcept(noexcept(g<int>())); };` | none | none | none | none |
| `struct S { enum { A = sizeof(g<int>()) }; };` | none | none | none | none |
| `struct S { static_assert(sizeof(X<int>::m) == 4); };` | none | none | none | none |
| `extern template struct X<int>; struct S { F f = 1; };` | none | none | none | none |
| `struct F2 { int *p; template <class T> F2(T) : p(&v<T>) {} }; struct S { F2 f = 1; };` | v<int> | none | none | none |
| `template <class T> struct Z { static inline int m = e(); }; struct S { int *a = &Z<int>::m; };` | Z<int>::m | none | none | Z<int>::m |
| `template <class T> int g2() { return g<T>(); } struct S { int a = g2<int>(); };` | X<int>::m | none | none | none |
| `template <class T> int sl() { static int q = e(); return q; } struct S { int a = sl<int>(); };` | none | none | none | none |
| `struct DT { constexpr DT() {} ~DT(); }; template <class T> DT dv; struct S { DT *a = &dv<int>; };` | dv<int> | none | none | dv<int> |
| `template <class T> struct K { static const int k; }; template <class T> const int K<T>::k = 7; struct S { int a = K<int>::k; };` | none | none | none | none |
| `struct S { bool a = requires { g<int>(); }; };` | none | none | none | none |
| `struct S { int a = [] { if constexpr (false) return X<int>::m; else return 0; }(); };` | none | none | none | none |
| `void h(F f = F(1));` | X<int>::m | none | none | none |
| `void h(F f = {1});` | none | none | none | none |
| `void h(int *a = &X<int>::m);` | X<int>::m | none | none | X<int>::m |
| `void h(int a = X<int>::m);` | X<int>::m | none | none | X<int>::m |
| `void h(int (*a)() = &g<int>);` | none | none | none | none |
| `void h(const F &f = 1);` | none | none | none | none |
| `void h(int a = [] { return X<int>::m; }());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct S { void h(int a = g<int>()); };` | X<int>::m | none | none | none |
| `struct S { S(int a = g<int>()); };` | X<int>::m | none | none | none |
| `struct S { friend void h(S, int a = g<int>()) {} };` | X<int>::m | none | none | none |
| `template <class T> void h(T, int a = g<int>());` | none | none | none | none |
| `template <class T> void h(T, int a = g<T>()); void u() { h(1, 2); }` | none | none | none | none |
| `template <class T> struct S { void h(int a = g<int>()); };` | none | none | none | none |
| `template <class T> struct S { void h(int a = g<int>()); }; template struct S<char>;` | none | none | none | none |
| `void h(int a = g<int>()); void u() { h(1); }` | X<int>::m | none | none | none |
| `template <class T> struct S { int a = g<int>(); };` | none | none | none | none |
| `template <class T> struct S { int a = g<int>(); }; int n = sizeof(S<char>);` | none | none | none | none |
| `template <class T> struct S { int *a = &X<int>::m; };` | none | none | none | X<int>::m |
| `template <class T> struct S { int *a = &X<int>::m; }; int n = sizeof(S<char>);` | none | none | none | X<int>::m |
| `template <class T> struct S { F f = F(1); };` | none | none | none | none |
| `template <class T> struct S { int a = g<T>(); }; int n = sizeof(S<int>);` | none | none | none | none |
| `template <class T> struct S { int a = [] { return X<int>::m; }(); }; int n = sizeof(S<char>);` | none | none | none | X<int>::m |
| `template <class T> int k() { return g<int>(); }` | none | none | none | none |
| `template <class T> int *k() { return &X<int>::m; }` | none | none | none | X<int>::m |
| `template <class T> struct S { int k() { return g<int>(); } }; int n = sizeof(S<char>);` | none | none | none | none |
| `template <class T> struct G { G(int) {} ~G() { X<T>::m = 1; } }; struct S { G<int> a; S(); };` | none | none | none | none |
| `template <class T> struct G { G(int) {} ~G() { X<T>::m = 1; } }; struct S { G<int> a = 1; };` | X<int>::m | none | none | none |
| `template <class T> struct G { G(int) {} ~G() { X<T>::m = 1; } }; struct S { G<int> a{1}; };` | none | none | none | none |
| `template <class T> struct G { G(int) { X<T>::m = 1; } }; struct S { G<int> a = 1; };` | X<int>::m | none | none | none |
| `template <class T> struct G { G() { X<T>::m = 1; } }; struct S { G<int> a{}; };` | X<int>::m | none | none | none |
| `template <class T> struct G { G() { X<T>::m = 1; } }; struct S { G<int> a; };` | none | none | none | none |
| `struct H { int *p; template <class T> constexpr H(T) : p(&X<T>::m) {} }; struct S { H f = 1; };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> constexpr int *cg() { return &X<T>::m; } struct S { int *a = cg<int>(); };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> auto ag() { return X<T>::m; } struct S { int a = ag<int>(); };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `struct V { template <class T> operator T() { return X<T>::m; } }; struct S { int a = V(); };` | X<int>::m | none | none | none |
| `template <class T> int operator+(F, T) { return X<T>::m; } struct S { int a = F(1L) + 2; };` | X<int>::m,X<long>::m | none | none | none |
| `template <class T> struct G { static int s() { return X<T>::m; } }; struct S { int a = G<int>::s(); };` | X<int>::m | none | none | none |
| `template <class T> struct G { F f = 1; }; struct S { G<int> a{}; };` | X<int>::m | X<int>::m | X<int>::m | none |
| `template <class T> struct G { F f = 1; }; struct S { G<int> a = {}; }; S s;` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct G { F f = 1; }; struct S { G<int> a = G<int>(); };` | X<int>::m | X<int>::m | X<int>::m | none |
| `template <class T> struct G { F f = 1; }; G<int> a = {};` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct G { F f = 1; }; void h(G<int> a = {});` | X<int>::m | X<int>::m | X<int>::m | none |
| `template <class T> struct G { F f = T(1); }; struct S { G<int> a = {}; };` | X<int>::m | X<int>::m | X<int>::m | none |
| `struct G { F f = 1; }; struct S { G a = {}; };` | X<int>::m | none | X<int>::m | X<int>::m |
| `void k() { void h(int a = g<int>()); }` | X<int>::m | none | none | none |
| `void k() { struct S { F f = 1; void z() {} }; }` | X<int>::m | none | none | none |
| `using Q = decltype(sizeof(int)); struct S { F f = 1; }; S *q; extern S s;` | X<int>::m | none | none | none |
| `template <class T> constexpr int ce(bool b) { return b ? 1 : X<T>::m; } struct S { enum { A = ce<int>(true) }; };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> constexpr int ce(bool b) { return b ? 1 : X<T>::m; } struct S { static_assert(ce<int>(true)); };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> constexpr int ce(bool b) { return b ? 1 : X<T>::m; } struct S { int b : ce<int>(true); };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> constexpr int ce(bool b) { return b ? 1 : X<T>::m; } struct S { void h() noexcept(ce<int>(true)); };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> constexpr int ce(bool b) { return b ? 1 : X<T>::m; } struct S { explicit(ce<int>(true)) S(int); };` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> constexpr int ce(bool b) { return b ? 1 : X<T>::m; } template <int N = ce<int>(true)> struct S;` | none | X<int>::m | X<int>::m | none |
| `struct S { int a = __builtin_constant_p(g<int>()); };` | X<int>::m | none | none | none |
| `struct S { friend struct R; struct R2 { F f = 1; }; };` | X<int>::m | none | none | none |
| `template <class T> void k() { struct S { F f = 1; }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { F f = 1; }; } }; void u() { O<int>().k(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { F f = 1; }; } }; int n = sizeof(O<int>);` | none | none | none | none |
| `template <class T> auto k() { struct S { F f = 1; }; return 0; } int n = sizeof(k<int>());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = [](auto x) { using T = decltype(x); struct S { F f = 1; }; return 0; }(1);` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = sizeof([](auto x) { using T = decltype(x); struct S { F f = 1; }; return 0; }(1));` | error | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { F f = 1; S() : f(0L) {} }; } void u() { k<int>(); }` | X<int>::m,X<long>::m | X<int>::m,X<long>::m | X<int>::m,X<long>::m | X<int>::m,X<long>::m |
| `template <class T> void k() { struct S { F f = 1; S() = delete; }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { struct R { F f = 1; }; }; } void u() { k<int>(); }` | none | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { if constexpr (sizeof(T) == 1) { struct S { F f = 1; }; } } void u() { k<int>(); }` | none | none | none | none |
| `template <class T> void k() { struct S { F f = T(1); }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { F f = T(1); }; } }; void u() { O<int>().k(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { F f = T(1); }; } }; int n = sizeof(O<int>);` | none | none | none | none |
| `template <class T> auto k() { struct S { F f = T(1); }; return 0; } int n = sizeof(k<int>());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = [](auto x) { using T = decltype(x); struct S { F f = T(1); }; return 0; }(1);` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = sizeof([](auto x) { using T = decltype(x); struct S { F f = T(1); }; return 0; }(1));` | error | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { F f = T(1); S() : f(0L) {} }; } void u() { k<int>(); }` | X<int>::m,X<long>::m | X<int>::m,X<long>::m | X<int>::m,X<long>::m | X<int>::m,X<long>::m |
| `template <class T> void k() { struct S { F f = T(1); S() = delete; }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { struct R { F f = T(1); }; }; } void u() { k<int>(); }` | none | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { if constexpr (sizeof(T) == 1) { struct S { F f = T(1); }; } } void u() { k<int>(); }` | none | none | none | none |
| `template <class T> void k() { struct S { int f = g<T>(); }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { int f = g<T>(); }; } }; void u() { O<int>().k(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { int f = g<T>(); }; } }; int n = sizeof(O<int>);` | none | none | none | none |
| `template <class T> auto k() { struct S { int f = g<T>(); }; return 0; } int n = sizeof(k<int>());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> auto k() { struct S { int f = g<T>(); S(int) {} S(char) : f() {} }; return (S *)0; } int n = sizeof(k<int>());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = [](auto x) { using T = decltype(x); struct S { int f = g<T>(); }; return 0; }(1);` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = sizeof([](auto x) { using T = decltype(x); struct S { int f = g<T>(); }; return 0; }(1));` | error | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { int f = g<T>(); S() : f(0) {} }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { int f = g<T>(); S() = delete; }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { struct R { int f = g<T>(); }; }; } void u() { k<int>(); }` | none | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { if constexpr (sizeof(T) == 1) { struct S { int f = g<T>(); }; } } void u() { k<int>(); }` | none | none | none | none |
| `template <class T> void k() { struct S { int *f = &X<T>::m; }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { int *f = &X<T>::m; }; } }; void u() { O<int>().k(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { int *f = &X<T>::m; }; } }; int n = sizeof(O<int>);` | none | none | none | none |
| `template <class T> auto k() { struct S { int *f = &X<T>::m; }; return 0; } int n = sizeof(k<int>());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> auto k() { struct S { int *f = &X<T>::m; S(int) {} S(char) : f() {} }; return (S *)0; } int n = sizeof(k<int>());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = [](auto x) { using T = decltype(x); struct S { int *f = &X<T>::m; }; return 0; }(1);` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = sizeof([](auto x) { using T = decltype(x); struct S { int *f = &X<T>::m; }; return 0; }(1));` | error | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { int *f = &X<T>::m; S() : f(0) {} }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { int *f = &X<T>::m; S() = delete; }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { struct R { int *f = &X<T>::m; }; }; } void u() { k<int>(); }` | none | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { if constexpr (sizeof(T) == 1) { struct S { int *f = &X<T>::m; }; } } void u() { k<int>(); }` | none | none | none | none |
| `template <class T> void k() { struct S { int f = g<int>(); }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { int f = g<int>(); }; } }; void u() { O<int>().k(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { int f = g<int>(); }; } }; int n = sizeof(O<int>);` | none | none | none | none |
| `template <class T> auto k() { struct S { int f = g<int>(); }; return 0; } int n = sizeof(k<int>());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> auto k() { struct S { int f = g<int>(); S(int) {} S(char) : f() {} }; return (S *)0; } int n = sizeof(k<int>());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = [](auto x) { using T = decltype(x); struct S { int f = g<int>(); }; return 0; }(1);` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = sizeof([](auto x) { using T = decltype(x); struct S { int f = g<int>(); }; return 0; }(1));` | error | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { int f = g<int>(); S() : f(0) {} }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { int f = g<int>(); S() = delete; }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { struct R { int f = g<int>(); }; }; } void u() { k<int>(); }` | none | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { if constexpr (sizeof(T) == 1) { struct S { int f = g<int>(); }; } } void u() { k<int>(); }` | none | none | none | none |
| `template <class T> void k() { struct S { int *f = &X<int>::m; }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { int *f = &X<int>::m; }; } }; void u() { O<int>().k(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> struct O { void k() { struct S { int *f = &X<int>::m; }; } }; int n = sizeof(O<int>);` | none | none | none | X<int>::m |
| `template <class T> auto k() { struct S { int *f = &X<int>::m; }; return 0; } int n = sizeof(k<int>());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> auto k() { struct S { int *f = &X<int>::m; S(int) {} S(char) : f() {} }; return (S *)0; } int n = sizeof(k<int>());` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = [](auto x) { using T = decltype(x); struct S { int *f = &X<int>::m; }; return 0; }(1);` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `int n = sizeof([](auto x) { using T = decltype(x); struct S { int *f = &X<int>::m; }; return 0; }(1));` | error | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { int *f = &X<int>::m; S() : f(0) {} }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { int *f = &X<int>::m; S() = delete; }; } void u() { k<int>(); }` | X<int>::m | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { struct S { struct R { int *f = &X<int>::m; }; }; } void u() { k<int>(); }` | none | X<int>::m | X<int>::m | X<int>::m |
| `template <class T> void k() { if constexpr (sizeof(T) == 1) { struct S { int *f = &X<int>::m; }; } } void u() { k<int>(); }` | none | none | none | X<int>::m |
