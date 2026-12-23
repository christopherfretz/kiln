# Scripts that every package uses

`TM_BUILD_DIR` must be set to the build volume; the scripts expect one worktree per package and one target directory per worktree.

- `stale-files.sh`: a PCH, a module file and a declaration image written by one build and read by another under the same path.
- `census-diff.sh`: the written-reference census of all suites, main against the head.
- `kiln-env.sh`, `cargo-lane.sh`, `cargo-lane.conf`: the environment of a build and the queue in front of cargo (lock files in /run/kiln).
- `toolchain-trees.sh`, `kiln-cxx19.sh`: the GCC 16.1 tree and LLVM 22 with libc++ 19 headers; the compiler for `xtask test` with them.
