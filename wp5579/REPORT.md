# WP-5579 step 1: linking a qualified pseudo-destructor expression to its written qualifier

Baseline: main 15068a2d8, kiln 1.4.0, x86_64 host. Compilers: clang 22.1.8, clang 19.1.7, g++ 14.2.0.
Flags unless stated: `-std=c++20 --target=x86_64-unknown-linux-gnu` (g++ without `--target`); kiln at
`-fclang-compat=22` and `=19`. Not covered: aarch64, Darwin, g++ 16, libc++ 19 headers.
Labels: MEASURED = command output. READING = from the source only.

## Answer

1. **Option A is not inert.** With the tables filled, the called overload changes on a valid program, diagnostics
   change on 6 of 9 diagnostic probes, and exported templates stop being carried by the module image (all MEASURED).
   `pseudo_dtor_first` causes every one of these. Filling only `expr_nns` changed no output in my probes, but
   `expr_nns` alone cannot hold the first name `F`, so it does not meet the requirement.
2. **Recommendation: option B**, a record-only side table from the expression to its rows. No existing row changes.
3. **Do not add `q=F` to the tilde row.** On that row `q=` says where the name was looked up, not what was written
   before it, and the respelling session reads it. The table makes it unnecessary.
4. In almost every case that moved, A gives clang's answer (section 2 names the exception). Today's
   answers there are kiln bugs (section 5), but the fix should be its own package: this one promises unchanged results.
5. WP-5523: neither A nor B touches its state (READING, section 6).

## 1. Forms (brief item a)

B is `struct B { int v; ~B() {} };`. Each template is `template <class T> int f(T *p) { return (<form>, 7); }`
in namespace `legacy`, instantiated through `int g(...)`.

| id | form | clang 22 / 19 | g++ | kiln 22 / 19 |
|---|---|---|---|---|
| F0 | control, no template: `p->B::~B()` | ok | ok | ok |
| F1 | `p->B::~B()` | ok | ok | ok |
| F2a, F2b | `p->T::~T()`, T = B; T = int | ok | ok | ok |
| F3a | `p->N::B::~B()`, N encloses f | **error** | ok | ok |
| F3b | the same, N does not enclose f | **error** | ok | ok |
| F3c | `p->::N::B::~B()` | ok | ok | ok |
| F3d | F3b, never instantiated | ok | ok | ok |
| F4a | `p->Alias<T>::~B()` | ok | ok | ok |
| F4b | `p->template Alias<T>::~B()` | ok | **error** | ok |
| F5 | `p.B::~B()` | ok | ok | ok |
| F6a, F6b | `this->B::~B()`, base B; base T | ok | ok | ok |
| F7 | `p->T::Inner::~Inner()` | **error** | ok | ok |
| F7t | `p->typename T::Inner::~Inner()` | error | error | error (not valid syntax) |

F3a and F3b error: `use of undeclared identifier 'N'`. F7: the same with `'T'`. F4b, g++: no class template named
'Alias' in 'struct legacy::B'.

Side-table values, from a throwaway dump per expression (MEASURED; F1, F2a, F2b, F3a, F3b, F3c, F4a, F4b, F5, F6a,
F6b, F7 at compat 22; F1, F2b, F3a, F4a, F5, F6b, F7 also at 19, with the same values):

| expression | `pseudo_dtor_first` | `pseudo_dtor_name` | `expr_nns` | `expr_begin` | `pattern_entry(Expr(e))` |
|---|---|---|---|---|---|
| pattern, every form but F7 | None | None | None | None | None |
| pattern, F7 | `T::Inner` | None | None | Some | None |
| F2b instantiation (T = int), still a pseudo-destructor | None | None | None | None | None |

- `pseudo_destructor_qualified(e)` is true on every row above. The other instantiations are a `MemberExpr` with its
  own `qualifier`. That qualifier holds only the class: F3a's gives `B` and has lost `N`.
- With substitution keys on (`-fkiln-written-ref-keys`), `PatternNode::ExprRow(e)` already gives the tilde row for a
  pattern expression (seen on F1, F2b, F4a, F7), but not for the F2b instantiation, and never the first name.

Rows, byte-identical at 22 and 19 for every form:

| form | component rows | first name F | tilde row |
|---|---|---|---|
| F1, F2, F5, F6 | none | `type`, no `q=` | `type`, no `q=` |
| F3a, F3b | `nns 'N'` | `type`, `q=N` | `type`, `q=N` |
| F4a, F4b | `nns 'Alias'` | that same `nns` row | `type`, `q=Alias` |
| F7 | `nns 'T'` | `type`, dependent, `q=T` | `type`, dependent, `q=T` |
| F0 | none | `nns 'B'` | `member`, `q=B`, plus its `type` companion |

So F's row is role `type` in most forms and `nns` where it is a template-id. A link must allow both.

Positions cannot replace a link. In
`#define M(X) p->X::~X()` / `template <class T> void d9(T *p) { M(B); M(B); }`
the F row and the tilde row of one use both print range 13:38-13:39.

### Why clang rejects F3a and F3b

MEASURED: clang accepts the ordinary member `p->N::B::m()`, accepts `p->::N::B::~B()`, and accepts F3b until it is
instantiated. It rejects when N is a namespace, a class or a namespace alias, on class and scalar objects.
INFERENCE (clang's source was not read): at instantiation clang looks the first component up again without the
result from the definition. By [basic.lookup.qual.general] the name is found in the enclosing scope, so I read
kiln's and g++'s acceptance as right.

## 2. Option A: every reader (brief item b)

Search: `pseudo_dtor_first` and `expr_nns` over all `*.rs` files: 134 hits in 41 files, tests included. The
throwaway build filled `pseudo_dtor_first` (mode 1), `expr_nns` (mode 2) or both (mode 3) at every parser site that
builds a qualified pseudo-destructor. `F` is the last component and `expr_nns` the part before it. With the switch
off it matched the baseline on every probe. It did not fill instantiated expressions and did not set `expr_begin`.

### Readers of `pseudo_dtor_first`

| reader | changes? | evidence |
|---|---|---|
| `templ/subst/exprs.rs:3727` instantiation | **yes** | MEASURED: overload and diagnostics below |
| `bmi_image/body.rs:2430` | **yes**: the declaration is not carried | MEASURED below |
| `concept_operands.rs:207` | yes when F differs from Q: extra operands | READING; no difference in my concept probe |
| `class/friend.rs:1097` | can: F may name the enclosing template | READING; no difference in my friend probe |
| `ast/reach.rs:793`, `ns_lookup_default_reach.rs:1552`, `types/written_exprs.rs:890`, `written_refs_selcov_req.rs:608`, `requal/landing/decay/holders.rs:908` | walkers: F's type is visited too; new items only when F differs from Q | READING; their consumers were not tested |
| `templ/subst/exprs.rs:3788` | no: reached only when `pseudo_dtor_name` is set, which these forms never have | the code, and the dump |
| `roles.rs:1246`, `slot.rs:204`, `templates.rs:1128` | schema names and the memory row | READING |
| `driver/tests/error_node_reachability.rs:853` | test walker | not run |

### Readers of `expr_nns` that a pseudo-destructor reaches (no check on the expression kind)

| reader | effect | evidence |
|---|---|---|
| `bmi_image/body.rs:2263`, `:3786` | carried by the existing flag: bytes change, format does not | READING; still carried in mode 2 |
| `concepts/used.rs:364` | more template parameters count as used | READING |
| `templ/pack_empty.rs:766`, `:1339` | packs in the qualifier are found | READING |
| `written_specs.rs:3682` (`written_expr_qualifier`), used at `:599 :739 :2333 :2375 :3629` and `written_refs.rs:672 :738 :5910` | qualifier evidence of a rebuilt name | READING; no row moved in mode 2 |
| `reach.rs:781`, `ns_lookup_default_reach.rs:1558`, `written_refs_selcov_req.rs:596`, `written_exprs.rs:960`, `holders.rs:951`, `concept_operands.rs:362`, `written_refs/inst_verify.rs:1531` | walkers: more visited | READING |
| `driver/tests/error_node_reachability.rs:841` | test walker | not run |

### Readers of `expr_nns` that a pseudo-destructor does not reach

What shows it: each sits behind a match or guard on another expression kind (READING), and mode 2 moved no
diagnostic, IR or row in the probes.
- Mangling: `mangle/dep.rs:297 1693 2402` (the pseudo-destructor arm at 2230 reads object, arrow and destroyed
  type), `mangle/constraint.rs:219`.
- Identity and profiles: `odr_def/signature.rs:779`, `exact_map_equiv.rs:3120 3162`, `profile_expr.rs:1237 1250 1547`,
  `bmi_ast/inst/identity/written.rs:117`.
- AST: `ast.rs:527 1490`, `templates.rs:1875 3156`, `expr_extent.rs:713`, `dump/names.rs:2640 2657 2683`,
  `ns_lookup_default_reach.rs:3388`.
- Sema: `friend.rs:990`, `actions.rs:1176 1596`, `current_inst.rs:71 91`, `funcs.rs:2948 3007`,
  `deduce_call.rs:3523 3592`, `sat.rs:2082`, `overload/call.rs:488 541 706`, `overload/address.rs:1082 1496 2198 2228`,
  `member_expr.rs:366`, `written_specs.rs:2986 3680`, `written_keys.rs:14735 17550 18074`,
  `subst/exprs.rs:97 823 829 2162 2215 3787 4169 4179 4437 4450 4507 4544 4937`.
- Schema names and memory row: `roles.rs:1238`, `slot.rs:171`, `templates.rs:1134`.
- Tests: `exact_path_oracle.rs:762 786`, `kiln_parse/tests/written_refs.rs`.
- `subst_expr_nns` in `templ/subst` and `concepts/requires.rs` is a separate transient field, not this table.

### What moved with `pseudo_dtor_first` filled (MEASURED, same at 22 and 19)

1. **The called overload.**
```
struct B { int v; ~B() {} };
template <class T, class = typename T::nope> using Al = B;
template <class T> auto f(T *p) -> decltype(p->Al<T>::~B(), 1) { return 1; }
template <class T> int f(...) { return 2; }
int g(B *b) { return f<B>(b); }
```
   | | calls |
   |---|---|
   | clang 22, clang 19, g++ | `f(...)`, `_Z1fI1BEiz` |
   | kiln today | the first `f`, `_Z1fI1BEDTcmclptfp_dnS0_ELi1EEPT_` |
   | kiln with A | `f(...)`, `_Z1fI1BEiz` |

2. **Diagnostics**, 6 of 9 probes. With A, 5 of the 6 give clang's errors at both levels; the sixth, which also has a
   reference and an array object, differs from clang before and after. Two of them:
```
template <class T, class U> void f(U *p) { p->T::~T(); }
template void f<int, long>(long *);          // today: 1 mismatch error; clang and A: 2
struct B { ~B(); };
template void f<int, B>(B *);                // today: 2:51 "destructor type 'int' in object destruction expression
                                             //   does not match the type 'B' of the object being destroyed"
                                             // clang and A: 2:47 "'int' is not a class, namespace, or enumeration"
```
3. **Module image** (`-fkiln-bmi-image -fkiln-bmi-image-census --precompile`), exported
   `template <class T, class U> int f(U *p) { return (p->T::~T(), 7); }`: today 5 of 5 declarations carried; with A
   4 of 5, "an expression annotation the image does not carry". The importer's IR is unchanged. F7's form already
   has this fallback today. Avoiding it needs a new image field and an `IMAGE_VERSION` bump.

Mangled names in my mangling probe did not change.

**The corpus does not notice any of this.** `xtask test tests/conformance` (10489 tests, clang++-22 oracle) gives the
same totals and the same failures with the switch off, in mode 1 and in mode 3: 10071 passed, 2 failed, 37 xfail, 379 skipped. The 2 failures are the
two `lto-two-tu-*-lld-run` tests, with `invalid linker name in argument '-fuse-ld=lld'` on this host.
`--bmi-kind 2 --bmi-image` (300 tests selected): 292 passed, 8 skipped in all three. A package that takes option A
would need new tests for every change above.

## 3. Option B: a record-only link (brief item c)

A cold table in `WrittenRefs`, filled only while written references are recorded:

    ExprId -> { qualifier: RefQualifier, name: Option<WrittenRefId> }

- `qualifier` is the last component before `::~`: F's row (`type` or `nns`), or `decltype(...)` / `::`, which have no
  row. `RefQualifier` already represents all of these. From F's row the client follows the existing `qualifier` links
  to the left for the other components, and each row says what it names or that it is dependent.
- `name` is the tilde row. It is optional because `p->B::~decltype(*p)()` records none.
- The parser has both ids where the expression is built (`parse_pseudo_destructor`, the two `S::~Q` sites at
  `expr.rs:2216` and `:2222`, and the implicit-this site at `:3295`).
- Places that must copy the link (READING): `pseudo_destructor_expr` in `subst/exprs.rs` when the result is still a
  pseudo-destructor (scalar T, or a generic lambda's body rebuilt in an instantiation), and
  `clone_expr_with_children` in `class/temporary.rs`. Rolling back a tentative parse must drop links whose rows go.
- Existing rows: none change. F keeps role `type` (or `nns`), and no golden moves.
- Spec conflict to settle: spec/ast.md 18.11.1 has the rule "No expression-to-entry map", for cost, for names in
  general. This table holds only qualified pseudo-destructors, so the text needs a stated exception.

If `q=F` were added as well (not recommended):
- By a mechanical count, 19 qualified pseudo-destructor tilde rows in 8 golden files could be affected: 6 rows in 3
  files (`pseudo-destructors`, `pseudo-dtor-void-t-attempt`, `pseudo-dtor-late-and-arrow-attempt`) have no `q=` and
  would gain one; the other 13 already have a `q=`, and those pointing at S would be repointed.
- `qualifier_successors` / `written_terminal` in `requal.rs` would then run from F to the tilde row (READING).

## 4. Cost (brief item d)

| | A | B |
|---|---|---|
| Compile results, diagnostics | change | none expected: nothing in sema reads the table |
| Existing rows | move where overload resolution moves | 0 |
| Memory, 42 standard headers | 0 entries | 0 entries |
| PCH snapshot | no new field; contents change | new field: `FORMAT_VERSION` bump (353 today) |
| Module image | new field and bump, or lose the carry | new field in the references section: `IMAGE_VERSION` bump (225 today) |

- Memory is MEASURED: one unit including 42 standard headers has 47 pseudo-destructor expressions with libstdc++ and
  24 with libc++, none qualified. Where used, a B entry is about 12 bytes plus map overhead (estimate).
- `dtor_companions` (WP-4721) is an existing table of the same kind, already carried in both formats.
- Without the image field, a client importing the module from its image would find no link for its patterns.

## 5. Findings outside this package

Each needs its own decision. The first four are MEASURED at kiln's compat 22 and 19.
1. **Wrong overload** (program in section 2, item 1): kiln drops the substitution failure in an alias qualifier. Related open
   rows: WP-3022 and WP-3023. Option A's fill fixes this program.
2. **Missing or different diagnostics** on qualified pseudo-destructors (section 2, item 2). A fixes the ones shown.
3. **Valid code rejected.** clang 22, clang 19 and g++ accept this; kiln says "pack expansion does not contain any
   unexpanded parameter packs". An ordinary member `p->Alias<Ts>::m()` fails too, so it is not specific to destructors.
```
struct B { int v; ~B() {} };
template <class U> using Alias = B;
template <class... Ts> int k(B *p) { return ((p->Alias<Ts>::~B(), 0) + ... + 3); }
int g(B *b) { return k<int, char>(b); }
```
4. **Invalid code accepted.** clang 22 says `'M::N::B::~B' is not a member of class 'N::B'` (clang 19 rejects with another
   message). kiln and g++ accept. For `p->N::B::m()` in the same setting kiln does reject, as clang does.
```
namespace M { struct N { struct B { ~B(); }; }; }
namespace N { struct B { int v; typedef M::N N; ~B() {} }; }
template <class T> void f(T *p) { p->N::B::~B(); }
template void f(N::B *);
```
5. `p->B::~decltype(*p)()` in a template: kiln accepts the definition, all three other compilers reject it. I did
   not check it against the standard.

## 6. Overlap with WP-5523

READING of its landed diff. It added lookup scratch state for member-access qualifiers (`member_scope_dependent`,
`nns_dep_member_first`, `dep_member_nns_entries`), its save and restore, and route guards that follow `qualifier`
links (`is_dep_member_rooted_qualifier`). B reads and writes none of it, and A's fill does not either. Only a new
`q=F` would add a step to the links those guards follow.

## 7. Rulings needed

1. Option B as in section 3, without `q=F`?
2. **Forms written with a qualifier but answering `pseudo_destructor_qualified(e)` = false.** MEASURED:
   `p->C<T>::~D()`, `p->NS::X<T>::~Q()`, `p.T::~Q()` (Q looked up at instantiation) and `p->B::~decltype(*p)()`.
   The requirement's wording leaves them out, and the client would still have to give them up. I recommend giving
   them the link too and leaving the flag's answer unchanged.
3. Carry the link in the module image now (`IMAGE_VERSION` bump)? I recommend yes.
4. Class instantiations are a `MemberExpr` and outside the requirement; F3a's qualifier there has lost `N`. Confirm
   that they stay out.
5. Whether findings 1 to 4 of section 5 become packages.

## 8. Not run

- Option B was not built, so its row says "expected". The copy sites are from reading.
- With A's switch on: crate tests (including the respelling-session tests), `cargo xtask extents`, the census, a PCH round trip,
  and the corpus with clang 19 as oracle.
- The walkers' consumers, and filling `expr_nns` with the whole qualifier, F included.
