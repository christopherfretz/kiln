# (4) Standing checks and the GNU dialect (WP-5911)

State: the branch of WP-5911 (base: main `69eb598d4`). "Each PR" = the jobs of `ci.yml`.

| check | dialects it runs | a run in the GNU dialect | when |
|---|---|---|---|
| conformance corpus | c++26 unless a test says otherwise | 49 of 10,597 tests name a `gnu++` dialect, 21 of them gnu++23. On main: 31 and 3 | each PR |
| written-reference tests of the corpus | the same | 2 tests, gnu++20 | each PR |
| `predefines_match_clang_except_intended_classes` | on main c++17/20/23/26. Now also gnu++17/20/23/26, `-fPIC`, x86-64 and aarch64 | **yes, new** | each PR |
| `extended_float_predefines_have_gcc_13_values` | c++17/20/23 and gnu++17/20/23, levels 19 and 22, both targets | **yes, new** | each PR |
| `tests/header-use/` (146 programs) | gnu++23 `-fPIC` | **yes, new** | `cargo xtask stress`, by hand before a release candidate |
| `xtask libstdcxx` (each header alone, `-fsyntax-only`) | c++26 by default. On main c++11 to c++26 only; now also `--std gnu++NN`, `--sysroot`, `-fPIC`, `--experimental` | **possible, new**; no scheduled run | by hand |
| `xtask libcxx` | c++26 | no | sweep |
| `xtask written-refs` and its census | c++17, c++20, c++23 | no | by hand |
| benches (front end, PCH, entry cost) | c++20, c++26 | no | by hand; some in the PGO job of the sweep; the entry-cost checksums each PR |
| `xtask clang-neg` | gnu++17 where the clang test names no standard | yes, not on library headers | by hand |
| g++.dg runner | `gnu++` for tests with a `dg-options` line | yes, not on library headers | sweep |
| open-source projects | gnu++20 and gnu++23 where the CMake project leaves extensions on | yes, with the library of the image | sweep |

Before WP-5911 no check took the libstdc++ headers one by one in the GNU dialect, and none dumped the written references of library headers in it.
The second is still so.

## Proposal: what becomes a gate

| | check | state | cost |
|---|---|---|---|
| 1 | The two tests of the predefined macros | in the PR, a gate | 3 s together |
| 2 | 18 programs `tests/conformance/*/gnu23-*.cpp` | in the PR, a gate | part of the corpus |
| 3 | `tests/header-use/` | in the PR, with the stress suites. Including a header alone does not find what a program that uses it finds: `<experimental/simd>` is accepted by every compiler in the tables beside this file, and kiln rejects programs that use it (WP-5928) | about 340 s of CPU time, the oracle's compiles included |
| 4 | One scheduled run of `xtask libstdcxx --std gnu++23 -fPIC --experimental` with libstdc++ 13, which fails when kiln rejects a header that the reference clang accepts | not done. The options are in the PR. Missing: a CI image with libstdc++ 13 (the images have 14 and 16.1), and an exit status for that case (today only a tool error fails the run) | about 150 headers, each compiled by two compilers |
| 5 | One unit with all top-level headers, with written-reference keys and the verifier, in gnu++23; it must exit 0 | not done, needs WP-5067 first: with a use of `std::unordered_map::swap` the verifier reports a misheaded link | two compiles |
