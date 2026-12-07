# LLVM lib/Support census corpus

The 151 translation units of LLVM `lib/Support` used by the written-refs census
suite (`cargo xtask written-refs census --suite llvm-support`). The list is in
`tus.txt`, with paths relative to the llvm-project root.

## Source

llvm-project `llvmorg-19.1.7` (commit `cd708029e0b2869e80abe31ddb175f7c35361f90`).

## Configure

```
cmake -S llvm -B build -G "Unix Makefiles" -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_C_COMPILER=clang-19 -DCMAKE_CXX_COMPILER=clang++-19 \
  -DCMAKE_CXX_STANDARD=17 -DCMAKE_EXPORT_COMPILE_COMMANDS=ON \
  -DLLVM_ENABLE_PROJECTS=clang "-DLLVM_TARGETS_TO_BUILD=X86;AArch64" \
  -DLLVM_INCLUDE_TESTS=ON -DLLVM_INCLUDE_BENCHMARKS=OFF -DLLVM_INCLUDE_EXAMPLES=OFF \
  -DLLVM_ENABLE_ZLIB=OFF -DLLVM_ENABLE_ZSTD=OFF -DLLVM_ENABLE_LIBXML2=OFF \
  -DLLVM_ENABLE_LIBEDIT=OFF -DLLVM_ENABLE_LIBPFM=OFF
make -C build intrinsics_gen llvm_vcsrevision_h
```

Assertions are off (the default). `lib/Support` needs `build/include/llvm/Config/*`
plus the two generated targets above.

## Host and flags

- aarch64 Linux, libstdc++ from GCC 14 (`/usr/lib/gcc/aarch64-linux-gnu/14`).
- kiln runs at its default `-fclang-compat` (19); no compat flag is passed.
- Each TU's flags come from its entry in `build/compile_commands.json`. There are
  three flag sets:
  - 142 C++ TUs share one: `-std=c++17 -O3 -DNDEBUG -fno-exceptions -fno-rtti -fPIC`,
    the `-D_GNU_SOURCE` / `__STDC_*_MACROS` / `GTEST_HAS_RTTI=0` defines, and
    `-I build/lib/Support -I llvm/lib/Support -I build/include -I llvm/include`.
  - 5 regex C files (`regcomp.c`, `regerror.c`, `regexec.c`, `regfree.c`, `regstrlcpy.c`).
  - 4 BLAKE3 C files (`-DBLAKE3_NO_AVX2 -DBLAKE3_NO_AVX512 -DBLAKE3_NO_SSE2
    -DBLAKE3_NO_SSE41`, `-I llvm/lib/Support/BLAKE3`).
