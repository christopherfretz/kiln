# WP-5560 step 1: written references for the operand of `^^` (census, no code)

Compiler under test: kiln 1.4.0 built from main 301d44dbb, x86_64. Reference: GCC 16.1 (clang has no `^^`).
Flags, kiln: `-std=c++26 -freflection -fsyntax-only -fkiln-dump-written-refs`; GCC: `-std=c++26 -freflection -fsyntax-only`.
Every program starts with `using info = decltype(^^int);` as line 1, omitted below, so the listed text starts at line 2.
"Run" = taken from output of these commands. "Reading" = from the source or spec, not executed. No product code was written, so every proposed row is a proposal, not a result.
x86_64 only: nothing here was run on an arm host.

## 1. Answers

1. **The client's table is reproduced exactly** (run, 32 programs: 18 operand files in the table + `dependent` + `template-argument` = the "20 operand files", 8 `splice-*`, 4 `rename_*`; no row is missing). Kiln and GCC 16.1 accept 31 and both reject `rename_after-by-rows`, as intended.
2. **Rule today:** the operand's last name has a row only when the operand is parsed as a *type-id*. All other operand names have none, in every position (initializer, template argument, splice, annotation, `consteval` block, default argument, requires-expression, macro). Names *inside* the operand (qualifiers, template arguments, `decltype` operands) do have theirs.
3. **Correction to the added `using enum` row.** `using enum [: ^^Bq<sizeof(t)>::E :];` in a function template *does* have a qualifier row (`nns 'Bq'`, with its route). What is missing is only the row for `E`. And the program is **ill-formed**: kiln and GCC 16.1 both reject it, and both reject the twin without a splice (a dependent type in `using enum`, [enum.udecl]). See section 4.
4. **Proposal:** one row per operand name, with the role, entity, `found` and routes of the control; dependent operands get a `(dependent)` row plus one per specialization. One **ruling** is needed first, on namespace operands and on marking the row as an operand (section 6).
5. **Formats:** rows alone need no PCH schema change. The recommended operand mark moves both (PCH 359, IMAGE 229).
6. **Cost off:** zero by design (every recording call returns on its first test); to be measured in step 2.
7. **Two bugs found on the way,** outside this package (section 10).

## 2. Census: operand forms (run)

"none" = no row for that name. Controls are the same name without `^^` in the same scope. `ord(X)`/`qual(X)` = the route printed for the unqualified / qualified form. All forms accepted by both compilers unless noted.

| operand | row today | control's row | proposed row |
|---|---|---|---|
| `^^::` | none | (no name is written) | none: exception, no name token |
| `^^n`, `^^q::n`, `^^::n` namespace | none | `nns 'n' -> n` ord / qual | entity `n`, same routes; role: ruling 1 |
| `^^na` namespace alias, also `^^d::e` | none | `nns 'na' -> na` (the alias, not its target) | entity = the alias, same routes; role: ruling 1 |
| type-id: `^^S`, `^^const S`, `^^S*`, `^^S(&)(S::M, int)`, `^^S[3]`, `^^struct S`, `^^typename S::M`, `^^decltype(v)::M`, `^^A` | `type` row, equal to the control | same | unchanged |
| `^^decltype(v)` | `expr 'v'` | same | unchanged |
| `^^Ts...[0]` | `type 'Ts'` | not probed | unchanged. GCC rejects: "'^^' cannot be applied to a pack index"; kiln accepts |
| `^^CT<int>`, `^^AT<S>`, `^^S::MC<int>` | `template` row, equal to the control | same | unchanged |
| `^^CT`, `^^AT`, `^^S::MC`, `^^S::MA`, `^^S::template MC` | none | `template`, ord / qual; no route for a class member | `template`, the template |
| `^^TT` template template parameter | none | `template 'TT' -> TT` | same as control |
| `^^CT` inside `CT` (injected name) | `type ... how=injected` | same | unchanged |
| `^^C` concept | none | `concept` ord / qual | same as control |
| `^^f`, `^^q::f`, `^^::f` | none | call: `expr` ord / qual + `adl-ns=`; `&f`: same row without `adl-ns=` | as `&f` (no argument-dependent lookup happens) |
| `^^v`, `^^e`, `^^E::e1` | none | `expr`; ord / qual, none for `E::e1` | same as control |
| `^^ft`, `^^S::mt`, `^^S::template mt` | none | `ft<int>`: `expr -> ft<int> found=ft`, route to `ft` | `expr -> ft`, no `found=`, route to `ft` (the reflection holds the template) |
| `^^gt<S>`, `^^::gt<S>`, `^^S::mt<int>` | none (arguments have rows) | `expr -> gt<S> found=gt` | same as control |
| `^^vt`, `^^vt<S>`, `^^S::vt<int>` | none | `expr -> vt found=vt` | same as control |
| `^^S::a`, `^^S::s`, `^^S::g`, `^^S::me`, `^^S::u` (anonymous union member) | none (`nns 'S'` only) | `expr`, no route | same as control |
| `^^S::b` (bit-field) | none | `member` from `s.b` (`&S::b` is ill-formed) | `expr`, no route |
| `^^D::a`, `^^D::s`, `^^D::g` inherited | none | `expr -> B::a`, no route | same as control |
| `^^a`, `^^s`, `^^g`, `^^mt`, `^^me` inside the class | none | `expr`; functions print `routes=none` | same as control |
| `^^operator+`, `^^q::operator-`, `^^::operator+`, `^^S::operator()`, `^^S::operator==`, `^^operator+<int>`, `^^operator""_x`, `^^q::operator""_y` | none | `expr 'operator+'`; ord / qual for namespace members | same as control |
| `^^S::operator int`, `^^S::operator I` | none (`type 'I'` has its row) | `expr 'operator I' -> S::operator int` | same as control |
| `^^S::~S` | none | `p->S::~S()`: `member 'S' -> ~S tilde=` + `type 'S' dtor-of=` | the same pair, first row `expr` |
| `^^p` parameter, `^^loc`, `^^sl` local, `^^x` structured binding | none | `expr`, no route | same as control |
| `^^be` block `extern`, `^^le` block enumerator | none | `expr`, no route | same as control |
| `^^lf` block function | none | `expr`, route `ord(h->lf)` | same as control |
| `^^f` through a using-directive, inline or unnamed namespace, static anonymous union | none | route with `udir=` / `steps=` | same as control |
| `^^n` / `^^S` hidden by a function of the same name in an inner scope | none (names the function) | `expr` for the function | `expr`, the function |
| `^^stat` with `struct stat` and `int stat(int)` | none | `expr -> stat` (function) | same as control |
| `^^decltype(S())::s`, `^^[: ^^S :]::a`, `^^[: ^^n :]::x` | none for the last name | `expr`, `q=specifier:`, `member(..)` / `qual(..)` route | same as control |
| operand written through a macro | none | row with `exp=` | same as control |

`enclosing` (`in=`) always follows the declaration being written, for names inside operands as for the control, so the new rows need no rule of their own.

### Operands that make the program ill-formed (run)

| operand | kiln | GCC 16.1 | row today | proposed |
|---|---|---|---|---|
| `^^ov`, `^^X<int>::g` (overload set) | error | error | none | ruling 3; recommended `expr -> (unresolved)`, as for an undeclared name |
| `^^ft<int>` matching two templates | error | error | none | same |
| `^^S::S` constructor | error | error | none | same |
| `^^nope`, `^^q::nope`, `^^S::nope` | error | error | none; control `expr -> (unresolved)` | same as control |
| `^^C::a` private | error | error | none; control names the entity | same as control |
| `^^N` non-type template parameter, `^^t` requires-expression parameter | error | error | none | `expr -> N` / `-> t` (lookup found one) |
| `^^C<S>` concept-id | error | error | none; control `concept` | `concept` |
| `^^f`, `^^P::g` by a using-declaration | error | accepted | none | `expr`, `found=` the using-declaration's name |
| `^^T` (class) by a using-declaration, `^^a` by `using enum` | error | error | none | as above, with the control's role |
| `^^[: r :]` | error | error | names in the splice have theirs | none: no name |

**A set resolved by a target:** there is none. `^^` never has a target type, so `^^ov` is an error even in a context that would select for `&ov`. The only selection is by explicit template arguments (`^^gt<S>` with one matching template); its row names that specialization.

## 3. Census: templates, annotations, `consteval` blocks (run)

| operand in a template | pattern today | specialization today | control |
|---|---|---|---|
| `^^T::a`, `::s`, `::g`, `::me`, `::operator()` | `nns 'T'` | nothing | `expr (dependent) dep-lookup=type-member` + `expr -> S::a spec=c1<S>` each; `naming=D` when found in a base |
| `^^CT<T>::a` | `nns 'CT'` with route | nothing | the same pair |
| `^^T::~T` | `nns 'T'` | nothing | no control probed; propose dependent + one per specialization |
| `^^typename T::M`, `^^typename T::template MC<int>` | dependent row | one per specialization | same: already right |
| `^^T::template mt<int>` | `nns 'T'` | nothing | pair with `found=S::mt`. GCC 16.1 rejects the operand ("'mt' was not declared"), so no reference for it |
| `^^T::template MC` | `nns 'T'` | nothing | no control probed; propose dependent + one per specialization. GCC 16.1 rejects this operand too |
| `^^ft<T>`, `^^n::gt<T>` | arguments (and `nns 'n'`) | nothing, and the dump prints `spec-miss ... frame=instantiation` | `(dependent) def=1`, plus `ft<int> found=ft spec=` with route |
| `^^vt<T>` | arguments only | nothing | `expr -> vt`, route, not dependent |
| `^^CT<T>`, `^^AT<T>` | `template`, route | none needed | same: already right |
| non-dependent `^^f`, `^^v`, `^^n`, `^^CT`, `^^ft`, `^^C`, `^^S::a`, `^^n::x` | none | none needed | one row in the pattern, none per specialization |
| `^^X::a`, `^^X<T>::g`, `^^a` (current instantiation) | `nns` only | nothing | `expr -> X::a would-be-dep`, resolved in the pattern |
| `^^I::k` (nested class of the current instantiation) | `nns 'I'` | nothing | dependent + one per specialization |
| `^^p`, `^^loc`, `^^dl`, `^^x`, `^^L::m` (locals) | none | none needed | `expr`, no route (`L::m` also `would-be-dep`) |
| default arguments `info R = ^^f`, `info R = ^^T::a`, `info r = ^^f` | as above | as above | as `auto P = &f`, `auto P = &T::a` |

`^^T::M` without `typename`, where `M` is a type, is rejected at instantiation by both compilers: propose the dependent row only.

**Annotations.** `[[=k]]`, `[[=A{k}]]`, `[[=fn(^^f)]]`: `k`, `A`, `fn` have rows with routes, `in=` the annotated declaration. `[[=^^f]]`, `[[=^^S::a]]` on a variable, function, parameter, class, member, enumeration, enumerator and namespace: the operand has no row, only the qualifier. `[[=^^T::a]]` on a member of a class template: nothing per specialization, while `[[=T::k]]` beside it has its dependent row and `spec=X<S>`.

**`consteval` blocks.** Ordinary names have rows with `in=(lambda)::operator()`. `^^f`, `^^v`, `^^n`, `^^S::a`, `^^b`, `^^T::a` have none; `^^S` has its type row. A block in a template also prints one `spec-miss` at its closing brace; that also happens without any `^^` (run: `consteval { use(1); }`), so it is not part of this package.

## 4. Census: splice positions (run)

The operand of a splice is parsed as an ordinary constant expression, so `[: ^^X :]` has the row `^^X` has: a gap in the operand is a gap in the splice. A splice of a named variable (`[: rf :]`) has its `expr` row in every position.

| position | row for `X` today | proposed |
|---|---|---|
| expression `[: ^^f :]()`, `[: ^^v :]`, `[: ^^S::s :]`, `&[: ^^S::a :]`, `template [: ^^ft :]<int>()`, `template [: ^^vt :]<int>` | none | from the operand rule |
| type `typename [: ^^S :]`, `[: ^^S::M :]`, `[: ^^CT<int> :]` | yes | unchanged |
| template `typename [: ^^CT :]<int>`, `[: ^^AT :]<int>` | none | from the operand rule |
| namespace qualifier `[: ^^q::n :]::x()`, `[: ^^q::na :]::x()`, `[: ^^:: :]::q::n::x()` | `x` yes (`q=specifier:`, `qual` route), `n` none | from the operand rule |
| class qualifier `[: ^^S :]::s`, `typename [: ^^S :]::M`, `template [: ^^CT :]<int>::s` | `S` yes; `CT` none | from the operand rule |
| base `struct D : [: ^^S :]`, `[: ^^CT<int> :]` | yes, role `type` / `template` (control `base`) | unchanged; the name is an operand, not a base-specifier |
| base `[: ^^CT :]<int>`, `typename [: ^^CT :]<int>` | none | from the operand rule |
| member `o.[: ^^S::a :]`, `p->[: ... :]`, `o.template [: ^^S::mt :]<int>()` | `nns 'S'` only | `expr` (control `member`) |
| `namespace al = [: ^^q::n :]`, `using namespace [: ^^q::n :]` | `nns 'q'` only | from the operand rule |
| `using [: ^^q::n :]::y` | `using-decl 'y'` with route; `n` none | from the operand rule |
| `using enum [: ^^n::E :]` | `type 'E'` with route, `in=E` (control `using-decl`) | unchanged, see below |
| template argument `G<^^f>`, `G<^^n>`, `G<^^CT>`, `G<^^S::a>` | none | from the operand rule |
| `H<&[: ^^f :]>` | none | from the operand rule |
| dependent `o.[: ^^T::a :]`, `[: ^^T::s :]` | `nns 'T'` only | dependent + one per specialization |
| dependent `[: ^^T :]::s`, `struct D : [: ^^T :]`, `[: ^^typename T::M :]` | right already | unchanged |

`template [: ^^CT :]<int>` as a base, unparenthesized `I<[: ^^S :]>` and `J<template [: ^^CT :]>` are rejected by both compilers.

### The added row

```
template<int N> struct Bq { enum E { E1 = 1 }; };
template<class T> int g(T t) { using enum [: ^^Bq<sizeof(t)>::E :]; return E1; }
int z = g(1);
```
| line 3 | splice form | twin `using enum Bq<sizeof(t)>::E;` |
|---|---|---|
| `Bq` | `nns 'Bq' -> Bq in=g routes=ord(::->Bq)` | the same |
| `t` | `expr 't'` | the same |
| `E` | **none** | `using-decl 'E' -> (dependent) dep-lookup=type-member` |
| `E1` | `expr 'E1' -> (unresolved)` | the same |
| instantiation | nothing | nothing |
| kiln | error: '[:...:]' is not an enumerated type; use of undeclared identifier 'E1' | error: 'Bq<sizeof (t)>::E' is not an enumerated type; the same second error |
| GCC 16.1 | error: 'using enum' of dependent type; 'E1' was not declared | the same |

With `^^typename Bq<sizeof(t)>::E` the program is rejected the same way, but `E` has a `type (dependent)` row today.
**Proposed:** `expr 'E' -> (dependent)` from the operand rule. **Stated exception:** no `using-decl` row for a spliced `using enum`, because no name is written there except the operand's; and no row per specialization, because no valid specialization exists. The client's unit is indeterminate because the *source* is ill-formed; if its real code compiles, it differs from this program and we need the real shape.

## 5. Why there is no row (reading)

- `crates/kiln_parse/src/reflect.rs`, `parse_reflect_expr` (line 24). If the operand can be a type-id (line 42), it goes through `parse_type_id_into`, the ordinary type parser, which records the name. That is the only recording path.
- Every other operand parses its qualifier with `parse_nested_name_nns` (records the `nns` rows; the link to the last one is dropped), takes the identifier, and calls `act_on_reflect_name`, `act_on_reflect_dependent` or `act_on_reflect_template_id`. Operator, conversion, literal-operator and destructor names go through `parse_reflect_special_name` (line 137). None of them calls a `note_written_*` function.
- A bare template name, `S::S` and a name found by a using-declaration are kept off the type path on purpose by `reflect_lookahead` (line 281).
- The lookup itself is in `crates/kiln_sema/src/reflect_operand.rs`, `act_on_reflect_dn` (line 100): ordinary lookup first, and only if that finds nothing, namespace lookup. Routes must be captured from this lookup.
- Per specialization, `reflect_dependent_name` (`crates/kiln_sema/src/templ/subst/exprs.rs`, line 2860) resolves the name again and records nothing. The dependent operand is already a `DependentScopeDeclRefExpr` (or an unresolved lookup for `^^ft<T>`), the node kinds the existing pattern rows are keyed by, so the existing mechanism fits.
- `note_written_name` cannot simply be given the finished `^^` expression: it does not look inside it and would record `(unresolved)`.

## 6. Requalification and rename

### The four rename programs (run)

| program | what today's rows show |
|---|---|
| `rename_before` | the only row naming `q::old` is the call in `c()`; `^^old` has none |
| `rename_after-by-rows` | a rename that follows the rows leaves `^^old`: ill-formed, both compilers |
| `rename_before-hidden` | the only row naming `q::f` is the call; `^^f` has none |
| `rename_after-hidden-by-rows` | `^^f` now names `::f`; accepted by both compilers with `static_assert(q::r == ^^::f)`: a silent change of meaning |

With the proposed row (`expr -> q::old`, route `ord(q->q::old)`), a rename by rows edits both sites and `q::r != ^^::f` still holds. A namespace move is similar: moving `h` with `call<^^f>()` next to a second `f` makes `^^f` an overload set, which both compilers reject (run).

### Would today's queries accept the new rows? (reading; the queries are a library interface, so no answer was run)

- `requalify` takes a row, so today there is nothing to ask about these names. `expr`, `template` and `concept` rows are looked up with ordinary lookup, which matches `^^`. Class members, locals and parameters are refused (`NotNamespaceMember`), dependent rows too (`DependentName`), both as for the controls. A function name that is not a callee must keep exactly the same overload set, which is the right condition for `^^f`.
- **Namespaces are the problem.** An `nns` row is looked up ignoring functions and variables. `^^n` is not: (run, both compilers)
  ```
  namespace n { int x(); }
  namespace q { int n(int); constexpr info a1 = ^^n; int c1() { return n::x(); } static_assert(a1 != ^^::n); }
  ```
  `n::x()` still finds the namespace while `^^n` names the function. A query that treats `^^n` as an `nns` row could certify a respelling that changes the reflected entity.
- A name found by a using-declaration is fine in ordinary code but ill-formed after `^^`. A query that does not know the row is an operand could certify a respelling that no longer compiles.
- So the query needs to know that a row is a reflection operand. This also applies to the `type` rows that exist today.
- **In-place queries:** a test comment in the tree (`ns_requal_in_place/wp4800.rs`, line 893) states that `[: ^^legacy::detail :]::x` certifies because `detail` has no row, and that `^^legacy::detail::anchor` refuses because its `detail` qualifier row is not used by any later row. Both can change: with a row for the operand, the first may refuse if it is recorded as `nns`, and the second may be answered by the normal path. The first certificate is given today without the site being seen.
- **Namespace rename** (`crates/kiln_ast/src/ns_rename.rs`, line 1099) already works around the gap: it searches the `^^` expressions for namespaces. Equal edits at one place are merged, so rows and search can coexist. The search does not cover dependent patterns or other entities. It should be removed in favour of the rows, or kept as a cross-check.

## 7. PCH and modules

Run, with a header holding `^^f, ^^v, ^^n, ^^S::a, ^^S, ^^CT`, `ga<T>` returning `^^T::a` and its control, used by a main file:
- through a PCH (header compiled with `-fkiln-written-refs`, used with `-include-pch`): the dump equals the dump of the same main file with `-include` of the header, byte for byte;
- through a module (`-fkiln-written-refs --precompile`, then `-fmodule-file=`): the importer shows the same set of rows.
In both, the operand names are missing exactly as in plain text. The importer instantiates `ga<S>` and gets no row; its control gets `spec=gc<S>`.

Formats (reading). Base: PCH 353, IMAGE 225.
- *Rows with existing roles and no mark:* the PCH schema does not change, and then a PCH bump is not even possible: the format record refuses a second version for the same schema hash. A snapshot from another kiln build is replayed, not used, so stale rows are not a risk. For the image, earlier packages did bump `IMAGE_VERSION` for a change of content only; by that precedent 229 would be used.
- *With an operand mark (recommended):* the row's `extra_flags` byte is full (all 8 bits assigned), so the mark needs a new table field or a new role. Both formats move: **PCH 359, IMAGE 229.**

## 8. Cost

**Off: zero by design** (reading): each recording function returns at its first test; the captured lookup must sit behind the same test. The step 2 check is identical tracked memory and unchanged instruction counts on `bench/reflect`.

**On** (estimate): one row per operand name, about 44 to 51 bytes with its route by the figures in `spec/ast.md`, and about 150 bytes per specialization row.

Today's counts (run, GCC 16.1's `<meta>`; operand names found by a text scan, so approximate):

| file | rows today | `^^` operand names | without a row |
|---|---|---|---|
| s1 | 731 | 1 | 0 |
| s2 | 583 | 2 | 0 |
| s3 | 587 | 202 | 1 |
| s4 | 1538 | 2 | 0 |
| s5 | 56 | 1 | 1 |
| s6 | 114 | 1 | 1 |
| s7 | 2557 | 39 | 1 |
| s8 | 11821 | 0 | 0 |
| s9 | 4257 | 1125 | 0 |
| s10 | 20607 | 400 | 0 |

The benchmarks reflect mostly types, so they gain 4 rows in total and **cannot show the cost of this feature**; step 2 needs a generated file with many `^^f` and `^^T::a`. In the conformance corpus, 365 reflection tests compile with these flags: 72124 rows, 15393 operand names, about 2163 without a row, in 227 files (one file has over 11000 names, all types).

Time today, best of 5, on a **loaded host**, so indicative only (off / on): s3 0.58 / 0.86 s, s7 0.98 / 1.07 s, s9 0.03 / 0.03 s, s10 0.04 / 0.06 s.

## 9. Accounting, tests, mutants

**What hides the gap today** (reading, `crates/kiln_parse/tests/written_refs_accounting.rs`). No exemption names `^^`; the checks never reach it:
1. `every_identifier_is_accounted_for` parses without `-freflection`, so a file that needs it has errors and is skipped.
2. Its directory list has `written_refs` and a fixed list of others, but none of the reflection or splice directories.
3. The route-presence invariant (P) honours `-freflection` and covers `basic.splice`, but only checks rows that exist. A missing row is invisible to it.
4. The join from name expressions to rows visits ordinary name and member expressions, not `^^`.

Also run: `KILN_VERIFY_WRITTEN_REFS=1` reports nothing on any program of this report.
The rows remove no exemption. The package should add coverage: honour `-freflection` in (1), add `expr.reflect`, `basic.splice`, `dcl.type.splice` and `expr.prim.splice` to (2), and make (4) visit `^^`. The fixed count 5 in `route_presence_checks_reflected_namespace_specifiers` will probably rise and must be updated with the new sites named.

**Tests**
- `.refs` goldens under `expr.reflect` and `basic.splice`: every row of sections 2 to 4, each operand next to its control, with one test asserting role, entity, `found` and routes are equal. Validity checked with GCC 16.1; clang skipped, as it lacks `^^`.
- Dependent operands with two specializations and one found through a base; annotations; `consteval` blocks; macros.
- Each form as text, from a restored PCH and in an importer.
- The two rename pairs: apply the edit at the rows, compile, and check the `static_assert`.
- Requalification: hidden namespace (`^^n` above), using-declaration, added overload, class member refused, and both in-place cases of section 6.
- No moved rows on the non-reflection corpus; full `kiln_parse` tests; `cargo xtask extents`.

**Mutants** (each must fail a named test): drop the recording call on each path separately (name, template-id, dependent, operator, destructor); record the alias's target instead of the alias; give `^^ft` a specialization; drop `found`; drop the qualifier link; take routes from a second lookup instead of the operand's own; mark a dependent operand's routes complete; skip the specialization row; record again while instantiating a non-dependent operand; treat a namespace operand as an ordinary qualifier in the query.

## 10. Found on the way (separate from this package)

1. **Kiln rejects valid code** (run): `template<class T> struct B { int a; }; template<class T> struct D : B<T> { static consteval info r() { return ^^D::a; } }; constexpr info u = D<int>::r();` gives "no member named 'a' in 'D<T>'"; GCC 16.1 accepts it, and kiln accepts `&D::a` in the same place. `^^D<T>::a` fails the same way. The lookup should be deferred because of the dependent base. It also blocks the row for this form.
2. **Acceptance differences** (run): `^^Ts...[0]` (kiln accepts, GCC rejects), `^^f` for a function named by a using-declaration (kiln rejects, citing [expr.reflect]/5, GCC accepts), `^^__builtin_abs` undeclared (kiln rejects, GCC accepts). Not judged here.

## 11. Rulings needed

1. **Role of a namespace or namespace-alias operand.** (a) `nns`, equal to the control; (b) a new role for it. Recommended: (a) with the mark of ruling 2; without the mark, (a) is unsafe for queries.
2. **Mark every operand row as a reflection operand** (also the existing `type` and `template` ones), so queries use the right lookup and refuse using-declarations. Recommended: yes, using PCH 359 and IMAGE 229. If no: rows only, with namespace operands refused by the queries.
3. **Ill-formed operands.** Recommended: when lookup finds one entity, record it (as `&C::a` for a private member does); otherwise `(unresolved)`. The brief owes no row here; the alternative is none.
4. **In-place certificate for `[: ^^legacy::detail :]::x`:** may it become a refusal in this package if the query cannot prove it? Recommended: yes.
5. **The `using enum` row:** accept the exception of section 4, and ask the client for its real shape.
6. **Bug 1 of section 10:** a separate package, or a prerequisite here?

## 12. Not run or not proved

- Every proposed row, the cost with rows on, and the zero cost off: there is no code yet.
- The answers of the requalification and in-place queries: read from the source only.
- Arm hosts. Compile time on a quiet host.
- The scan counts are approximate. 154 of the 519 corpus reflection tests do not compile with plain flags (many are tests of errors) and are left out of the totals.
- `^^T::template mt<int>` and `^^T::template MC`: no reference, GCC 16.1 rejects them.

## Appendix: the programs

Each block is one file: `using info = decltype(^^int);` as line 1, then the text. `a*`, `r*`, `u*` names are operands, `c*`, `d*` controls. Kiln and GCC 16.1 exit codes are given with each.

### Operands

```
// ==== op-typeids: kiln 0, GCC 0
struct S { struct M { }; int a; };
extern S v;
constexpr info a1 = ^^const S;
constexpr info a2 = ^^S*;
constexpr info a3 = ^^S(&)(S::M, int);
constexpr info a4 = ^^decltype(v);
constexpr info a5 = ^^S[3];
constexpr info a6 = ^^typename S::M;
constexpr info a7 = ^^struct S;
constexpr info a8 = ^^unsigned int;
constexpr info a9 = ^^decltype(v)::M;
using c1 = const S; using c2 = S*; using c4 = decltype(v); using c6 = typename S::M; struct S* c7; using c9 = decltype(v)::M;
// ==== op-packindex: kiln 0, GCC 1
template<class... Ts> constexpr info a1 = ^^Ts...[0];
template<class... Ts> constexpr info a2 = ^^Ts...[0]::a;
template<class... Ts> constexpr auto c2 = &Ts...[0]::a;
struct S { int a; };
constexpr info u1 = a1<S>, u2 = a2<S>;
constexpr auto u3 = c2<S>;
// ==== op-global-ns: kiln 0, GCC 0
constexpr info a = ^^::;
// ==== op-ttp: kiln 0, GCC 0
template<class T> struct CT { };
template<template<class> class TT> constexpr info a1 = ^^TT;
template<template<class> class TT> struct U { };
template<template<class> class TT> U<TT> c1;
template<template<class> class TT> constexpr info a2 = ^^TT<int>;
constexpr info u1 = a1<CT>, u2 = a2<CT>;
// ==== op-param: kiln 0, GCC 0
int f(int p, int (&arr)[2]) {
  constexpr info a1 = ^^p;
  int c1 = p;
  int loc = 0;
  constexpr info a2 = ^^loc;
  int c2 = loc;
  auto [x, y] = arr;
  constexpr info a3 = ^^x;
  int c3 = x;
  return 0;
}
// ==== op-member-kinds: kiln 0, GCC 0
struct S { int a; static int s; int g(); static int sg(); enum { me = 3 }; template<class T> int mt(); template<class T> static int vt; template<class T> struct MC { }; template<class T> using MA = T; int b : 3; union { int u; }; };
constexpr info a1 = ^^S::me;    int c1 = S::me;
constexpr info a2 = ^^S::mt;    int c2(S s) { return s.mt<int>(); }
constexpr info a3 = ^^S::mt<int>; auto c3 = &S::mt<int>;
constexpr info a4 = ^^S::vt;    int c4() { return S::vt<int>; }
constexpr info a5 = ^^S::vt<int>;
constexpr info a6 = ^^S::MC;    S::MC<int> c6;
constexpr info a7 = ^^S::MC<int>;
constexpr info a8 = ^^S::MA;    S::MA<int> c8;
constexpr info a9 = ^^S::u;     int S::* c9 = &S::u;
constexpr info b1 = ^^S::b;     int c10(S s) { return s.b; }
constexpr info b2 = ^^S::sg;    int c11() { return S::sg(); }
// ==== op-in-class: kiln 1, GCC 1
struct S { int a; static int s; int g(); static int sg();
  static constexpr info a1() { return ^^a; }
  static constexpr info a2() { return ^^s; }
  static constexpr info a3() { return ^^g; }
  static constexpr info a4() { return ^^sg; }
  int c1() { return a; }
  int c2() { return s; }
  int c3() { return g(); }
  int c4() { return sg(); }
};
// ==== op-operator-ids: kiln 0, GCC 0
struct S { S& operator=(int); operator int() const; int operator()(int); bool operator==(const S&) const; };
S operator+(S, S);
int operator""_x(unsigned long long);
namespace q { struct Q { }; Q operator-(Q, Q); int operator""_y(unsigned long long); }
constexpr info a1 = ^^operator+;       S (*c1)(S, S) = &operator+;
constexpr info a2 = ^^S::operator();   int (S::*c2)(int) = &S::operator();
constexpr info a4 = ^^operator""_x;    int (*c4)(unsigned long long) = &operator""_x;
constexpr info a5 = ^^q::operator-;    q::Q (*c5)(q::Q, q::Q) = &q::operator-;
constexpr info a6 = ^^S::operator==;   bool (S::*c6)(const S&) const = &S::operator==;
constexpr info a7 = ^^q::operator""_y; int (*c7)(unsigned long long) = &q::operator""_y;
constexpr info a8 = ^^::operator+;     S (*c8)(S, S) = &::operator+;
// ==== op-operator-ids2: kiln 0, GCC 0
struct S { S& operator=(int); operator int() const; };
constexpr info a3 = ^^S::operator int; int (S::*c3)() const = &S::operator int;
using I = int;
constexpr info a4 = ^^S::operator I; int (S::*c4)() const = &S::operator I;
// ==== op-dtor: kiln 0, GCC 0
struct S { ~S(); };
constexpr info a1 = ^^S::~S;
void c1(S* p) { p->S::~S(); p->~S(); }
// ==== op-template-ids: kiln 0, GCC 0
struct S { };
template<class T> struct CT { }; template<class T> using AT = T; template<class T> constexpr int vt = 1; template<class T> int ft(T); template<class T> int ft(T*);
template<class T> int gt(); template<class T> concept C = true; template<class T> S operator+(S, T);
constexpr info a1 = ^^AT<S>;      AT<S> c1;
constexpr info a2 = ^^vt<S>;      int c2 = vt<S>;
constexpr info a3 = ^^gt<S>;      auto c3 = &gt<S>;
constexpr info a4 = ^^operator+<int>; S (*c4)(S, int) = &operator+<int>;
constexpr info a5 = ^^::gt<S>;    auto c5 = &::gt<S>;
// ==== op-concept-id: kiln 1, GCC 1
struct S { };
template<class T> concept C = true;
constexpr info a1 = ^^C<S>;
constexpr bool c1 = C<S>;
// ==== op-overload-set: kiln 1, GCC 1
int ov(int); int ov(long);
constexpr info a1 = ^^ov;
int c1 = ov(1);
int (*c2)(long) = &ov;
// ==== op-overload-template-id: kiln 1, GCC 1
template<class T> int ft(T); template<class T> int ft(T*);
constexpr info a1 = ^^ft<int>;
// ==== op-overload-template-set: kiln 1, GCC 1
template<class T> int ft(T); template<class T> int ft(T*);
constexpr info a1 = ^^ft;
// ==== op-overload-constrained: kiln 1, GCC 1
template<class T> struct X { static int g() requires (sizeof(T) > 1); static int g() requires (sizeof(T) == 1); static int h(); static int h() requires (sizeof(T) > 1); };
constexpr info a1 = ^^X<int>::g;
int (*c1)() = &X<int>::g;
// ==== op-overload-more-constrained: kiln 1, GCC 1
template<class T> struct X { static int h(); static int h() requires (sizeof(T) > 1); };
constexpr info a1 = ^^X<int>::h;
int (*c1)() = &X<int>::h;
// ==== op-ctor: kiln 1, GCC 1
struct S { S(); };
constexpr info a1 = ^^S::S;
// ==== op-nttp: kiln 1, GCC 1
template<int N> constexpr info a1 = ^^N;
constexpr info u = a1<1>;
// ==== op-undeclared: kiln 1, GCC 1
constexpr info a1 = ^^nope;
constexpr int c1 = nope;
namespace q { }
constexpr info a2 = ^^q::nope;
constexpr int c2 = q::nope;
struct S { };
constexpr info a3 = ^^S::nope;
constexpr int c3 = S::nope;
// ==== op-using-declarator: kiln 1, GCC 1
namespace n { int f(); struct T { }; }
using n::f; using n::T;
constexpr info a1 = ^^f;
constexpr info a2 = ^^T;
int c1 = f(); T c2;
// ==== op-using-directive: kiln 0, GCC 0
namespace n { int f(); int v; struct T { }; namespace in { int k; } template<class T> struct CT { }; template<class T> concept C = true; enum { e }; inline namespace i { int g(); } }
using namespace n;
constexpr info a1 = ^^f;     int c1 = f();
constexpr info a2 = ^^v;     int c2 = v;
constexpr info a3 = ^^T;     T c3;
constexpr info a4 = ^^in;    int c4 = in::k;
constexpr info a5 = ^^CT;    CT<int> c5;
constexpr info a6 = ^^C;     bool c6 = C<int>;
constexpr info a7 = ^^e;     int c7 = e;
constexpr info a8 = ^^g;     int c8 = g();
constexpr info a9 = ^^n::g;  int c9 = n::g();
// ==== op-using-enum: kiln 1, GCC 1
namespace n { enum class E { a, b }; } 
using enum n::E;
constexpr info a1 = ^^a;     n::E c1 = a;
// ==== op-hidden-namespace: kiln 0, GCC 0
namespace n { int x(); }
namespace q { int n(int); constexpr info a1 = ^^n; int c1() { return n::x(); } static_assert(a1 != ^^::n); }
// ==== op-hidden-class: kiln 0, GCC 0
struct S { static int x(); };
namespace q { int S(int); constexpr info a1 = ^^S; int c1() { return S::x(); } static_assert(a1 != ^^::S); }
// ==== op-injected: kiln 1, GCC 1
template<class T> struct CT { constexpr static info r() { return ^^CT; } CT* c(); };
struct D : CT<int> { constexpr static info r() { return ^^CT; } CT* c(); };
constexpr info u1 = CT<int>::r(), u2 = D::r();
// ==== op-parens: kiln 0, GCC 0
int f();
constexpr info a1 = (^^f);
constexpr bool a2 = ^^f == ^^f;
constexpr info a3[] = { ^^f, ^^::f };
// ==== op-macro: kiln 0, GCC 0
int f(); namespace n { int g(); }
#define R(x) ^^x
#define F f
#define N n
constexpr info a1 = R(f);   int c0 = f();
constexpr info a2 = ^^F;    int c1 = F();
constexpr info a3 = R(n::g);
constexpr info a4 = ^^N;    int c2 = N::g();
// ==== op-extern-anon: kiln 0, GCC 0
namespace { int h(); namespace deep { int d(); } }
static union { int au; };
constexpr info a1 = ^^h;  int c1 = h();
constexpr info a2 = ^^deep; int c2 = deep::d();
constexpr info a3 = ^^au; int c3 = au;
// ==== op-builtin: kiln 1, GCC 0
constexpr info a1 = ^^__builtin_abs;
int c1 = __builtin_abs(1);
```

### Templates

```
// ==== dep-in-class: kiln 0, GCC 0
struct S { int a; static int s; int g(); static int sg(); enum { me }; struct M { }; template<class T> int mt();
  static consteval info a1() { return ^^a; }
  static consteval info a2() { return ^^s; }
  static consteval info a3() { return ^^g; }
  static consteval info a4() { return ^^sg; }
  static consteval info a5() { return ^^me; }
  static consteval info a6() { return ^^M; }
  static consteval info a7() { return ^^mt; }
  static consteval info a8() { return ^^S; }
  int c1() { return a; } int c2() { return s; } int c3() { return g(); } int c4() { return sg(); } int c5() { return me; } M c6(); int c7() { return mt<int>(); }
};
// ==== dep-injected: kiln 0, GCC 0
template<class T> struct CT { static consteval info r() { return ^^CT; } CT* c(); int a; static consteval info ra() { return ^^CT::a; } static consteval info rb() { return ^^a; } int cb() { return a; } int CT::* cc() { return &CT::a; } };
struct D : CT<int> { static consteval info r() { return ^^CT; } CT* c(); };
constexpr info u1 = CT<int>::r(), u2 = D::r(), u3 = CT<int>::ra(), u4 = CT<int>::rb();
template struct CT<long>;
// ==== dep-qualified: kiln 0, GCC 1
template<class T> consteval info a1() { return ^^T::a; }
template<class T> consteval info a2() { return ^^T::s; }
template<class T> consteval info a3() { return ^^T::g; }
template<class T> consteval info a4() { return ^^typename T::M; }
template<class T> consteval info a5() { return ^^T::template mt<int>; }
template<class T> consteval info a6() { return ^^T::template MC; }
template<class T> consteval info a7() { return ^^T::operator(); }
template<class T> consteval info a8() { return ^^T::me; }
template<class T> consteval info a9() { return ^^T::~T; }
template<class T> auto c1() { return &T::a; }
template<class T> auto c3() { return &T::g; }
template<class T> typename T::M c4();
template<class T> auto c5() { return &T::template mt<int>; }
template<class T> auto c7() { return &T::operator(); }
template<class T> int c8() { return T::me; }
struct S { int a; static int s; int g(); struct M { }; template<class U> int mt(); template<class U> struct MC { }; int operator()(int); enum { me }; };
constexpr info u[] = { a1<S>(), a2<S>(), a3<S>(), a4<S>(), a5<S>(), a6<S>(), a7<S>(), a8<S>(), a9<S>() };
auto z1 = c1<S>(); auto z3 = c3<S>(); auto z5 = c5<S>(); auto z7 = c7<S>(); auto z8 = c8<S>();
// ==== dep-two-specs: kiln 0, GCC 0
template<class T> consteval info a1() { return ^^T::a; }
template<class T> auto c1() { return &T::a; }
struct S { int a; }; struct R { int a; }; struct B { int a; }; struct D : B { };
constexpr info u[] = { a1<S>(), a1<R>(), a1<D>() };
auto z1 = c1<S>(); auto z2 = c1<R>(); auto z3 = c1<D>();
// ==== dep-ctq: kiln 0, GCC 0
template<class T> struct CT { int a; static int s; int g(); };
template<class T> consteval info a1() { return ^^CT<T>::a; }
template<class T> auto c1() { return &CT<T>::a; }
constexpr info u = a1<int>();
auto z = c1<int>();
// ==== dep-nondep-in-template: kiln 0, GCC 0
int f(); extern int v; namespace n { int x(); } template<class T> struct CT { }; template<class T> int ft(); template<class T> constexpr int vt = 1; template<class T> concept C = true; struct S { int a; };
template<class T> consteval info a1() { return ^^f; }
template<class T> consteval info a2() { return ^^v; }
template<class T> consteval info a3() { return ^^n; }
template<class T> consteval info a4() { return ^^CT; }
template<class T> consteval info a5() { return ^^ft; }
template<class T> consteval info a6() { return ^^C; }
template<class T> consteval info a7() { return ^^S::a; }
template<class T> consteval info a8() { return ^^n::x; }
template<class T> int c1() { return f() + v + n::x() + ft<int>(); }
template<class T> auto c7() { return &S::a; }
constexpr info u[] = { a1<int>(), a2<int>(), a3<int>(), a4<int>(), a5<int>(), a6<int>(), a7<int>(), a8<int>() };
int z = c1<int>(); auto z7 = c7<int>();
// ==== dep-template-ids: kiln 0, GCC 0
template<class T> struct CT { }; template<class T> int ft(); template<class T> constexpr int vt = 1; template<class T> using AT = CT<T>; namespace n { template<class T> int gt(); }
template<class T> consteval info a1() { return ^^CT<T>; }
template<class T> consteval info a2() { return ^^ft<T>; }
template<class T> consteval info a3() { return ^^vt<T>; }
template<class T> consteval info a4() { return ^^AT<T>; }
template<class T> consteval info a5() { return ^^n::gt<T>; }
template<class T> auto c2() { return &ft<T>; }
template<class T> int c3() { return vt<T>; }
template<class T> auto c5() { return &n::gt<T>; }
constexpr info u[] = { a1<int>(), a2<int>(), a3<int>(), a4<int>(), a5<int>() };
auto z2 = c2<int>(); auto z3 = c3<int>(); auto z5 = c5<int>();
// ==== dep-locals: kiln 1, GCC 1
template<class T> consteval bool a(T p) { int loc = 0; T dl = p; struct L { int m; }; auto [x, y] = L2{1, 2}; return ^^p != ^^loc && ^^dl != ^^x && ^^L::m != ^^p; }
// ==== dep-locals2: kiln 0, GCC 0
struct L2 { int i, j; };
template<class T> consteval bool a(T p) { int loc = 0; T dl = p; struct L { int m; }; auto [x, y] = L2{1, 2};
  constexpr info r1 = ^^p;
  constexpr info r2 = ^^loc;
  constexpr info r3 = ^^dl;
  constexpr info r4 = ^^x;
  constexpr info r5 = ^^L::m;
  constexpr info r6 = ^^L;
  int c1 = p, c2 = loc, c3 = dl, c4 = x; auto c5 = &L::m; L c6;
  return r1 != r2 && r3 != r4 && r5 != r6; }
static_assert(a<int>(1));
// ==== dep-class-template-member: kiln 0, GCC 0
template<class T> struct X { int a; void g(); struct I { int k; }; static consteval info r1() { return ^^X::a; } static consteval info r2() { return ^^X<T>::g; } static consteval info r3() { return ^^I::k; } static consteval info r4() { return ^^I; }
  auto c1() { return &X::a; } auto c3() { return &I::k; } };
constexpr info u[] = { X<int>::r1(), X<int>::r2(), X<int>::r3(), X<int>::r4() };
auto z1 = X<int>().c1(); auto z3 = X<int>().c3();
// ==== dep-base: kiln 1, GCC 0
template<class T> struct B { int a; int g(); };
template<class T> struct D : B<T> { static consteval info r1() { return ^^D::a; } auto c1() { return &D::a; } };
constexpr info u = D<int>::r1();
auto z = D<int>().c1();
// ==== dep-default-arg: kiln 0, GCC 0
int f(); struct S { int a; };
template<info R = ^^f> struct G { };
G<> g1;
template<class T, info R = ^^T::a> struct H { };
H<S> h1;
template<auto P = &f> struct GC { }; GC<> c1;
template<class T, auto P = &T::a> struct HC { }; HC<S> h2;
consteval int fn(info r = ^^f) { return 1; }
constexpr int z = fn();
// ==== dep-requires: kiln 0, GCC 0
struct S { int a; }; template<info R> struct G { };
template<class T> concept Q = requires { typename G<^^T::a>; };
template<class T> concept QC = requires { &T::a; };
static_assert(Q<S> && !Q<int>);
static_assert(QC<S> && !QC<int>);
template<class T> requires (^^T::a != ^^int) int k(T); 
int z = sizeof(k(S{}));
// ==== dep-generic-lambda: kiln 0, GCC 0
int f();
auto l = [](auto x) consteval { return ^^x != ^^f; };
static_assert(l(1));
auto lc = [](auto x) { return x; };
int z = lc(1);
// ==== dep-explicit-spec: kiln 0, GCC 0
int f();
template<class T> consteval info a() { return ^^f; }
template<> consteval info a<int>() { return ^^f; }
constexpr info u = a<int>(), w = a<long>();
```

### Splices, annotations, consteval blocks

```
// ==== sp-client-using-enum: kiln 1, GCC 1
template<int N> struct Bq { enum E { E1 = 1 }; };
template<class T> int g(T t) { using enum [: ^^Bq<sizeof(t)>::E :]; return E1; }
int z = g(1);
// ==== sp-client-using-enum-twin: kiln 1, GCC 1
template<int N> struct Bq { enum E { E1 = 1 }; };
template<class T> int g(T t) { using enum Bq<sizeof(t)>::E; return E1; }
int z = g(1);
// ==== sp-client-using-enum-typename: kiln 1, GCC 1
template<int N> struct Bq { enum E { E1 = 1 }; };
template<class T> int g(T t) { using enum [: ^^typename Bq<sizeof(t)>::E :]; return E1; }
int z = g(1);
// ==== sp-client-using-enum-dep: kiln 1, GCC 1
struct S { enum E { E1 = 1 }; }; struct R { enum E { E0, E1 }; };
template<class T> int g(T t) { using enum [: ^^typename T::E :]; return E1; }
template<class T> int h(T t) { using enum T::E; return E1; }
int z = g(S{}) + g(R{}) + h(S{}) + h(R{});
// ==== sp-using-enum-nondep: kiln 0, GCC 0
namespace n { enum class E { a }; struct S { enum F { b }; }; }
int c1() { using enum n::E; return (int)a; }
int c2() { using enum [: ^^n::E :]; return (int)a; }
int c3() { using enum [: ^^n::S::F :]; return (int)b; }
template<class T> int c4() { using enum [: ^^n::E :]; return (int)a; }
int z = c4<int>();
// ==== sp-expr: kiln 0, GCC 0
int f(); extern int v; struct S { int a; static int s; int g(); }; enum { e }; template<class T> int ft(); template<class T> constexpr int vt = 1;
int a1() { return [: ^^f :](); }        int c1() { return f(); }
int a2() { return [: ^^v :]; }          int c2() { return v; }
int a3() { return [: ^^e :]; }          int c3() { return e; }
int a4() { return [: ^^S::s :]; }       int c4() { return S::s; }
auto a5 = &[: ^^S::a :];                auto c5 = &S::a;
auto a6 = &[: ^^S::g :];                auto c6 = &S::g;
int a7() { return template [: ^^ft :]<int>(); }  int c7() { return ft<int>(); }
int a8() { return template [: ^^vt :]<int>; }    int c8() { return vt<int>; }
int a9() { return [: ^^ft<int> :](); }
// ==== sp-member: kiln 0, GCC 0
struct S { int a; static int s; int g(); template<class T> int mt(); };
int f(S o, S* p) { return o.[: ^^S::a :] + p->[: ^^S::a :] + o.[: ^^S::g :]() + o.[: ^^S::s :] + o.template [: ^^S::mt :]<int>(); }
int c(S o, S* p) { return o.S::a + p->S::a + o.S::g() + o.S::s + o.S::mt<int>(); }
// ==== sp-type: kiln 0, GCC 0
struct S { struct M { int k; }; static int s; }; template<class T> struct CT { static int s; struct M { }; }; template<class T> using AT = T;
typename [: ^^S :] a1;                  S c1;
typename [: ^^S::M :] a2;               S::M c2;
typename [: ^^CT :]<int> a3;            CT<int> c3;
typename [: ^^AT :]<int> a4;            AT<int> c4;
typename [: ^^CT<int> :] a5;            
using a6 = [: ^^S :];                   using c6 = S;
int a7 = [: ^^S :]::s;                  int c7 = S::s;
typename [: ^^S :]::M a8;               S::M c8;
int a9 = template [: ^^CT :]<int>::s;   int c9 = CT<int>::s;
typename [: ^^CT :]<int>::M b1;         CT<int>::M d1;
// ==== sp-base: kiln 0, GCC 0
struct S { }; template<class T> struct CT { };
struct A1 : [: ^^S :] { };              struct C1 : S { };
struct A2 : [: ^^CT<int> :] { };        struct C2 : CT<int> { };
struct A3 : [: ^^CT :]<int> { };
// ==== sp-base2: kiln 0, GCC 0
struct S { }; template<class T> struct CT { };
struct A3 : typename [: ^^CT :]<int> { };
// ==== sp-base3: kiln 1, GCC 1
struct S { }; template<class T> struct CT { };
struct A3 : template [: ^^CT :]<int> { };
// ==== sp-namespace: kiln 0, GCC 0
namespace q { namespace n { int x(); int y(); struct T { }; } namespace na = n; }
int a1() { return [: ^^q::n :]::x(); }  int c1() { return q::n::x(); }
int a2() { return [: ^^q::na :]::x(); } int c2() { return q::na::x(); }
int a3() { return [: ^^:: :]::q::n::x(); }
namespace b1 = [: ^^q::n :];            namespace d1 = q::n;
namespace b2 = [: ^^q::na :];           namespace d2 = q::na;
int a4() { using namespace [: ^^q::n :]; return x(); }  int c4() { using namespace q::n; return x(); }
int a5() { using [: ^^q::n :]::y; return y(); }         int c5() { using q::n::y; return y(); }
[: ^^q::n :]::T a6;                     q::n::T c6;
// ==== sp-targ: kiln 0, GCC 0
int f(); extern int v; namespace n { } struct S { int a; }; template<class T> struct CT { };
template<info R> struct G { }; template<auto V> struct H { }; template<class T> struct I { }; template<template<class> class T> struct J { };
G<^^f> a1; G<^^v> a2; G<^^n> a3; G<^^S::a> a4; G<^^CT> a5; G<^^S> a6; G<^^CT<int>> a7;
H<&f> c1; H<&v> c2; H<&S::a> c4; J<CT> c5; I<S> c6;
H<&[: ^^f :]> b1; I<typename [: ^^S :]> b2; I<typename [: ^^CT :]<int>> b4;
// ==== sp-targ-bad: kiln 1, GCC 1
struct S { }; template<class T> struct I { };
I<[: ^^S :]> b2;
// ==== sp-targ-bad2: kiln 1, GCC 1
template<class T> struct CT { }; template<template<class> class T> struct J { };
J<template [: ^^CT :]> b3;
// ==== sp-nested: kiln 1, GCC 1
int f(); struct S { int a; };
constexpr info r = ^^f;
constexpr info a1 = ^^[: r :];
constexpr info a2 = ^^[: ^^f :];
constexpr info a3 = ^^[: ^^S :]::a;
constexpr info a4 = ^^typename [: ^^S :];
// ==== sp-dep: kiln 0, GCC 0
template<class T> int a1(T o) { return o.[: ^^T::a :]; }
template<class T> int a2() { return [: ^^T::s :]; }
template<class T> auto a3() { return typename [: ^^typename T::M :]{}; }
template<class T> int a4() { return [: ^^T :]::s; }
template<class T> int c1(T o) { return o.T::a; }
template<class T> int c2() { return T::s; }
struct S { int a; static int s; struct M { }; };
int z1 = a1(S{}) + a2<S>() + a4<S>() + c1(S{}) + c2<S>(); auto z3 = a3<S>();
// ==== sp-dep-base: kiln 0, GCC 0
struct S { }; template<class T> struct D : [: ^^T :] { }; template<class T> struct C : T { }; D<S> z; C<S> y;
template<class T> struct D2 : [: ^^typename T::M :] { }; template<class T> struct C2 : T::M { }; struct R { struct M { }; }; D2<R> z2; C2<R> y2;
// ==== sp-named: kiln 0, GCC 0
int f(); namespace n { int x(); } struct S { int a; }; template<class T> struct CT { };
constexpr info rf = ^^f, rn = ^^n, rs = ^^S, ra = ^^S::a, rt = ^^CT;
int a1() { return [: rf :]() + [: rn :]::x() + S{}.[: ra :]; }
typename [: rs :] a2; typename [: rt :]<int> a3; struct A4 : [: rs :] { }; namespace al = [: rn :];
int a5() { using namespace [: rn :]; return x(); }
// ==== ann-1: kiln 0, GCC 0
struct A { int v; }; constexpr int k = 1; consteval int fn(info) { return 2; } int f(); struct S { int a; };
[[=k]] int a1; [[=A{k}]] int a2; [[=fn(^^f)]] int a3; [[=^^f]] int a4; [[=^^S::a, =^^S]] void a5(); struct [[=^^f]] a6 { [[=^^S::a]] int m; }; enum class [[=^^f]] a7 { x [[=^^f]] };
int c1 = k; A c2{k};
void a8([[=^^f]] int p);
namespace [[=^^f]] a9 { }
// ==== ann-dep: kiln 0, GCC 0
template<class T> struct X { [[=^^T::a]] int m; [[=T::k]] int n; };
struct S { int a; static constexpr int k = 1; };
X<S> x;
template<class T> [[=^^T::a]] void g(); void h() { g<S>(); }
// ==== ceb-1: kiln 0, GCC 0
int f(); extern int v; struct S { int a; }; namespace n { } consteval void use(info) { }
consteval { use(^^f); use(^^v); use(^^S::a); use(^^n); use(^^S); (void)f; }
struct Q { int b; consteval { use(^^b); use(^^f); use(^^Q::b); } };
template<class T> struct X { int b; consteval { use(^^T::a); use(^^b); use(^^f); } };
X<S> x;
template<class T> void g() { consteval { use(^^T::a); use(^^f); } } void h() { g<S>(); }
```

### Further operands

```
// ==== ex-template-kw: kiln 0, GCC 0
struct S { template<class U> int mt(); template<class U> struct MC { }; };
constexpr info a1 = ^^S::template mt<int>;  auto c1 = &S::template mt<int>;
constexpr info a2 = ^^S::template MC<int>;  S::template MC<int> c2;
// ==== ex-template-kw-bare: kiln 0, GCC 0
struct S { template<class U> int mt(); template<class U> struct MC { }; };
constexpr info a1 = ^^S::template mt;
constexpr info a2 = ^^S::template MC;
// ==== ex-dep-mt: kiln 0, GCC 1
struct S { template<class U> int mt(); };
template<class T> consteval info a5() { return ^^T::template mt<int>; }
constexpr info u = a5<S>();
// ==== ex-dep-mc: kiln 0, GCC 1
struct S { template<class U> struct MC { }; };
template<class T> consteval info a6() { return ^^T::template MC; }
constexpr info u = a6<S>();
// ==== ex-dep-mc-id: kiln 0, GCC 0
struct S { template<class U> struct MC { }; };
template<class T> consteval info a6() { return ^^typename T::template MC<int>; }
template<class T> typename T::template MC<int> c6();
constexpr info u = a6<S>();
auto z = &c6<S>;
// ==== ex-dep-rest: kiln 0, GCC 0
struct S { int a; static int s; int g(); struct M { }; int operator()(int); enum { me }; };
template<class T> consteval info a7() { return ^^T::operator(); }
template<class T> consteval info a9() { return ^^T::~T; }
template<class T> consteval info a1() { return ^^T::a; }
constexpr info u[] = { a7<S>(), a9<S>(), a1<S>() };
// ==== ex-dep-type-found: kiln 1, GCC 1
struct S { struct M { }; };
template<class T> consteval info a1() { return ^^T::M; }
constexpr info u = a1<S>();
// ==== ex-base-member: kiln 1, GCC 0
template<class T> struct B { int a; };
template<class T> struct D : B<T> { static consteval info r() { return ^^D::a; } };
constexpr info u = D<int>::r();
// ==== ex-base-member-this: kiln 1, GCC 0
template<class T> struct B { int a; };
template<class T> struct D : B<T> { static consteval info r() { return ^^D<T>::a; } };
constexpr info u = D<int>::r();
// ==== ex-block: kiln 0, GCC 0
int f(); namespace n { int g(); namespace m { } }
void h() {
  using namespace n;
  static int sl; extern int be; int lf();
  constexpr info a1 = ^^g;  int c1 = g();
  constexpr info a2 = ^^sl; int c2 = sl;
  constexpr info a3 = ^^be; int c3 = be;
  constexpr info a4 = ^^lf; int c4 = lf();
  namespace la = n::m;
  constexpr info a5 = ^^la;
  constexpr info a6 = ^^m;
  enum { le }; constexpr info a7 = ^^le; int c7 = le;
}
// ==== ex-inline-ns: kiln 0, GCC 0
inline namespace i { int f(); extern int v; } namespace o { inline namespace j { int w(); } }
constexpr info a1 = ^^f; int c1 = f();
constexpr info a2 = ^^o::w; int c2 = o::w();
constexpr info a3 = ^^o::j; int c3 = o::j::w();
// ==== ex-alias-to-alias: kiln 0, GCC 0
namespace a { namespace b { int x(); } } namespace c = a::b; namespace d { namespace e = a::b; }
constexpr info a1 = ^^c, a2 = ^^d::e; int c1 = c::x(), c2 = d::e::x();
namespace g = c; using namespace c;
static_assert(^^c != ^^a::b);
// ==== ex-splice-scope: kiln 0, GCC 0
int f(); struct S { int a; static int s; }; namespace n { int x(); }
constexpr info a1 = ^^[: ^^S :]::a;   auto c1 = &[: ^^S :]::a;
constexpr info a2 = ^^[: ^^n :]::x;   auto c2 = &[: ^^n :]::x;
constexpr info a3 = ^^decltype(S())::s;   int* c3 = &decltype(S())::s;
// ==== ex-inherited: kiln 0, GCC 0
struct B { int a; static int s; int g(); }; struct D : B { }; struct P : private B { using B::g; };
constexpr info a1 = ^^D::a;  auto c1 = &D::a;
constexpr info a2 = ^^D::s;  int* c2 = &D::s;
constexpr info a3 = ^^D::g;  auto c3 = &D::g;
// ==== ex-inherited-using: kiln 1, GCC 0
struct B { int g(); }; struct P : private B { using B::g; };
constexpr info a3 = ^^P::g;
// ==== ex-private: kiln 1, GCC 1
class C { int a; };
constexpr info a1 = ^^C::a;
int C::* c1 = &C::a;
// ==== ex-requires-param: kiln 1, GCC 1
template<class T> concept C = requires(T t) { ^^t; };
constexpr bool b = C<int>;
// ==== ex-typedef-hidden: kiln 0, GCC 0
struct stat { int a; }; int stat(int);
constexpr info a1 = ^^stat; constexpr info a2 = ^^struct stat; int c1 = stat(1); struct stat c2;
static_assert(a1 != a2);
```

### PCH and module

```
// ==== header (module form: the same declarations exported from module M)
#pragma once
using info = decltype(^^int);
int f(); extern int v; namespace n { int x(); } struct S { int a; }; template<class T> struct CT { };
inline constexpr info hf = ^^f, hv = ^^v, hn = ^^n, ha = ^^S::a, hs = ^^S, hct = ^^CT;
template<class T> consteval info ga() { return ^^T::a; }
template<class T> auto gc() { return &T::a; }
// ==== main file
#include "h.h"
constexpr info mf = ^^f, ms = ^^S, mg = ga<S>(); auto mc = gc<S>(); static_assert(mf == hf);
// ==== move, after: rejected by both compilers
using info = decltype(^^int);
namespace b { int f(int); }
namespace b { int f(); template<info R> int call(); int h() { return call<^^f>(); } }
```
