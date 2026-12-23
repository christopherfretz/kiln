# WP-5606 state: PAUSED 2026-12-23 13:07 (lands after WP-5749). Nothing running or queued.
HEAD 12ef566ebbbe4b5cfcc54c48fa0144d858245207 on ext/wp-5606, tree clean, NOT pushed. Older notes: STATE-old.txt.
Commits on top of 050458de7: 4b2add41f = merge of WP-5584's head 5493cb8a304f341cc9468becf75b33b5fb531e55 (only source change: IMAGE_VERSION 234);
then the test fix (image really read), then the spec limit (ast.md 9.2 and 29.8). No source change after 4b2add41f.
Binary of 4b2add41f, valid for HEAD: bin/kiln-h (harness; bin/{g,f,m,gpp}/kiln++ link to it).

## Guard patch, NOT applied (ruling: WP-5749 replaces it)
guard-number-239-is-a-placeholder.patch (against 4b2add41f; also contains the test fix, so it needs a rebase onto HEAD); generator steps.py <tree> <number>.
Applied only to a copy (steps-try/), never compiled.

## What ran on which commit
- HEAD's test file: late_definition_locals 9 passed (logs/h-late.log; run on the same content just before the commit).
- 4b2add41f: harness build rc 0; stale files, 22/19, O0/O2 (stale/run.sh, logs/stale-files.txt): PCH and image written by WP-5584 give 30 for 55,
  its replayed module is right; files of main (301d44dbb: all 4 settings; 15068a2d8: same) are refused and give 55.
- 050458de7 (same source but for IMAGE_VERSION): cost, 132 programs, enum / inf / NaN sets, 286 header+Support units, IR sweeps 22/19 (logs/mrg2.out). Valid unless source changes.
  The 28 new WP-5584 programs hold (btw/run.py).
- e97119795: a first set of gates; must all run again. PR body Gates section has numbers of an even older commit.

## What is left
1. Merge what the coordinator names (WP-5749, a later WP-5584 head, or main). Check with
   git diff --stat 050458de7 HEAD -- 'crates/*/src/**'   (the pathspec needs the /** ; 'crates/*/src' alone matches NOTHING)
   If source other than the version changed: build-h.sh (rebuilds bin/kiln-h), cost and sweeps again.
2. Every gate once: final.sh > logs/final.out (cargo gates) and final-corpus.sh > logs/final-corpus.out (conformance, goldens, keys sweep, census), each with a pid file;
   needs bin/xtask current. gates6.sh LAST (patches fold.rs in the worktree, needs a clean tree).
   final.sh was never run: build-h.sh's xtask build and driver-lib step were stopped for the pause.
3. After WP-5749: rerun stale/run.sh with stale/w5584/kiln and main as writers; every row must give 55. Then replace the "older build" paragraph and table in pr-body.md.
4. pr-body.md: Gates section (one PENDING line), base commit in line 5. No host paths, no tracker ids.
Not covered on this host: aarch64 lanes and goldens.
