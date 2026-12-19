# WP-5448: prefix images for the library entry (measurement, requirements, failure modes)

A tooling client parses every translation unit several times through the library entry
(`kiln_driver::front_end::run_front_end`). The caller's numbers, per command:

- one map parse on the unedited bytes;
- judging round 1 on the fully edited tree;
- rounds 2 to 4, which differ from round 1 only in the files that hold a reverted site.

The edits arrive as an overlay. The caller's mass-edit run edited 765 files, 387 of them headers. Almost all of a parse
goes to the headers that the unit's leading `#include` lines read. This note measures what reusable images of that work
could share. It covers per-header images (C, §3-§7) and a per-command chain of prefix snapshots (D, §8). It states what
an image would have to check and carry, and for each option it names the case in which that option would give a wrong
table silently. It is not an implementation plan.

The measurements are in `bench/entry-cost/prefix-results.md` (M1-M5), over LLVM 19.1.7 `lib/Support` and `lib/IR`:
226 commands, 223 of them with a leading include block. The tool is `kiln-entry-cost prefix-run`
(`bench/entry-cost/src/prefix.rs`). Its small example and unit tests are in `bench/entry-cost/Inputs/prefix/`.

## Conclusion

No prefix-image shape pays today for the caller's pattern: one map parse, then judging rounds on an overlay that edits
hundreds of files, the later rounds differing only in reverted files. None is pursued. The reasons, shape by shape:

- **One image of the whole block, or of a shorter prefix:** nothing is shared across commands. The whole-block key gives
  223 keys for 223 commands, and from k = 2 on every k-prefix is unique (§1). Within one command, the image does not
  survive an edit to any file the block reads: the mass edit keeps 11 of 223.
- **Per-header images:**
  - The key that shares is the preprocessor-context key. With it, round 0 parses 19.1% and round 1 12.2% (§4). But it
    is unsound: a declaration or a pragma in an earlier edited file changes a later header's tables without changing
    its key, and the table comes out wrong without an error (§5, §7).
  - The sound key, the contents of everything read before the header, leaves 96.8% of round 0 and 96.5% of round 1 to
    parse.
  - Restoring any per-header image means remapping every per-unit index of every table the caller reads. No such code
    exists (§6).
- **A chain of prefix snapshots per command (D):** no remap, but round 1 still parses 99.9%, because each command's
  first include is its own edited header (§8).
  - Only the revert rounds gain: 0.8-18.7% left to parse for median-fan-in reverts, 92-95% for top-fan-in ones.
  - It would need a restore under the library entry, a resume point inside the main file, writes in the same pass, and
    the prefix's lookups, token rows and warnings carried.
  - Each command and round would store about 58-83 MB.
- **Against every shape:**
  - A restored prefix's warnings are neither shown nor counted, so R-a refuses any image whose build emitted a
    diagnostic (§6).
  - Today's snapshot checks its files on the disk, not through the overlay. That is a known hazard of the PCH path
    under an overlay, WP-5455 (§2); this note does not fix it.

What would change the answer:

- per-round changed-file lists in which the reverted files are read late in most commands, for D's revert rounds;
- a record of what a header's lookups depend on, beyond what they found, which could make a key between the two
  above sound.

The time shares in this note come from a run on a busy host. They are provisional until a run in a quiet window
replaces them; the counts and token shares hold.

## 1. The measurements in short

**The block (M1).** A main file's leading include block is its longest prefix made of blank lines, comments and
`#include`, `#include_next` and `#import` lines (`leading_block`); it is never inside a conditional. On the median
block:

- 5 include lines;
- 302 files read (4.0 MiB);
- 99.6% of the unit's tokens (96.7% over all units);
- about 91% of the unit's parse time (provisional: these timings did not come from a quiet window).

**One image of the whole block, or of a shorter prefix, shares nothing across commands (M2, M3).**

- The whole-block key gives 223 distinct keys for 223 commands, under the strict key and the relaxed one alike.
- The block's text is not the cause: with the text left out, the first include alone still gives 213 keys for 223
  commands, the largest group being 5. The cause is the files: each LLVM source file includes its own header first,
  and the blocks read 222 distinct file lists.
- From k = 2 on, every k-prefix key is unique. Images shared by ≥ 2 commands serve 0.0% of the block time at every k.

The whole-block image is therefore not pursued. It would serve only the parses of one command whose prefix is
unchanged, such as a judging round in which only the command's own main file changed.

**Per-header contexts (M4).** The tool records each entered inclusion, 99164 in all (445 per block on average), with
its *context*:

- the flags, without `-D`/`-U` and without the search and warning flags;
- every preprocessor event in the inclusion's subtree that reads something from outside the subtree:
  - an inclusion's spelling and outcome;
  - a conditional's outcome;
  - a macro read from outside, with the definition's text or "undefined";
  - an expansion of an outside macro;
  - `__COUNTER__`'s ordinal, `__INCLUDE_LEVEL__`, `__FILE__`/`__BASE_FILE__`, the time;
- the subtree's files with their contents.

The 223 blocks read 775 headers in 6009 distinct (header, context) pairs. 277 headers have one context. The blocks'
tokens inside the outermost inclusion of a header with one context are 23.5%; with at most 5 contexts, 60.9%.

If each (header, context) pair were one image, the outermost inclusions whose image is shared by at least N commands
would hold this much of the tokens (time is the token share times the block time, an approximation):

| N | 2 | 5 | 20 | 100 |
|---|---|---|---|---|
| images | 1412 | 934 | 544 | 177 |
| tokens served | 87.5% | 77.9% | 62.7% | 16.3% |
| time served | 86.7% | 76.6% | 60.9% | 15.4% |

The headers with the most contexts read their includer's macros by design: `bits/version.h` (633 contexts), `cstring`
(104). For the LLVM headers, most of the difference is which nested includes were already guarded off: `Hashing.h` has
78 contexts, `ArrayRef.h` 72, `SmallVector.h` 57, `StringRef.h` 46. An image of a subtree holds what its nested includes
contributed, so it differs with them.

**Edits (M5).** The tool simulates an edit by changing the edited files' content hashes.

- A single edit changes the whole-block key of every command that reads the file. Under the Pp key, these are the
  per-header images it rebuilds:

  | edited file | commands | whole-block tokens rebuilt | header images | their tokens |
  |---|---|---|---|---|
  | `llvm/IR/FMF.h` (a leaf) | 54 | 37.1% | 146 | 8.1% |
  | `llvm/Support/Error.h` | 95 | 55.0% | 226 | 11.0% |
  | `llvm/ADT/StringRef.h` | 189 | 95.9% | 301 | 5.1% |
  | `llvm/Support/Compiler.h` | 209 | 99.1% | 1971 | 56.9% |
  | `llvm/IR/Value.h` | 65 | 42.9% | 229 | 5.7% |

  A leaf's edit rebuilds every enclosing subtree's image too.
- `llvm/Support/Compiler.h` rebuilds the most: it is read early, and many headers read its macros.
- The mass edit (every file under `include/llvm/{Support,ADT,IR}` and `lib/{Support,IR}` that opens `namespace llvm`:
  479 files, 339 of them read by a block) keeps 11 of 223 whole-block images and 3243 of 6009 header images.
  The surviving header images hold 36.2% of the distinct images' tokens.
- Reverting the edited file with the highest fan-in (196 commands) rebuilds 196 whole-block images (98.4% of the
  tokens) against 322 header images (6.9%).

§4 refines the 36.2% and 6.9% figures.

**Build cost** is not measured. The consumer side is known: on `CommandLine.cpp` a PCH consumer takes 185 ms against
479 ms for the plain parse (`bench/entry-cost/results.md`, WP-5446).

## 2. What kiln has today

Every claim below was checked at the cited line. `FORMAT_VERSION` is 349 (`crates/kiln_driver/src/pch_snapshot.rs:515`);
`IMAGE_VERSION` is 223 (`crates/kiln_sema/src/bmi_image.rs:293`).

**No image under the library entry.**

- The entry refuses `-include-pch` after the probe (`crates/kiln_driver/src/lib.rs:1456-1459`).
- Its job path has no restore branch (`front_end.rs:1036-1057` → `syntax_cmd.rs:874-891`, `run_hooked`).
- Every call builds a fresh source manager, interner and engines (`front_end.rs:1023`, `syntax_cmd.rs:876-883`). Nothing
  survives between calls.

**The PCH snapshot** is one image of a list of `-include` headers over an empty main file. The producer appends the
header to the includes and compiles an empty stdin (`pch_snapshot.rs:2179-2216`). The consumer restores, then enters its
own main file (`pch_snapshot.rs:1836-1842`). It is a whole-prefix image, never a per-header one. What it carries:

| recording | carried | where |
|---|---|---|
| written refs | only if the producer recorded them; an empty section gives `Unrecorded::Prefix` | `crates/kiln_ast/src/written_refs_carry.rs:1544-1554, 1575-1582` |
| written-ref keys | only if the producer recorded keys; otherwise `Unrecorded::PrefixKeys` | `written_refs_carry.rs:1615-1636` |
| decl extents | carried as AST data; `decl_extents` is in the identity's `options`, so a difference refuses | `crates/kiln_ast/src/ast/snap.rs:24, 237, 272`; `args.rs:934-937` |
| pp record, Full | complete when the producer recorded Full | `crates/kiln_pp/src/record/carry.rs:351-401` |
| pp record, Structure producer and Full consumer | the prefix is not restored and the record is marked `RESTORED` | `carry.rs:379-386` |
| lookup log | not carried; the head's log only re-checks lookups | `pch_snapshot.rs:990-999, 1343-1356` |
| token table | not carried: it holds the unit's tokens after the prefix only | `front_end.rs:265-268`; `crates/kiln_parse/src/lib.rs:447-451` |
| function names, builtin literals, static-init facts, shadow tables | not carried | `pch_snapshot.rs:1848-1850, 567-569, 590-597` |

The recording flags for written refs and the pp record are not in the identity (`pch_snapshot.rs:561-563, 584-586`). A
consumer with other flags restores, and whatever it lacks is marked.

**How the snapshot validates.**

- An identity: named text components compared one by one (`pch_snapshot.rs:806-917`). The search path and the working
  directory are left out and handled by the lookup check (`pch_snapshot.rs:1501-1512`).
- A file check: size, then mtime or an FNV-1a 64 of the content (`pch_snapshot.rs:1092-1105`).
- A lookup check that repeats the lookups (`crates/kiln_pp/src/lookups.rs:398-436`). A producer miss is trusted when the
  working directory is the same or the directory is absolute (`lookups.rs:455-458`).

The snapshot never sees an overlay, a known hazard of the PCH path under an overlay (WP-5455). The file check reads
through `std::fs` (`pch_snapshot.rs:1093, 1100`), the lookup check uses `RealFs` (`pch_snapshot.rs:1342`), and restored
lazy buffers open the disk file (`crates/kiln_source/src/manager.rs:545-547, 616-618`). `Trust::Nothing`, written for replaying a log under another
overlay view, has no driver caller (`lookups.rs:802-825`).

**State carried without a per-item check.**

- `#pragma once` files, include guards and `push_macro` stacks (`crates/kiln_pp/src/snap.rs:22, 86`).
- `__COUNTER__`'s value (`snap.rs:25, 87`).
- `__DATE__`/`__TIME__` are rebuilt from the consumer's clock (`snap.rs:33`), but text the prefix already expanded keeps
  the producer's time.
- Nothing refuses a prefix that expanded `__BASE_FILE__`: `stands_in` only keeps the one-pass shortcut away from it
  (`pch_snapshot.rs:2025-2036`).

**Header units are isolated, not textual.** An import saves the importer's preprocessor state, builds the unit from the
predefines only, restores the state and applies the unit's exported macros (spec/modules.md:145-154). An `#include` of
an importable header stays textual: kiln never translates it into an import (spec/modules.md:166-169). A named module's
tables are not merged into the importer's; a client joins the interface compile's record by `file:offset`
(docs/design/wp-5043-carried-macro-records.md, "BMI: nothing new").

**Sema's ambient state** lives behind one funnel that advances an epoch on every mutation:

- `#pragma pack`, `ms_struct`;
- floating-point pragmas, visibility;
- `#pragma clang attribute`, sections, `optimize`;
- `weak`, `redefine_extname`;
- the module state.

`Sema::ambient_snapshot` gives a comparable digest of it (`crates/kiln_sema/src/ambient.rs:1-10, 94-118, 540-556`). The
preprocessing record does not see this state.

**Writes.** `bmi::write_file` writes `<path>.tmp.<pid>` and renames it, with no lock and no fsync
(`crates/kiln_pp/src/bmi.rs:858-873`). The std module cache is the one store with build-once logic: an advisory `flock`
per entry, temp files named by pid, thread and time, and pruning by renaming stamps
(`crates/kiln_driver/src/module_cache.rs:826-829, 878-1015`). Under the entry it is read-only (`module_cache.rs:247`).

## 3. The unit: what a per-header image is

A per-header image stands for **one entered inclusion of a header, with its subtree, in one context**. Restoring it must
leave the consumer exactly where the textual parse would have:

- **preprocessor state:** macros, once and guard state, `push_macro`, `__COUNTER__`;
- **Sema state:** the subtree's declarations merged into the enclosing scopes, its pending instantiations queued, the
  ambient state;
- **recordings:** the subtree's recordings merged into the unit's tables.

Kiln has no machinery for this merge. A header unit gives an isolated state, not a merged one, and the PCH snapshot
gives a whole state, not a part of one (§2).

## 4. Refining 36.2% and 6.9%

The M5 figures count distinct images weighted by their own tokens. The caller's question is the work a round must
parse, so the refinement counts *work*: the own tokens of the images a round must build, each distinct image once, over
the own tokens of all of that round's inclusions (the work without images). The rounds:

- **round 0:** the unedited tree, from an empty store;
- **round 1:** the mass-edited tree, with round 0's images in the store;
- **a revert round:** K edited files reverted, picked by highest and by median fan-in, with rounds 0 and 1 in the store.

The images are keyed three ways, because the context key is the open question (§5):

- **Pp:** the preprocessor context of §1; a definition read from outside counts as changed when its file is.
- **Self-contained:** Pp, but an inclusion that has a written reference to a declaration outside its subtree is never
  shared. This approximates a semantic context, and it misses failed lookups and the like (§5).
- **Closed:** Pp, plus the ordered contents of every file entered before the inclusion. Any edit before it changes the
  key.

| key | images, round 0 | work, round 0 | work, round 1 | revert 1 (top) | revert 5 (top) | revert 20 (top) | revert 1 (median) | revert 5 (median) | revert 20 (median) |
|---|---|---|---|---|---|---|---|---|---|
| Pp | 6009 | 19.1% | 12.2% | 1.3% | 2.0% | 7.9% | 0.0% | 0.0% | 0.3% |
| Self-contained | 43995 | 94.2% | 94.0% | 93.9% | 93.9% | 93.9% | 93.5% | 93.5% | 93.6% |
| Closed | 95699 | 96.8% | 96.5% | 76.8% | 88.0% | 90.2% | 0.8% | 3.7% | 14.3% |

The top-fan-in picks have fan-in 196 to 118; the median picks have fan-in 6 to 4. Time is the token share times the
block time. That is an approximation: tokens are not equally costly, and the end-of-unit instantiations are in no
header.

**Reading the table.**

- With the Pp key, per-header images would cut round 0's work to 19.1%: an 81% saving from sharing across commands.
  Round 1, the first edited round, would cost 12.2%, and a revert round 0-8%.
- The Pp key is not sound (§5).
- The sound key, Closed, keeps almost nothing across commands (3.2% saved in round 0). Round 1 costs 96.5% too: almost
  every inclusion follows some edited file.
- What the Closed key does save is reuse across the rounds of one command, when the reverted files are read late.
  Reverting median-fan-in files rebuilds 0.8-14.3%; reverting high-fan-in files rebuilds 77-90%.
- The Self-contained approximation sits with Closed, not with Pp. Almost every header in this corpus refers to a
  declaration outside its own subtree (`std::size_t`, `llvm::StringRef`), so a key that must cover those references
  shares almost nothing either.

The 36.2% and 6.9% of M5 are therefore Pp figures, an upper bound. Under a sound key, the mass edit leaves 3.5% of the
work reusable in round 1. Reverting the top-fan-in file rebuilds 76.8% of round 1's work, not 6.9%.

## 5. (i) What a header's context key must hold to be sound under an overlay

An overlay edit of a header E can change the parse of a header H read after it in three ways. A sound key covers all
three, plus the inputs H reads from the file system.

1. **Through the preprocessor.**
   - Every macro H's subtree reads from outside it, defined or not, with its definition's text.
   - Every builtin value it reads: `__COUNTER__`'s ordinal, `__INCLUDE_LEVEL__`, `__FILE__`, `__BASE_FILE__`, the time.
   - The outcome of each nested inclusion: entered, skipped by `#pragma once`, or skipped by a guard. Files before H set
     the guard and once state.

   The Pp key has all three. It takes them from the pp record's stage-3 reads (`PpRecord::reads`) and its inclusion
   rows.
2. **Through Sema's ambient state.** A `#pragma pack`, a floating-point pragma, a `#pragma clang attribute` or a
   visibility push in E that is still in effect at H. The pp record does not see these. The key must hold
   `ambient_snapshot()` taken at H's entry (§2). The tool does not measure this, because the entry does not expose the
   digest.
3. **Through declarations.** With no macro and no pragma involved, H's name lookup, overload resolution, ADL,
   specializations, default arguments and deduction guides can bind to a declaration in E, or change because of one:
   - E adds an overload that is a better match for a call in an inline function of H.
   - E declares a specialization that H's instantiations pick.
   - E removes a name that H found, so H finds another one or none.

   The written-reference table records what a lookup **found**. It records neither what a lookup considered and
   rejected nor where a name was **not** found. A key built from H's out-references (the Self-contained variant) misses
   "E adds a better candidate that H never saw". Kiln records no data that bounds this dependence exactly. **The only
   sound key with today's data is Closed**: the contents of every file entered before H.

**What an overlay adds.** The key's contents and lookups come from the consumer's view, not from disk:

- **Contents.** Every file in the subtree, and for Closed every file before it, is hashed as the overlay presents it.
  A `replace_with` loader produces its content only on first read (`crates/kiln_source/src/overlay.rs:343-351`). So
  every loader of a file the key names must be forced, and its output hashed, before a candidate is validated. On the
  median block that is 302 files.
- **Lookups.** Every lookup the subtree made is repeated under the overlay's view, misses included, with no producer
  trust (`Trust::Nothing`, not `ProducerMisses`), because the producer's misses were against another view. An overlay
  that creates a file where the producer missed must change the result; a `__has_include` that turns true is one such
  lookup.
- **Spelling.** `__FILE__` expands to the spelling a lookup produced, so the key holds the directory as spelled, not the
  canonical path. The example's test pins this (`-I inc1` against `-I ./inc1`).

**What follows from the rest:**

- `#include_next`: its start directory is part of the lookup.
- `push_macro` and `pop_macro` inside the subtree: they are macro reads and definitions.
- `__COUNTER__`: its starting value is the ordinal read.

A subtree that expands `__DATE__`, `__TIME__` or `__TIMESTAMP__` is never shared. None of the 226 blocks does.

## 6. (ii) Can a per-header image carry the tables the caller reads?

An image that only skips building the AST is of no use to the caller, who reads the written-reference table, its keys,
the pp record and the diagnostics. For each table:

| table | what the image must carry | what stops it today |
|---|---|---|
| written refs (spec/ast.md §18) | the subtree's rows, with sites as `(file, offset)` and entities remapped to the consumer's ids | Rows hold `DeclId`s and other per-unit ids. A row whose entity lies outside the subtree must find the consumer's same declaration, and only a sound context guarantees that one exists (§5). The snapshot avoids the problem by restoring a whole state with the same ids. |
| written-ref keys (§18.14) | the subtree's keys and their rows | A key's identity is `(kind, template, args, ...)` in `DeclId`/`ArgListId` terms (§18.14.1), all to remap. A key for a template from outside, committed in the subtree, spans the boundary. Key scopes are empty at rest (§18.14.3), so a header's end is a valid cut. |
| pp record, Full | the subtree's rows, with `DefIx`/`ExpIx` remapped and stage-3 reads of outside definitions pointed at the consumer's | The record and its fate logs are indexed per unit (`carry.rs`). |
| diagnostics | with attribution on, the full records (subject, notes, macro chains, `counts_as_error`) and the cut-short state; otherwise a refusal (R-a) | A diagnostic restored from a PCH reads `NotRecorded` for its subject (WP-5447). |
| drain parent links (R-b) | the parent link of each instantiation the subtree queued (`PendingInst { decl, poi }`, `crates/kiln_sema/src/templ/pending.rs:14`) | The queue is unit-wide and ordered: the image appends its entries, and the links are remapped like the rows. |
| token table | the subtree's token rows | No image carries them today (§2). |
| lookup log | the subtree's lookups | Only re-checked today, never carried into the consumer (§2). |

**Yes in principle; not with what exists.** Every table can be cut at a header's end: key scopes and instantiation
frames are at rest there, and for a whole prefix the snapshot's at-rest check enforces that
(`pch_snapshot.rs:19-21`). But every table is indexed per unit. A per-header image needs every index remapped on load,
and each out-reference bound to the consumer's declaration through an identity both sides compute, such as the `(file,
offset)` of the declaration's written name in a file whose content the key pins. The BMI image machinery remaps
declarations for named modules, but it keeps their tables in the interface compile and joins them by `file:offset`; it
never merges them. Merging is new work. The cheaper path, keeping a header's tables apart and joining by `(file,
offset)` as for a named module, changes the contract the caller reads: one table per unit becomes one per unit plus one
per image.

**R-a (diagnostics in the prefix).** The default is to refuse: an image is neither written nor reused if its build
produced an error, and the consumer parses that subtree in process. Today's PCH does the same for a whole prefix: a
prefix with errors gets no PCH (`pch_snapshot.rs:18-19`). "An error" is any of:

- a diagnostic whose final severity is error or fatal after the warning policy, including one promoted by `-Werror`,
  `-Werror=<group>` or a pragma, and one counted toward the error limit (`counts_as_error`);
- a diagnostic held or suppressed in the subtree that some consumer would emit as an error (a SFINAE-captured
  diagnostic is not emitted and does not count);
- a cut-short build (`UnitEnd::CutShort`, WP-5444), for any cause.

Warnings are the harder half. A consumer that restores today's snapshot neither shows nor counts the diagnostics its
prefix reported when it was built; only `-v` says how many there were (`pch_snapshot.rs:1107-1125`). A diagnostic that
is restored reads `NotRecorded` for its subject (WP-5447). So an image whose build emitted any diagnostic, a warning
included, is refused, whether attribution is on or off. The alternative is that the image carries each diagnostic's full
record and the entry emits it again in place, with attribution on as R-a asks. Without either, the caller's diagnostic
table silently lacks the prefix's warnings. How often a header's build emits a warning is unknown: the records keep the
error count, not the warnings (§11). No block of the 226 commands had an error.

**R-b (drain parent links).** With the attribution switch on, the image stores the parent link of every instantiation
its subtree queued. A chain drained after a restored image then is not `Partial` because of the image. The cost is one
link per queued entry. How many entries a header subtree queues is not exposed (§11). With the switch off the image
stores no links, and a chain through it reads `Partial`, which is what the switch's own rule says for any unlinked
drain.

## 7. Options for per-header images and their silent failures

For each option: what it reuses, what it gains on the numbers above, and **the case in which it gives a wrong table
without any error**. In every example, E is a file entered before the header H, and the overlay edits E. "Work" is the
share of the block's work a round still builds (§4).

| option | key | work, round 0 / round 1 | silent wrong table when |
|---|---|---|---|
| C1 token images | Pp | 19.1% / 12.2% of the preprocessing only | a preprocessor input escapes the key: a lookup the producer missed is trusted, and the overlay has created the file |
| C2 header units | isolated | ≥ 81.1% (at most 18.9% served) | H's call binds its own overload in isolation, while textually E's earlier one is the better match |
| C3 merged, Pp | Pp | 19.1% / 12.2% | E gains a better overload or a specialization, with no macro involved |
| C4 merged, Self-contained | Pp + no out-reference | 94.2% / 94.0% | as C3 when H's lookup found its own declaration; also ADL and pragma state |
| C5 merged, Closed | Pp + contents before | 96.8% / 96.5% | an overlay loader is hashed from disk; an out-reference is remapped by an ambiguous `(file, offset)` |
| D snapshot chain (§8) | one command's whole prefix | 100% / 99.9% (top-level points) | the overlay edits a file before the cut and the check reads the disk; the prefix's warnings are dropped |
| E in memory | any | as its key | as its key: C3's case with Pp, C5's with Closed |

**C1, preprocessed-token images.** Cache a header subtree's token stream and pp-record rows under the Pp key, and re-run
Sema on the tokens.

- The written refs, keys and diagnostics come from a real Sema run, so they are right whenever the tokens are, and the
  ambient state is live.
- Gain: the preprocessor's share of the parse only, which is unmeasured (§11). Of that share, round 0 still builds
  19.1% and round 1 12.2%, as for Pp.
- C1 is the one option for which the cheap key is enough. A token stream depends on preprocessor inputs only (§5, point
  1), and the Pp key holds them all, given the overlay rules of §5. The pp-record rows still need their indices
  remapped (§6).
- Silent failure: a preprocessor input missing from the Pp key. Example: H has `#if __has_include("probe.h")`, the
  producer missed `probe.h`, and the overlay creates it. Under producer trust the miss is not looked up again, so the
  image's tokens and its pp record keep the false branch (§5).

**C2, header-unit images.** Treat a header with one context and no out-reference as an importable header unit, isolated
as today's header units are (§2).

- Gain: at most what such headers hold, 18.9% of the tokens (17.1% of the time, an approximation).
- Silent failure: the isolation itself. A header parsed in isolation binds its names without the declarations before it.
  "No written reference out of the subtree" does not prove that the header needs none. Example: H declares `f(long)` and
  calls `f(0)` in an inline function, and E, read earlier, declares `f(int)`. Textually the call binds `f(int)`; the
  isolated unit records `f(long)`, with no out-reference and no error. An isolated unit's tables are also joined, not
  merged, and kiln deliberately does not translate `#include` into an import (spec/modules.md:166-169).

**C3, merged images under the Pp key.** Restore the subtree's full state and tables, merged, keyed by the preprocessor
context.

- Gain: round 0 costs 19.1%, round 1 12.2%, a revert round 0-8%.
- Silent failure: E edits a declaration that H's parse depends on, with no macro involved (§5, point 3). Example: the
  edit adds `void g(int)` to E, and H's inline `g(0)` bound `g(long)`. H's Pp key is unchanged, its image is reused, and
  its written ref still names `g(long)`. A second case is the ambient state of §5 point 2: an edit adds `#pragma
  pack(1)` to E, and H's layouts and records keep the old packing, unless the digest is in the key.

**C4, merged images under the Self-contained key.** As C3, but an inclusion with an out-reference is never shared.

- Gain: round 0 costs 94.2%, round 1 94.0%, revert rounds 93.5-93.9%.
- Silent failures, in each of which H's own written references stay inside its subtree:
  - the C2 example: H found its own `f(long)`, and E's edit adds the better `f(int)`;
  - ADL: E's edit adds a `swap` in an argument's namespace, while H's call bound H's own one;
  - E's edit adds a partial specialization or a deduction guide that H's instantiations would now pick;
  - a pragma state pushed in E, unless the ambient digest is in the key.

**C5, merged images under the Closed key.** As C3, with the contents of every file before H in the key.

- Gain: round 0 costs 96.8%, round 1 96.5%. A revert round costs 0.8-14.3% for median-fan-in reverts and 76.8-90.2% for
  top-fan-in ones.
- Sound for edits: any edit before H changes H's key.
- Silent failure: none from what the files hold. The remaining cases are in how the key and the merge are computed:
  - **A lazy loader is not forced.** The overlay gives E a `replace_with` loader that nothing has read yet. If the key
    hashes E from disk, it matches the unedited image, and H's tables come from the unedited E.
  - **A lookup is repeated with producer trust:** C1's `probe.h` example, inside H's subtree.
  - **An out-reference is remapped by an ambiguous identity.** One macro expansion declares two entities, such as a
    macro that defines a pair of overloads, so both written names sit at the expansion's `(file, offset)`. A row that
    named the second can be bound to the first.
  - **State that no file holds** (a command-line `-include`, `-D`, `-fpack-struct`) is not a case: it is in the flags
    and the predefines, which are in the key.

**E, in-memory images.** An image kept inside one process helps nothing here. The caller runs one process per job, and
each `run_front_end` call builds its state afresh (§2). D would help only if the caller ran a command's map and judging
parses in one long-lived process and the entry kept state between calls. Neither is true today. An in-memory image
fails silently exactly as its key does: C3's case under the Pp key, C5's under the Closed key. An overlay changed
between two calls reaches it only through that key.

## 8. D: a chain of prefix snapshots per command

The Closed key says "everything read before this point is unchanged". A snapshot of one command's own state at an
include boundary gives exactly that, with no remap: the image *is* the unit's state, with the unit's ids. Each command
keeps a chain of snapshots taken during a parse. A later round resumes from the last snapshot before the first file
whose content differs, and parses the rest. Nothing is shared across commands.

**Work still to parse** (report-only, from the counts records, the rounds of §4; `prefix-results.md`, "Snapshot chain"):

| snapshots at | per command with a block (mean) | round 0 | round 1 | revert 1 (top) | revert 5 (top) | revert 20 (top) | revert 1 (median) | revert 5 (median) | revert 20 (median) |
|---|---|---|---|---|---|---|---|---|---|
| top-level include lines of the main file | 5.0 | 100% | 99.9% | 92.1% | 95.4% | 93.7% | 0.8% | 3.7% | 18.7% |
| every inclusion boundary | 444.7 | 100% | 99.7% | 79.7% | 90.7% | 92.7% | 0.8% | 3.7% | 14.3% |
| per-header images, Closed key (§4) | - | 96.8% | 96.5% | 76.8% | 88.0% | 90.2% | 0.8% | 3.7% | 14.3% |

- **Round 1 gains nothing.** Under the mass edit, almost every command's first top-level include reads an edited file:
  its own header is under `include/llvm`.
- **The revert rounds are where D pays.** A chain from round 1 serves rounds 2 to 4, which differ from round 1 only in
  the reverted files. Reverting median-fan-in files leaves 0.8-18.7% to parse; reverting top-fan-in files leaves
  92-95%.
- **Top-level points are the honest D.** Today's snapshot can only be taken where a main file ends, so its points are
  the top-level include lines (below). The every-boundary row matches the Closed key wherever no image is shared
  across commands. It is a bound that no existing machinery reaches: a point inside a header is inside the parser's
  call stack.
- **The main file is taken as unedited before the cut.** This holds when the edits are past the block.

**(1) Does today's snapshot, taken mid-block, carry what the caller reads?** A prefix that ends at a top-level include
line is what WP-5446's `cli-pch` row built: a header holding the unit's first include lines, compiled to a PCH with the
unit's flags. The consumer is the CLI; the library entry refuses `-include-pch` (§2). Table by table:

| table | carried by a snapshot | missing |
|---|---|---|
| written-ref rows | yes, if the producer recorded them | otherwise marked `Unrecorded::Prefix` |
| written-ref keys | yes, if the producer recorded keys | otherwise marked `Unrecorded::PrefixKeys` |
| decl extents | yes; the option is in the identity, so a difference refuses | nothing |
| pp record | yes, if the producer recorded Full | a Structure producer gives a `RESTORED` record |
| lookups (`record_lookups`) | no: not enabled for PCH-producer prefixes (spec/driver.md:2377-2378) | the prefix's lookups and observed directives, unmarked |
| token table | no: it holds the tokens after the prefix (`front_end.rs:265-268`) | the prefix's tokens, documented but not marked per call |
| diagnostics | errors: a prefix with errors gets no PCH (`pch_snapshot.rs:18-19`) | warnings: neither shown nor counted again (§6), unmarked |
| cut-short state (WP-5444) | a prefix that is cut short has errors, so it gets no PCH | nothing |
| drain parent links (R-b) | the pending queue is snapshotted as data (`crates/kiln_sema/src/templ/mod.rs:846`) | the links, until WP-5447 stores them in snapshotted state |

The recording flags are not in the identity (§2), so a producer with fewer recordings restores into a consumer that
wants more. Rows and keys are then marked as unrecorded; lookups, tokens and warnings are not. To meet R-a and R-b, a
chain must:

- record everything the caller's richest parse records, and put the recording options in its key;
- refuse a point whose prefix emitted any diagnostic (§6);
- carry WP-5447's links. A new field in a snapshotted struct is carried unless it is marked `#[snap(skip)]`, with a
  `FORMAT_VERSION` bump. With the switch off, a chain through the prefix reads `Partial`, as for any unlinked drain.

A point whose state is not at rest gets no snapshot (`pch_snapshot.rs:19-21`). The chain then resumes from an earlier
point, which costs time, not correctness.

Missing machinery:

- a restore under the library entry;
- a resume point inside the real main file, so the entry continues after include line j instead of re-reading the
  include lines and relying on guards to skip them;
- a snapshot written in the same pass at each point. Today's producer, unless its single pass stands in, compiles the
  prefix a second time over an empty main file (`pch_snapshot.rs:7-17`).

**(2) The validation key.** It must cover everything that can make the state at the cut differ:

- the command: today's identity components (`pch_snapshot.rs:806-917`), plus the recording options;
- the contents of every file read before the cut, read through the overlay, with every lazy loader forced (§5);
- the main file's bytes before the cut;
- every lookup before the cut, repeated under the overlay with `Trust::Nothing` (§5);
- the overlay's own state (its entries and the paths it hides or creates), which the repeated lookups cover;
- this build's format and schema.

Today's file check meets none of the overlay rows. It reads size and mtime, or a hash, from the disk (§2), so a header
the overlay edits still passes.

**(3) Disk and write cost per snapshot.** WP-5446 timed the consumer, not the producer: its PCHs were built unmeasured.
Its files are still on disk:

- **Size of a whole-block PCH:** 14.2-21.1 MB plain (median 15.6) and 17.9-25.5 MB with written references (median
  19.4), over the seven units.
- **Size of a chain**, if size is proportional to the prefix's tokens (an assumption): one command's chain adds up to
  4.3 whole-block PCHs on average (median 3.0, max 30.4). That is about 58-83 MB per command and round with written
  references (median and mean). Keys, the Full pp record and decl extents add to that by an unmeasured amount.
- **Restore gain:** with the block restored from a PCH (`cli-pch`), the CLI parses a unit 51-76% faster than with the
  same block as `-include` (`cli-include`).
- **Write cost:** not measured. With today's second-pass producer, each point would cost
  a further parse of its prefix: about 4.3 block parses per command and round. Three revert rounds can save at most
  3. An in-pass write costs the encode only, which `KILN_SNAP_TIMING` prints.

**D's silent failures:**

- **The overlay is invisible to today's file check** (WP-5455). E is edited before the cut, the check reads the
  unchanged disk file, the snapshot restores, and every table after the cut is built on the old E.
- **A lazy loader is not forced:** as C5.
- **A miss is trusted:** C1's `probe.h` example.
- **The prefix's warnings are dropped** from the diagnostic table, with no mark.
- **The lookups and token rows of the prefix are absent**, with no per-call mark.
- **An edit inside the main file's include lines** goes unseen when the key hashes only the included files.

## 9. On disk: build-once, storage, eviction

Requirements, whatever the key:

- **Lookup, not just a key.** A key holding the files a subtree read cannot be computed before the subtree is parsed, so
  the lookup is two-level, as the snapshot's is:
  1. a head key the consumer can compute at the `#include`: the resolved path, the flags, the outside macro reads, the
     ambient digest, and for Closed the contents before;
  2. under it, candidates, each validated by its file contents (through the overlay) and its repeated lookups. The first
     valid candidate is used.
- **Build-once under concurrent processes.** A process that misses takes an advisory `flock` on the candidate's lock
  file, with the stale-inode re-check of the std module cache (`module_cache.rs:878-976`). It writes to a temp file
  named by pid, thread and time and renames it (`module_cache.rs:999-1015`). A process that finds the lock held parses
  in process and does not wait. Readers open final names only, so they see a whole image or none. A checksum checked on
  load catches a torn file, so no fsync is needed. `bmi::write_file`'s pid-only temp name (`bmi.rs:858-873`) must not be
  reused: two threads of one process would share it.
- **Storage.** The store holds one image per distinct key in use: 6009 per tree for the Pp key on this corpus, 95699
  for Closed. Each round's edited images are new. The size of one per-header image is not measured; a whole-block PCH is
  14-21 MB (§8).
- **Eviction.** Images are immutable and content-addressed: an edit makes new keys and never rewrites an image. A
  round's edited images are shared within the round but never with the unedited tree, so they are garbage when the
  round ends. Beyond that, a size cap, then least recently used by a stamp touched on use, pruned by renaming the stamp
  first (`module_cache.rs:826-829`).
- **No stale image.** Each input of §5 is either in the head key or re-checked against the consumer's view before a
  restore. An image whose format or schema is not this build's is refused, as a snapshot is
  (`pch_snapshot.rs:1437-1441`).

## 10. The caller's reading, against the counts

*"Sharing across commands matters more than across parses of one command."*

- For a whole-block image there is nothing across commands (M2: one command per key).
- For per-header images it holds only under the Pp key, which is unsound: 81% of round 0's work shared.
- Under the sound Closed key it is reversed. Across commands, 3.2% of round 0's work is saved. Across the rounds of one
  command, a revert of median-fan-in files saves 86-99% of round 1's work.
- D, which shares nothing across commands, does the same in the revert rounds: top-level snapshots leave 0.8-18.7% to
  parse for median-fan-in reverts.

*"Per-header or shared-shorter-prefix units survive edits better than one whole-block image."*

- Shared shorter prefixes share nothing to begin with (M3).
- Per-header images survive edits better only under the Pp key: 36.2% of the images' tokens against 0.1% for whole
  blocks, and 6.9% against 98.4% for the top revert.
- Under the Closed key, round 1 reuses 3.5% of the work. Reverting a top-fan-in file rebuilds 76.8% of round 1's work,
  against 98.4% of the tokens for whole blocks.
- The units survive better only to the degree that the key ignores what an edit before them can change.

## 11. Unknowns

- The build cost of one image, and so the break-even reuse count (not measured: the package ends without it). For D:
  the size with keys, the Full pp record and decl extents, and the encode time of one in-pass snapshot.
- The preprocessor's share of a parse, which is C1's whole gain.
- A key between Self-contained and Closed: the contents of the files that hold the declarations a subtree's written refs
  name. It needs per-reference target files, which the records do not keep, and a re-run. It would still not be sound
  (§5, point 3).
- How many header builds emit a warning, and so how much R-a's attribution rule refuses.
- How many pending instantiations a header subtree queues, and so R-b's size.
- What it costs to force and hash the overlay's loaders, for the caller's 765-entry overlay.
- What it costs to remap the tables on load: no existing code does it for part of a unit.
- How far tokens are a fair cost measure for time (all time shares are approximations).
- The caller's per-round changed-file lists, which will replace the mass-edit model with exact groups.
