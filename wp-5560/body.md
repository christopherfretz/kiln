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

