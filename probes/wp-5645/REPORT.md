# Constraint accounts for abbreviated function templates: step 1 report

Compiler under test: main `301d44dbb`. No product code was changed for this report, and nothing was built.

How to read the labels: **[run]** is copied from output of that compiler. **[reading]** is a reading of its source, not proven by a run. **[estimate]** is reasoning only.

Flags of every run, unless a section says otherwise (the run matrix is `-std=c++20` / `-std=c++23` times `-fclang-compat=22` / `19`):

```
kiln++ --target=x86_64-unknown-linux-gnu -std=c++23 -fclang-compat=22 \
       -fsyntax-only -fkiln-written-ref-keys -fkiln-dump-written-refs <file>.cpp
```

`unaccounted=?` means "no account": the compiler does not say whether the rows are complete. `unaccounted=0 cert=1` means complete, and every key it relies on is complete too.

## 1. Answers

1. **Cause.** The type-constraint of `C auto` is parsed like any other, but its position in the reference table is not kept, and the function that records a template's constraint region withholds the whole region when any parameter is invented. It does so on purpose: a partial region would claim completeness.
2. **Fix for `C auto` (13 of the 26 programs lack an account today; this gives it to 10 of them).** Keep the span with the declaration specifiers, put it on the template head at the moment the invented parameter is created, and replace the blanket withholding by a check that every constraint of the template has a span.
3. **Implicit deduction guides are NOT given by that mechanism, and `<ranges>` needs them.** Every no-account key of `<ranges>` on its own is a constructor-made guide of `std::tuple` (4 of 4). They need a second, small mechanism (section 3.6). Recommended as a separate commit; it needs a ruling.
4. **Defaulted equality** is not given by it either; it needs a copy of one region at one place. **Non-generic lambdas** use the existing trailing-requires path, plus one lookup rule. Both also as separate commits.
5. **`subrange` gets an account, but not a complete one.** The constructor's keys will read `unaccounted=2 cert=0`, not `unaccounted=0 cert=1`. **[run]**, with a copy of the header in which that one constructor has a written head. The two are the read of `_S_store_size` in its requires-clause and one missed read behind it; neither has to do with `C auto`.
6. **After part 1**, over the five headers, 4 of 12 no-account keys remain, all implicit guides. With the guides in, none.
7. **No snapshot or module format changes shape** (reading), so the reserved numbers are not needed.

## 2. Where it is parsed, and why no span arrives

All **[reading]**.

- `parse_decl_specifiers` (`crates/kiln_parse/src/decl.rs:1478-1498`) sees `at_constrained_placeholder()`, stores `ds.constraint_loc`, calls `parse_type_constraint(..)` and stores `ds.auto_constraint`. The entries `C` and its arguments made are in the table, but their range is not stored. A written `template<C T>` does store it: `parse_constrained_param` (`crates/kiln_parse/src/templ.rs:1223-1228`) takes the table length before and calls `note_head_constraint_span`.
- `param_placeholders` (`decl.rs`, near 5886) later calls `Sema::act_on_invented_template_param` (`crates/kiln_sema/src/templ/mod.rs:2692`). It makes the invented parameter and its constraint, and opens an invented head if there is none. It receives a location, not a range.
- `parse_trailing_requires` (`crates/kiln_parse/src/templ.rs:2966-2975`) does record the trailing requires-clause on the head, invented heads included.
- `note_function_template_region` (`crates/kiln_sema/src/templ/mod.rs:3109`) then drops every `Constraint` span if the head is invented, if any parameter is implicit, or if the declarator is a lambda. So the trailing clause is lost too.
- `written_key_pattern_region` (`crates/kiln_sema/src/written_keys.rs:2586`) finds no `Constraint` region, and `compute_key_account` (`:19760`) returns "no account".
- Lambdas: `crates/kiln_parse/src/lambda.rs:216-218` parses the trailing requires-clause without recording a span at all.

## 3. Proposed change

### 3.1 The spans of `C auto`

- `DeclSpec` gets one optional field, the table range of the type-constraint, set where `auto_constraint` is set, keys on only. The constraint of a trailing return placeholder (`auto (*p)(int) -> C auto`) keeps its range beside `trailing_constraint`.
- `act_on_invented_template_param` receives the range and pushes one `Constraint` span on **the same head it adds the parameter to**, with the parameter's index.
- Consequences:
  - **Written head plus `auto`** (`template<class U> int f(U, C auto)`): that head is open, so it holds both sets of spans.
  - **Constructors, member templates, members of class templates, friends, out-of-class definitions:** the same function creates the parameter for all, and all reach `note_function_template_region`.
  - **Packs:** one span, because there is one written constraint; the rows of all elements bind the same entries, as for `template<C... T>`.
  - **`auto x` with a trailing requires-clause:** its span is already on the head and is no longer dropped.

### 3.2 When a region is recorded

The blanket withholding becomes a check. `Constraint` spans are kept only if (a) every template parameter that has a constraint has a non-empty span, (b) the head's requires-clause, if any, has one, and (c) the trailing requires-clause, if any, has one. If one is missing, all are withheld and the key stays `unaccounted=?`.

### 3.3 Nested constrained `auto`, and parameters that are not

- `C auto (*p)(D auto)`: the inner `D auto` is not in a function declaration's clause. All compilers reject it, this one too **[run]**: `'auto' not allowed in function prototype that is not a function declaration`. The rejecting path clears `auto_constraint` and never calls `act_on_invented_template_param`, so no span is made.
- `C auto (*p)(int)` and `C auto (&r)[2]` are accepted, and are ordinary invented parameters **[run]**.
- **Tentative parsing** cannot leave a span: the disambiguating scan (`crates/kiln_parse/src/tentative.rs`) only reads tokens. The one thing parsed ahead is a non-dependent qualified scope; it is reused, not parsed again. Its entries are not dependent.
- **A discarded declarator:** the span lives in the `DeclSpec` (dropped with it) and on the invented head (popped by `act_on_end_abbreviated` for every declaration, also after an error). A span therefore cannot reach the next declaration. An error in one abbreviated declaration followed by a good one behaves so today for keys and roots **[run]** (`int bad(int, C auto = );` then a valid `f`).
- **No doubles:** a parameter is created once, and the final list is sorted and deduplicated.
- One thing to handle: for a bare `C auto` the `Constraint` span equals the `ParamType` span already recorded for that parameter. The selection-coverage index has a "shared span" case for equal ranges. A written head avoids the question by dropping its duplicate. The step 2 tests must cover it.

### 3.4 Generic lambdas

- `[](C auto)` and `[]<C T>(T)` go through the same head code; the `!d.lambda` exclusion goes.
- The lambda parser must record its trailing requires-clause **on the lambda's own head only**. A non-generic lambda can sit inside another template's open head (a lambda in a constraint), and its clause must not land there.
- A lambda inside a template is rebuilt per instantiation, and the rebuilt call operator has no link to the written one. The satisfaction check does know the written pattern (`member_constraints`: pattern and levels). The rule: if the checked entity has no region, use that pattern's.

### 3.5 Non-generic lambdas

- The call operator's requires-clause takes the existing path for a non-template function's trailing requires-clause (`act_on_written_trailing_requires`), with the lookup rule of 3.4.
- The conversion to function pointer has its own key (program 16 has two). It shares the constraints with the call operator (`share_call_constraints`), and gets the region the same way.

### 3.6 Implicit deduction guides (separate mechanism)

- A guide made from a constructor is a detached template whose constraints are **copies** of the class template's and the constructor's. It is not parsed, so 3.1 cannot reach it.
- Its rows already point at the written entries. **[run]**: `template<class T> requires (T::v) struct G { G(T) requires (T::w) {} }; G g{Y()};` gives the guide key `rows=2`, one row at each written clause.
- Proposal: the guide's region is the union of the `Constraint` spans of the class template, the constructor's template (if any) and the constructor. It is withheld if one of these has a constraint but no span.
- Names already substituted while the guide is built (a member class template's outer arguments) may leave no row. They are then counted as unaccounted: over-reporting, not under-reporting.
- Copy, aggregate, alias-template and inherited guides are also without account today **[run]**. Aggregate guides have only the class's constraints and fit the same rule. Alias and inherited guides would follow their source guide. I propose constructor, constructor-template, copy and aggregate guides in, and alias and inherited guides out unless they fall out for free.

### 3.7 Defaulted equality (separate mechanism)

- The implicit `operator==` copies the requires-clause of the written `operator<=>` (`crates/kiln_sema/src/class/compare/default.rs:718`), but not its region. Proposal: copy the `Constraint` spans there, for the class template's own `operator==`. A specialization's is linked to it already.
- The row of a dependent name in that clause exists today **[run]** (`requires (T::v)`: `rows=1`, as in the control).

## 4. The 26 programs

All 26 are accepted without output at all four combinations, and the key lines are **byte-identical** across C++20 / C++23 and levels 22 / 19 **[run]**. The listing in section 11 therefore holds for all four.

"Today" is a run. "Same mechanism" means section 3.1 to 3.3. The expected result in every row marked IN is the control's: `unaccounted=0 cert=1`, everything else unchanged. That is a prediction, not a run.

| # | program | today | same mechanism? | this PR |
|---|---|---|---|---|
| 1 | function-control | 0, cert | - | control |
| 2 | function | ? | yes | IN |
| 3 | auto-and-head | ? | yes | IN |
| 4 | constructor-control | 0, cert | - | control |
| 5 | constructor | ? | yes | IN |
| 6 | constructor-of-template-control | 0, cert | - | control |
| 7 | constructor-of-template | ? | yes | IN |
| 8 | pack-control | 0, cert | - | control |
| 9 | pack | ? | yes | IN |
| 10 | requires-after-declarator | 0, cert | - | control |
| 11 | requires-after-declarator-auto | ? | yes | IN |
| 12 | name-in-requires-control | 0, cert | - | control |
| 13 | name-in-requires | ? | yes | IN |
| 14 | lambda-parameter | ? | yes, plus 3.4 | IN |
| 15 | lambda-template-head | ? | yes, plus 3.4 | IN |
| 16 | lambda-not-generic (2 keys) | ?, ? | no: 3.5 | proposed IN, own commit |
| 17 | deduction-guide | 0, cert | - | control |
| 18 | deduction-guide-auto | ? | yes | IN |
| 19 | deduction-guide-implicit (guide key; the constructor key is 0, cert) | ? | **no: 3.6** | proposed IN, own commit |
| 20 | defaulted-equality-control | 0, cert | - | control |
| 21 | defaulted-equality | ? | no: 3.7 | proposed IN, own commit |
| 22-26 | variable-control, variable, variable-in-template, return-type, return-type-in-template | 0, cert (on the concept's key) | nothing to do | unchanged |

Programs 23 to 26 have an account but `place=unplaced reason=unswept:hook`. That is a question of place, not of account, and is OUT.

## 5. How an account could wrongly claim to be complete

A key counts every written name of its region that needs evidence and has none. So a wrong `unaccounted=0` needs a name **outside** the region. The ways, and what excludes each:

| risk | excluded by |
|---|---|
| one constrained parameter has a span, another has not | the check in 3.2: all or none |
| dependent argument of the concept, `D<typename T::x> auto` | the span covers the whole type-constraint with its arguments. The row exists today: `rows=1`, as in the control **[run]** |
| nested requirements, `requires { requires C<decltype(x)>; typename decltype(x)::x; { x.v } -> D<bool>; }` | the span runs from `requires` to the end of the clause. `rows=2` today, as in the control **[run]** |
| pack of constrained `auto` | one written constraint, one span. Rows and roots equal the control's for two elements and for none **[run]** |
| `C decltype(auto)` as a parameter | rejected by every compiler tried and by this one; no key **[run]** |
| a guide built from two constrained parts, only one with a region | 3.6: withheld |
| a rebuilt lambda finds a wrong region | the pattern is the one whose constraints are being checked, taken from the same record |
| a redeclaration, one written `C auto` and one with a head | the key uses the region of the declaration whose constraint is checked (the first). Head first: `unaccounted=0` today; `C auto` first: `?` today **[run]** |
| a name in a constraint that is skipped after a failed one | recorded as not reached by existing code. Same as the control |

One known case errs on the safe side. In `template<class T> int f(T, auto (*p)(int) -> D<typename T::x> auto)`, the key has `rows=0` where its control has `rows=1` **[run]**. With a region, `x` is counted, so the key reads 1, not 0. See section 10.

## 6. No-account keys by form

libstdc++ 14 (`_GLIBCXX_RELEASE` 14, `__GLIBCXX__` 20250315), C++23, one header per unit **[run]**. All no-account keys are satisfaction keys. The counts are equal at levels 22 and 19.

| header | constructor with `C auto` | implicit guide | other | total | satisfaction keys (22 / 19) | left after part 1 |
|---|---|---|---|---|---|---|
| `<memory>` | 2 | 0 | 0 | 2 | 2081 / 2303 | 0 |
| `<chrono>` | 2 | 0 | 0 | 2 | 2370 / 2598 | 0 |
| `<format>` | 2 | 0 | 0 | 2 | 2078 / 2300 | 0 |
| `<thread>` | 2 | 0 | 0 | 2 | 2134 / 2362 | 0 |
| `<ranges>` | 0 | 4 | 0 | 4 | 195 / 693 | **4** |

- The constructor is `subrange` at `bits/ranges_util.h:298:7`, for `const char*` and `const wchar_t*`.
- The guides are those of `std::tuple` at `tuple:966:7`, `973:7`, `984:2` and `993:2`; the last three are unsatisfied.
- One more unit with 65 standard headers together: 6 of 2921 (level 22) and 6 of 3183 (level 19), the same six keys. **No other form occurs in these headers.**
- **LLVM Support census units: not run.** The LLVM source tree they need is not on this host, so there is no number. As a substitute only, a unit that includes eight LLVM 19 *headers* (`APInt.h`, `StringRef.h`, `SmallVector.h`, `DenseMap.h`, `STLExtras.h`, `raw_ostream.h`, `CommandLine.h`, `Error.h`) has 2 no-account keys, both the `subrange` constructor.

**What the accounts will say.** Having an account is not being complete.

- `subrange`: I replaced the one constructor's head in a copy of the header:

  ```cpp
  template<__detail::__convertible_to_non_slicing<_It> _Up> constexpr
  subrange(_Up __i, _Sent __s)
  ```

  Both keys then read, at levels 22 and 19 **[run]**:

  ```
  rows=0 unaccounted=2 cert=0
  unaccounted-silent=ranges_util.h:301:13 expr '_S_store_size'
  unaccounted-misses=1
  ```

  Expect this for `C auto` too. The same happens in a small program: `template<class I, bool K> struct R { static constexpr bool store = K; template<D<I> A> constexpr R(A i, I s) requires (!store) {} };` gives `unaccounted=1`, silent at `store`.
- `tuple` guides: the matching *constructor* keys of `tuple<int>` read 0 for 966, 1 for 973, 1 or 4 for 984 and 1 or 3 for 993 **[run]**. The guide keys will probably be similar, so most will have a number but not be certified. That is a prediction.

**Forms that remain after everything proposed here:**
- alias-template and inherited guides, if ruled out;
- explicit specializations of member templates (`template<> template<class U> void M<int>::c() requires (U::v) {}`). They have no account today even with a fully written head **[run]**. The cause is not established. It is a different defect, and OUT.

## 7. Precompiled headers and modules

**Today [run].** One header with an abbreviated function, an abbreviated constructor of a class template, a constrained generic lambda, a lambda in a template, an implicit guide, and written-head controls. It was used as text, through a PCH, and as a module at module-file kinds 1 and 2 and as a declaration image (C++20, level 22):

- PCH against `-include`: the whole dump is byte-identical.
- All three module forms give the same accounts as text: `?` for the five forms, `unaccounted=0 cert=1` for the controls. So regions, and accounts made after import, are already carried for written heads.
- The image importer does not list a key that only the module itself used. The other two do. That is so today, also for keys that have an account.

**After [reading].** Regions are stored per declaration, as (range, part, index), and per-key accounts as a number. More rows go in, but no table, field or enumerator is added. `DeclSpec` and `Declarator` are not part of a snapshot. So neither the PCH nor the image format needs a new number. The format-record test will confirm it. A PCH or module file written by an older build of the same format number would still say `?`: stale but safe.

## 8. Cost [estimate]

Nothing was measured; there is no changed compiler yet.

- **Keys off: zero table work.** Each new step is behind the existing keys-on test. What remains is an unset optional field in `DeclSpec`, a stack object. IR and diagnostics cannot change, because nothing there reads regions.
- **Keys on:** one 12-byte span per written `C auto`, plus one per constrained lambda, guide or implicit `==`. At key close, the account loop now runs for keys that skipped it: 6 of 10113 keys in the 65-header unit. I expect far less than the 0.3% limit. Step 2 will measure instructions, keys on and off.

## 9. Test plan and mutants

**Tests**
1. The 26 programs as driver tests, with the full key lines, at C++20 / C++23 and levels 22 / 19. Each form is compared with its control: same `rows`, account and roots.
2. The same comparison for dependent names, because the 26 mostly have none:
   - `D<typename T::x> auto`, alone, as a pack of two and of none, and unsatisfied;
   - under a pointer or reference declarator;
   - as a member, a friend and out of class;
   - in nested requirements.
3. A `subrange`-shaped constructor beside its written head: both must read the same non-zero account. This is the test against under-reporting.
4. Lambdas: in a template, nested, in a default argument, in a concept, with a trailing requires-clause, with a template head and requires-clause, and converted to a function pointer.
5. Guides: class constraint only, constructor constraint only, both, constructor template, member class template, pack, copy, aggregate.
6. Redeclarations: head then `auto`, `auto` then head, and both `auto` with a trailing requires-clause (section 10, item 1).
7. Errors: a rejected `C auto` in a nested clause, and a broken declaration followed by a good one.
8. PCH against `-include`; module at both file kinds and as an image. For the PCH and the image also a refusal test, only if a format number moves.
9. A key-dump comparison over the whole conformance corpus and the five headers. Only `unaccounted`, `cert` and the `unaccounted-*` lines of the named forms may differ.
10. Keys off: IR, diagnostics and memory equal to main's.

**Mutants (each must fail a test)**
- do not record the `C auto` span, but keep the region (the check in 3.2 must answer `?`);
- remove the check in 3.2 and drop one of two constrained parameters' spans;
- start the span after the concept's name, or end it before its arguments;
- drop the trailing requires-clause's span;
- put the span on the enclosing head instead of the invented one;
- keep the `!d.lambda` exclusion; take the lambda's own declaration instead of its pattern;
- let a non-generic lambda's clause land on an open outer head;
- build a guide's region from the constructor only, and from the class only;
- do not copy the region to the implicit `operator==`.

## 10. Other defects seen while probing

1. **A valid program is rejected when keys are dumped.** It needs `-fkiln-written-ref-keys` and `-fkiln-dump-written-refs` together; with either one alone it is accepted. A redeclared abbreviated template with a dependent trailing requires-clause:

   ```cpp
   template<class T> int c(T, auto x) requires (T::v);
   template<class T> int c(T, auto x) requires (T::v) { return 1; }
   ```

   `error: kiln internal check failed (written-reference ranges): dependent site of a redeclared entity lacks a part`. Without the requires-clause, or without `auto`, it passes. It is another effect of the withheld region, so I expect this change to fix it. That is not proven.
2. **A valid call is rejected in the dump**, with or without keys:

   ```cpp
   template<class T, class U> concept D = sizeof(T) == sizeof(U);
   struct Y { using x = int; };
   int g(int);
   template<class T> int f(T, auto (*p)(int) -> D<typename T::x> auto) { return 1; }
   int a = f(Y(), g);
   ```

   `error: kiln internal check failed (written-reference ranges): dependent type 'x' in instantiated declaration 'p' has neither specialization row nor spec-miss`. clang 19 and 22 accept it. A missing row, not a missing region: this change will not fix it.
3. **Two programs clang rejects are accepted**, unrelated to accounts. A block-scope abbreviated declaration (`int h() { int f(C auto); return f(1); }`), which clang 19 / 22 and GCC 14 reject. And class template argument deduction from an inherited constructor (`template<class T> struct B { B(T) {} }; template<class T> struct D : B<T> { using B<T>::B; }; D d(1);`): clang 19 / 22 reject it at C++20 and C++23; GCC 14 rejects it at C++20 and accepts it at C++23; this compiler accepts it at both. At C++20 no other compiler tried accepts it **[run]**.

## 11. The 26 programs and their key lines today

Key lines are complete, with the `keys  key=` prefix and the repeated key removed.

**1. function-control**

```cpp
template<class T> concept C = sizeof(T) > 0;
template<C T> int f(T) { return 7; }
int a = f(1);
```

```
sat:f@2:19<int>
    rows=0 unaccounted=0 cert=1
    place=written:expr@3:9
    root[0]=C<int>
```

**2. function**

```cpp
template<class T> concept C = sizeof(T) > 0;
int f(C auto) { return 7; }
int a = f(1);
```

```
sat:f@2:5<int>
    rows=0 unaccounted=? cert=0
    place=written:expr@3:9
    root[0]=C<int>
```

**3. auto-and-head**

```cpp
template<class T> concept C = sizeof(T) > 0;
template<class U> int f(U, C auto) { return 7; }
int a = f(1, 2);
```

```
sat:f@2:23<int, int>
    rows=0 unaccounted=? cert=0
    place=written:expr@3:9
    root[0]=C<int>
```

**4. constructor-control**

```cpp
template<class T> concept C = sizeof(T) > 0;
struct R { template<C T> R(T) {} };
R r(1);
```

```
sat:R::R@2:26<int>
    rows=0 unaccounted=0 cert=1
    place=written:type@3:1
    root[0]=C<int>
```

**5. constructor**

```cpp
template<class T> concept C = sizeof(T) > 0;
struct R { R(C auto) {} };
R r(1);
```

```
sat:R::R@2:12<int>
    rows=0 unaccounted=? cert=0
    place=written:type@3:1
    root[0]=C<int>
```

**6. constructor-of-template-control**

```cpp
template<class T, class U> concept C = sizeof(T) == sizeof(U);
template<class I> struct R { template<C<I> T> R(T, I) requires (sizeof(I) > 1) {} };
R<int> r(1, 2);
```

```
sat:R<int>::R@2:47<int>
    rows=0 unaccounted=0 cert=1
    place=written:template@3:1
    root[0]=C<int, int>
    root[1]=sizeof(int) > 1
```

**7. constructor-of-template**

```cpp
template<class T, class U> concept C = sizeof(T) == sizeof(U);
template<class I> struct R { R(C<I> auto, I) requires (sizeof(I) > 1) {} };
R<int> r(1, 2);
```

```
sat:R<int>::R@2:30<int>
    rows=0 unaccounted=? cert=0
    place=written:template@3:1
    root[0]=C<int, int>
    root[1]=sizeof(int) > 1
```

**8. pack-control**

```cpp
template<class T> concept C = sizeof(T) > 0;
template<C... T> int f(T...) { return 7; }
int a = f(1, 'c');
```

```
sat:f@2:22<pack<int, char>...>
    rows=0 unaccounted=0 cert=1
    place=written:expr@3:9
    root[0]=(C<int> && C<char>)
```

**9. pack**

```cpp
template<class T> concept C = sizeof(T) > 0;
int f(C auto...) { return 7; }
int a = f(1, 'c');
```

```
sat:f@2:5<pack<int, char>...>
    rows=0 unaccounted=? cert=0
    place=written:expr@3:9
    root[0]=(C<int> && C<char>)
```

**10. requires-after-declarator**

```cpp
template<class T> concept C = sizeof(T) > 0;
template<class T> int f(T x) requires C<decltype(x)> { return 7; }
int a = f(1);
```

```
sat:f@2:23<int>
    rows=0 unaccounted=0 cert=1
    place=written:expr@3:9
    root[0]=C<decltype(x)>
```

**11. requires-after-declarator-auto**

```cpp
template<class T> concept C = sizeof(T) > 0;
int f(auto x) requires C<decltype(x)> { return 7; }
int a = f(1);
```

```
sat:f@2:5<int>
    rows=0 unaccounted=? cert=0
    place=written:expr@3:9
    root[0]=C<decltype(x)>
```

**12. name-in-requires-control**

```cpp
namespace n { struct A { }; int hit(A); }
template<class T> int f(T x) requires requires { hit(x); } { return 7; }
int a = f(n::A());
```

```
sat:f@2:23<n::A>
    rows=1 unaccounted=0 cert=1
    place=written:expr@3:9
    made=spec:2:50-2:53 expr 'hit' -> n::hit@1:33 spec=f@2:23 how=adl adl-ns=n@1:11 adl-cls=n::A@1:22 adl-bring=n@1:11<-n::A@1:22 routes=adl-ns(n@1:11->n::hit@1:33)
    root[0]=requires { }
```

**13. name-in-requires**

```cpp
namespace n { struct A { }; int hit(A); }
int f(auto x) requires requires { hit(x); } { return 7; }
int a = f(n::A());
```

```
sat:f@2:5<n::A>
    rows=1 unaccounted=? cert=0
    place=written:expr@3:9
    made=spec:2:35-2:38 expr 'hit' -> n::hit@1:33 spec=f@2:5 how=adl adl-ns=n@1:11 adl-cls=n::A@1:22 adl-bring=n@1:11<-n::A@1:22 routes=adl-ns(n@1:11->n::hit@1:33)
    root[0]=requires { }
```

**14. lambda-parameter**

```cpp
template<class T> concept C = sizeof(T) > 0;
int a = [](C auto) { return 7; }(1);
```

```
sat:a::(lambda #1)::operator()@2:9<int>
    rows=0 unaccounted=? cert=0
    place=written:operator@2:33
    root[0]=C<int>
```

**15. lambda-template-head**

```cpp
template<class T> concept C = sizeof(T) > 0;
int a = []<C T>(T) { return 7; }(1);
```

```
sat:a::(lambda #1)::operator()@2:9<int>
    rows=0 unaccounted=? cert=0
    place=written:operator@2:33
    root[0]=C<int>
```

**16. lambda-not-generic**

```cpp
template<class T> concept C = sizeof(T) > 0;
template<class T> int w(T t) { return [](T) requires C<T> { return 7; }(t); }
int a = w(1);
```

```
sat:w<int>(type-parameter-0-0) -> int template<type-parameter-0-0>::(lambda #1)::operator int (*)(int)() const requires(C<type-parameter-0-0>)@2:39<int>
    rows=0 unaccounted=? cert=0
    place=spec:operator@2:72 in=w<int>@2:23
    root[0]=C<int>
sat:w<int>(type-parameter-0-0) -> int template<type-parameter-0-0>::(lambda #1)::operator()(int) const requires(C<type-parameter-0-0>)@2:39<int>
    rows=0 unaccounted=? cert=0
    place=spec:operator@2:72 in=w<int>@2:23
    root[0]=C<int>
```

**17. deduction-guide**

```cpp
template<class T> concept C = sizeof(T) > 0;
template<class T> struct G { G(T); };
template<class T> requires C<T> G(T) -> G<T>;
G g(1);
```

```
sat:<deduction guide for G>@3:33<int>
    rows=0 unaccounted=0 cert=1
    place=written:template@4:1
    root[0]=C<int>
```

**18. deduction-guide-auto**

```cpp
template<class T> concept C = sizeof(T) > 0;
template<class T> struct G { G(T); };
G(C auto) -> G<int>;
G g(1);
```

```
sat:<deduction guide for G>@3:1<int>
    rows=0 unaccounted=? cert=0
    place=written:template@4:1
    root[0]=C<int>
```

**19. deduction-guide-implicit**

```cpp
template<class T> concept C = sizeof(T) > 0;
template<class T> struct G { G(T) requires C<T> {} };
G g(1);
```

```
sat:<deduction guide for G>@2:30<int>
    rows=0 unaccounted=? cert=0
    place=written:template@3:1
    root[0]=C<int>
sat:G<int>::G@2:30<int>
    rows=0 unaccounted=0 cert=1
    place=written:template@3:1
    root[0]=C<int>
```

**20. defaulted-equality-control**

```cpp
template<class T> concept C = sizeof(T) > 0;
template<class T> struct W { T v; bool operator==(const W&) const requires C<T> = default; };
bool e = W<int>{1} == W<int>{1};
```

```
sat:W<int>::operator==@2:40<int>
    rows=0 unaccounted=0 cert=1
    place=written:operator@3:20
    root[0]=C<int>
```

**21. defaulted-equality**

```cpp
namespace std { struct strong_ordering { int v; static const strong_ordering equal, less, greater; friend constexpr bool operator==(strong_ordering, int) { return true; } friend constexpr bool operator<(strong_ordering, int) { return false; } }; inline constexpr strong_ordering strong_ordering::equal{0}, strong_ordering::less{-1}, strong_ordering::greater{1}; }
template<class T> concept C = sizeof(T) > 0;
template<class T> struct W { T v; std::strong_ordering operator<=>(const W&) const requires C<T> = default; };
bool e = W<int>{1} == W<int>{1};
```

```
sat:W<int>::operator==@3:56<int>
    rows=0 unaccounted=? cert=0
    place=written:operator@4:20
    root[0]=C<int>
```

**22. variable-control**

```cpp
namespace n { struct A { }; int hit(A); }
template<class T> concept C = requires(T t) { hit(t); };
int f() { auto x = n::A(); static_assert(C<decltype(x)>); return 7; }
```

```
sat:C@2:27<n::A>
    rows=1 unaccounted=0 cert=1
    place=written:concept@3:42
    made=spec:2:47-2:50 expr 'hit' -> n::hit@1:33 spec=C@2:27 how=adl adl-ns=n@1:11 adl-cls=n::A@1:22 adl-bring=n@1:11<-n::A@1:22 routes=adl-ns(n@1:11->n::hit@1:33)
    root[0]=requires (n::A t) { }
```

**23. variable**

```cpp
namespace n { struct A { }; int hit(A); }
template<class T> concept C = requires(T t) { hit(t); };
int f() { C auto x = n::A(); return 7; }
```

```
sat:C@2:27<n::A>
    rows=1 unaccounted=0 cert=1
    made=spec:2:47-2:50 expr 'hit' -> n::hit@1:33 spec=C@2:27 how=adl adl-ns=n@1:11 adl-cls=n::A@1:22 adl-bring=n@1:11<-n::A@1:22 routes=adl-ns(n@1:11->n::hit@1:33)
    place=unplaced reason=unswept:hook
    root[0]=requires (n::A t) { }
```

**24. variable-in-template**

```cpp
namespace n { struct A { }; int hit(A); }
template<class T> concept C = requires(T t) { hit(t); };
template<class T> int f(T t) { C auto x = t; return 7; }
int a = f(n::A());
```

```
sat:C@2:27<n::A>
    rows=1 unaccounted=0 cert=1
    made=spec:2:47-2:50 expr 'hit' -> n::hit@1:33 spec=C@2:27 how=adl adl-ns=n@1:11 adl-cls=n::A@1:22 adl-bring=n@1:11<-n::A@1:22 routes=adl-ns(n@1:11->n::hit@1:33)
    place=unplaced reason=unswept:hook
    root[0]=requires (n::A t) { }
```

**25. return-type**

```cpp
namespace n { struct A { }; int hit(A); }
template<class T> concept C = requires(T t) { hit(t); };
C auto f() { return n::A(); }
```

```
sat:C@2:27<n::A>
    rows=1 unaccounted=0 cert=1
    made=spec:2:47-2:50 expr 'hit' -> n::hit@1:33 spec=C@2:27 how=adl adl-ns=n@1:11 adl-cls=n::A@1:22 adl-bring=n@1:11<-n::A@1:22 routes=adl-ns(n@1:11->n::hit@1:33)
    place=unplaced reason=unswept:hook
    root[0]=requires (n::A t) { }
```

**26. return-type-in-template**

```cpp
namespace n { struct A { }; int hit(A); }
template<class T> concept C = requires(T t) { hit(t); };
template<class T> C auto f(T t) { return t; }
n::A a = f(n::A());
```

```
sat:C@2:27<n::A>
    rows=1 unaccounted=0 cert=1
    made=spec:2:47-2:50 expr 'hit' -> n::hit@1:33 spec=C@2:27 how=adl adl-ns=n@1:11 adl-cls=n::A@1:22 adl-bring=n@1:11<-n::A@1:22 routes=adl-ns(n@1:11->n::hit@1:33)
    place=unplaced reason=unswept:hook
    root[0]=requires (n::A t) { }
```
