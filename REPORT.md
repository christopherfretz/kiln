# WP-4505, report before code: attributes written only on a template member's definition

**Wrong code: yes.** On main `301d44dbb`, at levels 22 and 19, the first program below exits with **7**; clang 22 and
clang 19 exit with **50**. The function is never put in `llvm.global_ctors`. g++ 13, 14 and 16.1 also exit with 7.

All runs: `--target=x86_64-unknown-linux-gnu`; kiln with `-fclang-compat=22` and `=19`, each with the headers of that LLVM.
"clang" = clang++-22 and clang++-19 give the same answer, "g++" = 13, 14 and 16.1 give the same answer, unless a version
is named. "Prototype" = a throwaway change on top of `301d44dbb`, not committed.

## 1. The programs (C++17, C++20 and C++23: same answers)

Program 1:

```cpp
inline int n = 7;
template <class T> struct K { static void f(); };
template <class T> [[gnu::constructor]] void K<T>::f() { n = 50; }
void (*volatile p)() = &K<int>::f;
int main() { return n; }
```

| compiler | exit | `llvm.global_ctors` | `ConstructorAttr` on `K<int>::f` |
|---|---|---|---|
| clang 22, clang 19 | 50 | `{ i32 65535, ptr @_ZN1KIiE1fEv, ptr null }` | yes |
| kiln 22, kiln 19 | **7** | none | **no** (the pattern has it) |
| g++ 13, 14, 16.1 | 7 | IR not applicable | not applicable |
| prototype 22, 19 | 50 | as clang, one entry | yes |

Program 2, explicit specializations that do not repeat the attribute:

```cpp
#include <cstdio>
template<class T> struct M { static void c(); };
template<class T> __attribute__((constructor)) void M<T>::c() {}
template<> void M<int>::c() { puts("member"); }
template<class T> void t();
template<class T> __attribute__((constructor)) void t() {}
template<> void t<int>() { puts("function"); }
int main() {}
```

| compiler | member half alone | function template half alone | both |
|---|---|---|---|
| clang 22, 19 | `member` | `function` | `member function` |
| kiln 22, 19 | **nothing (wrong code)** | `function` | `function` |
| g++ 13, 14, 16.1 | nothing | nothing | nothing |
| prototype | `member` | `function` | `member function` |

With the attribute on the first declaration instead (in the class; on the first `t`), every compiler, kiln and g++ included,
runs both halves.

So clang and g++ differ here: *a constructor function for clang, not for g++*. Kiln should follow clang at both levels and
state the difference; it should not emulate g++.

## 2. A `constructor` member that is never odr-used

Clang does **not** instantiate it, so it does not run. This holds for an attribute in the class as well. In

```cpp
extern "C" int printf(const char*, ...);
template<class T> struct K { static void f(); static int g(); virtual void v(); int x; };
template<class T> __attribute__((constructor)) void K<T>::f() { printf("f%d ", (int)sizeof(T)); }
template<class T> __attribute__((constructor)) int K<T>::g() { printf("g%d ", (int)sizeof(T)); return 0; }
template<class T> __attribute__((constructor)) void K<T>::v() { printf("v%d ", (int)sizeof(T)); }
typedef K<char> onlynamed;
K<short>* ptr;
int sz = sizeof(K<int>);
int un = sizeof(K<long>::g());
K<double> obj;                 // its vtable odr-uses v
int main() { printf("main"); }
```

clang prints `v8 main`, kiln main `main`, g++ `main`, the prototype `v8 main`. The attribute must therefore not start an
instantiation; it only counts once the member is instantiated for another reason. An explicit instantiation of the class is
such a reason.

## 3. Priority, order, twice

| case | clang | kiln main | prototype | g++ |
|---|---|---|---|---|
| in class `constructor(300)`, on the definition `constructor(200)`, a plain function at 250 | 200 (`a m b main`) | **300** (`m a b main`) | 200 | 300 |
| plain, 150 and `destructor(150)` members of three specializations, mixed with ordinary constructors | `c4 c1 p1 a4 b4 a1 b1 p2 a2 b2 dyn main z1 z4` | `p1 p2 dyn main` | as clang | `p1 p2 dyn main` |
| attribute in class and again on the definition | runs once | once | once | once |
| member of a nested class, of a partial specialization, member template | `nested partial nestedtmpl main` | `nestedtmpl main` | as clang | `main` |
| member specialization declared **before** the attributed definition | not a constructor | not | not | not |
| class instantiated before the attributed definition is seen | not a constructor | not | not | not run |
| dependent `constructor(N)` on a definition | 22: runs; 19: error, "requires an integer constant" | 22: **does not run**; 19: same error | as clang | runs |

The first row is a second wrong-code form: with the attribute in both places kiln uses the priority of the class
declaration, clang the priority of the definition.

## 4. Attributes x entities

Method: generated programs, attribute by attribute. (i) AST: does the instantiated declaration carry it, clang's dump against
kiln's, both levels: 4,701 programs, 72 attributes for functions, 21 for variables, 20 for classes, 9 for enumerations;
C++17 and C++23 give the same table. (ii) Behaviour (runs, warnings, errors, symbols, IR), g++ included: 436 rows, C++17 and
C++23 the same.

### 4.1 Member functions (static, non-static, of a nested class, of a partial specialization)

Attribute **only on the out-of-class definition**. AST: clang carries it and kiln does not for **62 of the 72** (57 for static
members; `constructor` with a dependent priority only at level 22). The prototype closes 59 of the 62; the other three (`sentinel`, `reinitializes`,
`no_profile_instrument_function`, the last one only a different name in the dump) are missing in the class as well. Behaviour:

| attribute | clang | kiln main | g++ | prototype |
|---|---|---|---|---|
| `constructor`, `constructor(200)`, `destructor`, `destructor(200)` | yes | **no** | no | yes |
| `used` (unreferenced, `-O2`) | yes | **no** | yes | yes |
| `section` | yes | **no** | 13 no, 14 and 16.1 yes | yes |
| `weak` | yes | yes | yes | yes |
| `noinline`, `always_inline`, `cold`, `aligned(64)` | yes | **no** | yes | yes |
| `unavailable`, `deprecated`, `nodiscard`, `warn_unused_result` | yes | **no** | yes | yes |
| `format` on a non-static member | yes | **no** | yes | yes |
| `nonnull` (AST only, see 6) | yes | **no** (static: yes) | - | yes |
| GNU `noreturn` | no | no | yes | **yes: must be excluded** |
| `[[noreturn]]` | error | same error | error | same error |
| `alias` | error, "cannot also be an alias" | same error | error | same error |
| `visibility("hidden")` | no | **yes** | yes | yes |
| `abi_tag` | error | **accepted** | error | accepted |

- Only on a later redeclaration: not a case for members, every compiler rejects a second declaration outside the class.
- Only in the class (control): right in kiln for everything in this table; exceptions are listed in 6.
- Explicit specialization without the attribute: clang takes over the "yes" rows and kiln misses the same ones; the prototype
  closes them. Two rows differ from the table: `used` makes clang and g++ reject the specialization ("after instantiation"),
  kiln main accepts it, the prototype rejects it as clang; `aligned(64)` is in clang's AST but does not reach the emitted
  function in any compiler. g++ takes over only `section` (14, 16.1), `weak`, `visibility`, `unavailable`, `deprecated`.
- Class instantiated before the definition is seen: nothing is taken over, in clang and in kiln, except that kiln adds `weak`.

### 4.2 Function templates and member templates

Definition, later redeclaration and explicit specialization are right on main, except: `aligned`, `annotate` with arguments,
`diagnose_if`, `enable_if`, and a `constructor` with a dependent priority (level 22). `visibility("hidden")` on a member
template applies in clang 22 and g++, not in clang 19, and in kiln at neither level. A redeclaration *after* the definition
gives kiln `target` (both levels) and `[[nodiscard]]`, `[[deprecated]]` (level 22) that clang does not have.

### 4.3 Static data members, only on the out-of-class definition

AST: **15 of 21** missing, among them `used`, `retain`, `section`, `deprecated`, `unavailable`, `no_destroy`,
`require_constant_initialization`, `annotate`. Clang takes them even when the class was instantiated before the definition.
`weak`, `aligned` and the clang section pragmas are right. `init_priority` needs nothing: on a member of dependent type every
compiler rejects it, and on an explicit specialization it works. The prototype closes all 15.

### 4.4 Member classes, member class templates, class templates, member enumerations

On the definition: right, except five kinds kiln never records, on any class. **Only on the first declaration: 13 of 20
missing (those five and eight more, among them `packed`, `aligned`, `may_alias`, `trivial_abi`, `nodiscard`), and this changes
layout:**

```cpp
extern "C" int printf(const char*, ...);
template<class T> struct __attribute__((packed)) P; template<class T> struct P { char c; T i; };
template<class T> struct __attribute__((aligned(64))) A; template<class T> struct A { char c; T i; };
struct __attribute__((packed)) N; struct N { char c; int i; };
int main() { printf("%d %d %d", (int)sizeof(P<int>), (int)sizeof(A<int>), (int)sizeof(N)); }
```

clang and g++ print `5 64 5`, **kiln 22 and 19 print `8 8 5`**: silent, and different from every other compiler. The same
holds for a member class declared `packed` in the class and defined outside it. Member enumerations: as clang,
except that an opaque one defined after the class was instantiated gives "no member named" in kiln and g++, not in clang.

### 4.5 Variable templates, only on the first (`extern`) declaration

17 of 21 missing in the AST. `aligned(256)` and `section("sec")` are lost in the emitted variable (clang: `align 256`,
`section "sec"`; kiln: `align 4`, no section). Wrong code too; the prototype does not touch it.

## 5. Cause and cut

**Cause for member functions, confirmed by the prototype.** `member_function_attrs`
(`crates/kiln_sema/src/templ/subst/anon.rs:226`, called at `templ/subst/decls.rs:1427`) copies the attributes of the
declaration *in the class*; from later declarations it takes only availability. Behind that call, single attributes were
added one at a time: `weak`, `optnone`, and four index attributes for static members. Clang instantiates from the definition,
onto which it has merged the earlier declarations' attributes.
`llvm.global_ctors` is right once the attribute is there; no change in code generation was needed.

**One mechanism does both sizes for member functions:** walk the pattern's definition and its earlier declarations, newest
first, one attribute per kind, and instantiate the result. The prototype closes 59 of the 62 AST rows (4.1) and all start-up
rows of the behaviour table.
Limiting it to the start-up group would take an extra filter whose only effect is to keep the other rows wrong.

Proposed cut:

1. **Size 1:** the mechanism for member functions, for **all** attributes, with `noreturn` (GNU), visibility and mode excluded.
   It replaces the single-attribute code for `weak`, `optnone` and the index attributes. Plus static data members: a second,
   small place (`templ/class.rs`, next to the `weak` copy at about line 3118), which `used` and `section` need.
2. **Size 2:** what the mechanism does not reach: the operand cases of 4.2.
3. **Own package, proposed as urgent:** class layout (4.4) and variable templates (4.5). A second prototype shows the class
   part works at `class_body_attrs` (`anon.rs:191`), but a plain merge goes too far in two cases where clang does *not*
   carry the attribute: a dependent `aligned(sizeof(T)*8)` (clang 8, prototype 32) and a partial specialization declared
   `packed` before its definition (clang 8, prototype 5; g++ 5).

The start-up fact for functions belongs to WP-5694. This package needs no new field; that fact would read the attribute from
the instantiated declaration.

## 6. Risks and what was checked

- **Precompiled header, module, declaration image:** on the prototype all equal the textual build and clang at both levels.
  Files written by an *older* kiln were not tested: they may hold declarations without the attribute.
- **Behaviour change beyond start-up:** `always_inline`, `noinline`, `cold`, `nodiscard`, `deprecated` begin to apply to
  members of real headers. That is clang's behaviour, but IR and warnings will move.
- **Existing tests:** the whole corpus at level 22 with the second prototype (members, static data members, classes), without
  a g++ oracle: 11,140 tests, 10,616 passed, 87 failed, 395 skipped. Main fails the same 87 on this machine (85 preprocessor
  comparisons against the installed libc++ headers, 2 that need `lld`), so the change causes no new failure. No existing test
  pins the old behaviour, and none covers the defect.
- **Too many instantiations:** specializations with their own definition and early specializations were checked (3).

Other differences found, not part of the proposal: `visibility("hidden")` on a member's definition applies in kiln, not in
clang (g++ applies it); a redeclaration that adds `abi_tag` is accepted, clang and g++ reject it; `-Wnonnull` does not exist
in kiln; a member declared with GNU `noreturn` or `nothrow` in the class and specialized without it is rejected by kiln,
accepted by clang.

## 7. Not run

arm targets; files of an older kiln; IR and warnings over all standard headers; the corpus at level 19 with the prototype;
written-reference goldens and dumps; C++23 matrices with the prototype.
