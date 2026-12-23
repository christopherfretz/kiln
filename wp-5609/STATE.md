WP-5609 step 1: state for whoever continues (written 2026-12-23, at a handoff)

READ FIRST: $B/subagent-briefs/common.md, $B/subagent-briefs/wp-5609.md, then REPORT.md here.

STATUS
- Part 1 is FINISHED and written up in REPORT.md (complete, no placeholders). REPORT-early.md is superseded; its reading of
  pattern_mem_inits / oper_lookup / oper_cands as new costs was wrong (REPORT.md section 3 item 9).
- Part 2 (wall time, -ftime-trace) is NOT RUN. It needs a quiet window that the caller arranges.
- Nothing of mine is running. No build is half done.
- Step 1 lands no code. No push, PR, tracker call or message to other agents was made.

WORKTREES: all three clean, no uncommitted files, no stash
- $B/worktrees/wp-5609    15068a2d8 (B2), branch ext/wp-5609, no commits of its own
- $B/worktrees/wp-5609-b0 4bfd999da6 (B0), detached
- $B/worktrees/wp-5609-b1 49cf57d129 (B1), detached

BINARIES ($B/bin/<name>/kiln and kiln++, release, rustc 1.95.0)
- b0-4bfd999da, b1-49cf57d12, main-15068a2d8 (= B2; not mine: do not write there or rebuild it)
- x1-toggles = B2 + x1-toggles.patch; x2-toggles = B2 + x2-toggles.patch (x2 contains x1). Both patches apply to 15068a2d8.
- bis-<hash>: d8e87ce250 135ebde520 2f05764d66 c0208fca49 052ca6c484 ce12eb6afc f25c8a471a

SWITCHES in the toggle binaries: environment KILN_X = sum of bits; unset = same as B2
  1 macro scan only for #include/#embed (package A)      2 end-of-scope bookkeeping      4 occurrence() = nearest place
  8 carry for rebuilt qualifiers      16 stmts.end_locs    32 note_partial_arg_range     64 note_decl_type_span
  128 inclusion check answers false   256 written alias types   1024 written_expr_scope_from
  x2 only: 2048 derived_from_at fast path (package B)   4096 setting_aside_uses_outside without partition (no effect)
  1407 = all record switches (9: 1 2 4 8 16 32 64 256 1024).   KILN_XC=<ColdMap name> ignores inserts into that one table.

RESULTS (data/)
- final.txt: B0 -> B1 -> B2 per workload class (python3 final.py). hdr.jsonl, rss-hdr.jsonl: GCC 16.1 and libc++ 19 header runs.
- x.jsonl (xcmp.py), x2.jsonl (xcmp2.py), xpch.jsonl (`python3 cmp.py XC X1 data/xpch.jsonl`): switch savings.
- outcmp.json, outcmp-cold.json, outcmp-x2.json; logs/outcmp*.log: output comparison over 9,368 conformance files. Five files
  differ with no switch at all: subtract 5 from the 'diag-loc' counts.
- bis.jsonl (python3 bisview.py): bisection. rows.py, rsscmp.py, elem.py, textsz.py, respages.py: memory, sizes, executable pages.

BISECTION, all on fp-list.txt (first-parent merges, position 1..359 from B1 to B2)
- Measured: 45 d8e87ce25, 68 135ebde52, 90 f25c8a471, 135 2f05764d6, 167 c0208fca4, 168 052ca6c48, 180 ce12eb6af. 7 builds of 8.
- overload: DONE, the step is merge 168 (ctors +26.4%, calls +20.3%, less-10k +15.8% of B1).
- libc++: step is in merges 69-90 (+15.0% of B1 on C++20). Narrower is optional; the switch already proves the cause. I stopped a
  queued build of merge 76 (7b78a6365) before it began. To go on (one build left):
  `WT=wp-5609-b1 bash bis.sh 7b78a6365` in the background, then `python3 bisview.py`, then check 49cf57d129 out again in that worktree.
- reflection-mangle: +28.5% of B1 in merges 136-167, not narrowed.   templates_wide: spread over five ranges, no single step.

LEADS CONFIRMED (throwaway build)
- Macro scan in refresh_range_boundaries: libc++ syntax -9.0%, slice -7.3%, libc++ PCH load -43%, libstdc++ -0.8%, LLVM syntax -0.5%;
  no output change.
- derived_from_at (WP-5056): overload group -13.7%, ctors -20.5%; no output change. The written_refs tests were not in that check.
- stmts.end_locs: memory only, 326,600 B on libstdc++ C++23, 105,520 B on libc++ C++20.
LEADS RULED OUT
- setting_aside_uses_outside partition as the cause of reflection-mangle: no saving. The flush_pending_deleted / WP-4895 link is
  still only a sampled-profile reading.
- friend_bindings, using_shadows, shadow_using, unresolved_found as removable records: ordinary compiles need them.
- Rc -> Arc in the macro tables (WP-4975) shows nothing in instruction counts; only wall time can show it.
OPEN, said so in REPORT.md: about 88% of the libstdc++ growth and 90% of the LLVM growth is not separated by cause.

PART 2 SCRIPT: ready, not run (a small smoke run passed; its timings were thrown away)
- `bash $B/wp-5609-probes/part2.sh --core` about 17 min (102 units, 2,220 runs); without --core about 62 min (254 units, 6,170
  runs); a few minutes more for the traces. Estimates come from user times on a loaded host.
- It needs: the binaries b0, b1, main-15068a2d8 and x1-toggles above; all three cargo locks (it takes them itself, so nothing else may
  hold them); load under 2 within 5 minutes, or it gives up and says so. It checks load and cargo locks only: tests that
  others run outside cargo must be stopped by the caller first. Start it in the background.
- Output: part2/host.json, wall.jsonl, tt-*.json, host-end.json. Then compare B0/B1/B2/X1 medians against B2again as noise, and
  add wall time and the -ftime-trace split to REPORT.md sections 1-3 and 7.

AFTER STEP 1: the target dirs $B/target-wp-5609, -b0, -b1 (3 GB) and the bis-* binaries can go. Keep b0, b1 and x1-toggles until
Part 2 has run.
