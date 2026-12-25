# Tools for implementers (not for merging)

Set `KILN_BUILD` to a directory on a fast disk outside every checkout; everything else follows from it (`env.sh`).

| script | what it does | when |
|---|---|---|
| `toolchain-trees.sh` | makes `$KILN_BUILD/gcc16` (GCC 16.1 of the official image) and `$KILN_BUILD/llvm22cxx19` (LLVM 22 tools with the libc++ 19 headers), as in CI | once |
| `checked-build.sh WORKTREE OUT` | an optimized `kiln++` with debug assertions and overflow checks; 5 to 10 times faster in suites than a dev build | for suites and grids, not for costs |
| `kiln-cxx19.sh` | `kiln++` with CI's libc++ 19 headers, for `cargo xtask test --compiler` | every run at level 22 |
| `format-check.sh [WORKTREE]` | a stored field or diagnostic id without a new format number | before every head |
| `keys-ceiling.py WORKTREE XTASK KILN++` | new tests without their line in `keys-sweep-per-test.txt`; x86_64 does not check that list, CI's arm lanes do | before every head |
| `arm-ceiling.sh WORKTREE XTASK KILN++` | the same counts for the target aarch64, on x86_64 | if that list changes |
| `extents.sh WORKTREE XTASK KILN++` | expression extents of the new tests | before every head |
| `stored-dumps.sh WORKTREE XTASK KILN++ [--outside]` | every test that stores a written-reference dump, at 22 and 19 | if a dump can change, and after every merge |
| `other-char.sh WORKTREE KILN++ XTASK LOGS` | the new tests for aarch64 and with `-funsigned-char`, in each module kind | before landing |
| `census-diff.sh XTASK MAIN-KILN++ KILN++` | the written-reference census, main against the head | if keys or dumps change |
| `stale-files.sh OLD-KILN++ NEW-KILN++ m.cppm use.cpp ...` | a PCH, a module and an image of the older compiler, read by the newer | if a stored value changes |
| `grid.py DIR HEAD-KILN++ BASE-KILN++` | one program per run against clang and g++, at 22 and 19 | while you work |
| `mutants.sh NAMES COMMAND...` | all mutants from one build, through an environment switch | after the head, if asked for |
| `corpus-noanswer.py ROOT < rows` | which files of a corpus comparison compared nothing | with every corpus comparison |
| `test-cmp.py A.log B.log` | the tests of two `cargo test` logs, by name and result | if you run tests in parallel yourself |
| `layer.sh new, move, size, order` | the merge commits of a landing stack (first parent = the package's reviewed head, second = the layer below), their size for the reviewer, and a check of the parents' order | landing |
| `pr-body.sh NUMBER COPY NEW` | replaces a PR's text only if nobody changed it since your copy | PR text |

`XTASK` must be built in the worktree that it checks: its root is compiled in. A copied compiler must be named `kiln++`, and it reads
`resource/` of the checkout it was built in (`KILN_RESOURCE_DIR` overrides that).
A `kiln++` that you start yourself needs `-fclang-compat=19` for level 19; `KILN_ORACLE=19` works for `xtask test` only.
