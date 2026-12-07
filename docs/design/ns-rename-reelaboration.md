# Namespace-rename counterfactual by re-elaboration (WP-4534)

Design review of PR #1260 at `a816bad25` (base `850e68ad8`); this plan replaces its report half. Inputs: the PR diff, the WP-4534 row, review reports r1 to r4 and their probe corpora, `spec/ast.md` §4.3.1 to §4.3.3 and §18, `spec/driver.md` "Exact-path edited re-run".

**Recommendation in one paragraph.** Keep the PR's layout half (the renamed and merged namespace graph, the view queries, the error values). Replace its report half. The report should not be computed by replaying recorded rows through a second lookup engine. It should be computed by elaborating the renamed program with kiln's own sema over the same preprocessed token stream, and comparing the two elaborations. That is one mechanism for lookups, overload resolution, redeclaration rules and instantiation-time lookup, and it has no list of lookup kinds to keep complete. A probe on the reviewers' own 339 cases (section 2.6) shows it catches every r1 to r4 HIGH finding and is silent on every r4 MED noise case, with no case-specific code.

---

## 1. Diagnosis

### 1.1 The structural gap

`rename_report` (`ns_rename.rs` 774 to 870) answers "did any lookup change" from two things:

1. the written-reference tables, which record the **outcome** of each lookup site (the selected entity, plus provenance annotations added by later work packages);
2. a second lookup implementation, `NamespaceLookupAt::lookup`, which models namespace scopes on the finished `Ast` and nothing else (no class scopes, no block scopes, no overload resolution, no instantiation).

For each row the code first decides, from the row's role and from properties of the **winner**, whether namespace lookup was involved at all (`outside_namespace_lookup`, `relevant`, `RenameAdl::touches`, `dependent_adl_call`, `token_less_ordinary_changes`). Only rows that pass are replayed.

That structure has three properties, and each review round hit one of them.

- **It keys on the winner, but a rename acts on the losers.** A site is one syntactic construct that performs several searches. A written `a == b` performs a member search, an unqualified nonmember search, ADL and built-in candidate generation. The row records which candidate won. The filter `REF_MEMBER | REF_BUILTIN => outside namespace lookup` (line ~993) concludes from a member winner that no namespace search ran. The namespace search did run. It found nothing better then, and after the merge it does. This is r4 H1″, and r3 H1′ is the same mistake for token-less rows, and r1 H1 is the same mistake for ADL.
- **The default is "skip".** Every row kind has to be opted in to a check. A kind nobody thought of is silently treated as unaffected. With an opt-in structure the set of checked kinds can only be shown complete by enumerating everything sema does, which is what the four rounds have been doing one kind at a time. The MED findings are the mirror image: when a kind is opted in but the replay engine cannot model it (base specifiers, `new`, dependent qualifiers), the row is "unverified" although nothing can change.
- **It is a parallel reimplementation of sema.** The replay engine re-implements positioned unqualified and qualified lookup. `merge_conflict` and its helpers (`function_merge`, `variable_merge`, `compare_types`, `compare_template_heads`, about 830 lines) re-implement redeclaration matching and [basic.link], [dcl.constexpr], [dcl.fct.default], [dcl.align], [dcl.constinit], [temp.over.link]. r2 H2, r3 H2′ and the r3/r4 MED lists are all "sema knows a rule that the copy does not". A copy of sema converges on sema only by review.

Stated as one sentence: **the report is derived from a table of lookup outcomes by per-kind inference, so every lookup kind and every redeclaration rule is a separate obligation, and nothing in the structure makes the set of obligations closed.**

### 1.2 Why adding the next kind does not converge

The kinds still unchecked at `a816bad25`, found by reading the code against the same pattern (not probed individually, each follows from a filter in the code):

- written operator rows with a member or built-in winner (r4 H1″, confirmed by r4);
- plain calls whose ordinary lookup found a block-scope using-declaration (`is_function_local` filter) while ADL still runs;
- friend declarations: the lookup in the innermost enclosing namespace decides whether a friend redeclares an existing destination function or introduces a new one;
- definition-context candidate sets of dependent calls whose row has no recorded found set (the code falls back to scanning source text for `(`, `<`, `>` after the token, lines 968 to 984);
- any lookup made inside an instantiation that has no per-specialization row;
- every redeclaration rule not yet in `merge_conflict` (attribute rules, `[[nodiscard]]` reasons, contracts on redeclarations, module attachment, language linkage of function types, explicit specialization after instantiation, and so on).

Each of these could be fixed. The point is that the list was produced by reading sema and looking for what the copy lacks, and that procedure has no end.

---

## 2. The design: counterfactual re-elaboration

### 2.1 The observation the WP row already contains

The row says PP1 does not apply to an in-place rename because "tokens stay put, macro state unchanged". Take that further. An in-place rename changes no directive, no macro definition and no token boundary. The preprocessed token stream of the renamed program `P'` is the stream of `P` with some identifier tokens carrying a different symbol (rename) or preceded by inserted `name ::` tokens (wrap). So `P'` can be produced without any text edit, and then compiled by the real sema.

The structure is:

```
P  --(layout: RenameLayout, kept from the PR)-->  token rewrite set  R
P's preprocessed stream + R  --(parser + sema, unchanged)-->  P'
(P, P')  --(one structural comparison)-->  NsRenameReport
```

No component in this chain knows what a lookup kind is.

### 2.2 Components

**(a) Rewrite set `R` (kiln_ast, new, small).** A map from the raw `Loc` of an identifier token to its replacement symbols. It contains:

- the namespace-name token of every opening of every rename root (`NamespaceHead`, §19.4), replaced by the new path's suffix after the kept lexical parent prefix (`llvm` -> `mason`, or `llvm` -> `mason :: llvm`; for the nested root `llvm::yaml` -> `[llvm, mason, yaml]` the `yaml` token becomes `mason :: yaml`);
- the token of every written-reference row whose entity is a rename root (qualifier components, using-directive and alias targets, `^^llvm`), replaced the same way.

The second item is complete because of the identifier accounting contract (§18.8): every identifier token has a row or a stated reason for having none. `R` is the canonical respelling. It is the same edit the reviewers' ground-truth script performs. A later extension lets the tool pass its own spelling per row.

**(b) Token rewrite hook (kiln_parse, new, very small).** `TokKind::Identifier` carries its `Symbol`, and the token window has one push funnel (`tokens.rs` 532 and 619). With `ParseOptions::ns_token_rewrites` set, the funnel swaps the symbol or pushes the extra `name ::` tokens with the span of the original token. The preprocessor is not touched, so every raw `Loc` in `P'` equals the `Loc` of the same token in `P`, including tokens that come from macro expansions.

**(c) Second elaboration (kiln_driver, new, reuses `exact_path`).** `rename_exact(p_ast, p_sm, p_config, argv0, command_line, options, cf)` runs the front end again with `R`, under the configuration-equivalence and input-drift checks that `run_exact_path` already has (D1 to D5). No overlay and no text replacement is involved, so D6 and the paste checks do not apply.

**(d) Correspondence `φ` (kiln_ast, extends `DeclMap`).** A new proposer for same-stream runs: a source-anchored declaration of `P` corresponds to the declaration of `P'` with the same raw name `Loc` and `DeclKind`. Implicit and instantiated declarations use the existing Pass 2 roles and (template, arguments) keys. This proposer does not need text extents, so declarations produced by macros map too (the text-extent proposers mark those `MacroExpansion`). The existing certifier (Invariant I: I-owner, I-sig, I-entity, R-value, R-layout, R-sat) runs unchanged except for three declared exemptions that come straight from `RenameLayout`:

1. a namespace declaration in a rename root's group may differ in name and, for a wrap, in owner (the implied wrapper);
2. namespace entities in one layout group are expected to merge (`φ` is many-to-one on them);
3. two non-namespace entities may merge only when both are declared directly in one merged scope and come from different original namespaces. Such a merge is admitted to `φ` as a quotient and reported (below). Any other entity split or merge is a finding.

**(e) Comparison and report (kiln_driver).**

- **Diagnostics.** Every error `P'` reports that `P` did not is a row. A redefinition or redeclaration error whose note points at the other declaration becomes an `NsMergeConflict { kind: Conflict }` with both declaration ids. This replaces `merge_conflict` and all of its helpers. kiln's own redeclaration checking is the rule set.
- **Entity merges.** Each merge admitted under exemption 3 becomes `NsMergeConflict { kind: CompatibleRedeclaration }`. Distinct overloads produce nothing, because nothing merged and nothing was diagnosed.
- **Declarations.** A pair that fails certification with `SignatureChanged`, or with a changed recorded constant, layout or satisfaction answer, is a changed row at that declaration. `ReferentUnmapped` pairs are consequences of another finding and are listed separately.
- **Rows.** The written-reference rows, per-specialization rows, substitution rows and token-less selections of `P` and `P'` are aligned by (raw `Loc`, role, ordinal) and compared on their outcome fields only: `entity` and `found` through `φ`, and the member, built-in, rewritten, reversed and unresolved flags. Provenance fields (`how`, routes, ADL sets, searches) are not compared. A difference is a `changed_lookups` or `changed_token_less_lookups` row carrying both outcomes. A respelled token that no longer names the renamed namespace (capture by a nearer `mason`) is a difference like any other.
- **Bodies (stage 3 of the plan).** Function bodies and initializers are compared structurally through `φ`, with exhaustive matches over `StmtKind` and `ExprKind` and no wildcard arm, in the style `exact_map_equiv.rs` already uses for signatures. After this stage the row comparison is attribution only (it tells the tool which `WrittenRefId` to show).

`unverified_lookups` and `unverified_token_less` stay in the report type, but they are populated only by the closed list of reasons in section 4.3.

### 2.3 The completeness argument

**Claim.** If `rename_exact` returns a report with no row, then `P'` is well-formed and means what `P` means, up to the identity of the renamed namespaces.

**Argument.**

1. *Every lookup of `P'` is performed, not modelled.* `P'` is elaborated by the same parser and sema as `P`. Ordinary, qualified, ADL, operator, rewritten and reversed operator, implicit (range-for, structured bindings, defaulted comparisons, coroutines, literal operators, CTAD), friend, redeclaration, using-declaration and using-directive lookups, overload resolution with member and built-in candidates, and lookups during instantiation all run because sema runs. A lookup kind added to sema next year is covered without any change here.
2. *The meaning of a translation unit, as far as a front end determines it, is its elaborated AST, its recorded constant values and its diagnostics.* Code generation and constant evaluation read nothing else.
3. *The comparison is closed over the AST.* The certifier matches every `DeclKind`, `TypeView`, `ExprKind`, `ArgView`, `TemplateName`, `Nns`, `ExcSpec` and `ConstValue` with no wildcard arm, and stage 3 does the same for `StmtKind`. A new node kind does not compile until it is compared. So "equal under `φ`" cannot silently skip a kind of node.
4. *`φ` is anchored independently of what it certifies.* Two declarations are paired because they come from the same token, which is a fact about the shared token stream, not a result of lookup.

Steps 1 and 3 are where enumeration used to be. Step 1 has none. Step 3 enumerates AST node kinds, which is a closed set that the Rust compiler checks.

Until stage 3 lands, step 3 holds for declarations (existing certifier) and, for bodies, relies on the completeness of the written-reference and token-less tables. That is a weaker statement, and the document says so: stage 2 covers every finding of r1 to r4 (section 2.6), and stage 3 removes the dependence on the tables. Stage 3 also audits the tables for free: any body difference with no row at its location is a recording gap to file.

### 2.4 What a rename provably cannot change

With re-elaboration nothing has to be excluded by rule: a lookup that did not change compares equal and produces no row. The following statement is still worth having in the spec, because the tests assert it and because an optional prefilter (section 2.7) rests on it.

A rename changes exactly four inputs of sema:

- **I1, cells.** The declarations a namespace scope holds under a name, for the scopes of a merged group, at positions after the foreign declaration; and the cells that hold the old and the new namespace name.
- **I2, chain.** The scope chain of positions inside a wrapped root (the wrapper scopes are new), and the nearest common ancestor of a using-directive that crosses a wrapper.
- **I3, sets.** The inline namespace set, the using-directive list and the associated-namespace set of a merged group.
- **I4, names.** The spelling of the namespace path (reflection name queries, `__PRETTY_FUNCTION__`, mangled names).

A lookup that reads none of I1 to I3 is unchanged. Consequences, each of which r4 reported as a false "unverified":

- **A base specifier naming `other::B`.** It reads the cells `(llvm, other)`, `(::, other)` and `(other, B)`. It changes only if the destination declares `other` before that point (then it is a real change), never because it is a base specifier.
- **`new` and `delete`.** Allocation and deallocation functions are looked up in the class scope of the allocated type and then in the global scope ([expr.new]/12, [expr.delete]/9). Neither is a merged scope: a rename root is a named namespace and the wrapper is inserted below the global scope. The lookup of the type-id is a separate lookup and is compared as one.
- **Dependent qualified names** (`T::type`, `T::g(t)`, `typename V<T>::template R<int>`). No lookup runs at the definition, so there is nothing to change there. At instantiation the lookup is a class-scope lookup in the substituted type.
- **Dependent unqualified calls.** The definition-context unqualified lookup runs at the definition and reads cells like any other. ADL runs at each instantiation.
- **Names found in block, parameter, template-parameter or class scope.** The name-finding step stops before any namespace scope. This does not extend to the additional namespace searches the construct performs: an operator expression always runs the nonmember search and ADL, and a call whose ordinary lookup finds a block-scope using-declaration still runs ADL. That distinction is the one the PR's filter got wrong.

**Dependent names at instantiation.** `P'` instantiates what `P` instantiates, at the same points. Each specialization of `P` is paired with the specialization of `φ(template)` with equivalent arguments, and their bodies and rows are compared. So ADL at instantiation, and every other instantiation-time lookup, is checked exactly for every specialization this translation unit instantiates. A template this unit never instantiates has no instantiation-time meaning in this unit. Its definition-context candidate sets are compared, and a difference there is listed in a separate advisory field (`dependent_candidate_changes`), not as a refusal row: whichever unit instantiates the template gets the exact answer for its arguments. The promise is therefore per translation unit, and a whole-program promise needs every unit checked (section 4.2).

### 2.5 What re-elaboration finds that the PR's structure cannot

- Friend declarations that become redeclarations of destination functions (entity merge outside exemption 3, or inside it).
- Type-identity consequences of an entity merge outside the merged scopes: `void g(mason::Node*)` and `void g(llvm::Node*)` at global scope become one function, `hash<mason::Node>` and `hash<llvm::Node>` become one specialization. These are entity merges outside exemption 3, so they are findings.
- Constant values that change (`static_assert` operands, array bounds, template arguments), through R-value.
- Compile-time uses of namespace names (I4): reflection name queries and `__PRETTY_FUNCTION__` evaluate to the new names in `P'`, and a recorded constant that depends on them differs.

One gap is outside any per-unit analysis, and the PR has it too: **cross-unit collisions**. Unit 1 declares `mason::f` (defined in some other unit) and unit 2 defines `llvm::f`. After the rename the program has two definitions of `mason::f`, and each unit's report is clean. The report should therefore carry `exports`: for each merged scope, the external-linkage entities this unit declares and defines in it, with the mangled name in `P'`. The tool intersects these across units. This is cheap once `P'` exists and should be in the first version, because under the HIGH rule its absence is a missed change.

### 2.6 Evidence

Two probes, run with a current debug kiln on the review corpora of PR #1260.

**Probe 1: is kiln's own verdict on the edited program right?** All 317 edited programs from the four rounds (the reviewers' textual edit), compiled by kiln, clang++-19, clang++-22 and g++-16.

| kiln vs the three compilers | cases |
|---|---|
| all three agree, kiln agrees | 307 of 307 |
| compilers split (GCC accepts, both clangs reject), kiln sides with clang | 9 |
| compilers split, kiln sides with GCC | 1 (`w03b`, `int x = 1;` then `inline extern int x;`) |

So the redeclaration rules that took r2, r3 and r4 to add to `merge_conflict` (default arguments, constexpr and consteval mismatch, `[[noreturn]]`, deleted-after, inline-after-definition, alignas, constinit) are already right in sema, with one exception to file as a sema row (`w03b`, [dcl.inline]).

**Probe 2: does a comparison of two elaborations separate changed from unchanged?** 339 cases with header `RENAME llvm -> mason`. The original and the edited program were elaborated by kiln with `-fkiln-dump-written-refs`, using a same-length stand-in name so positions stay put, and the dumps were compared on outcome fields only.

| kiln on `P'` | outcome rows differ | compilers on `P'` | cases | reading |
|---|---|---|---|---|
| error | yes or no | reject (or split) | 202 | conflict or changed lookup, reported |
| ok | no | accept | 73 (+7 with no compiler record) | clean |
| ok | yes | accept | 54 (+1 split, +1 no record) | all are compatible-redeclaration merges (`c31`, `q16`, `s*`, `w*`, `x*`): the differing rows are the redeclaration rows now naming the merged entity |
| ok | no | reject | 1 (`c30`) | artifact: the reviewers' sed left `namespace L = llvm;` unrenamed, the canonical respelling renames it |

Specific cases:

- r4 H1″ (`z16`, `z16b`, `z17`, `z20`, `z21`): each shows the operator row changing from the member or built-in winner to `mason::operator…`. No operator-specific code is involved.
- r3 H1′ (`u01b`, `u02a`), r2 H1 (`d05c`), r1 H1 (`c08d`, `c33`), r2 H3 (`p03`): all reported.
- r4 M2″ noise (`y01`, `y02`, `y03b`, `y05`, `z02`, `z04`, `z07`, `z10`, `z11`) and r4 L1 noise (`y07b`, `y08`, `z12` to `z15`): all clean.

The probe is a textual diff of dumps, not the designed comparator, and it covers pure renames and merges only (wraps change column positions under a textual edit). It shows that the information needed is already present in two elaborations.

### 2.7 Cost

Measured on `llvm/lib/Support/YAMLTraits.cpp` (LLVM with libstdc++ 14, 84,771 preprocessed lines, 51 openings of `namespace llvm`), `-fsyntax-only`, on the shared host under load, so CPU time is the figure to read:

| Unit | Compiler and options | CPU (user+sys) | Peak RSS |
|---|---|---|---|
| `YAMLTraits.cpp` | clang++-19 | 0.62 to 0.73 s | 152 MB |
| `YAMLTraits.cpp` | kiln release (this head), no tables | 0.63 s | 56 MB |
| `YAMLTraits.cpp` | kiln, `-fkiln-written-refs` | 0.69 s | 64 MB |
| `YAMLTraits.cpp` | kiln, written refs + marks + decl extents | 0.74 to 0.79 s | 71 MB |
| `CommandLine.cpp` | clang++-19 | 0.83 s | 178 MB |
| `CommandLine.cpp` | kiln release, no tables | 0.84 s | 67 MB |
| `CommandLine.cpp` | kiln, `-fkiln-written-refs` | 1.00 s | 76 MB |
| `CommandLine.cpp` | kiln, written refs + marks + decl extents | 1.06 s | 83 MB |

So the second elaboration costs about 0.7 to 1.1 s of CPU and about 70 to 85 MB for a unit of this size.

What `rename_exact` adds on top of the elaboration the tool already has:

- **One more front-end pass** over the unit, with the written-reference tables on. This is the dominant term.
- **`φ` and certification:** linear in declarations with a memoized type comparison. Not measured for this unit. `DeclMap` runs today on exact-path units of this size, and the same-stream proposer is cheaper than the text-extent proposers it replaces (a hash join on `Loc` in place of sorted extent tables and byte comparison).
- **Row comparison:** one linear merge of two tables.
- **Memory:** two `Ast`s alive at once, so about twice the single-pass peak: roughly 150 to 170 MB here, which is still below one clang pass.

For a rename of `llvm` across a project this is one additional `-fsyntax-only` build, once per rename. It is not a per-query cost: `resolve_ns_path`, `lookup_in_namespace` and `ns_closure` under a rename view stay on the layout and keep the costs r4 measured (about 5 µs warm).

Two reductions are available later and are not needed for correctness:

- **Fork point.** `P` and `P'` are identical up to the first token in `R`. When that token is past the libstdc++ prefix, a snapshot there (the PCH snapshot machinery) removes the shared part.
- **Read-set prefilter.** Record, at the single choke point `LookupTables::lookup_local` and the using-directive and inline-set readers, the deduplicated set of (namespace, name) cells sema read. If no read cell is in I1 to I3 for the given rename, the unit is unchanged and no second pass is needed. This is the "inventory of lookup events" idea from the brief, used where it is strong (a proof that nothing was read) and not where it is weak (deciding what a changed read means, which needs overload resolution and redeclaration checking, that is, sema).

### 2.8 Why not the lookup-event inventory as the main structure

An inventory of every lookup event, replayed against the renamed layout, fixes the "default is skip" problem if it is recorded at the table choke point. It does not fix the other two. Replaying an event means deciding what the changed candidate set does to overload resolution, to hiding, to redeclaration matching and to instantiation, outside sema. That is the parallel reimplementation again, and it is where the MED findings come from. It also says nothing about collisions. And a per-site log of every namespace-table read in a libstdc++ unit is a large table that every compile with the option pays for, where re-elaboration costs nothing unless a rename is asked for.

---

## 3. Repoint or redesign

**Both, along the line that already divides the file.** The layout half is sound and reviewed four times with no open finding against it. The report half should be redesigned as above. The report half cannot be repointed, because what is wrong with it is its inputs (outcome rows) and its engine (a namespace-only replay), not its wiring.

### 3.1 What to keep from PR #1260

- `RenameLayout`, `rename_inputs`, `paths`, `inline_openings_valid`, the `View` methods in `ns_rename.rs` 1 to 680, and the `ns_lookup.rs` / `ns_lookup_exact.rs` / `lookup.rs` changes.
- `NsCounterfactual::rename_ns`, `NsPath`, `NsViewError::{InvalidRename, OverlappingRename, MacroNamespaceName}`, `check_rename_layout_names`.
- `NamespaceLookupAt` layout reuse and its `resolve_ns_path`, `lookup_in_namespace`, `ns_closure`.
- `NsMerge` and the `merges` list (pure layout).
- The layout tests in `ns_qual_lookup/rename.rs` and the `requal.rs` change.
- The spec paragraphs on paths, implied parents, merging, inline rules and macro-name refusal.

### 3.2 What to remove

- `rename_report`, `token_less_ordinary_changes`, `RenameAdl`, `dependent_adl_call`, `outside_namespace_lookup`, `written_query`, `same_lookup` (`ns_rename.rs` 766 to 1087).
- `merge_evidence` beyond the merge list, `merge_conflict` and every helper below it (1088 to 1915).
- `analyze_ns_rename` as a `kiln_ast` function. The report needs a second front-end run, so it moves to `kiln_driver`.
- The report tests in `rename.rs` (they become cases of the differential corpus).

That is about 1,230 of the 1,915 lines of `ns_rename.rs`.

### 3.3 Ordered plan

| # | Package | Content | New code (estimate) |
|---|---|---|---|
| 1 | **Trim #1260 to the layout** | Remove the report half and its spec and CHANGELOG text. Land as the view-only part of WP-4534. Unblocks the downstream `resolve_ns_path` repro in the row. | net negative |
| 2 | **Rewrite set and hook** | `rename_rewrites(ast, sm, cf) -> Result<NsTokenRewrites, NsViewError>` in `kiln_ast` (openings from `NamespaceHead`, references from rows, macro rules of section 4.3). `ParseOptions::ns_token_rewrites` at the `tokens.rs` funnel. Unit tests: the rewritten run of each layout test equals a textual edit's dump. | ~350 |
| 3 | **`rename_exact`, stage 2** | Driver entry, second run under the exact-path configuration checks. Same-stream proposer and the three exemptions in `DeclMap`. Diagnostics to `Conflict`, quotient merges to `CompatibleRedeclaration`, row comparison, `exports`. Fill `NsRenameReport`. | ~1,100 |
| 4 | **Differential matrix** (with 3) | Generator and harness of section 3.4. The r1 to r4 corpora are checked in as fixed cases. | ~700 |
| 5 | **Stage 3: body equivalence** | `StmtKind` and body `ExprKind` equivalence with no wildcard arm. Audit mode that fails a test when a body difference has no row. | ~600 |
| 6 | **Optional: fork point, read-set prefilter** | Only if the measured cost matters downstream. | later |

Packages 2 to 4 are one implementer package of the usual size or two smaller ones (2, then 3 with 4). Package 5 is independent of the tool-facing API and can follow. Total new code is about 2,700 lines, against about 1,900 removed (report half and its tests).

Package 3 depends on two things I read but did not exercise: that `DeclMap`'s certifier can take the exemptions as a parameter without disturbing the exact-path callers, and that raw `Loc`s of macro-expansion tokens are equal across two runs of the same preprocessor input. The first is a matter of plumbing a predicate into the stratified I-entity pass and the anchor check. The second follows from the preprocessor being deterministic and untouched, and package 2's unit test checks it directly.

### 3.4 Test strategy: a generated differential matrix

**Ground truth.** For a generated program, the textual edit (the canonical respelling, as text) compiled by clang++-19, clang++-22 and `$KILN_GCC`. "Changed" is defined per compiler as: the edited program fails to compile, or a witness value differs. The three compilers must agree for the case to count. Splits are logged and kept as a separate list.

**Witness channel.** Every probe site contributes a constant to `constexpr int probe_i`. Candidates return distinct constants, types are observed with `sizeof` or a trait. The harness appends `template<int> struct show; show<probe_i> w_i;` to a copy of the file and reads each value from the "incomplete type `show<K>`" error of each compiler. This needs no per-compiler support and no hand-written expected values.

**Axes.** The generator takes the product of the following and prunes ill-formed combinations by construction:

- **Site:** unqualified id; call with ADL on and off; qualified through the root, through an alias, through a using-directive; using-declaration; binary, unary, rewritten, reversed, subscript and call operators; range-for; structured binding; defaulted `==` and `<=>`; `co_await`, `co_yield`, initial and final suspend; literal operator; CTAD; base specifier; mem-initializer; elaborated-type-specifier; friend declaration; block-scope `extern` and function declaration; out-of-line definition; explicit specialization; `new` and `delete`; template argument; default argument; NSDMI; `noexcept` and `decltype` operands; requires-expression.
- **Original winner:** member of the root; member function; built-in candidate; block-scope declaration; block-scope using-declaration; global declaration; nothing (optional lookups).
- **Competitor placement:** destination namespace; inline child of the destination; namespace nominated by a destination using-directive; wrapper; nowhere (control).
- **Competitor kind:** function (better, worse, equal, deleted), function template, variable, class, alias, enumerator, namespace, concept, deduction guide.
- **Context:** namespace scope; function body; member function body; lambda; uninstantiated template; instantiated template with the instantiation in the root, in the destination, at global scope.
- **Rename shape:** new name; merge into an existing namespace; wrap; wrap that merges; nested root; inline namespace on the path.
- **Order:** destination opening before or after the site.
- **Redeclaration pairs** (the `q*`, `s*`, `w*`, `x*` families): for each declaration kind, each specifier and attribute that redeclaration rules mention, on the first, the second or both declarations.

**Oracle rules.**

1. Changed under all three compilers and an empty report: **failure, always**. This is the HIGH class.
2. Unchanged under all three and a refusal row (anything except `CompatibleRedeclaration` merges, `dependent_candidate_changes` and `exports`): **failure**, unless the row carries one of the closed reasons of section 4.3. This is the MED class, and the generator reports its rate per reason.
3. kiln's own compile of the textual edit must agree with `rename_exact`'s verdict on the same program. This runs without external compilers, so it can run in CI on every push.

**Sizes.** CI: one fixed seed, 1,000 programs, rule 3 only, plus the fixed r1 to r4 corpus with recorded compiler verdicts. Before landing a change to `rename_exact`: six seeds of 2,500 with all three compilers, following the existing `KILN_NSQ_GEN_FULL` convention.

---

## 4. Spec text

### 4.1 What `spec/ast.md` should promise

For the layout (§4.3.1, "In-place namespace rename"), keep the PR's text on paths, implied parents, merging, inline rules, nested roots, `InvalidRename`, `OverlappingRename` and `MacroNamespaceName`. Remove everything from "`analyze_ns_rename(ast, sm, cf)` returns" to the end of the section, and replace it with a pointer to the driver section below.

For the report (`spec/driver.md`, new section beside "Exact-path edited re-run", with the types in `spec/ast.md`):

> **Rename report (WP-4534).** `rename_exact(P, cf)` elaborates `P'`, the program whose preprocessed token stream is `P`'s with the rewrite set of `cf` applied, and compares it with `P`.
>
> *The rewrite set* replaces the namespace-name token of every opening of every rename root, and every token whose written-reference row names a rename root, by the root's new path after its kept lexical parent prefix. No other token changes.
>
> *The promise.* If the report has no entry in `collisions` with kind `Conflict` or `Unverified`, no `changed_lookups`, no `changed_token_less_lookups`, no `changed_declarations`, no `unverified_*` entry and `ill_formed` is false, then `P'` is well-formed, and every declaration, every expression, every recorded constant value, layout and constraint satisfaction of `P'` is that of `P` under the correspondence that pairs declarations made from the same token and identifies (a) the namespaces of each merged scope and (b) the entities listed in `collisions` with kind `CompatibleRedeclaration`.
>
> *Entity merges.* A `CompatibleRedeclaration` entry says that two entities of `P`, declared in two namespaces that the rename merges, are one entity in `P'`. The promise holds modulo that identification. Whether merging them is intended is the caller's decision. Every other entity merge or split is a `changed_declarations` entry.
>
> *Instantiations.* The promise covers every specialization `P` instantiates. For a template `P` does not instantiate, definition-context lookups are compared and reported in `dependent_candidate_changes`, which is advisory.
>
> *Program scope.* The report is about one translation unit. `exports` lists, per merged scope, the external-linkage entities the unit declares or defines there with their mangled names in `P'`. A caller that renames a program intersects `exports` across its units to find definitions that the rename makes collide.
>
> *Not compared.* Lookup provenance (which route found an entity), diagnostics below error level, and the run-time values of name-carrying expressions (`__PRETTY_FUNCTION__`, `typeid(...).name()`, reflection name queries evaluated at run time). A compile-time use of such a value that changes a constant, a type or a satisfaction result is a `changed_declarations` entry.

`NsRenameReport` gains `changed_declarations`, `dependent_candidate_changes`, `exports` and `ill_formed`, keeps `merges`, `collisions`, `changed_lookups`, `changed_token_less_lookups`, and keeps the two `unverified_*` lists with a reason per entry.

### 4.2 Stated categorical facts (asserted by tests)

The spec should state section 2.4 as facts about C++ that the differential matrix asserts with zero rows: allocation lookup, dependent qualified names, names bound in block, parameter, template-parameter and class scope, and base specifiers that read no changed cell. They are consequences of the promise, not separate rules in the implementation.

### 4.3 What stays refused, and why

Each is a closed reason on an `NsViewError` or on an `unverified_*` entry.

| Refusal | Reason |
|---|---|
| **Namespace-name token of a root's opening comes from a macro expansion** (`MacroNamespaceName`, kept from the PR) | The edit is not expressible at that opening: the token belongs to a macro body or argument that other code may share. |
| **A reference token in `R` is spelled in a macro body and some other expansion of the same body token is not in `R`** | A text edit of the macro body would change both expansions, and one of them does not name the root. No single text realizes the rewrite. |
| **A token in `R` is also an operand of `#` or `##`, or lies in a directive** | The textual edit changes a string or a pasted token that the token-level run does not see. The two programs could differ. |
| **A root or a merged destination is declared in an imported module or a PCH the unit consumes** | `P'` would need a rebuilt import. `P` and `P'` must be elaborated from source over the same inputs. |
| **`rename_ns` composed with `rehome_ns`, `add` or `remove` in the report** | Those are cut-and-paste edits with no in-place token form. The view queries still compose. The caller applies the rename first (verified here), re-parses, and then asks the move queries on the renamed program. |
| **`P'` has errors** (`ill_formed`) | The errors are reported as rows. Rows after the first error are best effort, because sema is recovering. The caller refuses in any case. |
| **A pair the certifier cannot decide** (depth cap, unattributed referent) | Inherited from `DeclMap`. Expected to be rare, counted by the differential matrix under oracle rule 2. |
| **A destination path through an unnamed namespace, or a root named `std` or merged into `std`** | Implicit lookups into `std` (`initializer_list`, `tuple_size`, comparison categories, `coroutine_traits`) and internal linkage change meaning in ways the rewrite set does not describe. Layout error. |

Nothing in this list depends on what kind of lookup a site performs. That is the property the current structure lacks.

---

## 5. Downstream requirements

- One report per (unit, rename) answering every path in the unit, as a per-unit lookup table (never per-site or per-path queries). State whether it is cached by unit digest + rename.
- `exports` specified precisely: declared names per namespace path after the rename, with entity kind, linkage, and signatures for functions (so `mason::f(int)` vs `llvm::f(long)` is not a collision). The consumer does the cross-unit intersection.
- The closed refusals are acceptable. Composing rename with rehome in one report is not needed.
- Land package 1 (layout half) early. Order: the T-unseen rows (WP-4535/4536/4537) still come before WP-4534.
