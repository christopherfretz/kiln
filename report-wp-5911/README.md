# libstdc++ 13 headers in the GNU dialect (WP-5911)

What kiln does with every header of libstdc++ 13 at `-std=gnu++23 -fPIC`, alone and in programs that use it. x86-64.
These are tables (2), (3) and (4) of WP-5911 and the scripts that made them. Table (1), the predefined macros, is a test in the pull request.

| file | content |
|---|---|
| `headers-installed.md` | (2) each header alone, gnu++23 and c++23, libstdc++ 13.3 as Debian installs it |
| `programs-installed.md` | (2) 164 programs that use the headers: compiled, linked, run, output compared |
| `headers-glibc-2.28.md` | (3) each header alone, gnu++23 and c++23, a vendor toolset layout: libstdc++ 13 of a GCC toolchain under a sysroot with glibc 2.28 headers |
| `programs-glibc-2.28.md` | (3) the same 164 programs in that layout, `-c` only |
| `standing-checks.md` | (4) which standing checks run in the GNU dialect, and a proposal for what becomes a gate |
| `headers.py`, `table.py` | make the header tables |
| `programs.py` | makes the program tables |

## Result
**Programs that use the headers, gnu++23 `-fPIC`: kiln passes all 164 at both levels**, linked and run with the installed library, and compiled in the vendor layout with glibc 2.28 headers.
The 164 programs include all 113 headers directly in the library's directory and 40 of the 42 in `experimental/`. clang rejects 19 of them on the installed library, because it has no extended floating-point types (16 programs) or rejects the header itself (`<experimental/socket>`, `<tr2/dynamic_bitset>`).
In the vendor layout it rejects 3 more, which name `_Float32` or `_Float128`: these are built into kiln and g++, and clang has them only from the C library's headers.

**Each header alone: the answers are the same in both layouts, and the same in gnu++23 and c++23.** Of 340 headers outside the library's internal directories:

| | number | headers |
|---|---|---|
| kiln accepts, g++ accepts | 280 | all 113 at the top, all 42 of `experimental/`, 125 others. clang rejects 3 of these: `<experimental/net>`, `<experimental/socket>`, `<tr2/dynamic_bitset>` |
| kiln rejects, g++ accepts | 21 | clang rejects the same. 20 in `parallel/`: they include `omp.h`, which g++ keeps in a directory of its own (WP-6089). `<decimal/decimal>`: needs decimal floating point, which clang does not have |
| all five reject | 39 | parts of other headers that do not compile alone |

No header is accepted by clang and rejected by kiln, at either level.

## Compilers
kiln: release build of main `69eb598d4` at `-fclang-compat=22` and `19`; WP-5911 changes no compiler code. The programs are those of WP-5911 at `c4cf13a13`.
clang++-22, clang++-19 and g++ 13.3.0 of Debian. No run has `-w`. Every run is one file with an address limit of 8 GiB; a timeout or a killed run would show as `missing` or "without an answer".

## What is not measured
- **Nothing was linked or run in the vendor layout.** An old glibc at run time is not measured, and neither is that toolchain's own g++: the g++ column there is the installed g++ 13.3 on the same header directories.
- g++ accepts these headers when each is included alone, but none of the 164 programs includes them directly: 29 in `parallel/`, 29 of the C headers in `tr1/` (`<tr1/cctype>` and so on), 11 in `debug/`, 6 in `backward/` (`<backward/hash_map>`, `<backward/strstream>`, ...), 8 in `ext/`, `<tr2/type_traits>`, `<decimal/decimal>`, `<experimental/contract>` and `<experimental/simd>`.
  `<experimental/simd>` is the one with a known kiln defect: kiln accepts the header and rejects programs that use it (WP-5928).
- A program uses a part of its header, not all of it.
- `-O2`, aarch64, PCH and modules of these headers.
- The internal headers (`bits/`, `pstl/`, `*.tcc`) are not in the tables; no program is meant to include them.

## Repeat
```
headers.py --kiln <kiln++> --work <dir> --out inst.jsonl --lib-flag=--gcc-install-dir=<lib/gcc/x86_64-linux-gnu/13> \
  --include <include/c++/13> --include <target directory of include/c++/13>
table.py inst.jsonl
programs.py <checkout> --kiln <kiln++> --work <dir> --out prog.jsonl --run --lib-flag=--gcc-install-dir=<lib/gcc/x86_64-linux-gnu/13>
programs.py <checkout> --table prog.jsonl
```
For a toolchain under a sysroot: `--lib-flag=--sysroot=<sysroot> --lib-flag=--gcc-toolchain=<toolchain>`, `--compile-only` for the programs, and for g++
one `--gxx-include` for each of its directories, in this order: the C++ headers, their target directory, `backward`, the compiler's own `include`, the sysroot's `usr/include`.

## The programs under the sanitizers
g++ 13.3, each program with its own `//@ args` line plus the options in the first column, linked and run. "Clean" = exit status 0 and the expected output.

| build | clean | not clean |
|---|---|---|
| plain | 164 | |
| `-fsanitize=address,undefined -fno-sanitize-recover=all` | 164 | |
| `-D_GLIBCXX_DEBUG` | 163 | `cxxabi.cpp` prints `std::__debug::vector` where it prints `std::vector` otherwise |
| both together | 162 | `cxxabi.cpp` as above. `pbds.cpp`: `ext/pb_ds/detail/pat_trie_/erase_fn_imps.hpp:164:31: runtime error: downcast of address`. The fault is inside pb_ds: its `clear_imp()`, called by the trie's destructor, casts a leaf after the leaf's destructor. The program stays as it is |
