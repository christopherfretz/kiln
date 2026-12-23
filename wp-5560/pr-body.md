## WP-5560: written references for the operand of `^^`

`^^f`, `^^n`, `^^S::a`, `^^ft<int>` and the other reflection operands that are not type-ids had no row for their last name, in any position: initializer, template argument, splice, annotation, `consteval` block. A rename by rows missed them, and the program stopped compiling or reflected another entity.

Lands after WP-5663, which is merged in.

### What is recorded

The operand's last name has the row of the same name without `^^` in the same scope: role, entity, `found`, routes, qualifier, flags, enclosing declaration. `^^T::a` has a dependent row and one row per specialization. The rules and the table of operand kinds are in `spec/ast.md` §18.4.1.

- Every row that names an operand is marked, the type-id operands included: `WrittenRefs::is_reflect_operand(id)`, `reflect_operands()`, ` op=^^` in the dump. It is a flag beside the row. A reader that looks only at role, entity and routes keeps working.
- The mark is needed because lookup differs: with `namespace q { namespace n { int x; } int n(); }`, `q::n::x` names the namespace and `^^q::n` the function. `requalify` and the in-place queries read it.
- `^^d` reads the declaration of `d`, as any other use of the name does (`spec/ast.md` §18.14.11). A key over it was certified although that declaration is unaccounted. Main has this defect too. Smallest program, with `-fkiln-written-ref-keys`:

  ```cpp
  constexpr auto lam = [](int v) { return v; };
  template <unsigned long N> struct P {};
  template <class T> using A = P<sizeof(^^lam)>;  // main: cert=1, now cert=0
  template <class T> using B = P<sizeof(lam)>;    // cert=0 on both
  A<int> a;
  B<int> b;
  ```
- An ill-formed operand has the entity when lookup found exactly one, else `(unresolved)`.
- `^^O::ua`, a member of an anonymous union, keeps the `IndirectField`, as `&O::ua` does. Compare through `Ast::reflected_key` (WP-5663).

No row, with the reason: `^^::` (no name is written), `^^[: r :]` (ill-formed; `r` has its rows), a `using-decl` row for `using enum [: ^^E :];` (only the operand's name is written).

Formats: PCH 359, declaration image 229. The refusal tests write the older numbers out: 353 and 358 for a PCH, 225 and 228 for an image (353 and 225 are the merge base's).

Files written by the merge base's compiler and read by this PR's, both started under the same path, with eight kinds of operand in the header or module, compared with the same files written by this PR's compiler. The dump has all 12 marked rows in each case, and does not differ:

| file | what the reader does |
|---|---|
| PCH | not used, `its section has format version 353, expected 359`; the header is processed again, exit 0 |
| module, replayed | replayed, exit 0 |
| declaration image | `replayed 'm': its declaration image version is 225, expected 229`, exit 0 |

The change is to records only (rows, marks, the dump); no constant or generated code depends on it, so the module case has no constant aimed at it.

### Changed answers

Measured over all 10,488 conformance sources of the merge base, level 22, C++26 when the test names no standard, once with the dump alone and once with keys, against the merge base's binary. No exit code and no diagnostic differs, apart from the checkout's path, the names of crash files and the version hash. The 264 sources whose arguments name a toolchain or test directory ran in a second sweep with the names filled in. 10,040 dumps are equal without keys, @@KEYEQ@@ with them.

| what | before | after | count |
|---|---|---|---|
| operand rows that were missing | none | 2,789 rows | 368 files |
| existing rows that name an operand | | ` op=^^` appended | 14,101 rows |
| `in=` of the names in `namespace a = [: R :];` | the enclosing function, member function, lambda operator or translation unit (`in=fn`) | the alias (`in=Alias`), as for `namespace a = q::n;` | 11 rows, 6 files |
| `in=` of the names in `using namespace [: r :];` | the translation unit (`in=(tu)`) | the directive (`in=using-directive`) | 1 row, 1 file |
| `spec-miss` lines of a dependent operand | one per specialization | gone, the row exists | 39 lines, 9 files |
| accounts of satisfaction keys whose constraint has such an operand | `rows=0` | `rows=1` | 13 keys, 5 files |
| place of satisfaction keys reached from `^^demo::f<int>` | `unplaced`, `unswept:hook` | `written:expr@` the operand | 4 keys, 1 file |

@@CERTFIX@@ (keys that lose the certificate because they name `^^d` of an unaccounted declaration: count and list; keys that gain one: must be 0; total key accounts)

The queries:

- `respell_out_of_line_in_place` and `respell_namespace_declarator_in_place` refuse (`QualifierUnstable`) when unmoved code splices the split namespace: `[: ^^legacy::detail :]::x`. The certificate was given without seeing that use. The twin `[: ^^legacy::detail :]::helper(42L)`, where `helper` is the moved name, shows why it cannot be kept. Test cases `reflected-split-namespace-splice-scope-old-root-refuses` and `reflected-split-namespace-splices-the-moved-using`.
- No in-place answer changes from refusal to certificate. If the query ignored the mark, `^^legacy::detail::f` would: the mutant `in-place-ordinary` shows it, and `wp4800_non_moved_only_explicit_old_root_and_broken_inline_still_refuse` fails.

### Commits

The recording commit is not green alone: two reflection cases of `wp4800_non_moved_only_explicit_old_root_and_broken_inline_still_refuse` need the mark (next commit) and the query that reads it (the one after). The first case was seen failing; the loop stops there, and the second is a reading. The commits hold only together.

### Limits

- `^^D::a` with a dependent base that declares `a` is still rejected at the definition: WP-5654.
- Three acceptance differences from GCC 16.1 found on the way are WP-5655.
- The name of a dependent namespace alias (`namespace Alias = [: R :];`, then `Alias::g`) has a route in the pattern and none in its rows per specialization. Main has the same gap: the rows are equal in the three `dependent-namespace-alias*.cpp` tests at levels 22 and 19. The route check now parses these files and would report them, so it excuses exactly these: a row per specialization without a route, whose pattern row has the route to the alias. `a_dependent_namespace_alias_is_excused_only_by_its_patterns_route` takes that route away and sees the rows reported, and a namespace name of another form as well.
- `^^T::M` without `typename`, where `M` is a type, is ill-formed; its row names `M`.
- A key whose pattern has a dependent operand (`template<class T, info R = ^^T::a>`, `requires (^^T::a != ^^int)`) lists the operand's row and stays uncertified with one unaccounted miss, as for `^^typename T::M` on main.
- A split session admits no forwarder in a unit with `-freflection` (as on main), so the query has no rule for an operand that would reach a function through one. `driver_forwarder_is_not_admitted_beside_reflection_operands` holds that.
- A dependent operand inside a `consteval` block of a template still prints a `spec-miss`, as on main.

### Tests

- `reflect_operand_refs` (new): every operand kind and position beside its control; 32 whole programs of a tooling client as text; both rename pairs applied at the rows and compiled.
- `tests/conformance/written_refs/reflect-operand*`: the same as goldens, from a restored PCH, from a replayed module unit and from a module file's image, compared with GCC 16.1 where it accepts the file.
- `reflected_entity`: the operand rows against `Ast::reflected_entity` for every kind, also from a restored PCH and in an importer.
- `ns_requal` and `ns_requal_in_place`: hidden namespace, second alias, using-declaration, added overload, class member, split namespace.
- `written_refs_accounting`: honours `-freflection`, covers `expr.reflect`, `basic.splice`, `dcl.type.splice` and `expr.prim.splice`, and requires one marked row for each written `^^` and the reverse. The search of `^^` expressions in the namespace rename test stays as a cross-check.

### Mutants

Each was built and run; the named test fails with it, and all pass without a mutant. Names without a file are in `reflect_operand_refs`.

| change | failing test (one of them) |
|---|---|
| no row for a name | `an_operand_has_the_row_of_its_name`; also `every_reflection_joins_its_operands_entry` |
| no row for an operand written as a template argument, `Gen<^^n::f>` | `every_reflection_joins_its_operands_entry` (`0 entries` for the `^^`) |
| no row for a template-id | `an_operand_has_the_row_of_its_name` |
| no row for a dependent operand | `a_dependent_operand_has_an_entry_per_specialization` |
| no row for an operator name | `an_operand_has_the_row_of_its_name` |
| no row for a destructor name | `an_operand_without_arguments_names_the_template` |
| no row per specialization | `a_dependent_operand_has_an_entry_per_specialization` |
| the target of a namespace alias instead of the alias | `an_operand_names_templates_namespaces_and_concepts` |
| a specialization for `^^ft` | `an_operand_without_arguments_names_the_template` |
| no `found` | `reflect-operand-invalid.cpp` (golden) |
| no qualifier link | `an_operand_has_the_row_of_its_name` |
| routes from a second lookup | `an_operand_has_the_row_of_its_name` |
| a dependent operand's routes complete | `a_dependent_operand_has_an_entry_per_specialization` |
| a second row when a template is instantiated | `a_dependent_operand_has_an_entry_per_specialization` |
| no mark | `an_operand_has_the_row_of_its_name` |
| the PCH drops the marks | `reflect-operand-pch.cpp` (golden) |
| the declaration image drops the marks | `reflect-operand-module-image.cpp` (golden) |
| `requalify` ignores the mark | `ns_requal::wp5560::a_function_hides_the_namespace_of_an_operand_only` |
| the in-place queries ignore the mark (refusal becomes a certificate) | `wp4800_non_moved_only_explicit_old_root_and_broken_inline_still_refuse` |
| no routes on rows per specialization (scope of the alias excuse) | `routes_and_bringers_satisfy_invariants` |

The image mutant passed at first: the test's module had no image, since `info` variables are not carried, and the import replayed the unit. The test has its own module now, in which every declaration is carried.

### Census baseline

Without the nine new tests the census of this PR's compiler is byte-identical to that of the merge base's compiler over the same files (567 compiled files, x86_64). `xtask written-refs census --check --verify --suite conformance` passes with the file of this PR. What rises in it comes from:

| cells | rise | reason |
|---|---|---|
| `withheld-run` 928 to 974; `extent-drops` none 1891 to 1902, blocked 438 to 484; by declaration ns +11, fn +1, var +45; `extent-charges` b +2, c +1, f +91, g +63, i +1 | new tests | declarations of the new files; 43 of the 46 withheld runs and 42 of the 45 variables are in `reflect-operand-dependent.cpp` |
| `operand-rows` made +1 | new tests | the default argument of `Q` in `reflect-operand-dependent.cpp` |
| `alias` keys, complete and certified +1 | new tests | a certified key in `reflect-operand.cpp` |
| `default` keys and rows +1, unaccounted miss 175 to 176, `template=Q` | new tests | `template<class T, info R = ^^T::a> struct Q;` in `reflect-operand-dependent.cpp`, see Limits |
| `files` 562 to 567, `extent-charges` c +1, `discarded-only` keys and roots +15, `base-clause` +2, `deduce` +15 (`failed` +15) | not this PR | the merge base's compiler gives the same numbers on this x86_64 host; the committed file was recorded elsewhere. None of these cells is a ceiling the check compares |


### Cost

`scripts/gen-reflect-operands.py 20000`: 20,000 `^^f` and 20,000 specializations of `^^T::a`, release build, `-fsyntax-only`, user instructions (median of 3).

| | merge base | this PR |
|---|---|---|
| rows off, tracked memory | 30,709,913 live / 42,865,291 reserved | the same |
| rows off, instructions | 5,102.1 M | 5,106.5 M (+0.09 %) |
| rows on, tracked memory of the table | 5,680,168 for 40,001 rows | 13,600,232 for 60,002 rows and 20,000 per specialization |
| rows on, instructions | 5,466.5 M | 5,688.4 M (+4.1 %) |
| the same names behind `&` instead of `^^`, rows on, table | 15,840,448 for 60,003 rows | the same |

With rows off nothing is recorded; the 0.09 % is about 110 instructions per operand for passing the lookup result between the split functions, on a file that is nothing but operands. The `&` file, which has no operand, differs by -0.04 %. No wall time was measured.

### Gates

@@GATES@@

🤖 Generated with [Claude Code](https://claude.com/claude-code)
