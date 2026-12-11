# Rule H: template heads are holders of written-ref keys

Status: design, with measurements from a prototype implementation. Scope: `spec/ast.md` §18.14.11
(the completeness account of written-ref substitution keys),
`crates/kiln_sema/src/written_keys.rs` and the template declaration actions.

## 1. Summary

A substitution key is certified (`cert=1`) only if every read that could change its value is a row,
an edge, a charge, or a proved exemption (holder totality). Holder totality holds wherever a holder is
open: a key scope, a deduction attempt, or the declaration extent of a class or member. It did not
hold for what is written *in a template's head at namespace scope*: there no holder is open, so a
charge has nowhere to go and is dropped. The head replay patched two read kinds (base-choice reads and
member-bit reads) for the defining head of templates formed on two code paths. Everything else was
certified while its value could flip.

Rule H removes the gap at its root instead of extending the replay:

> **Rule H.** Every parsed template head is a holder. From the `template` keyword to the point where
> the declaration it introduces takes over, *every* charge that would be dropped lands on the head's
> holder, whatever kind of read made it. When that holder ends with a miss, the miss becomes the
> definition-time bit of the template entity it declared, keyed by the entity's first declaration.
> Every formation of a specialization name of a template reads that bit.

There is no list of read kinds and no list of construction paths: the holder is an ordinary extent,
so rules K, L, M and P and every later rule charge it through the one existing charge function.

Measured:

- every shape of the six open families is charged in both worlds at compatibility levels 19 and 22,
  and every clean twin stays certified (§8);
- eleven further fail-open forms of the same family were found and are closed by the same rule (§8.2);
- libstdc++ `<bits/stdc++.h>` at C++20: 5967 certified keys before, 5965 after. Both lost keys make
  a read that is charged inside a class today (§9). `chrono::duration` member aliases stay 42 of 72
  certified, unchanged;
- cost: one extent push and pop per parsed template head and one hash probe per specialization-name
  formation while any definition-time bit is set (§7).

Not closed, because they are not template heads: reads made by a non-template declaration at
namespace scope (including an abbreviated function template, which has no head before its first
`auto`), and reads made in function bodies (§10).

## 2. Root cause

`extent_holder()` answers `None` at namespace scope while no key scope, attempt or extent is open,
and `note_extent_miss` then has no target. Three things are parsed in that state:

1. template heads and the declarations they introduce up to a class body or a function body;
2. non-template declarations at namespace scope;
3. function bodies.

The head replay handled part of (1) by logging two kinds of reads (rules L and M) with their
written-reference position and replaying the log into an extent of the pattern when the template
declaration was formed. Its limits are structural:

| limit of the replay | consequence |
|---|---|
| logs rule L and M reads only | a child key committed in a head (rule K), a completion read, a pattern-bit read are never replayed |
| replays the reads since the innermost head began | a redeclaration that adds a default argument, an enclosing head of a member definition, are not covered |
| keyed by the declaration it ran on | a redeclaration's bit is not the one readers look up (they use the first declaration) |
| runs where `finish_template_pattern` or `begin_class_extent` runs | variable template partial specializations, explicit specializations and concepts never pass |
| an invented head has no start position | a generic lambda replays every read since the last template declaration ended (an over-charge that happens to cover it) |

## 3. Rule H

### 3.1 The head holder

A *head holder* is an extent (`KeyScopes::extents`) whose entity is not known when it opens. It is
opened only while parsing (`inst.stack` is empty) and only when extent events are possible at all.
It is *observed*: when it ends with a miss, the holder below it (an enclosing class or member extent,
an enclosing head holder) is charged too, exactly as a member extent charges its class today.

While it is the innermost holder, `extent_holder()` answers `Extent`, so every existing charge site
reaches it unchanged:

- rule K: a child key committed under it is conserved into it at key close;
- rules L and M: `note_base_choice_reads` and `note_member_bits_read` queue their reads on it;
- rule P and the completion read (`link_completion`): charge it directly;
- any rule added later charges it without knowing that heads exist.

### 3.2 Where a holder opens and closes

| declaration form | opens | closes (the holder is *harvested*) |
|---|---|---|
| `template<...>` head of a class template or class template partial specialization that is defined | `act_on_template_params_start` | where the class's own extent begins (`begin_class_extent`); a miss is also charged to that class extent, which takes over |
| the same, declared only (forward declaration, redeclaration, friend) | `act_on_template_params_start` | `act_on_finish_template_decl` |
| function template, member function template, deduction guide, friend function template; declaration | `act_on_template_params_start` | `act_on_finish_template_decl` |
| the same, defined | `act_on_template_params_start` | the start of the function body (`act_on_start_function_def`): default arguments, the exception specification and a trailing *requires-clause* are in, the body is out |
| variable template, static data member template, partial specialization of one | `act_on_template_params_start` | **two holders.** The head holder ends where the variable is declared (`finish_template_pattern` for the primary, `act_on_var_spec_declarator` for a specialization). A second holder, the *initializer holder*, opens there and ends at `act_on_finish_template_decl` |
| alias template | `act_on_template_params_start` | `act_on_finish_template_decl` (the aliased type is in) |
| concept | `act_on_template_params_start` | `act_on_finish_template_decl` (the constraint-expression is in) |
| explicit specialization `template<>` of a class, function, variable or member | `act_explicit_spec_start` | as the row of its kind above; else `act_explicit_spec_end` |
| out-of-line definition of a member of a class template (one head per enclosing template) | each head at its `act_on_template_params_start` | all of the declaration's holders together, at the point of its kind above |
| lambda-expression (generic or not) | `act_on_lambda_start` | the end of `act_on_lambda_declarator` (the call operator and its template exist); also `act_on_lambda_end` and `act_on_lambda_error` if still open |

Not holders of their own, because their reads belong to the holder already open:

- the parameter list of a template template parameter (inside the enclosing head);
- a member template head of a class template *being instantiated* (`inst.stack` is not empty: the
  reads belong to the instantiation's key scope);
- a `requires`-expression's parameter list.

Two guards make the close points exact:

- **Nested bodies.** A head can contain a lambda with a body, and through it a local class. Their
  `begin_class_extent` and body starts are not the head's. A holder records the number of open
  lambdas when it opens and is harvested at a class extent or a function body only when the count is
  the same. (Matrix row X13: a default template argument
  `decltype([] { struct L {}; return L{}; }())` followed by a parameter whose default reads a missed
  member.)
- **Closure classes.** `begin_class_extent` of a closure type never harvests.

A holder that is not the innermost extent at its close point (an error path left an extent open above
it) is dropped without binding; the unit already failed.

### 3.3 What a missed holder binds

When a harvested holder has a miss, the bit of each *templated entity declared since the holder
opened* is set in `templ.extent_miss`, always under `first(entity)`:

| declared | bits set |
|---|---|
| a template declaration (class, function, variable, alias, concept; first declaration, redeclaration, member template, friend function template, deduction guide) | the template and its pattern |
| a friend declaration of a class template | nothing: it declares no default argument and no definition. The miss reaches the befriending class through observation |
| a partial specialization (class or variable): its head and template-argument list | the partial specialization **and its primary template** (a rejected match is a read of the argument list too, §8.2 row X8) |
| an explicit specialization (class, function, variable): its template-argument list and declaration | the specialization and its primary template (which specialization is explicit is a property of the template's specialization set) |
| an explicit specialization of a member of an implicit instantiation | the member, and each declaration it was instantiated from, up to the pattern member |
| an out-of-line definition of a member of a class template | the member's first declaration (member-precise, as rule M reads it); for a member template also the template |
| the class a harvested head defines (`begin_class_extent(r)`) | `r`, its described template, and for a member of a specialization what each was instantiated from |
| a lambda's declarator | the call operator and, for a generic lambda, its template |
| the initializer holder of a variable template or of a partial specialization | that variable (and its template) **only**: an initializer is read only by the specializations instantiated from it |
| the initializer holder of an explicit specialization of a variable | the specialization and its primary template |

The entities are found by scanning the declarations created since the holder opened (declaration ids
are allocated in order; `template_head_owner` already relies on that) and keeping those that were
*parsed*: a declaration created by an instantiation that ran inside the head (its context chain
contains an implicit specialization, or it has an instantiated-from link and is not an explicit member
specialization) is skipped. The scan runs only on a miss. It is total by construction: a new
declaration form needs a row in the table above, not a new call site. Under
`KILN_VERIFY_WRITTEN_REFS`, a missed holder that binds nothing and has no holder below it is an
internal-check failure.

### 3.4 Who reads the bits

| reader | reads | state |
|---|---|---|
| a key opening over a pattern (rule P, `link_pattern_bit`) | bit(template), bit(pattern) | existing |
| a deduction key (`key_scope_open_deduction`) | bit(function template) | existing |
| instantiating a variable template specialization (`note_var_template_bit`) | bit(variable template) | existing |
| a class instantiated from a pattern (`note_pattern_extent_miss`) | bit(pattern) | existing |
| a lookup that finds a member (rule M) | bit(member) | existing |
| **forming a specialization name** (`check_template_args_at`): the arguments are checked against the head, defaults are taken from it, and the name selects among the template's specializations | bit(first(template)), and bit of each declaration the template was instantiated from | **new (rule H read)** |

The new read is what makes identity-only uses sound: `In9<U>*` and
`__is_same(In9<U>, In9<U, Meta>)` complete nothing and open no key over `In9`, yet their value depends
on `In9`'s default argument.

### 3.5 The declarator's own class is not a read

A nested-name-specifier `C::` requires `C` complete and, when `C` is in `extent_miss`, charges the
reader (the completion read). In the head of an out-of-line definition
`template<...> struct C::M { ... }`, `C::` names the class the declared entity is a member of. An
in-class definition of `M` does not charge for being inside `C` (the class being defined excuses the
read); the out-of-line one must not either, or every specialization of a member template defined
outside a class with any miss loses its certificate.

Under a head holder, a completion read that comes from a nested-name-specifier and finds its class in
`extent_miss` is therefore *deferred*: it is recorded on the holder, and at harvest it charges the
holder unless the class is in the context chain of an entity the head declared. A qualifier in a
default argument, a base clause, a parameter type or an argument list names some other class and
charges as before.

### 3.6 A declaration seen after a use (rule O)

Bits are monotone (set, never cleared) and keyed by the first declaration, and every reader reads at
its own formation or opening, never when a memoized result was filled. So:

- **A key committed before a later declaration** read a clear bit and stays certified. That is
  correct: a default argument added by a later redeclaration is not visible at the earlier point; a
  partial or explicit specialization declared after a use that it would have matched makes the program
  ill-formed ([temp.expl.spec], [temp.spec.partial]), so no well-formed edit changes the earlier key
  through it.
- **A key committed after it** reads the set bit, whichever declaration set it and whichever
  declaration the name was found through (a using-declaration, an inline namespace).
- **First and later consumers agree.** The bit is read by each consumer's own name formation, not
  once at a memo fill.
- **A consumer that reuses a child key committed before the declaration** is certified through it:
  the child's value was fixed before the declaration existed.
- **A read of the template's own bit while its head is still open** would see a clear bit. A template
  cannot name its own specializations in its head before its declarator. After the declarator, only a
  class body, a function body and a variable's initializer remain; the first two start after the
  harvest, and the two-holder split of a variable template harvests the head before the initializer
  is parsed.

A later consumer that passes every argument explicitly (`Od1<U, int>` after a default was added) is
charged although the default is not used. That is the granularity of the bit, the same in both
compatibility levels, and it costs nothing on the census (§9).

## 4. Composition: what rule H replaces

Rule H is one new kind of extent and one new read. It changes nothing in key scopes, attempts, class
and member extents, or the rules that charge them.

Deleted with it:

| deleted | replaced by |
|---|---|
| `KeyScopes::head_reads`, `log_head_read`, `clear_head_reads` | reads charge the open head holder directly |
| `replay_head_reads`, `head_refs_start` as its input | the holder is the extent |
| `note_template_head_reads` and its call in `finish_template_pattern` | harvest and binding (§3.2, §3.3) |
| `KeyScopes::head_vars` and its drain in `act_on_finish_template_decl` | the head holder and the initializer holder of a variable template |
| the replay branch of `begin_class_extent` | harvest plus the charge of the class extent |

Kept unchanged: `begin_member_extent`/`end_member_extent_as`, `insert_extent_miss`, rule P's
`link_pattern_bit`, rule M's `member_bit_set`, `note_var_template_bit`, `note_pattern_extent_miss`,
the carried `extent_miss` set.

The two mechanisms never run together: the change that adds the new read deletes the replay.

The charge of the class extent at `begin_class_extent` is redundant with the binding of the class in
§3.3: the matrix and the census are identical without it. It is kept for symmetry with member
extents; an implementation may drop it.

## 5. Member precision

Rule M stays member-precise because a head holder never widens what the body charges:

- a class template's head holder ends *where its class extent begins*. Body reads are charged to the
  member extents and the class extent as before; the head's miss is added to the class extent, which
  is what the replay did;
- a member template's head inside a class body opens under that member's extent. Its miss sets the
  member template's own bit and is observed by the member extent, so the member bit is what it was;
- the initializer of a variable template partial specialization charges that partial specialization
  only; a specialization instantiated from the primary stays certified (row X13: `vp<int>` with a
  missed `vp<U*>` initializer);
- an out-of-line member definition binds the member's first declaration, the bit rule M reads.

Guard: the 72 `chrono::duration` member alias keys of the census are certified 42 before and 42
after; `basic_string::_If_sv` is unchanged.

## 6. Carry through PCH and module images

The bits live in `templ.extent_miss`, which precompiled-header snapshots and module images already
carry, and they are keyed by first declaration, which is what an importer resolves a redeclaration
to. Rule H adds no new carried state:

- a head holder never spans an image boundary (it ends with its declaration);
- a consumer of an image reads the bit through the same readers, including the new read in
  `check_template_args_at`;
- a redeclaration in the consumer of a template first declared in the image sets the bit under the
  imported first declaration, in the consumer's own set.

The carry test of the head replay is kept and extended to the matrix of §8: the certification of
every consumer key must be the same in one translation unit, through `-include`, through a PCH,
through a module image, and through module replay (§8.4).

## 7. Cost

Nothing is added to key close. The costs are:

| event | cost | count on `<bits/stdc++.h>` C++20 |
|---|---|---|
| a parsed template head or `template<>` run | one extent push and pop (two for a variable template) | 8 925 |
| a parsed lambda-expression | one extent push and pop | 94 |
| a specialization name is formed | one branch while `extent_miss` is empty; else one hash probe, plus one per instantiated-from link | 44 858 formations, 39 302 probes, 197 hits |
| a child key closes under a head holder | rule K's conservation, as under any extent | (existing path) |
| a holder ends with a miss | one scan of the declarations created since it opened | 35 |

Measured on one binary with the rule switched on and off: on the census unit 18.40 s with the rule
and 18.84 s without (mean user time of 4 alternating runs, unoptimized build; best runs 18.01 s and
18.06 s); on a unit
that also uses the library 24.47 s and 24.60 s (3 runs). The difference is inside the run-to-run
noise. Peak memory is unchanged (150 MB).

## 8. Test matrix

Every row is run in two worlds (the prelude's `W<T>` constructor is `noexcept` iff
`sizeof(T) == sizeof(int)`, or `sizeof(long)`), at `-fclang-compat=19` and `=22`. "Charged" means the
consumer key is not certified in either world; "clean" means certified in both. The clean twin of a
row replaces the flipping base `SN<long>` by a fixed base and the flipping alias `TA<long>` by a
fixed alias.

Shared prelude:

```cpp
template <class T, T V> struct IC { static constexpr T value = V; };
template <class T> struct W { W() noexcept(sizeof(T) == sizeof(int)); };
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
struct Meta {}; struct Other {};
template <class T> struct TrB { using type = typename Pick<noexcept(W<T>()), Meta, Other>::type; };
template <class T> T&& decl() noexcept;
template <class X> using GetMine = typename X::mine;
struct MB { static constexpr int v = 1; using q = Meta; using type = Meta; };
struct OB { static constexpr int v = 2; using type = Other; };
using q = Other;
template <class T> struct SN : Pick<__is_same(typename TrB<T>::type, Meta), MB, OB>::type {};
constexpr int zz = sizeof(SN<long>);
template <class T> using TA = typename TrB<T>::type;
```

### 8.1 The six open families

| row | shape | before | rule H |
|---|---|---|---|
| A1 | default on the in-class declaration, definition out of line: `struct NA : SN<long> { template <class U, class V = type> struct In; }; template <class U, class V> struct NA::In { using mine = V; };` | certified, flips | charged |
| A2 | default on a forward declaration, definition later (class template) | certified, flips | charged |
| A3 | default added by a redeclaration (function template) | certified, flips | charged |
| B1 | child key in a member class template's default: `class V = TA<long>` | certified, flips | charged |
| B2 | child key in a variable template initializer: `= __is_same(TA<long>, Meta) ? 1 : 2` | certified, flips | charged |
| B3 | child key as a function template's return type: `TA<long> ff3(U)` | certified, flips | charged |
| B4 | child key in an aliased type: `Pick<sizeof(U) == 1, TA<long>, int>` | certified, flips | charged |
| B5, B6 | child key in a namespace class template default; in a function template default | certified, flips | charged |
| C1 | namespace alias template reading a missed member: `Pick<sizeof(U) == 1, NF8::t, int>` | certified, flips | charged |
| C2, C4 | the member as a function template default; as a class template default | certified, flips | charged |
| C3 | variable template initializer `= NF8::k` | certified, flips | charged |
| C5 | twin: the read in a member alias template of a non-template class | charged | charged |
| D1 | variable template partial specialization: `vc1<U*> = SN<long>::v` | certified, flips | charged |
| D2 | concept: `concept CC2 = (SN<long>::v == 1)` | certified, flips | charged |
| E1 | explicit specialization argument list in a class: `template <> struct In<type>` | certified, flips | charged |
| E2 | the same at namespace scope: `template <> struct ES<SN<long>::type>` | certified, flips | charged |
| F1 | a member's default function argument read from a namespace alias template: `NF1::g()` with `g(int x = v)` | certified, flips | charged (the member's bit was already set; the reading head had no holder) |

Clean twins of all rows: certified before and after.

### 8.2 Further forms of the same family

| row | shape | before | rule H |
|---|---|---|---|
| X1 | identity-only readers of a default: `In9<U>*`; `__is_same(In9<U>, In9<U, Meta>)`; a declared-only template; an alias, variable and concept template with a default | certified, flips (4 of 6) | charged |
| X2 | deduction guide whose own head has a default: `template <class U, class V = TA<long>> DG4(U, V = V()) -> DG4<V>` | certified, flips | charged |
| X3 | friend templates: defined friend with a default from a base; declared friend returning a base member; class template befriended, default on its own declaration | not certified (charged through the befriending class or the completion) | charged |
| X4 | alias templates of alias templates: `AA2<U> = AA1<U>`, `AA1<U> = TA<long>`; an alias as another alias's default; through `Pick` | certified, flips | charged |
| X5 | template template parameters: a default template naming `PickT<__is_same(SN<long>::type, Meta)>::template tt`; a default inside a template template parameter's own list | 2 of 3 certified in some world | charged |
| X6 | redeclaration reached through another namespace: a default added in `N1`, used through `using N1::RU` in `N2`; through an inline namespace | certified, flips | charged |
| X7 | a non-type parameter whose type is read from a base: `typename SN<long>::type* P = nullptr` | not certified already | charged |
| X8 | **a partial specialization's argument list on a rejected match**: `template <class X> struct PS<X, SN<long>::type>`, read by `PS<U, Other>::val` in the world where the list is `Meta`; the same for a variable template and for a non-type argument | certified in the rejecting world, flips | charged |
| X9 | out-of-line definitions of members of a class template: a static data member's initializer, a member class template with a base, a scoped enumeration's enumerator, a static data member template | certified, flips (3 of 5) | charged |
| X10 | explicit specializations: of a variable, of a function (with and without explicit arguments), of a static data member, of a member function, of a member class template, of a member template of a specialization (`template <> template <class Y> struct EN<SN<long>::type>::In`), declared only | certified, flips (8 of 8) | charged |
| X11 | lambdas: a non-generic lambda's trailing return type; a generic lambda returning a child key; a lambda in a default template argument; an abbreviated member function template of a class | 3 of 6 certified and flipping; 2 more charged only by the replay's whole-log fallback | charged |
| X12 | member template heads of a class template, a static member variable template, a variable template declared `extern` then defined | the `extern`-then-defined variable template certified and flipping; the rest charged | charged; the identity-only reader of a class template with a missed *body* stays certified |
| X13 | a head with a nested lambda body or local class before the read; initializer precision (`vp<int>` clean, `vp<char*>` charged) | n/a | as specified |
| X14 | the declarator's own class (§3.5): `QC::In` defined out of line, `QC` in `extent_miss` | n/a | definition not charged by its own qualifier; a reader naming `QC::` is charged as it is inside a class today |
| X16 | an implicit instantiation that runs inside a head before the read: `int N = sizeof(Fresh2<int>)` or `class N = typename Fresh1<long>::type` ahead of a default that reads a missed name; the same in a variable template initializer and in an aliased type | the function template default certified, flips; the others not certified | charged; the instantiation neither ends the holder nor is bound by it |
| X17 | precision of §3.5: a partial specialization of a member template written outside a class that has a miss, `template <class U> struct QE::Inp<U, U*>` | certified | certified; without the rule of §3.5 its key is charged |

X14 is a precision row: its values do not flip. Its readers that name `QC::` were certified before and
are charged with rule H, which is the class-level qualifier read discussed in §10.

Clean twins of X1 to X16: certified before and after, except five keys that are not certified before
either (`vd<U>` with a non-type default, a `noexcept(rq4(...))` reader, and three keys of X16 whose
head completes a class through a non-dependent `sizeof`); rule H makes no clean-twin key lose its
certificate.

### 8.3 Order twins

| row | shape | expected and measured |
|---|---|---|
| O1 | `Od1<U, int>*` committed, then a redeclaration adds `V = SN<long>::type`, then `Od1<U>*` twice | before: certified; after: charged, both consumers alike |
| O3 | `Od3<U>*` before the definition `struct Od3 : SN<long> {}`, then `Od3<U>::type`, then `Od3<U>*` again | identity-only readers certified before and after; the completing reader charged (as before rule H) |
| O5 | `Od5<U, int>::val` committed, then a partial specialization `Od5<X, TA<long>>`, then two readers | before: certified; after: charged, both alike |
| O7 | `od7<U, int>(...)` committed, then a redeclaration adds a default, then two deducing readers | before: certified; after: charged, both alike |
| O8 | `Od8<U*>*` committed, then `template <> struct Od8<SN<long>::type>`, then two readers | before: certified; after: charged |
| O9 | `od9<U>` committed, then a partial specialization `od9<U*> = SN<long>::v`, then `od9<U*>` and `od9<int>` | before: certified; `od9<char*>` charged; `od9<int>` certified (initializer holder) |

All rows give the same certification at compatibility levels 19 and 22. One row of X7 (a
type-constraint with a read) differs in its own account between the levels but is uncertified in
both.

### 8.4 Carry

Each file of §8.1 and §8.2 is split into its declarations and its consumers and run five ways (one
unit, `-include`, PCH, module image, module replay) in both worlds; the consumer keys must have the
same certification in all five. Measured: identical for all 21 files in both worlds. A
redeclaration *in the consumer* of a template first declared in a PCH (a default added, an explicit
specialization added) is charged through the imported first declaration.

## 9. Census

`#include <bits/stdc++.h>` at `-std=c++20 -fclang-compat=22`, libstdc++ 14, 7404 keys:

| kind | keys | certified before | certified with rule H |
|---|---|---|---|
| alias | 1850 | 1627 | 1627 |
| base-clause | 1471 | 1293 | 1293 |
| constexpr-body | 7 | 7 | 7 |
| default | 638 | 593 | 593 |
| partial | 1278 | 1215 | 1213 |
| sat | 1778 | 850 | 850 |
| var-init | 382 | 382 | 382 |
| **total** | **7404** | **5967** | **5965** |

No key is gained and none changes its own account except the two lost ones. Both are keys of one
partial specialization:

```cpp
// <future>
template<typename _Res, typename _Arg>
  struct __is_location_invariant<__future_base::_State_base::_Setter<_Res, _Arg>> : true_type { };
```

for the arguments `_Setter<void, void>` and `_Setter<void, __exception_ptr_tag>`. The
template-argument list names `__future_base::` and `_State_base::` (`_State_baseV2`), two classes that
are in `extent_miss`; the completion read at each qualifier charges its reader. Which types this
partial specialization matches is decided by that list, so the key depends on it. The read is the
same one that is charged today wherever a holder is open: the control
`struct NR { template <class U> using rd = Pick<sizeof(U) == 1, std::__future_base::_State_base, int>; };`
is uncertified before rule H. It was certified here only because the partial specialization's head is
at namespace scope.

Each choice of §3.3 to §3.5 was also measured switched off (no rule H read, no binding of a partial
specialization to its primary, no charge of the class extent, no initializer holder, no lambda holder,
no own-class rule): all give the same 5965. On this unit the choices cost nothing either way.

`chrono::duration` member aliases: 72 keys, 42 certified before, 42 after.

A second unit that also *uses* the library (containers, algorithms, ranges, chrono, format, regex,
futures, smart pointers; 13 560 keys) was measured to see consumers: 10 492 certified before,
10 489 after. The three lost keys are the two above and the sibling partial specialization
`__is_location_invariant<__future_base::_Task_setter<...>>`, for the same reason. Without the
own-class rule of §3.5 the loss is 15: the out-of-line definition
`template<...> struct __future_base::_Task_setter { ... }` would charge every `_Task_setter`
specialization for naming its own class.

Population of the missed heads in the census: 35 of 9 019 holders end with a miss: 24 are
the deduction guides of the four unordered containers (their parameter types name members of a
container specialization), 3 are friend declarations of a class template inside `promise` (they bind
nothing and are observed by the class), 2 are the `__is_location_invariant` partial specializations
above, and 6 are single function and class templates of `<future>`, `<chrono>`, `<semaphore>` and
`<filesystem>`. 29 completion reads at a qualifier were deferred: 18 named the declaration's own class
and were excused, 11 charged.

## 10. What rule H does not close

These are not template heads and have no holder under rule H. They are pinned as known gaps in the
tests, so that the change that closes them flips their expectation:

| form | example | belongs to |
|---|---|---|
| a non-template function at namespace scope: return type, parameter types, default arguments | `constexpr int g9(int x = SN<long>::v)` | namespace-scope declaration extents |
| a non-template variable or alias at namespace scope | `inline constexpr int nv = SN<long>::v;` `using na = TA<long>;` | the same |
| an abbreviated function template at namespace scope (no head exists until the first `auto`, after the return type) | `SN<long>::type ab(auto);` | the same: it needs a holder that opens with the declaration |
| a function body | `static constexpr int h() { return v; }` read through a call | function-body extents |

The first three share one fix: an extent that opens with every namespace-scope declaration. Rule H's
holder is that extent restricted to declarations that start with `template`; the same harvest and
binding apply, with the function, variable or alias as the bound entity and rule M (for members) or a
new read at name lookup (for namespace-scope entities) as the reader. That reader does not exist yet,
which is why it is a separate step.

A precision note that rule H makes visible but does not own: the completion read at a
nested-name-specifier is class-level. A reader of `C::other` is charged when any member of `C` missed,
although rule M would look at `other` alone. It behaves this way inside a class today; under rule H it
behaves the same at namespace scope. It accounts for most missed heads in libstdc++ (§9) and is the
first place to look if more certified keys are wanted.

## 11. Changes to `spec/ast.md` §18.14.11

Replace the sentences on the head replay ("What a template's head reads ... have no bit yet.") by:

> **Template heads (rule H).** Every template head parsed outside an instantiation is a holder: an
> extent that opens at the `template` keyword (for an explicit specialization, at `template<>`; for a
> lambda-expression, at its introducer) and ends where the declaration it introduces takes over: at
> the start of a class's own extent, at the start of a function body, at the end of a lambda's
> declarator, where a variable template is declared (a second holder then covers its initializer),
> and otherwise at the end of the template declaration. A class or function body nested in a lambda
> inside the head does not end it. Every charge made while it is the innermost holder lands on it,
> whatever read made it. It is observed: its miss also charges the holder below.
>
> A head holder that ends with a miss puts in `extent_miss`, under their first declarations, the
> templated entities parsed since it opened: a template and its pattern; a partial specialization and
> its primary template; an explicit specialization and its primary template; an explicitly specialized
> member and the declarations it was instantiated from; the first declaration of a member defined out
> of line; a lambda's call operator and its template; the class whose extent ended it. A friend
> declaration of a class template binds nothing. The initializer holder of a variable template or of
> a partial specialization binds that variable and its template only; of an explicit specialization,
> also the primary template. A declaration created by an instantiation that ran under the head is not
> one of its entities.
>
> Forming a specialization name of a template reads the template's bit and the bit of each
> declaration it was instantiated from, in addition to the readers above (rule P, rule M, the
> instantiation of a variable template's specialization).
>
> A completion read made by a nested-name-specifier under a head holder charges it when the holder
> ends, unless the class is one the declared entity is a member of.
>
> A key committed before a declaration that sets a bit is not charged by it; every key committed
> after is, whichever declaration the name was found through.
>
> Not covered: reads made by a non-template declaration at namespace scope, including an abbreviated
> function template, and reads made in a function body.

In the known-limits list, drop "an out-of-line definition of a placeholder member" only if the
implementation's matrix shows it charged; rule H does not address placeholder members specifically.

## 12. Implementation plan

Each step builds and keeps the suite green; the matrix rows named are added with the step that makes
them pass. Consumers of the account (downstream refactoring tooling) see only more charges on keys
that could flip, and the two census losses of §9.

1. **Holder type.** Add `HeadHolder { extent, serial, decl_mark, heads_len, explicit, lambda,
   lambda_depth, init_of }` and `KeyScopes::head_holders`, plus the list of deferred qualifier reads.
   No behavior change.
2. **Open and close.** `begin_head_holder(explicit)` in `act_on_template_params_start` and
   `act_explicit_spec_start`; `finish_head_holders` in `act_on_finish_template_decl` (after the head
   is popped) and `act_explicit_spec_end`; `harvest_head_holders` in `begin_class_extent` (not for a
   closure class) and at the top of `act_on_start_function_def`; all three only while `inst.stack` is
   empty, and harvest only at the recorded lambda depth. Check with `KILN_VERIFY_WRITTEN_REFS` that no
   extent is open at the end of every unit of the suite.
3. **Binding.** `head_targets` (the scan of §3.3 with the table's classification, the class passed by
   `begin_class_extent`, the parsed-versus-instantiated filter) and `insert_extent_miss(first(d))`
   for each. In `begin_class_extent`, charge the new class extent when its head missed. Add the
   verify-mode check for a missed holder that binds nothing at namespace scope.
4. **The new read.** `note_template_head_bit(first(tmpl))` in `check_template_args_at`, walking the
   instantiated-from chain, guarded by `extent_miss.is_empty()`.
5. **Delete the replay** (§4) in the same change as step 4, so that no unit sees both. Rows A, C, D,
   E, F, X1 to X6, X8 to X10, X12 and the order twins pass here.
6. **Variable templates.** `begin_var_init_holder(var)` at the `VarTemplate` arm of
   `finish_template_pattern` and at the end of `act_on_var_spec_declarator`; bind per §3.3. Rows B2,
   C3, D1, O9 and the initializer-precision rows of X13.
7. **Lambdas.** `begin_lambda_holder` in `act_on_lambda_start`, `finish_lambda_holder` at the end of
   `act_on_lambda_declarator`, in `act_on_lambda_end` and `act_on_lambda_error`. Row X11 and the
   nested-body rows of X13.
8. **Own-class qualifier.** Defer the nested-name-specifier completion read under a head holder
   (`require_complete_nns_ctx` marks the call; `link_completion` defers; harvest settles). Row X14.
9. **Spec text** (§11), the matrix as driver tests (one test per file, two worlds, two compatibility
   levels, clean twin), the carry test over the matrix (§8.4), the residual forms pinned as known
   gaps (§10).
10. **Census gate.** Record the certified count of `<bits/stdc++.h>` before and after; every lost key
    must be explained by a read that is charged inside a class today.

## 13. Risks

- **Close points on error paths.** A holder left open leaks an extent. The harvest refuses to pop a
  holder that is not innermost and the finish drops it; the verify-mode check at the end of the unit
  catches a leak. The suite must run once under `KILN_VERIFY_WRITTEN_REFS` with rule H on.
- **The scan's classification.** A parsed declaration form missing from the table of §3.3 binds
  nothing and the charge is lost at namespace scope. The verify-mode check of step 3 turns that into
  a test failure instead of a silent certificate.
- **Granularity of the bit.** One bit per template covers its head, its defaults and its
  specialization set, so a consumer that uses none of the missed parts is charged once any part
  missed. Measured cost on libstdc++ is nil; a code base with many explicit specializations whose
  argument lists read missed names would see more. The split point, if needed, is a second bit for
  the specialization set, read only when a specialization is selected.
- **Class-level qualifier reads** (§10) now also apply to namespace-scope heads. This is consistent
  with class scope, and it is the cause of every census loss.
- **Explicit specialization of a variable template whose initializer missed** charges the primary's
  other specializations (it binds the primary). A reader of the explicit specialization's own bit at
  name formation would make it precise.
