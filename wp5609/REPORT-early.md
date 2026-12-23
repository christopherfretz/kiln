WP-5609 step 1, EARLY PARTIAL: W1 and W2, the last commit before the tooling work against main

Scope. Two builds: B0 = 4bfd999da6 (2026-11-22, version 1.3.0) and B2 = main 15068a2d8 (version 1.4.0, 492 first-parent
merges and 5,659 commits later). Both: `cargo build --release --bin kiln`, rustc 1.95.0, same profile (thin LTO, 4 codegen
units), same x86_64 host, clean trees. B0 builds with today's toolchain. Each build finds its own resource headers (checked).
Not in this partial: B1 (v1.4.0; built, not measured), W3, W4, wall time, -ftime-trace, structure sizes, bisections, and
any split into eager / on-request / inherent.

NOT WALL TIME. The host is busy, so the time metric is user-mode instructions of the whole process tree
(`perf stat -e instructions:u`). It does not show cache misses, page faults or kernel time. Expect the wall-time change to
differ from it in either direction.

Workloads. No tooling flag anywhere. Default level (22) and, beside it, -fclang-compat=19.
- W1: main's bench corpus, the same 66 files and flags for both builds (frontend 20, oven 29, overload 4, reflect 10, pp 3).
  B0's own bench list lacks two of them, frontend/member-call-chain and frontend/using-virtual-lattice; B0 compiles both.
  bench/pch is NOT run.
- W2: `#include <bits/stdc++.h>` (libstdc++ 14.2) and main's 17-header libc++ umbrella list (libc++ 22.1.8 headers, at both
  levels), at C++17/20/23, `-fsyntax-only` and `-S -emit-llvm -O0`.
- The reflect entries need <meta>; I used the headers of Debian's libstdc++ 16.2.0, not GCC 16.1.
Every compile exited 0 with both builds. Instructions are medians of 5 runs.

1. ONE LINE
Main executes 14% more instructions than B0 on the libstdc++ unit and 26-27% more on the libc++ unit; accounted memory is up
3-4% on both; peak RSS is up 10-11% and 15%, and about three quarters of that RSS growth is file-backed pages (the executable's text
grew from 26.0 to 35.6 MB), not data.

2. NOISE (main against itself, 156 unit/level pairs, 5 runs a side)
- instructions: median difference 0.001%, 90th percentile 0.033%, largest 0.26%
- peak RSS: median 0.11%, 90th percentile 1.1%, largest 2.2% (from the 5-run set; the RSS figures of section 5 are a
  separate 3-run set whose own noise I did not measure)
- accounted memory and Oven counters: identical in every pair
So any instruction change above 0.3% and any accounted-memory change at all is real.

3. INSTRUCTIONS, B0 -> B2 (change of the group's sum; level 22, then level 19)
W2
- libstdc++ syntax: +14.2%; +15.0%   (C++17 5,512M -> 6,271M; C++20 8,440M -> 9,644M; C++23 9,281M -> 10,619M)
- libstdc++ emit:   +14.2%; +14.9%
- libc++ syntax:    +26.6%; +26.1%   (C++17 2,955M -> 3,747M; C++20 3,812M -> 4,855M; C++23 3,397M -> 4,269M)
- libc++ emit:      +26.0%; +25.5%
W1
- overload: +24.0%; +23.9%   (ctors +34.4%, calls +30.2%, less-10k +23.4%, arrow-chain +5.6%)
- reflect:  +14.4%; +14.2%   (s9 +29.0%, s8 +20.8%, s10 +20.7%, the other seven +9% to +15%)
- pp:       +8.2%; +8.2%     (headers +9.4%, xmacro +8.3%, repetition +6.0%)
- frontend: +7.6%; +7.6% over 18 entries (geometric mean +14.2%); worst templates_wide +45.9%, reflection-mangle +44.0%,
  templates-wide-g +30.1%, simd-generate +25.1%
- oven:     +2.3%; +2.4%     (geometric mean +3.7%; entries that include library headers +4% to +15% except
  string-view-pairs +0.3% and string-view-find-if -8.7%; header-free ones mostly under +5%)
Faster on main:
- frontend/using-virtual-lattice 1,022,611M -> 37M and frontend/member-call-chain 14,686M -> 333M. B0 was superlinear on
  both, so I left them out of the frontend figures above; with them the group falls by 85%.
- oven/string-view-find-if -8.7% (Oven steps 14.48M -> 13.20M), oven/soa -2.3%.

4. ACCOUNTED MEMORY (-fkiln-memory-report, live bytes; level 22)
- libstdc++ syntax +3.5% (C++23 42.28 -> 43.83 MB); libc++ syntax +3.3% (C++20 17.60 -> 18.20 MB); emit +3.3% and +3.1%
- frontend +3.4%, oven +1.8%, overload +0.1%, reflect +5.9% (s1 +13.9%); pp has no memory report
- reserved bytes: libstdc++ syntax +4.1%, libc++ syntax +2.7%, reflect +5.6%
By category, libstdc++ C++23 syntax, +1,549 KB in all: templates +445 KB, stmts +329, decls +203, oven +189, types +157,
lists +156, sema +37, exprs +31, the rest under 6 each.
By category, libc++ C++20 syntax, +594 KB in all: templates +171 KB, stmts +106, oven +104, decls +80, types +61, lists +30,
exprs +27, attrs +12, the rest under 3 each.
Largest rows, libstdc++ C++23 syntax:
- stmts.end_locs, new: 40,825 entries, +327 KB
- oven.funcs: +182 KB although the entry count fell (24,091 -> 23,937), so each entry holds more
- templates.pattern_mem_inits, new: 1,531 entries, +180 KB
- templates.templ.oper_lookup, new: 13,793 entries, +124 KB; templates.templ.oper_cands, new: 10,179 entries, +81 KB
- lists.data: +125 KB; exprs.cold.end_loc: 59,708 -> 71,703 entries, +108 KB
- decls.vars: same count, +48 KB (24 -> 28 bytes an entry); exprs.nodes: 6,863 fewer nodes, -137 KB
The report covers kiln's registered tables only. In the libc++ C++20 unit anonymous RSS grew by 2.7 MB against 0.67 MB of
accounted reserved bytes, so most of that growth is in memory without a row or in the allocator. Not attributed yet.

5. PEAK RSS (level 22; separate runs without the perf wrapper, median of 3, split at the peak sample)
- libstdc++ syntax: 244.7 -> 270.9 MB summed over the three standards, +10.7%: anonymous +6.1 MB, file-backed +19.8 MB
- libc++ syntax:    176.0 -> 202.2 MB, +14.9%: anonymous +7.0 MB, file-backed +19.3 MB
- per W2 syntax unit: +8 to +9 MB, of which 6.4 to 6.7 MB file-backed and 1.6 to 2.7 MB anonymous
- frontend +8.1%, oven +26.9%, overload +15.2%, reflect +19.2%, pp +1.2%. The large percentages are small processes carrying
  the same extra file-backed pages (4 to 7 MB outside pp).
That the file-backed part is the larger executable is a reading (text 26.0 -> 35.6 MB), not a separate measurement. File-backed pages are shared between concurrent compiles, so they
cost less than their RSS figure when many run at once.

6. OVEN COUNTERS
W2 does almost no constant evaluation (libstdc++ C++23 syntax: 4,304 -> 4,250 steps). Steps are equal or slightly lower on
main in the W1 and W2 units where they differ, except +2 steps in two libc++ units. The growth is not extra evaluation.

7. FIRST LEAD ON THE CAUSE (preliminary: sampled profiles of one unit, no throwaway build yet)
- libc++ C++20 syntax: SourceManager::find_expansion went from 69M to 469M instructions, 38% of that unit's growth. In a
  call-stack sample of main, 9.5% of all samples (115 of 1,213) are under SourceManager::refresh_range_boundaries, an index of
  include, embed and macro boundaries that B0 does not have. It rescans every new macro expansion when queried. 107 of the 115
  come through has_inclusion_or_embed_in, called from next_written_in and note_partial_arg_range in Sema's written-location
  code. It runs although no
  flag was given. If a throwaway build confirms the cost, this is one localized fix.
- libstdc++ C++23: find_expansion is only 3.6% of the growth. The rest is spread over name lookup, the preprocessor's token
  loop, allocation and declaration parsing. Many functions were split or renamed since B0, so I cannot yet say how much of
  that is record work and how much is ordinary feature or conformance work.
I have NOT shown that all of the growth comes from the tooling records. The range also holds conformance fixes and features;
the bisections and skip-the-record builds are what will separate them.

8. NOT COVERED
Wall time; B1; W3; W4; bench/pch; clang 19's own libc++ headers; aarch64 (x86_64 only).
