WP-5609 step 1, Part 1: what the tooling-record work costs a compile that passes no tooling flag

This report replaces the early partial. It holds no wall time: the host was busy, so wall time and the -ftime-trace splits are
Part 2 (section 7). One reading of the early partial was wrong and is corrected in section 3, item 9.

BUILDS AND METRICS
- B0 = 4bfd999da6 (v1.3.0, 2026-11-22, the last commit before the work). B1 = v1.4.0, 49cf57d129 (2026-12-02).
  B2 = main 15068a2d8 (2026-12-22). All `cargo build --release --bin kiln`, rustc 1.95.0, x86_64 Linux. aarch64 is not covered.
- "Instructions" = user-mode instructions of the whole process tree (`perf stat -e instructions:u`). NOT time: cache misses,
  page faults, locked operations and kernel work do not show in it.
- "Live" = kiln's own accounted memory (-fkiln-memory-report). "RSS" = peak resident memory.
- "Throwaway build" = B2 plus switches read from the environment, each of which skips one piece of work. With no switch set it
  matches B2 within 0.07% on every group (overload -0.38%), so a switch's effect is measured against the same binary.
- "Output check" = 9,368 conformance files (all but those under written_refs and module directories, and a few with flags my
  script does not handle) compiled to IR with and without the switch, comparing exit code, IR and diagnostics. Five of
  them differ from one run to the next with no switch at all, and are ignored.

1. ONE LINE, B0 -> B1 -> B2 (instructions; level 22, level 19 is within 1 point in every class)
Main executes 14% more instructions on libstdc++ code, 26% more on libc++ code and 15% more on LLVM's own sources than before
the work; nearly all of it arrived AFTER v1.4.0; accounted memory is up 3-5% and most of that arrived BEFORE v1.4.0.
- W2 all-headers, libstdc++ 14.2:  +0.6%, then +13.5%, total +14.2% (emit: total +14.2%)
- W2 all-headers, libc++ 22.1.8:   +0.5%, then +26.1%, total +26.6% (emit: +26.0%)
- W2 all-headers, libc++ 19 headers, level 19: +0.4%, then +23.1%, total +23.6% (emit: +23.2%)
- W3 libcxx-slice, 48 tests:       +1.5%, then +23.9%, total +25.8%
- W4 LLVM 19.1.7 lib/Support, 20 files: -fsyntax-only +1.2%, then +13.9%, total +15.3%; -O2 -c total +8.5%
- W1 frontend, 18 entries:         +1.0%, then +6.6%, total +7.6%
- W1 oven:                         -0.4%, then +2.7%, total +2.3%
- W1 overload:                     +0.3%, then +23.6%, total +24.0%
- W1 reflect, GCC 16.1 headers:    +2.6%, then +11.5%, total +14.4%
- W1 pp:                           +2.4%, then +5.7%, total +8.2%
- W1 pch: writing a PCH +17.7%; a unit that loads one +29.7%, worst a unit that loads the libc++ PCH and adds nothing: +90%
  (1,042M -> 1,982M); the same headers without a PCH +18.2%
Memory, B0 -> B1 -> B2
- live: libstdc++ syntax +3.0%, then +0.5%; libc++ syntax +2.7%, then +0.7%; slice +3.9%, then +0.7%; LLVM syntax +2.3%, then
  +0.5%; reflect +5.8%, then +0.2%; frontend +2.4%, then +1.0%; overload +0.1% in all
- RSS, total: libstdc++ syntax +10.7%, libc++ syntax +14.9%, slice +16.4%, LLVM syntax +17.1%, LLVM -O2 -c +0.7%, reflect
  +20.1%, oven +26.9%, overload +15.2%, frontend +8.1%, pch +10% to +11%. About 3/4 of it is file-backed: see section 3, item 7.
Faster on main: frontend/using-virtual-lattice (1,022,611M -> 37M) and frontend/member-call-chain (14,686M -> 333M). Both were
superlinear in B0, both were fixed before v1.4.0, and they are left out of the frontend line. oven/string-view-find-if -8.7%.

2. NOISE (B2 against itself, 156 unit/level pairs)
- instructions: median 0.001%, 90th percentile 0.033%, largest 0.26%
- RSS: median 0.11%, largest 2.2%
- live bytes and Oven counters: identical
A switch's effect below about 0.05% on a group is noise.

3. THE LARGEST COSTS
Time (instructions):
 1. The macro scan behind the written-location search. Asking "is there an #include or #embed between these two places?" first
    brings an index up to date over EVERY macro expansion of the unit, to fill two lists that only the tooling's declaration
    extents read (SourceManager::refresh_range_boundaries). CONFIRMED by a throwaway build that updates only the #include/#embed
    part: libc++ all-headers -9.0% syntax, -8.5% emit; slice -7.3%; LLVM syntax -0.5%; libstdc++ -0.8%; oven -0.65%; reflect -0.2%;
    libc++ PCH load -43% (1,982M -> 1,124M, which is 91% of that unit's growth). Output check: no file changed.
    In shares of the growth since B0: 43% on libc++, 35% on the slice, 6% on libstdc++, 4% on LLVM.
    History: WP-3875 (2026-12-01, just after v1.4.0) added the scan. It cost ordinary compiles nothing until merges 69-90
    (2026-12-04 to 12-06), where libc++ C++20 jumps by 15.0% of its v1.4.0 figure and libstdc++ by 2.9%. Which merge of those 22 did it was
    not bisected further (the builds were queueing ahead of other work); by reading, WP-4456 (merge 76) calls the check from the
    search and WP-4657's batch (merge 87) removed the "only when recording" test in front of it.
 2. "Is class D derived from B?" asked while ranking overloads. The question now always goes through the class-completion path and
    a full search of the bases, even when D is complete and has no base. CONFIRMED by a throwaway build that answers at
    once when D is complete: ctors -20.5%, calls -18.4%, less-10k -12.7%; the overload group -13.7%, 72% of its growth; libstdc++
    and LLVM syntax -0.2%. Output check: no file changed.
    CONFIRMED by bisection to one merge, 168 (052ca6c48, 2026-12-10): ctors +26.4%, calls +20.3%, less-10k +15.8% of
    their v1.4.0 figures in that merge alone; by blame the function came with WP-5056.
    This is a CONFORMANCE fix (instantiate the class tested as derived, as clang does), not a record. The merge carries
    record work too, but the time is in the new test.
 3. The written-location search itself (which occurrence of a dependent name is being instantiated). Switch "use the nearest
    recorded place, no scoped search": templates_wide -7.6%, templates-wide-g -5.2%, frontend group -0.6%, libc++ -0.5%, libstdc++
    -0.3%. It is NOT removable: see section 4, inherent.
 4. Declaration-type spans, which bound that search: templates_wide -6.0%, templates-wide-g -4.3%, frontend group -0.3%,
    libc++/libstdc++ -0.1%. Same remark. (3 and 4 overlap; do not add them.)
 5. frontend/templates_wide, +46%, does not come from one merge: +8%, +11%, +12%, +6% and +2.5% of the v1.4.0 figure in five successive ranges
    from 2026-12-02 to 12-11. By sampled profile about a quarter is that kiln now defines implicit special members there
    (20,100 more nodes; conformance). By switch, another quarter is item 3. The rest is not separated.
 6. The remaining growth on libstdc++ (about 88% of it) and LLVM code (about 90%). No single cause: by sampled profile it is
    spread over the shared name-lookup walk, entering and leaving an instantiation, the scope index and the constrained-placeholder check.
    Per range of merges, libstdc++ C++23 in % of v1.4.0: 1-45 +1.6, 46-68 +1.6, 69-90 +2.9, 91-135 +1.7, 136-167 +2.9, 168-180 +1.3,
    181-359 +1.6. Conformance and record work share these merges and these functions: NOT SEPARATED.
Memory:
 7. The executable. Its code grew from 26.0 to 35.6 MB, and resident code in a libc++ unit from 14.7 to 20.9 MB (read from the
    process's page map). Of those 6.2 MB, 1.8 MB is code of the record modules that a compile with no tooling flag
    does not need: 0.15 MB resident in B0, 1.97 MB in main. They are resident because the kernel maps pages around each one touched.
    The other 4.4 MB is growth of shared code, not separated. These pages are shared between concurrent compiles.
 8. stmts.end_locs, the written end of every statement: 326,600 bytes on libstdc++ C++23 (0.75% of live, 21% of its growth),
    105,520 on libc++ C++20 (0.6%, 18%). CONFIRMED by a build that skips it. Time: nothing measurable (0.02-0.04%).
 9. CORRECTION. The rows pattern_mem_inits, oper_lookup and oper_cands (386 KB together on libstdc++) are not new costs. B0 had the
    same tables in hash maps its memory report did not count (by reading; WP-2021 and WP-3026 moved them into counted tables). Every
    instantiation reads them. So the true growth of live memory is up to 386 KB smaller than the figures in section 1.
10. decls.vars: 24 -> 28 bytes an entry (+48 KB, 0.1%), for a local-variable index that only the dump code reads (by reading).
Node sizes: expression 20, statement 16, declaration 28, type 8, attribute 16, function 24, record 40, field 12, parameter 12 bytes:
all unchanged from B0. Changed: variable 24 -> 28 (after v1.4.0), Oven function 64 -> 72 (before v1.4.0; not attributed).
The per-reference record (28 bytes) is not allocated without a flag. Record counts for the libstdc++ C++23 unit, B0 -> main:
expressions 387,737 -> 380,874, statements 72,911 -> 73,043, declarations 167,872 -> 168,260, types 245,560 -> 248,301, statement ends
0 -> 40,825, friend forms 0 -> 786. libc++ C++20: 141,098 -> 140,039, 23,549 -> 23,582, 69,514 -> 69,647, 91,036 -> 92,116, 0 -> 13,190,
0 -> 202.
Third-largest single regression, frontend/reflection-mangle +44%: 28.5 of the points come from merges 136-167 (2026-12-08 to 12-10).
By sampled profile the new time is in flushing pending deleted functions, last reworked by WP-4895 (merge 139), which is inside that
range. NOT confirmed: the one change I tried there saved nothing.

4. EAGER / ON-REQUEST / INHERENT
All the switches for record-related work together (9 of them): libc++ syntax -10.0%, slice -8.3%, libstdc++ syntax -1.4%, LLVM syntax
-1.2%, frontend -0.8%, reflect -0.7%, oven -0.75%, overload and pp 0. As shares of the growth since B0: 47%, 40%, 11%, 9%,
11%, 6%, 34%, 0 and 0. So on libc++ just under half of the slowdown is record-related, and on libstdc++ and LLVM code about a
tenth. That is a LOWER bound for the influence of the work: shared code rewritten for the records' sake is not in it.

EAGER: paid although nobody asked, and no ordinary output changes without it
- Macro scan for cross-file macros. 9.0% of libc++ syntax, 0.8% of libstdc++, 43% of a libc++ PCH load. Reader of the two lists:
  declaration extents (kiln_ast decl_extents). If lazy: nothing breaks; the extents already ask through their own function.
- Statement ends (WP-3702). 0.75% of live memory, no time. Readers: statement extents and one requalification query, both tooling.
  If kept only on request: a PCH or module written without the request would lack them for a tooling client that loads it later
  (by reading, not tried).
- Extra end-of-scope bookkeeping of the written-location search, and the carry of locations for rebuilt qualifiers. 0.04% and 0.1%.
- Three small tables, decl_qualifier, friend_spec_locs, member_overload: 41 KB on libstdc++ (0.09% of live), 10 KB on libc++.
  The compiler does not need them (output check: no change). Readers: tooling queries. Same PCH question as statement ends.
- Local-variable index: 48 KB on libstdc++ (0.1%). By reading, not by a build.
- Record code resident in every process: 1.8 MB of a 67 MB peak on libc++. Measured as resident; what a reordering would save is NOT.

ON REQUEST: already behind a flag, close to free when off
- The per-reference rows, substitution keys, selection places, attempt collection, lookup marks, class-read notes, completion links
  and the preprocessing record all test a flag and return. ESTIMATE from sampled profiles, not a build: all these tests together
  are about 1% of a libstdc++ compile or less. They have no rows in the memory report.

INHERENT: the compiler itself needs it, though part of it came with the record work
- The written-location search (0.3-0.6%) and the spans that bound it (0.1-0.3%), and the scopes around written expressions
  (0.1%). Without them 13 conformance files report an error at the wrong place (13, 1 and 4 files per switch; some shared).
  Needed only when a diagnostic is printed, so it could be computed late.
- Written alias types: read by reflection; without them 3 reflection tests fail to compile. No measurable time, 68 KB on libstdc++.
- friend_bindings (377 files change, most stop compiling), using_shadows (139), shadow_using (3), unresolved_found (1), trait_rhs_loc (2 messages move):
  58 KB on libstdc++ plus 50 KB for trait_rhs_loc. The first four are ordinary semantic data despite the tooling-like names.
- Item 2 of section 3 (derived-from test): conformance, inherent in what it answers, not in what it costs.
NOT TESTED by a switch: friend_forms and written_ns (48 KB on libstdc++).

5. PROPOSED PACKAGES, largest saving first
 A. Split the macro-boundary index: the #include/#embed list and the cross-file-macro lists get separate cursors, the second filled only
    when the extents ask. Saves 9% on libc++ all-headers, 7% on the slice, 43% on a libc++ PCH load, 0.5% on LLVM, 0.8% on libstdc++, nothing on overload and pp. Risk low: 40 lines, no
    output changed. Held by: the pch/lcx load entry and the slice, once package C exists.
 B. Fast path in the derived-from test: a complete class is not re-completed, and one without bases answers at once. Saves
    13-20% on overload/{ctors,calls,less-10k}, 0.2% on ordinary code. Risk low to medium: the completion call also links records when
    substitution keys are on, so that mode must keep it; my output check did not include the written_refs tests. Held by: the overload entries.
 C. An instruction budget in the bench. Nothing in place could have caught this growth: the baselines of overload, pp, pch,
    reflect and oven were last recorded on 2026-11-21 and frontend on 2026-11-24, and no CI lane compares against them
    (the only bench run in CI is the profile-guided build's). `instructions:u` is stable to 0.3% on a loaded host, so a CI lane could hold a
    1% limit where a wall-time limit cannot. Saves nothing itself; without it A and B can be lost again. Cost: CI runners must allow
    `perf_event_open`; I have not checked that they do.
 D. Compute the written location only when a diagnostic needs it. Saves at most 0.3-0.5% on headers, about 8% on templates_wide. Risk
    medium: the places come from state that must still exist when the message is printed.
 E. Statement ends and the three small tables on request, or an explicit decision to keep them. Saves 0.8% of live memory. Risk medium: PCH and
    module contents. Needs a ruling on whether a PCH must serve tooling when it was not built for it.
 F. Group the record modules' code in the executable. Saves at most 1.8 MB resident per process. ESTIMATE, no build tried.
 G. Follow-up measurement for the remaining 88% on libstdc++: profile-led work on name lookup and instantiation entry. No saving
    claimed; no single cause is known.
A and B together, measured in one build (with a third switch that has no effect of its own): libc++ syntax -9.0%, overload -13.7%,
libstdc++ syntax -0.9%, LLVM syntax -0.7%. So A and B leave most of the libstdc++ and LLVM growth in place.

6. NOT MEASURED, AND WHY
- Wall time and the -ftime-trace splits: Part 2.
- How the rest of the growth divides between conformance fixes, features and record work: merges carry several packages
  each and they change the same functions. Not separated.
- bench/pch replay variants (-fno-kiln-pch-snapshot). RSS at level 19 except with the libc++ 19 headers.
- The growth of anonymous memory outside kiln's own tables (libc++ C++20: 2.7 MB against 0.67 MB of accounted reserve). Not attributed.
- Atomic reference counts on macro definitions (WP-4975 made the preprocessing record shareable between threads) and other locked operations: one
  instruction each here, so only wall time can show their cost.
- The output check skipped the written_refs and module tests.

7. PART 2, READY TO RUN
- `part2.sh` takes all three cargo lanes, waits up to 5 minutes for the load to fall below 2 (else it stops and says so), then runs
  one compiler at a time with the builds interleaved and rotated, 5 kept runs after a warm-up, and records load and token count.
- `part2.sh --core`: W1, W2, W4 syntax and PCH loads at level 22, with B0, B1, B2 and package A's switch on the header units: about
  17 minutes. `part2.sh` alone: everything, both levels, W3 and objects: about 62 minutes. Both estimates come from user times
  taken on a loaded host. Add a few minutes for the traces (3 runs each of B0, B1, B2 on the three slowest W2 units and the slowest
  of W1 and W4). A small smoke run of the script passed; its timings were discarded.

WORKLOADS
- W1: main's bench files for all builds (18+2 frontend, 29 oven, 4 overload, 10 reflect, 3 pp, 5 pch cases; member-call-chain and
  using-virtual-lattice are not in B0's own list but B0 compiles them). Reflect was run on Debian's libstdc++ 16.2.0 headers and then
  on GCC 16.1's, all three builds; both give +14.4%.
- W2: `#include <bits/stdc++.h>` and main's 17-header libc++ list, C++17/20/23, -fsyntax-only and -S -emit-llvm -O0.
- W3: bench/libcxx-slice/slice.list, tests of llvm-project ca7933e47d (22.1.8), the slice's own flags.
- W4: 20 files of LLVM 19.1.7 lib/Support (Debian source package llvm-toolchain-19 19.1.7).
- Every compile reported here exited 0. Instructions are medians of 3 or 5 runs (switches: 1 run); RSS medians of 3.
