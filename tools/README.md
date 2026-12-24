# Tools for an author's checks (not for merging)

| Script | What for |
|---|---|
| `toolchain-trees.sh` | makes the two toolchains the hosted jobs use: LLVM 22 with libc++ 19, and GCC 16.1 |
| `kiln-cxx19.sh` | `kiln++` with libc++ 19 headers, for `xtask test --compiler`; `xtask test` ignores an exported `KILN_LLVM_DIR` |
| `refs-outside.sh` | tests with stored written-reference dumps outside `tests/conformance/written_refs`, at 22 and 19 |
| `keys-ceiling.py` | the changed tests against their `[aarch64]` lines of `keys-sweep-per-test.txt`; an x86_64 host checks nothing by itself |
| `census-diff.sh` | the written-reference census of every suite, main against the head |
| `stale-files.sh` | a PCH, module file and image written by main and read by the head |
| `test-par.py`, `test-cmp.py` | `cargo test` with its test programs side by side; the comparison with a serial run |
| `sweep-run.sh` | one shared limit for all self-written sweeps of a host, with a memory limit |
| `run-wait.py` | waits for a hosted run, ends at the first failed job |
