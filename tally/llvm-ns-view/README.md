# Namespace-lookup view refusal tally: LLVM 19.1.7 lib/Support + lib/IR

## Method
- kiln `b0b2e4930da6` (origin/main, includes WP-3848 #1020), release build, throwaway harness
  `llvmtally_harness.rs` (was `crates/kiln_driver/examples/llvmtally.rs`), driver
  `llvmtally_run.py`, aggregator `llvmtally_agg.py`. 2 TUs at a time.
- LLVM `llvmorg-19.1.7` sparse checkout at `/build/llvmtally/src`; configured with clang-19,
  AArch64, Release, `CMAKE_EXPORT_COMPILE_COMMANDS`, ZSTD/LIBXML2/tests/benchmarks/examples off.
  Only the generated headers were built (`intrinsics_gen llvm_vcsrevision_h acc_gen omp_gen vt_gen`).
- Each TU is parsed by `kiln_driver::front_end::run_front_end("kiln++", …)` with the exact
  compile_commands flags (`-o`/`-c` dropped, `-fsyntax-only` added; `-std=c++17 -fno-rtti
  -fno-exceptions -pedantic -Wall -Wextra -Werror=global-constructors …`), with
  `written_refs` and `decl_extents` on. Corpus: top-level `lib/Support/*.cpp` (142) and
  `lib/IR/*.cpp` (75).
- **Moves.** Group = every entity of one name in one namespace that has a namespace-scope
  declaration in the main file (functions, overloads, classes, enums, variables, typedefs and
  aliases, templates). All of its namespace-scope redeclarations, headers included, go into
  `remove` and `add`, plus written explicit and partial specializations. Out-of-line member
  definitions cannot be listed (they are not namespace members). Destinations:
  - (a) a new sibling: `NewNs{parent, "<ns>_kiln_sib"}`. For TU-level decls, a new child of the TU.
  - (b) the enclosing namespace: the real parent, or `::` for a top-level anonymous namespace,
    or a new `<ns>2` at file scope for a named top-level namespace (`llvm` → `llvm2`).
    TU-level decls have no (b).
  - Cap: 300 moves per TU, sampled with a fixed seed. Only `Core.cpp` hit it (769 → 300).
- **Queries per view.** Main-file written references whose found entity is a namespace-scope
  name (identifier or operator):
  - qualified `N::x` / `::x`: `lookup_in_namespace(N, x)`;
  - unqualified `x`: one query per namespace from the reference's innermost enclosing namespace
    outward, up to the first where the plain unit finds `x`, plus `x`'s home namespace. This
    inflates NotFound by design (inner namespaces that do not declare `x`).
  - Namespace nested-name-specifier chains: `resolve_ns_path`.
  - Every queried namespace: `ns_closure`.
  - Each API is tallied separately.
- **Refusal** means `Err(Unanswerable)`, or `Ok` with a `NotRecomputed` using-declaration set
  (101 cases, all under `-A:delta`). The rule is taken from `view_tally()` exactly as
  `assert_view_matches_move` takes it: the first `-` rule met, or `structural` when none was met.
  The histogram uses that primary rule, so its counts sum to the refusals. Blame = the
  `Unanswerable` `DeclId`.

## Totals
| | Support | IR | combined |
|---|---|---|---|
| TUs / parsed / parse failures | 142/142/0 | 75/74/1 | 217/216/1 |
| TUs with no movable group | 36 | 14 | 50 |
| groups / moves (run) | 853 / 1387 | 1493 / 1748 (1279) | 2346 / 3135 (2666) |
| distinct queries (lookup; Q/U) | 5924 (1266/4658) | 8161 (1745/6416) | 14085 |
| lookup_in_namespace calls | 177,833 | 401,778 | 579,611 |
| Ok | 52.99% | 80.70% | 72.20% |
| NotFound | 37.60% | 13.08% | 20.60% |
| Ambiguous / ill-formed (`UsingNamesNothing`) | 0 / 2 | 2 / 0 | 2 / 2 |
| **Refused** | **9.41%** (16,731) | **6.22%** (24,996) | **7.20%** (41,727) |
| Refused, excluding NotFound | 15.1% | 7.2% | 9.1% |
| per-TU refusal rate, median / max | 6.9% / 31.7% (KnownBits) | 9.6% / 26.7% (Comdat) | 7.5% / 31.7% |
| resolve_ns_path (15,529 calls) | 0 refused | 0 refused | 0 refused (56 NotFound) |
| ns_closure (17,016 calls) | 0 refused | 0 refused | 0 refused |

The generator refuses about 2% of its queries. Real code refuses 3.5× as often.

Almost every refusal is on a query whose name is not the moved name:
- queries naming the moved entity: 2,736 calls, 3.2% refused (91% NotFound: mostly the
  inner-namespace legs of the unqualified chain);
- all other queries: 576,875 calls, 7.2% refused.

The same few refusals repeat in every view of a TU: 41,727 refused calls are only 1,440
distinct (TU, query, rule, blame) refusals.

Parse failure: `lib/IR/PassManager.cpp:23`, "duplicate explicit instantiation of 'Invalidator'".
This is a kiln bug and clang 19 accepts the code. Minimal repro:
`template<class T> struct AM { class Inv; class Inv {}; }; template class AM<int>;`
(a member class declared, then defined in the class, then the class template explicitly
instantiated).

## Refusal histogram by rule (lookup_in_namespace, primary rule)
| rule | Support | IR | combined | % of refusals | % of all calls |
|---|---|---|---|---|---|
| `-not-signature` | 6,036 | 14,571 | 20,607 | 49.4% | 3.56% |
| `-A:delta` | 8,538 | 8,666 | 17,204 | 41.2% | 2.97% |
| `-no-table` | 951 | 1,469 | 2,420 | 5.8% | 0.42% |
| `-C:T` | 1,088 | 233 | 1,321 | 3.2% | 0.23% |
| `structural` | 57 | 17 | 74 | 0.18% | 0.01% |
| `-A:content` | 16 | 20 | 36 | 0.09% | — |
| `-B:value` | 23 | 0 | 23 | 0.06% | — |
| `-A:E2` | 0 | 20 | 20 | 0.05% | — |
| `-A:kind` | 20 | 0 | 20 | 0.05% | — |
| `-A:chain` | 2 | 0 | 2 | — | — |

Secondary rules also met in those refusals: `-A:typedef` 229 (with `-C:T`, `-B:value`,
`-A:E2`).

Refusal rate by destination kind:
- new sibling: 9.9%
- new child of TU: 6.2%
- new top-level `llvm2`: 7.6%
- real enclosing namespace: 7.5%
- `::`: 6.5%

Rule mix by destination:
- New-namespace views: `-A:delta`, `-not-signature`, `-no-table` (16.5k of the 17.2k `-A:delta`).
- Real-namespace views: `-not-signature`, `-C:T`, a little `-A:delta`, and all of the
  `structural`, `-A:content` and `-A:chain` refusals.

## Blame kinds and where
- `-not-signature`: FunctionTemplate 100%, almost all in headers. Examples: `cast`/`dyn_cast`/`isa`
  (Support/Casting.h), `is_contained`, `join`, template `operator<<`/`operator==`.
- `-A:delta`: Function 100% (51% header, 49% main file), 101 of them `NotRecomputed`. Blamed
  are overload sets or redeclared functions: APInt operators, `wrap`, and the file's own helpers.
- `-no-table`: Function 100%, all the implicit global `operator new/delete/new[]/delete[]`
  (no extent, location `?`).
- `-C:T`: Function (54% main file). Their signatures use class templates (`pred_begin`,
  `gep_type_begin`, `Intrinsic::getName`).
- `structural`: the moved declaration itself in 65 of 74 cases (CXXRecord 22, Function 43,
  EnumConstant 8, ClassTemplate 1).
- `-A:content`, `-B:value`, `-A:E2`, `-A:kind`, `-A:chain`: Function.

## Examples (top 5 rules; TU | move | query | blamed decl)
`-not-signature`
1. AbstractCallSite.cpp | `::NumInvalidAbstractCallSitesNoCallback` [Var] → new `::kiln_sib` | `llvm::cast` | `cast` FunctionTemplate, Support/Casting.h:565
2. AsmWriter.cpp | `::maybePrintCallAddrSpace` [Function] → new `::kiln_sib` | `::isa` | `isa` FunctionTemplate, Support/Casting.h:548
3. Assumptions.cpp | `llvm::hasAssumption` → new `llvm_kiln_sib` | `llvm::join` | `join` FunctionTemplate, ADT/StringExtras.h:478

`-A:delta`
1. AsmWriter.cpp | `::maybePrintCallAddrSpace` → new `::kiln_sib` | `llvm::printLLVMNameWithoutPrefix` | Function, lib/IR/AsmWriter.cpp:383
2. Assumptions.cpp | `llvm::getAssumptions` → new `llvm_kiln_sib` | `::hasAssumption` | Function, lib/IR/Assumptions.cpp:70
3. Attributes.cpp | `::EnumAttr` [CXXRecord] → new `::kiln_sib` | `llvm::operator+` | Function, ADT/APInt.h:2142

`-no-table`
1. AsmWriter.cpp | `::maybePrintCallAddrSpace` → new `::kiln_sib` | `::operator new` | implicit `operator new` (no location)
2. AsmWriter.cpp | same move | `::operator delete` | implicit `operator delete`
3. APFloat.cpp | `llvm::maxExponent` [Var] → new `llvm_kiln_sib` | `::operator new[]` | implicit `operator new[]`

`-C:T` (with `-A:typedef`)
1. AsmWriter.cpp | `(anon)::FieldSeparator` [CXXRecord] → `::` | `llvm::pred_begin` | Function, IR/CFG.h:110
2. AutoUpgrade.cpp | `(anon)::StrictFPUpgradeVisitor` → `::` | `llvm::Intrinsic::getName` | Function, IR/Intrinsics.h:67
3. DataLayout.cpp | `(anon)::StructLayoutMap` → `::` | `llvm::gep_type_begin` | Function, IR/GetElementPtrTypeIterator.h:173

`structural`
1. AsmWriter.cpp | `(anon)::TypePrinting` [CXXRecord] → `::` | `::TypePrinting` | the moved class, lib/IR/AsmWriter.cpp:474 (its out-of-line members stay behind)
2. DebugInfo.cpp | `(anon)::DebugTypeInfoRemoval` → `::` | `::DebugTypeInfoRemoval` | the moved class, lib/IR/DebugInfo.cpp:620
3. Function.cpp | `llvm::Intrinsic::getIntrinsicInfoTableEntries` → `llvm` | `::IITDescriptor` | the moved function, lib/IR/Function.cpp:1357

## Timing and memory (2 TUs at a time)
- Parse (kiln front end, tables on): median 449 ms, max 2.4 s (IR median 1.0 s, Support 0.38 s).
- Setup per view (building the `NsCounterfactual`): max 2.5 µs. The API has no persistent
  view: every call runs `View::new` and rebuilds its lazy indexes, so the setup cost is
  inside each query.
- Query time per view (all three APIs over the TU's query set): overall 64.6 ms per view,
  282 µs per query.
  - Median TU mean is 6.7 ms per view, worst view 638 ms (IR/Function.cpp).
  - IR is 111 ms per view (340 µs per query); Support is 21.7 ms (155 µs).
- Peak RSS per TU (`/usr/bin/time -v`, parse plus every view): median 57 MB, max 181 MB
  (IR/Function.cpp); Support max 142 MB (Signals.cpp).
- Wall time per TU: median 0.5 s, max 45 s (Core.cpp, 300 views). The whole corpus took 155 s.

## Sanity check (view vs real edit)
- Separate pass, 1 sample per TU. A sample is a (b) move into a real namespace with an Ok
  answer to the query of the moved name.
- The moved program is built in place: close the source namespace, paste the declaration's
  text, reopen it. It is parsed through an `Overlay` of the main file, and the plain query is
  compared, after canonicalizing both sides, by namespace path, the texts of the entity's
  declarations, and `how`.
- Result: **61 samples, 59 match, 0 mismatches.** 2 were skipped because the moved program is
  ill-formed, so they fall outside the contract (AMDGPUMetadata.cpp `yaml::*Traits` → `llvm`).
- Sample mix:
  - kinds: CXXRecord 34, Function 12, Var 7, Enum 3, FunctionTemplate 2, TypeAlias 2,
    ClassTemplate 1;
  - destinations: `::` 56, `llvm` 2, `llvm::detail` 2, `llvm::vfs::detail` 1.
- Caveat: Ok answers on a real destination are mostly anonymous-namespace → `::` moves. Real
  named-namespace (b) moves are rare in .cpp files.

## Judgement: inherent vs cheap widening
Root cause of about 95% of the refusals: `own_set` runs `check_regrouping` for every
non-empty view and every real-namespace lookup with 2 or more function declarations
(overloads or redeclarations). That requires `stable()` for each declaration. With LLVM's
destinations the edit front is effectively 0: `new_ns` forces 0, and `llvm` or `::` is first
opened in the first header. So every overload set in the TU is put through table A–C,
whatever was moved.

- **`-not-signature` (49%): widening, cheap.** `written_types` returns `None` for any function
  template.
  - *Sketch:* a kept template whose whole extent (template-head and signature, bodies
    excluded) has no written reference to a delta name and no table-B form reads identically
    in every P′. Pasted or removed declarations and a fresh namespace only change the lookup
    of their own names. So its redeclaration matching, head included, cannot change, and it
    is stable.
- **`-A:delta` (41%): mostly widening, cheap.** `delta_names()` returns `None` (every name)
  whenever `new_ns` is non-empty. That accounts for 16.5k of the 17.2k.
  - *Sketch:* a fresh, empty `NewNs` with no re-homing introduces only its own name into its
    parent, so delta = (carried names of add/remove) ∪ {new names} is exact.
    `rehome_ns` must keep `None`.
  - The remaining ~650 (real destinations) are signatures that write the moved name, which
    is genuine under paste-anywhere. A narrower arm is possible but not cheap: a kept
    reference that already finds the moved entity keeps finding it whenever P′ is
    well-formed.
- **`-no-table` (5.8%): widening, trivial.** Every case is an implicit global allocation
  function.
  - *Sketch:* `[basic.stc.dynamic.general]/2` declarations have no written names and fixed
    parameter types (`std::size_t`, `std::align_val_t`, `std::nothrow_t`), so they read the
    same in every P′. Treat `IMPLICIT` functions with no extent as stable (R0-like).
- **`-C:T` (3.2%, with `-A:typedef`): widening, moderate.** Rule T requires every
  declaration of the template to precede the front, which is 0 here.
  - *Sketch:* if no declaration of the template or of its defaults writes a delta name, a
    later redeclaration's default reads the same in every P′. So gate the
    "precedes the front" requirement on delta, as for `-not-signature`. `-A:typedef` follows
    automatically.
- **`-A:E2`, `-B:value`, `-A:content`, `-A:kind` (under 0.3% together): small widening by the
  same delta gate.**
  - *Sketch:* an elaborated-type-specifier `struct S` in a kept declaration declares or
    finds the same class unless `S` ∈ delta.
  - A value or member-of-specialization form only reads non-delta names unless the operand
    reaches ADL or overload resolution on a delta name. Keep table B's refusal when the
    operand has calls or operators.
  - Not worth doing before the three above.
- **`structural` (0.18%): inherent.** The moved class's out-of-line member definitions,
  friend declarations or enumerators stay behind.
  - *Sketch:* P′ is ill-formed ([namespace.memdef]: "cannot define … here") or declares a
    different entity. The view cannot spell the member definitions as `add`/`remove`, so
    refusing is the only exact answer. A client that wants these moves needs an API to move
    out-of-line members, not a widening.
- **`-A:chain` (2): inherent.** `llvm::detail::frexp` → `llvm`, where `llvm` has its own
  `frexp` overloads: the moved function's unqualified names really can find another entity at
  the destination.

**Expected effect.** With the `new_ns` delta fix, the delta-gated stability arm (covering
`-not-signature`, `-C:T` and `-A:typedef`) and implicit-decl stability, the refusals left are
the ~650 real-destination `-A:delta` cases, `structural`, and `-A:chain`: about 0.15% of calls
(estimate; not prototyped). The generator misses all of this. Its prelude never has overload
sets of function templates or implicit `operator new` in the queried namespaces, and the
regrouping check on unrelated names is what real code exercises. Worth adding: generator
gadgets with function templates, overload sets and new-expressions in namespaces that are
queried but not moved.
