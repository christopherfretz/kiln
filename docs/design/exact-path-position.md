# WP-3994 stage 2: position-dependent semantics on the exact path

Design review of PR #1076 after four failing review rounds. Basis: PR head `05a83aae3`, the round-3 and round-4
probes, spec/ast.md §4.3.3, spec/driver.md "Exact-path edited re-run", `crates/kiln_driver/src/exact_path.rs`,
`crates/kiln_sema/src/snap.rs`. Probes below were run at that head and, where it says so, with clang 19. Nothing
lands from this note.

## 0. Verdict
- **Round 5 is a reshape, not a fifth patch.** Rounds 3 and 4 each closed a list of features (pragmas, then macros)
  and each next review found a feature outside the list. The list must be over *where data can live*, which is
  finite and already enumerated in the code, not over C++ features, which is not.
- **Shape: (b) generalized, (c) for state, (a) only for coordinates.** The classifier that is the single source of
  truth is the snapshot field census (`sema_fields!`), not the pragma enum. State that persists between
  declarations and is not an entity is *ambient*; it lives behind one mutation funnel and is compared at source and
  destination (candidate (c), §2). Values decoded from a location (line, column, file) differ on every move, so
  equality cannot be required; those reads, and only those, are logged (candidate (a), §3). A full read log (a) for
  every channel is rejected: it costs per read, and it needs an attribution rule for deferred work that (c) does not.
- **`__INCLUDE_LEVEL__` refuses; the coordinate family notes** (§3.2). Diagnostic severity is state (§5).
- **The severity bug is kiln's, and separate** (§5): SFINAE must follow the diagnostic's identity, as clang does.
  The exact-path rule does not depend on that fix.
- **Five findings beyond the round-4 list**, all run at the PR head (§6):
  1. Module region and `export` block are position state nobody compares (M1-M3): a move changes a symbol name or
     drops an export; result `Ok`, mapped.
  2. A *kept* declaration whose line shifts gets no note (L1-L3). Round 4 found this for moved text only.
  3. Reflection reads coordinates of a moved declaration from kept text (L6).
  4. `__INCLUDE_LEVEL__` through a macro is equally silent (L7), so the transitive scan does not help.
  5. Reflection enumerates a namespace in declaration order (O1). This is an order channel, not position state;
     it gets its own row (§7.2).

## 1. The model
A declaration `D` is processed by a deterministic function of five inputs. The list is closed because it is a list
of storage, and every byte the front end can read is in one of them:

| input | what it is | who compares it |
|---|---|---|
| **T** tokens | the preprocessed tokens of `D`, without their locations | §4 |
| **N** entities | declarations, types, instantiations found by lookup or by id | `DeclMap` (Invariant I) and the written-reference projection |
| **A** ambient state | every field that survives from one declaration to the next and is not owned by an entity | §2 |
| **C** coordinates | any value computed *from a location*: line, column, file, include depth, system-header flag, the diagnostic mapping in effect there | §3, §5 |
| **K** configuration | options, environment, file contents, date and time | D1-D6 and the configuration check, unchanged |

**Position lemma.** Let `D` map to `D′`. If T is equal, N corresponds under the map, A is equal at every entry into
the processing of `D` (§2.3), and every C value read is equal or reported, then `D′` means what `D` means.

*Proof sketch.* Run P and P′ side by side over `D` and take the first step at which they differ. A step reads
tokens, entities, ambient fields, coordinates or configuration, or it reads transient state written earlier in the
same declaration, which is equal by induction. So the first difference is a difference in one of the five inputs. ∎

What rounds 3 and 4 lacked is the middle column: **A and C were lists of features.** `PragmaStateSnapshot` names
seven pragmas; `ObservedBuiltinMacroKind` names four macros. §2 and §3 replace both with lists the compiler checks.

## 2. Ambient state (rule A)
### 2.1 The census exists
`sema_fields!` in `kiln_sema/src/snap.rs` puts every `Sema` field in one class, and a new field does not compile
until it is classified. Its `state` class is exactly "survives from one top-level declaration to the next": that is
what a precompiled prefix has to carry, and the snapshot gates test it. `Parser::snapshot_ready` does the same for
the parser (its table ends "No field is state"), and the preprocessor has its state record.

So input A is a subset of about 150 named fields, not an open question. **Rule A-census:** split `state` into four
sub-classes in the same macro, with the same compile error for an unclassified field:

| sub-class | meaning | exact-path treatment |
|---|---|---|
| `entity` | keyed by or owned by a declaration, type or expression (`redecl_index`, `special`, `templ`, `inst`, ...) | input N; nothing here |
| `ambient` | set by a directive or as a side effect, read by later unrelated declarations (`pack`, `ms_struct_pragma`, `fp_pragma`, `vis_stack`, `pragma_attrs`, `clang_sections`, `weak_pending`, `extname_pending`, `no_builtin_pending`, `reverted_traits`, `glibc_float128_alias`, `modules`, ...) | rule A-equal |
| `order` | numbers or accumulates in translation order (`lambda_mangle`, `anon_namespaces`, `typo_count`, `failures`, `sections`) | one written line each in the spec table: why no kept value depends on it, or which rule covers it |
| `diag` | "already warned" memos and re-warn tables | warnings only; errors reach the gate |

`modules` is in `state` today. The census would have put the module region in front of a reviewer in round 3; the
pragma enum never could (`classify_event_for_exact_path` returns `None` for `ModuleDirective`).

The `order` class is the one residue that stays an argued list. It is closed, about ten fields, and §7.3 tests it.

### 2.2 One funnel, one digest
**Rule A-funnel.** The `ambient` fields move into one struct, `Ambient`, with private fields. Reads go through
`Sema::ambient()`. Every mutation goes through `Sema::ambient_mut()`, which increments an epoch counter. There is no
other way to write them: the module boundary enforces it.

**Rule A-digest.** `Ambient::portable()` destructures `Ambient` exhaustively (no `..`) and builds the comparable
value: no locations, strings and literal bytes by content, declarations by portable name. `PragmaStateSnapshot`
becomes this function's result. A new ambient field does not compile until it is in the digest.

This is what LOW-1 of round 4 asked for, at the right level. The pragma classes stop being the mechanism. `STATE`
needs no list: a pragma is state exactly when its handler calls `ambient_mut()`. The classification that remains is
checked against the funnel: in a debug build, an event classified `INERT` that moves the epoch is an assertion
failure, and the whole conformance suite runs that assertion. `ORDERED` is subsumed too, because `weak_pending` and
`extname_pending` are ambient (the by-name rule for `weak` and `redefine_extname` stays, it is stricter).

### 2.3 Where it is sampled
**Rule A-sample.** When declaration extents are on, the parser compares the epoch with the last one logged at every
*entry into the processing of a declaration that has an extent row*: its first token, and the start of each
late-parsed part (function body, default argument, default member initializer, exception specification). If it
moved, the log gets `(declaration, part, digest)`; at the end of the declaration it is compared again, and a change
is logged with the flag `by_declaration`.

Sampling at entry, not at the pragma, removes the question "where is a replayed pragma". PR #1101 replays pragmas
through `Parser::on_event` when a class closes, and the PR computes an effective location by hand
(`record_pragma_state_closing`, `replay[0].cur`). Under A-sample the log holds what the parser actually had when it
started each part, in whatever order kiln replays. The effective-location code goes away; S20 must still refuse and
S20b must still be `Ok`.

### 2.4 The comparison
**Rule A-equal.** For every moved declaration, the sequence of digests over its entries is equal in P and P′, else
`InvalidMove(AmbientStateMismatch { field })`, where `field` is a closed enum generated from the census.
**Rule A-inert.** A moved declaration with a `by_declaration` entry in P or P′ refuses with
`InvalidMove(MovedDeclChangesAmbientState { field })`: it would change the state of every kept declaration between
source and destination (a typedef that sets `glibc_float128_alias`, a class that reverts a trait keyword).

Kept declarations need no check of their own. Ambient changes come from directives, which D6 keeps in the same
order with the same payload, or from declarations, which A-inert removes from the moved set.

### 2.5 Deferred work
**Rule A-pattern.** Template instantiation, implicit member definition and constant evaluation read ambient state as
it was at the pattern or the declaration, never as it is at the point that triggers the work. Otherwise moving the
*first use* of a specialization changes a kept declaration that A-equal never looks at.

kiln obeys this today for pack (round-4 T3), floating-point state (C1) and visibility (C2); both agree with clang 19.
Enforcement: `ambient()` asserts in debug builds that the instantiation stack is empty or that the caller passed
through `ambient_of_pattern()`. Round 5 adds it as a counter that the suite reports; a follow-up row makes it hard.

### 2.6 Lexical context (rule A-chain)
Some position state is not a field: it is the chain of blocks around the declaration. Round 3 found one link of it
(HIGH-2, the visibility attribute on one block of a namespace), and the fix compared that one attribute.

**Rule A-chain.** For a moved declaration, walk outwards from the source and from the destination and build, per
enclosing block, `(block kind, digest of everything on the block except the namespace's identity)`: for a
namespace-definition its attribute list, `inline`, and `export`; for a linkage-specification its language; for an
export-declaration its presence. Add the region of the translation unit: none, global module fragment, purview of
module `M` (and partition), private fragment. The two chains, with namespace names erased, must be equal, else
`InvalidMove(LexicalContextMismatch { component })`. The walk matches on `DeclKind` exhaustively, so a new
block-like kind must be classified. `namespace_visibility` in the snapshot becomes one case of this rule.

### 2.7 The preprocessor and PCH
The preprocessor's state record gets the same sub-classes. Its `ambient` fields (macro table, counter, include
depth, poison set) do not need A-equal: they reach the parser only as tokens (§4). The two that reach it another
way are the diagnostic mapping (§5) and per-file flags in the source manager (§3.1).

`Ambient` is snapshot state, so a restored prefix carries it and the log starts with one entry at the end of the
prefix. Nothing exact-path-only has to be written to the snapshot, and the reason `-include-pch` is refused
(`PchRefused`: the log would miss prefix events) disappears. Lifting the refusal is a separate row (§7.2).

## 3. Coordinates (rule C)
### 3.1 Two kinds
- **Flags of a region** differ rarely: system-header status. They are treated as ambient: compared at source and
  destination, refuse on difference. This is what the PR does (control C4) and it stays.
- **Coordinates proper** differ on every move or on every kept line after an edit: line, column, file name, include
  depth. Equality cannot be required, so the *reads* are tracked.

### 3.2 Which outcome
A channel **notes** when both hold: (1) its value is by definition where the text is, so the edit *is* the change
and the client cannot want it preserved; (2) it is common enough in ordinary code that refusing would make the path
useless (`assert`). Every other channel **refuses**. A value that reaches the declared interface is caught by the
certifier in either case; no rule here produces `SignatureChanged`.

| channel | source forms | outcome when the value differs |
|---|---|---|
| line | `__LINE__`, `__builtin_LINE()`, `source_location::line`, contract-violation site, `std::meta::source_location_of` | counted note, kind `Line` |
| column | `__builtin_COLUMN()`, `source_location::column` | counted note, kind `Column` (new) |
| file | `__FILE__`, `__FILE_NAME__`, `__builtin_FILE()`, `__builtin_FILE_NAME()`, `source_location::file_name` | counted note, kind `File` |
| base file | `__BASE_FILE__` | cannot differ (same main file); counted as today |
| include depth | `__INCLUDE_LEVEL__` | **refusal** `BuiltinValueChanged { IncludeLevel }` |
| counter | `__COUNTER__` | refusal `CounterConflict` (unchanged) |
| file time | `__TIMESTAMP__` | refusal, D5 (unchanged, control C3) |
| date, time | `__DATE__`, `__TIME__` | pinned by the configuration check (unchanged) |
| any of the above in the declared interface | array bound, template argument, `noexcept` operand | `SignatureChanged` from the certifier (R11, C5), plus the note where the channel notes |

`__INCLUDE_LEVEL__` refuses because it fails (2). In running text it is close to unused; its real use is in `#if`,
which D6 already owns. A note is something the client has to triage, and a note kind that never fires in ordinary
code but silently admits a changed constant when it does is the wrong trade under deny-by-default. The refusal fires
only when the depth differs, so a move within one file is unaffected. The LLVM count is expected to be 0; round 5
reports it.

Function-name values (`__func__`, `__PRETTY_FUNCTION__`, `__builtin_FUNCTION()`, `source_location::function_name`)
are not coordinates. They follow the entity's qualified name, which the move changes on purpose. Out of scope here;
question for the client in §8.

### 3.3 Recording
**Rule C-pp.** `kiln_pp::Builtin` gets `position_class()`: an exhaustive match, no wildcard, into `Constant`,
`Coordinate(kind)` or `Stateful(kind)`. The dispatcher in `expand.rs` records a use from that result, with the
value's digest, before it enters the per-builtin arm. Today each arm calls `record_builtin_use` itself and two arms
(`IncludeLevel`, `Timestamp`) do not. `ObservedBuiltinMacroKind` becomes the range of `position_class()`.

**Rule C-sema.** A semantic read of a coordinate goes through `Sema::pos_read(loc, channel)`, which returns the value
and, when extents are on, logs `(loc, channel)`: 8 bytes. There are about five such sites today (`builtins.rs` twice,
`contracts.rs`, the reflection source-location query, code generation for the same constants).

**Rule C-lint.** In `kiln_sema`, `kiln_oven` and `kiln_codegen`, clippy's `disallowed-methods` lists the source
manager's decoders (`presumed_line_col`, `line_col`, `presumed_file_name`, `file_name`, `include_loc`). A site that
only renders a diagnostic carries `#[expect(clippy::disallowed_methods, reason = "position: diagnostic text")]`. An
xtask test pins the list of expectations in a checked-in file, so a new one is a visible diff for the reviewer.

### 3.4 Comparison
Each channel is a pure function of a location, so it can be evaluated after the fact on both sides. For every
logged read (P's log and P′'s), map the location through the edit (shift for kept text, the move for moved text),
evaluate the channel at both ends, and if the values differ apply §3.2 to *the declaration whose extent contains the
location*. That declaration can be kept (L1-L3) or moved, and the reader can be elsewhere (L6: kept text reads the
line of a moved declaration; the note goes on the moved declaration).

Kept text after a line-changing edit can hold thousands of `assert`s. Notes for moved declarations stay per
declaration. For kept declarations the report carries one aggregate per file: `KeptLineShift { file, uses,
declarations }`. Counting only uses whose value changed is exact here (a `__FILE__` moved within its file does not
change); the PR counts every use in moved text. The client confirms which it wants (§8).

## 4. Tokens (rule T)
The macro-environment refusal of round 4 is a sufficient condition for "same tokens": same binding for every
identifier the text mentions, transitively. With C-pp closing the dynamic builtins it is complete, by this argument:
the expansion of a fixed text is a function of the macro table restricted to the identifiers it reaches, of the
builtins it reaches, and of nothing else (poisoning only raises errors; `__has_include` outside `#if` is an error in
kiln; `_Pragma` is an event, D6).

Round 5 keeps it. It over-refuses (R9, a stringized name), which is fine. The exact rule, "the preprocessed token
sequence of the moved text is equal", is not needed in production, but it is the oracle for this argument:
**T-oracle** (test-only): preprocess P and P′ to tokens and compare the moved ranges and the kept ranges, with the
coordinate builtins replaced by a placeholder. Any difference on a run the exact path accepted is a bug in rule T.

## 5. Diagnostic severity
### 5.1 The kiln bug (own row)
clang decides a diagnostic's effect on substitution from the diagnostic's identity: errors and the ones marked as
substitution failures fail; everything else is suppressed or deferred, whatever severity a flag or pragma maps it to.
kiln's `Sema::emit` computes `failure` from `severity_at(id, loc)`, and `-Wincrement-bool` is missing from
`is_sfinae_failure`. So position is not even needed (D1):

| D1, `-std=c++17` | clang 19 | kiln |
|---|---|---|
| no flag | `r == 2` | `r == 2` |
| `-Wno-increment-bool` | `r == 2` | `r == 1` |
| `ignored` pragma around the template | `r == 2` | `r == 1` |

**Rule S-static.** A semantic decision never reads a mapped severity. It reads the diagnostic's class and its marks
(`DiagClass::Error`, `is_default_error`, `is_sfinae_failure`). The seven reads to change:

| site | decides | must read |
|---|---|---|
| `lib.rs` `emit`, `failure` | substitution failure | class `Error` or `is_sfinae_failure`; the table gains the default-error extensions clang marks, starting with increment of `bool` |
| `lib.rs` `emit`, `failures` counter | "failed silently" | drop the `severity_at` disjunct |
| `lib.rs` `emit`, trailing notes | which notes attach | diagnostic only; may stay |
| `coroutine.rs` `stash_has_error` | whether a stashed attempt failed | static |
| `expansion.rs` `drop_after_capture_error` | which stashed diagnostics survive | static |
| `generic_sel.rs` `check_assoc_types` | association invalid | static (C; clang oracle decides `-Werror`) |
| `builtins.rs` `va_arg` | the node's error bit | `DiagEngine::severity(id)`: the command-line mapping has no position |

After that row, `DiagEngine::severity_at` becomes `pub(crate)`: only `emit` needs it.

### 5.2 The exact-path rule (round 5, independent of 5.1)
Even with S-static the mapping has a second outlet: `is_enabled_at` and `would_emit` gate analyses at about 40 call sites, and
some of them evaluate or instantiate (`static_assert` message, integer overflow). Proving each one free of side
effects is enumeration by review again.

**Rule S-state.** The diagnostic mapping in effect is ambient state. For a moved declaration, the mapping at source
and at destination (digest of the pragma-set entries in effect, by group and severity) must be equal, else
`InvalidMove(DiagnosticStateMismatch)`. Q1 then refuses, whether or not 5.1 has landed. The spec line "alters
diagnostic severities only" goes.

Cost of the over-refusal: a declaration cannot leave an `ignored` region on the exact path. Round 5 reports the
count on the LLVM move set. If it matters, the refinement is a per-region bit set of the ids actually queried through
`is_enabled_at` / `would_emit`, and S-state compares only those (row in §7.2).

## 6. Probes
Run at `05a83aae3`. "Witness" means the same unit with a kept `static_assert` that pins the P value: the exact path
then refuses only through the error gate, which proves the value changed.

**New wrong answers**

- **M1** global module fragment to purview. `module; namespace N { int f(); } export module M; namespace N { }`,
  `f` moved to the second block. Result `Ok`, `f` mapped. With a body, kiln and clang 19 both emit `_ZN1N1fEv` for
  P and `_ZN1NW1M1fEv` for P′. Rule A-chain (region).
- **M2** `export module M; export namespace N { int f(); } namespace N { }`, `f` moved to the second block. `Ok`,
  mapped. An importer's `N::f()` compiles against P and fails against P′ ("must be imported"). Rule A-chain.
- **M3** same from `export { namespace N { int f(); } }` to a plain `namespace N { }`. `Ok`, mapped.
- **L1** kept `__LINE__`. `namespace N { constexpr int x = (newline) 1; } constexpr int k = __LINE__; namespace N { }`, `x`
  moved to the last block. `Ok`, `k` and `x` mapped, no note. Witness `k == 3` fails in P′. Rule C, aggregate note.
- **L2** the same with `__builtin_LINE()`. `Ok`, no note.
- **L3** kept call of `f(unsigned l = __builtin_LINE())` whose line shifts. `Ok`, no note.
- **L4** `__builtin_FILE()` moved from a header to the main file. `Ok`, no note; witness fails in P′. The macro form
  in the same layout gives `(File, 1)`. (Round-4 MED-1, cross-file.)
- **L5** `std::source_location::current().line()` moved. `Ok`, no note. (Round-4 MED-1.)
- **L6** kept `constexpr unsigned ln = std::meta::source_location_of(^^N::a).line();`, `a` moved. `Ok`, `a` and `ln`
  mapped, no note; witness fails in P′.
- **L7** `#define LVL __INCLUDE_LEVEL__` then `constexpr int x = LVL;` moved from a header to the main file. `Ok`,
  mapped, no note. (Round-4 HIGH-2 through a macro.) Expected after round 5: `BuiltinValueChanged`.
- **O1** `constexpr bool first = identifier_of(members_of(^^N, unchecked())[0]) == "a";` kept, `a` moved to a later
  block of `N`. `Ok`, `a` and `first` mapped; witness fails in P′. Not position state; §7.2.

**Controls (correct today, must stay)**

- **C1** floating-point state at instantiation. Template defined in the default state; first instantiated by a kept
  `k` inside `float_control(push)` / `FENV_ROUND FE_UPWARD` / `float_control(pop)`; a later `m` moved before the
  region. `Ok`, and `k` keeps the to-nearest value in P and P′: kiln (and clang 19) instantiate with the pattern's
  state. The reverse layout refuses with the state mismatch.
- **C2** visibility at instantiation: a template first used inside `visibility push(hidden)` or before it gives the
  same IR in kiln and in clang 19.
- **C3** `__TIMESTAMP__` moved across files: `InputDrift` (D5).
- **C4** a region made a system header by a line marker; a function with `throw` under `-fno-exceptions` moved out:
  refused, system-header state.
- **C5** kept `int k[__builtin_LINE()]` whose line shifts: `SignatureChanged`.
- **C6** a `[[deprecated]]` call inside `decltype` SFINAE under `diagnostic error`: refused by the error gate.
- **C7** `__is_pod(int)` moved across `template<class T> struct __is_pod {};`: `Ok` with no change; kiln does not
  revert the keyword there. `reverted_traits` is ambient all the same.

**Severity (D1)**: the table in §5.1; the unit is round-4 Q1.

## 7. Plan
### 7.1 Round 5 must contain
1. **Census.** `sema_fields!` state split into `entity` / `ambient` / `order` / `diag`; the same for the
   preprocessor's record; the table in spec/sema.md with one line per `order` field. *Test:* compiles; a
   deliberately unclassified field fails to build (compile-fail test).
2. **Funnel and digest.** `Ambient` with private fields, epoch, exhaustive `portable()`. `let _class = ...` is gone.
   *Test:* the debug assertion "an `INERT` event does not move the epoch" runs in the conformance suite.
3. **A-sample, A-equal, A-inert.** Log at declaration entries, late-parsed parts included; `effective_loc` removed.
   *Test:* every round-3 and round-4 state probe keeps its result, S20 / S20b included on the merge with PR #1101;
   a typedef that sets `glibc_float128_alias` moved inside a system region refuses with A-inert.
4. **A-chain.** *Test:* M1, M2, M3 refuse with `LexicalContextMismatch`; round-3 S6 / S6w refuse by the same rule;
   S7 and S12 stay `Ok`; a move between two plain blocks of different namespaces stays `Ok`.
5. **C-pp and C-sema.** *Test:* L7 and round-4 R12 refuse; L4, L5, L6 and round-4 T1, T2 give notes of the right
   kind on the right declaration; a same-depth move of `__INCLUDE_LEVEL__` stays `Ok`.
6. **Kept coordinates.** *Test:* L1, L2, L3 give the per-file aggregate; C5 stays `SignatureChanged`.
7. **C-lint** with the pinned expectation list.
8. **S-state.** *Test:* Q1 refuses with `DiagnosticStateMismatch`; a move between two regions with identical
   mappings stays `Ok`.
9. **Wrap differential, unit scale** (§7.3) in the test suite, and the T-oracle on the oracle suite.
10. **Spec.** §4.3.3 and spec/driver.md replace the pragma lists with the five inputs, the channel table of §3.2 and
    the closed reasons added here (`AmbientStateMismatch`, `MovedDeclChangesAmbientState`,
    `LexicalContextMismatch`, `BuiltinValueChanged`, `DiagnosticStateMismatch`, note kind `Column`,
    `KeptLineShift`).
11. **Numbers.** Per new reason, the refusal count on the LLVM move set; time and peak memory against the round-4
    figures (lookup recording +6.7 MiB, checks 0.2-0.3 s on the all-headers unit).

Expected cost, to be measured: A is two integer compares per declaration entry and one digest per state change
(tens of bytes each, hundreds of changes in a large unit). C is 8 bytes per semantic coordinate read; `assert` is
not one (its `__LINE__` is the preprocessor's, already logged). A-chain and S-state run for moved declarations only.

### 7.2 Separate rows
- **S-static** (§5.1): kiln against clang, with a differential over the default-error warnings under `-Wno-…`,
  `-Werror=…`, `-pedantic-errors` and the pragma forms. Then `severity_at` goes crate-private.
- **Scope enumeration** (O1): `members_of` and the other reflection queries that list a scope log a row for that
  scope; a move into or out of an enumerated scope, or across a member of one, is a projection verdict `Changed`
  or a refusal. Belongs with the written-reference projection.
- **A-pattern hard assertion** (§2.5) once the counter is at 0.
- **PCH on the exact path** (§2.7): lift `PchRefused`.
- **S-state refinement** (§5.2), if the LLVM count asks for it.
- **Wrap differential, soak scale** (§7.3).
- Existing rows stay: balanced conditionals in moved text, `#pragma pack` in an inline member body against clang.

### 7.3 The differential that finds the next channel
**Wrap differential.** It needs no knowledge of which channel exists; it asks the compiler.

1. *Corpus.* Every namespace-scope declaration `D` of every conformance test that compiles without errors.
2. *Perturbations.* Pairs `(open, close)` that change one piece of position state around `D`. The list is generated
   from the enums, each through an exhaustive match that must return at least one sample: every pragma kind
   (`PpBuiltinPragma`, `ParsedIgnoredPragma`, every `Event` variant), every `Builtin` macro (as a `#define` of an
   identifier `D` uses), every block kind (`extern "C"`, `export`, attributed and inline namespace), every region
   (module fragment, an included file, a system-header line marker), `diagnostic ignored "-Weverything"` and
   `error "-Weverything"`, added lines, added indentation.
3. *Observation.* Compile the unit with and without the pair around `D`, as ordinary translation units. Compare an
   observation digest: the value of every constant-initialized variable, size and alignment of every class,
   normalized IR (names, linkage, visibility, section, floating-point flags, attributes), and the export set of a
   module unit.
4. *Verdict.* If the digests differ, the pair is a channel that reaches `D`. Build the move of `D` out of the
   wrapped region into an empty block of its namespace before `open`, and run the exact path. `Ok` with `D` and
   every kept declaration mapped and no note is a **failure**. A refusal where the digests are equal is counted as
   over-refusal, not failed.
5. *First-use variant* for A-pattern: the pair wraps a kept use of a template; the moved declaration is another use
   that was the first.

Checked against history: round 3 (floating-point state, namespace visibility, attribute arguments, `weak`,
`redefine_extname`) differs in IR; round 4 (`diagnostic ignored` over a SFINAE test, include depth, builtin line)
and M1-M3, L1-L7 differ in constants, symbols or exports. O1 is found by the order variant (swap `D` with its
neighbour). The unit-scale run takes a fixed seed and a few hundred (`D`, pair) samples; the soak runs the corpus.

## 8. Not verified
- No LLVM-size measurement was made for this note. The costs in §7.1 are estimates.
- The `order` fields were listed, not audited. `lambda_mangle` in particular (closure numbering) may reach names
  that kept code can observe through `typeid` or `__PRETTY_FUNCTION__`.
- The preprocessor's state record was not read field by field; §2.7 assumes it has an exhaustive classification
  like `sema_fields!`.
- A-pattern was probed for pack, floating-point state and visibility only. `clang attribute`, `clang section` and
  `ms_struct` at a displaced first instantiation were not run.
- Whether the debug assertion of §2.5 fires in code that reads ambient state and then discards it is unknown; that
  is why round 5 only counts.
- S-static: clang's marks were inferred from behaviour (D1 and a designated-initializer probe under
  `-pedantic-errors`, where both compilers pick the same overload), not read from clang's tables. The row starts by
  generating the table from them.
- `generic_sel.rs` and the `va_arg` error bit were read, not probed.
- Reflection queries other than `members_of` and `source_location_of` were not probed (`enumerators_of`,
  `bases_of`, `annotations_of`, `display_string_of`).
- Header units and partitions under A-chain were not probed; M1-M3 are a single interface unit.
- Questions for the client: (1) note kind `Column` and the per-file `KeptLineShift` aggregate; (2) notes count
  changed values only, or every use as today; (3) function-name strings of a moved function are not reported;
  (4) `DiagnosticStateMismatch` as a refusal until the refinement.
