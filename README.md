# keys-ceiling.py: check the keys-sweep list on a host that is not aarch64

`keys-sweep-per-test.txt` has only an `[aarch64]` section. On another architecture the sweep prints "not checked" and passes, so a missing line shows only in CI's arm lanes.

1. Build `xtask` and `kiln++` in the worktree of the branch (`xtask` has its worktree compiled in; one from another tree checks that tree).
2. `KILN_GCC=<g++ 16> python3 keys-ceiling.py WORKTREE WORKTREE_TARGET/debug/xtask KILN++ [BASE]` (BASE: default `git merge-base origin/main HEAD`).
3. `0 problems` is a pass. `MISSING LINE`: add the printed count to `[aarch64]`, sorted. `FAILS UNDER THE SWEEP`: an internal check stops the test; that is a fault, not a list entry.

Limits: counts are measured on the host, not on aarch64, so a test whose rows depend on the target can still differ. Only `.cpp` / `.cppm` tests that the branch adds or changes are run; a source change that raises the count of an old test is not seen (run the whole sweep for that). Changed `Inputs/` headers alone do not select a test. Compile-fail tests are never swept, and PCH tests may print no count; both are listed as "not swept". For a test that includes libc++ headers, pass a `kiln++` wrapper that uses the libc++ 19 headers, as CI does.
