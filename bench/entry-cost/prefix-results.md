# Prefix images: recorded results

The counts behind `docs/design/prefix-image-entry.md` (M1-M5, `kiln-entry-cost prefix-run`, WP-5448).

- **Date:** 2026-12-18/19. **Commit:** `414580290` (the WP-5446 bench harness on main `4b1053ef5`) plus this harness;
  no library change.
- **Build:** `cargo build --release -p kiln_entry_cost` (the workspace's `release` profile).
- **Host:** shared aarch64 Linux machine with other agents' containers running. 1-minute load average 2.90 at the start
  of the run and 1.16 at the end.
- **Status:** a *counts run* (`--counts`): every unit was parsed, one process at a time, without waiting for a quiet host.
  The keys, counts and token shares hold. The wall times and time shares are provisional until a run in a quiet window
  replaces them.
- **Inputs:** 226 compile commands of LLVM 19.1.7, `lib/Support` (151) and `lib/IR` (75), from the LLVM build
  (`-std=c++17`, LLVM's flags, `-o`/`-c` dropped, `-fsyntax-only` added), against GCC 14's libstdc++. Single edits: a leaf
  (`llvm/IR/FMF.h`), a mid fan-in header (`llvm/Support/Error.h`), the hubs `llvm/ADT/StringRef.h` and
  `llvm/Support/Compiler.h`, and an IR hub (`llvm/IR/Value.h`). Mass edit: every file under `include/llvm/{Support,ADT,IR}` and
  `lib/{Support,IR}` that opens `namespace llvm` (479 files). The command list is local and not in the repository.
- **Method:** each unit runs in its own process (`prefix-one`) and takes these parses through the library entry:
  1. the unit;
  2. its block alone;
  3. each k-prefix, with the preprocessing record (Full) and the lookup log;
  4. the block, with the token table and the written references.

  The tables are computed from those records (`prefix-report`). Edits are simulated by changing the edited files'
  content hashes. Every approximation is labelled where it is used.

**Counts run: the timings and time shares below were not taken in quiet windows; only the counts hold.**

## M1: the leading include block

- commands: 226 with a record (0 without: -), 223 with a block; the block ends at: code 186, directive 40; commands with errors in the unit or the block: 0

min / p25 / median / p75 / max over the commands with a block:

| measure | spread |
|---|---|
| include lines in the block | 1 / 3 / 5 / 11 / 81 |
| block bytes | 25 / 574 / 703 / 968 / 5524 B |
| files the block reads | 1 / 276 / 302 / 358 / 453 |
| KiB the block reads | 2 / 3621 / 4034 / 4937 / 7020 |
| unit parse | 3 / 215 / 334 / 502 / 1428 ms |
| block parse | 1 / 201 / 298 / 478 / 1007 ms |
| block time / unit time | 2.4 / 86.3 / 94.5 / 98.3 / 142.1% |
| block tokens / unit tokens | 0.3 / 98.5 / 99.6 / 99.9 / 100.0% |

Total over the commands with a block: block time 91.3% of unit time (81.4 s of 89.2 s), block tokens 96.7% of unit tokens.

## M2: keys of the whole block

- Strict: 223 distinct keys over 223 commands; commands per key -> keys: 1 -> 223
- Relaxed: 223 distinct keys over 223 commands; commands per key -> keys: 1 -> 223
- by component: 4 flag sets (strict), 3 (relaxed); 4 search lists; 3 predefines; 223 block texts; 222 lookup logs with the list; 222 file lists (paths and contents); prefixes naming the main file: 0; reading the time: 0

## M3: shorter shared prefixes

T(k) is the block's time scaled by the k-prefix's share of the recording parses' time (an approximation: those parses record, the block's does not). Served: the share of the total block time the k-prefix images shared by >= N commands would replace. The no-text key leaves the block's own text out (its comments and line numbers; the include lines still count through the lookups): the key an image with remapped main-file locations would need.

| k | commands with >= k includes | distinct keys (strict) | (relaxed) | (relaxed, no block text: largest group) | largest group (strict) | served >= 2 | >= 5 | >= 20 |
|---|---|---|---|---|---|---|---|---|
| 1 | 223 | 222 | 222 | 213 (5) | 2 | 0.0% | 0.0% | 0.0% |
| 2 | 204 | 204 | 204 | 202 (3) | 1 | 0.0% | 0.0% | 0.0% |
| 3 | 173 | 173 | 173 | 172 (2) | 1 | 0.0% | 0.0% | 0.0% |
| 4 | 150 | 150 | 150 | 150 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 5 | 124 | 124 | 124 | 124 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 6 | 108 | 108 | 108 | 108 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 7 | 92 | 92 | 92 | 92 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 8 | 81 | 81 | 81 | 81 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 9 | 65 | 65 | 65 | 65 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 10 | 58 | 58 | 58 | 58 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 11 | 56 | 56 | 56 | 56 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 12 | 52 | 52 | 52 | 52 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 13 | 48 | 48 | 48 | 48 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 14 | 44 | 44 | 44 | 44 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 15 | 37 | 37 | 37 | 37 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 16 | 33 | 33 | 33 | 33 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 17 | 31 | 31 | 31 | 31 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 18 | 28 | 28 | 28 | 28 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 19 | 24 | 24 | 24 | 24 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 20 | 22 | 22 | 22 | 22 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 21 | 20 | 20 | 20 | 20 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 22 | 17 | 17 | 17 | 17 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 23 | 17 | 17 | 17 | 17 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 24 | 14 | 14 | 14 | 14 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 25 | 13 | 13 | 13 | 13 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 26 | 13 | 13 | 13 | 13 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 27 | 13 | 13 | 13 | 13 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 28 | 11 | 11 | 11 | 11 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 29 | 10 | 10 | 10 | 10 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 30 | 10 | 10 | 10 | 10 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 31 | 8 | 8 | 8 | 8 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 32 | 7 | 7 | 7 | 7 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 33 | 7 | 7 | 7 | 7 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 34 | 7 | 7 | 7 | 7 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 35 | 7 | 7 | 7 | 7 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 36 | 7 | 7 | 7 | 7 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 37 | 6 | 6 | 6 | 6 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 38 | 6 | 6 | 6 | 6 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 39 | 6 | 6 | 6 | 6 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 40 | 6 | 6 | 6 | 6 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 41 | 5 | 5 | 5 | 5 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 42 | 4 | 4 | 4 | 4 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 43 | 4 | 4 | 4 | 4 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 44 | 4 | 4 | 4 | 4 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 45 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 46 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 47 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 48 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 49 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 50 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 51 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 52 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 53 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 54 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 55 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 56 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 57 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 58 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 59 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 60 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 61 | 3 | 3 | 3 | 3 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 62 | 2 | 2 | 2 | 2 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 63 | 2 | 2 | 2 | 2 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 64 | 2 | 2 | 2 | 2 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 65 | 2 | 2 | 2 | 2 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 66 | 2 | 2 | 2 | 2 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 67 | 2 | 2 | 2 | 2 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 68 | 2 | 2 | 2 | 2 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 69 | 2 | 2 | 2 | 2 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 70 | 2 | 2 | 2 | 2 (1) | 1 | 0.0% | 0.0% | 0.0% |
| 71 | 2 | 2 | 2 | 2 (1) | 1 | 0.0% | 0.0% | 0.0% |

Per command, the longest prefix shared with at least N commands (strict key):

| N | commands with one | images | mean k chosen / mean n | served |
|---|---|---|---|---|
| 2 | 2 | 1 | 1.0 / 1.5 | 0.0% |
| 5 | 0 | 0 | 0.0 / 0.0 | 0.0% |
| 20 | 0 | 0 | 0.0 / 0.0 | 0.0% |

## M4: per-header contexts

- headers read: 775; with one context: 277 (header flags: relaxed flags without -D/-U), 180 (strict: all flags, the search list and the predefines)

Share of the blocks' tokens (and of their time, by that share: an approximation) inside the outermost inclusion of a header that passes:

| headers that | tokens | time (approx.) |
|---|---|---|
| have one context (header flags) | 23.5% | 21.7% |
| have one context (strict) | 20.0% | 18.2% |
| have at most 2 contexts (header flags) | 42.7% | 40.3% |
| have at most 5 contexts (header flags) | 60.9% | 58.5% |
| have one context and no reference out of the subtree | 18.9% | 17.1% |

Sharing across commands (header flags): 99164 inclusions, 6009 distinct (header, context) images. Served: the blocks' tokens inside the outermost inclusions whose image at least N commands have (the image holds the inclusion's subtree; time by the token share, an approximation).

| N | images | inclusions served (outermost) | tokens | time (approx.) |
|---|---|---|---|---|
| 2 | 1412 | 8299 | 87.5% | 86.7% |
| 5 | 934 | 13121 | 77.9% | 76.6% |
| 20 | 544 | 18702 | 62.7% | 60.9% |
| 100 | 177 | 31171 | 16.3% | 15.4% |

The 40 headers read by the most commands (subtree share: the tokens of its inclusions' subtrees over all blocks' tokens):

| header | commands | inclusions | subtree share | contexts (header flags) | (strict) | self-contained contexts |
|---|---|---|---|---|---|---|
| stddef.h | 220 | 2680 | 0.0% | 35 | 55 | 35 |
| __stddef_size_t.h | 220 | 2478 | 0.0% | 4 | 8 | 4 |
| __stddef_null.h | 219 | 1643 | 0.0% | 4 | 8 | 4 |
| aarch64-linux-gnu/bits/long-double.h | 219 | 635 | 0.0% | 2 | 4 | 2 |
| aarch64-linux-gnu/bits/timesize.h | 219 | 436 | 0.0% | 2 | 4 | 2 |
| aarch64-linux-gnu/bits/wordsize.h | 219 | 1449 | 0.0% | 2 | 4 | 2 |
| aarch64-linux-gnu/gnu/stubs-lp64.h | 219 | 219 | 0.0% | 2 | 4 | 2 |
| aarch64-linux-gnu/gnu/stubs.h | 219 | 219 | 0.0% | 2 | 4 | 2 |
| aarch64-linux-gnu/sys/cdefs.h | 219 | 219 | 0.0% | 2 | 4 | 2 |
| features-time64.h | 219 | 219 | 0.0% | 2 | 4 | 2 |
| features.h | 219 | 219 | 0.0% | 2 | 4 | 2 |
| stdc-predef.h | 219 | 219 | 0.0% | 2 | 4 | 2 |
| __stddef_wchar_t.h | 218 | 1039 | 0.0% | 3 | 6 | 3 |
| aarch64-linux-gnu/bits/types.h | 217 | 217 | 0.1% | 2 | 4 | 2 |
| __stddef_max_align_t.h | 217 | 217 | 0.0% | 2 | 4 | 2 |
| aarch64-linux-gnu/bits/stdint-intn.h | 217 | 217 | 0.0% | 2 | 4 | 0 |
| __stddef_ptrdiff_t.h | 217 | 629 | 0.0% | 4 | 8 | 4 |
| __stddef_header_macro.h | 217 | 217 | 0.0% | 2 | 4 | 2 |
| __stddef_offsetof.h | 217 | 629 | 0.0% | 4 | 8 | 4 |
| aarch64-linux-gnu/bits/libc-header-start.h | 217 | 1209 | 0.0% | 13 | 22 | 13 |
| aarch64-linux-gnu/bits/time64.h | 217 | 217 | 0.0% | 2 | 4 | 2 |
| aarch64-linux-gnu/bits/typesizes.h | 217 | 217 | 0.0% | 2 | 4 | 2 |
| aarch64-linux-gnu/bits/types/locale_t.h | 215 | 215 | 0.0% | 2 | 4 | 2 |
| aarch64-linux-gnu/bits/types/__locale_t.h | 215 | 215 | 0.0% | 2 | 4 | 2 |
| llvm/Config/llvm-config.h | 214 | 214 | 0.0% | 2 | 4 | 2 |
| aarch64-linux-gnu/bits/endian.h | 212 | 212 | 0.0% | 2 | 3 | 2 |
| aarch64-linux-gnu/bits/endianness.h | 212 | 212 | 0.0% | 2 | 3 | 2 |
| aarch64-linux-gnu/bits/wchar.h | 212 | 212 | 0.0% | 2 | 4 | 2 |
| endian.h | 211 | 211 | 0.1% | 3 | 5 | 0 |
| aarch64-linux-gnu/bits/byteswap.h | 211 | 211 | 0.1% | 2 | 3 | 0 |
| aarch64-linux-gnu/bits/uintn-identity.h | 211 | 211 | 0.0% | 2 | 3 | 0 |
| aarch64-linux-gnu/bits/pthreadtypes.h | 210 | 210 | 0.1% | 2 | 3 | 2 |
| aarch64-linux-gnu/bits/thread-shared-types.h | 210 | 210 | 0.0% | 2 | 3 | 2 |
| aarch64-linux-gnu/bits/struct_rwlock.h | 210 | 210 | 0.0% | 2 | 3 | 2 |
| aarch64-linux-gnu/bits/struct_mutex.h | 210 | 210 | 0.0% | 2 | 3 | 0 |
| aarch64-linux-gnu/bits/types/__sigset_t.h | 210 | 210 | 0.0% | 2 | 3 | 2 |
| aarch64-linux-gnu/bits/atomic_wide_counter.h | 210 | 210 | 0.0% | 2 | 3 | 2 |
| aarch64-linux-gnu/bits/types/struct_timespec.h | 210 | 210 | 0.0% | 3 | 5 | 0 |
| aarch64-linux-gnu/bits/types/struct_timeval.h | 210 | 210 | 0.0% | 2 | 3 | 0 |
| __stddef_nullptr_t.h | 210 | 612 | 0.0% | 2 | 4 | 2 |

The 15 headers with the most contexts (header flags):

| header | commands | contexts | subtree share |
|---|---|---|---|
| c++/14/bits/version.h | 209 | 633 | 0.0% |
| c++/14/cstring | 200 | 104 | 0.8% |
| llvm/ADT/Hashing.h | 175 | 78 | 17.1% |
| llvm/ADT/ArrayRef.h | 170 | 72 | 31.9% |
| llvm/Support/Error.h | 95 | 68 | 3.2% |
| llvm/ADT/SmallVector.h | 193 | 57 | 29.8% |
| llvm/ADT/STLExtras.h | 172 | 54 | 7.9% |
| llvm/ADT/DenseMap.h | 91 | 53 | 5.8% |
| llvm/IR/Function.h | 64 | 52 | 3.8% |
| c++/14/string | 202 | 48 | 15.1% |
| c++/14/iterator | 198 | 47 | 13.0% |
| c++/14/bits/basic_string.h | 202 | 47 | 6.8% |
| c++/14/bits/streambuf_iterator.h | 198 | 46 | 11.9% |
| llvm/ADT/StringRef.h | 189 | 46 | 7.8% |
| c++/14/streambuf | 198 | 45 | 11.4% |

Contexts per header (header flags; 21 = more than 20) -> headers: 1 -> 277, 2 -> 178, 3 -> 60, 4 -> 30, 5 -> 21, 6 -> 17, 7 -> 9, 8 -> 10, 9 -> 11, 10 -> 10, 11 -> 15, 12 -> 7, 13 -> 7, 14 -> 5, 15 -> 7, 16 -> 3, 17 -> 4, 18 -> 6, 19 -> 4, 20 -> 10, 21 -> 84

## M5: edits

Units: (A) the whole block, strict key; (B) per command the longest prefix shared with >= 2 commands (the whole block when none), strict key; (C) a (header, context) image per inclusion, header flags, a definition read from outside counting as changed when its file is. An image to rebuild is a key of the edited tree that the unedited tree does not have; its cost is its tokens (A, B: the prefix's; C: the header's own).

| edited header | commands reading it | A: commands whose key changes | A: images to rebuild | B: images to rebuild | C: images to rebuild |
|---|---|---|---|---|---|
| llvm/IR/FMF.h | 54 | 54 | 54 (37.1% of the tokens) | 54 (37.1% of the tokens) | 146 (8.1% of the tokens) |
| llvm/Support/Error.h | 95 | 95 | 95 (55.0% of the tokens) | 95 (55.0% of the tokens) | 226 (11.0% of the tokens) |
| llvm/ADT/StringRef.h | 189 | 189 | 189 (95.9% of the tokens) | 189 (95.9% of the tokens) | 301 (5.1% of the tokens) |
| llvm/Support/Compiler.h | 209 | 209 | 209 (99.1% of the tokens) | 208 (99.1% of the tokens) | 1971 (56.9% of the tokens) |
| llvm/IR/Value.h | 65 | 65 | 65 (42.9% of the tokens) | 65 (42.9% of the tokens) | 229 (5.7% of the tokens) |

Mass edit: 479 files edited together, 339 of them read by some block.

| unit | keys unedited | keys edited | shared by both trees | their share of the unedited images' tokens |
|---|---|---|---|---|
| A whole block | 223 | 223 | 11 | 0.1% |
| B longest shared prefix | 222 | 222 | 10 | 0.1% |
| C per header | 6009 | 6009 | 3243 | 36.2% |
| C per header, definitions by text | 4368 | 4368 | 2483 | 38.6% |

A round that reverts K of the edited files: images neither the edited nor the unedited tree has (rebuilds), with their share of the edited tree's tokens.

| K | picked | A | B | C |
|---|---|---|---|---|
| 1 | highest fan-in (fan-in 196) | 196 (98.4% of the tokens) | 196 (98.4% of the tokens) | 322 (6.9% of the tokens) |
| 1 | median fan-in (fan-in 5) | 5 (3.7% of the tokens) | 5 (3.7% of the tokens) | 2 (0.0% of the tokens) |
| 5 | highest fan-in (fan-in 196, 194, 194, 193, 193) | 198 (98.8% of the tokens) | 198 (98.8% of the tokens) | 499 (10.5% of the tokens) |
| 5 | median fan-in (fan-in 5, 5, 5, 5, 5) | 20 (12.7% of the tokens) | 20 (12.7% of the tokens) | 10 (0.0% of the tokens) |
| 20 | highest fan-in (fan-in 196..118) | 199 (98.6% of the tokens) | 199 (98.6% of the tokens) | 1435 (41.4% of the tokens) |
| 20 | median fan-in (fan-in 6..4) | 64 (38.1% of the tokens) | 64 (38.1% of the tokens) | 80 (1.7% of the tokens) |

Per-header images (C) by key, counted in work: the own tokens of the images a round must build, each distinct image once, over the own tokens of all inclusions of that round (the work without images). Pp: the preprocessor context (a definition read from outside changes with its file). Self-contained: Pp, but an inclusion with a written reference out of its subtree is never shared (an approximation of the semantic context: it misses failed lookups and the like). Closed: Pp plus the contents of every file entered before the inclusion (any edit before it changes the key). Round 0: the unedited tree from an empty store. Round 1: the edited tree, the store holding round 0's images. A revert round: K edited files reverted, the store holding rounds 0 and 1.

| key | images round 0 | work round 0 | images round 1 | work round 1 | revert 1 (top) | revert 5 (top) | revert 20 (top) | revert 1 (median) | revert 5 (median) | revert 20 (median) |
|---|---|---|---|---|---|---|---|---|---|---|
| Pp | 6009 | 19.1% | 6009 | 12.2% | 1.3% | 2.0% | 7.9% | 0.0% | 0.0% | 0.3% |
| Self-contained | 43995 | 94.2% | 43995 | 94.0% | 93.9% | 93.9% | 93.9% | 93.5% | 93.5% | 93.6% |
| Closed | 95699 | 96.8% | 95699 | 96.5% | 76.8% | 88.0% | 90.2% | 0.8% | 3.7% | 14.3% |

Snapshot chain (D), counted in work as above: each command keeps snapshots of its own parse, and a round resumes from the last snapshot before the first file whose content differs from a stored round's (the main file's include lines are taken as unedited). Nothing is shared across commands. Top-level: a snapshot after each include line of the main file. Every boundary: one at every inclusion's entry, an inclusion still open at the resume point counted whole. Round 0: no snapshot. Round 1: round 0's. A revert round: rounds 0 and 1's.

| snapshots at | per command with a block (mean) | work round 0 | work round 1 | revert 1 (top) | revert 5 (top) | revert 20 (top) | revert 1 (median) | revert 5 (median) | revert 20 (median) |
|---|---|---|---|---|---|---|---|---|---|
| top-level include lines | 5.0 | 100.0% | 99.9% | 92.1% | 95.4% | 93.7% | 0.8% | 3.7% | 18.7% |
| every inclusion boundary | 444.7 | 100.0% | 99.7% | 79.7% | 90.7% | 92.7% | 0.8% | 3.7% | 14.3% |

