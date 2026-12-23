#!/bin/sh
# kiln++ with CI's libc++ 19 headers and module sources, for `cargo xtask test --compiler`.
# `xtask test` overrides an exported KILN_LLVM_DIR with /usr/lib/llvm-<oracle> (libc++ 22 here), so set it in the compiler.
# Binary: $KILN_CXX19_KILN, else $CARGO_TARGET_DIR/debug/kiln++ (set by scripts/kiln-env.sh).
KILN_LLVM_DIR=${TM_BUILD_DIR:?}/llvm22cxx19 exec "${KILN_CXX19_KILN:-${CARGO_TARGET_DIR:?source scripts/kiln-env.sh first}/debug/kiln++}" "$@"
