# kiln 1.4.0 release measurements

Written by `cargo xtask release-gate record` (docs/RELEASING.md). The tables between the `release-gate` markers are generated from the gate's state records; text outside them is written by hand and kept.

The release gate for 1.4.0, a feature release
([../../CHANGELOG.md](../../CHANGELOG.md)), run with
`cargo xtask release-gate`: the release archive, the merge gate and the
clang 19 oracle lane, the precompiled-header release sweep, gcc.c-torture
in two modes, libc++ 22.1.8 and GCC's C++ testsuite on aarch64 and
x86_64, the x86_64 sweep, the full open-source corpus and a downstream
reflection-heavy build. The baseline is the 1.3.0 gate
([release-1.3.0.md](release-1.3.0.md)) and the counts stored with it; a
step passes when it is not below that baseline.

- Release candidate: `49015a109`, version `1.4.0`. The tag goes on the
  commit that adds these results, which changes only docs.
- Host: aarch64 Linux unless a row says x86_64 (hosted). The host is
  shared with other builds; the load at each step is in the summary.
- This is the third candidate. The first, `76435783a`, regressed the
  x86_64 g++.dg and open-source rows; the fixes landed before the second.
  The second, `500007113`, regressed `lambda-targ10` in g++.dg on x86_64
  (a lambda in an alias template used with dependent arguments got a
  dependent closure; WP-3860), and its precompiled-header sweep replayed
  13 tests added after 1.3.0 that the sweep cannot restore by design
  (WP-3870, test infrastructure). Those two changes are the only
  differences from the second candidate. Every step was run again on
  this candidate.

## Summary

<!-- release-gate:begin summary commit=49015a109 version=1.4.0 mode=release fnv64=035db23b93d0e40d -->
- Release candidate: `49015a109`, version `1.4.0`, mode `release`.
- 71 steps, run 2026-12-01 08:57 UTC to 2026-12-02 10:46 UTC; load (1-minute average at each step's start and end): 25.39-44.94, 44.94-40.28, 40.28-36.70, 36.70-35.67, 35.67-37.68, 44.94-21.85, 21.85-34.79, 34.79-31.95, 31.95-31.72, 31.72-31.35, 31.35-31.64, 31.64-31.43, 31.43-40.60, 40.60-33.95, 33.95-36.74, 36.74-34.18, 34.18-33.77, 33.77-40.62, 40.62-38.66, 38.66-42.57, 42.57-38.62, 38.62-38.16, 38.16-36.84, 36.84-45.41, 45.41-37.12, 37.12-30.34, 30.34-27.86, 27.86-38.70, 38.70-45.43, 45.43-37.03, 37.03-42.47, 42.47-31.18, 31.18-45.06, 45.06-34.53, 20.06-21.09, 38.84-36.50, 36.50-41.05, 41.05-32.00, 32.00-37.59, 22.18-18.84, 37.59-38.00, 38.00-39.70, 39.70-22.54, 22.54-22.48, 22.48-20.96, 20.96-42.31, 42.31-39.73, 39.73-38.95, 38.95-37.82, 37.82-49.57, 49.57-50.73, 50.73-48.18, 48.18-21.47, 21.47-24.74, 24.74-21.84, 21.84-42.28, 42.28-20.72, 20.72-20.11, 20.11-35.17, 35.17-19.76, 19.76-20.03, 20.03-20.09, 20.09-20.39, 20.39-20.50, 20.50-19.50, 19.50-15.33, 15.33-17.58, 13.72-13.72.

**Status: every step passed.**

The `kiln++` the steps ran is the release archive's: kiln version 1.4.0 (C++26 frontend, LLVM IR backend); kiln++ 2decdc2a2cc9e62f; PGO build, profile sha256 1a874a1e5a93e5db (44 training cases, llvm-profdata 22.1.8; 0 of kiln's functions without profile data).
<!-- release-gate:end summary -->

## RC gate: the release archive

<!-- release-gate:begin archive commit=49015a109 version=1.4.0 mode=release fnv64=fb7c2d20764de0af -->
| step | host | commit | units | counts | verdict | detail |
|---|---|---|---:|---|---|---|
| `archive` | aarch64 | `49015a109` | 2 | archives_ok=2 pgo=1 unprofiled=0 | pass | kiln version 1.4.0 (C++26 frontend, LLVM IR backend); kiln++ 2decdc2a2cc9e62f; PGO build, profile sha256 1a874a1e5a93e5db (44 training cases, llvm-profdata 22.1.8; 0 of kiln's functions without profile data) |
<!-- release-gate:end archive -->

## The merge gate, both oracle lanes

<!-- release-gate:begin merge-gate commit=49015a109 version=1.4.0 mode=release fnv64=ae93656a5d071c10 -->
| step | host | commit | units | counts | verdict | detail |
|---|---|---|---:|---|---|---|
| `merge-gate` | aarch64 | `49015a109` | 9281 | passed=9281 failed=0 lines=8 | pass | 8 corpus lines, 0 failed |
| `oracle19` | aarch64 | `49015a109` | 9117 | passed=9117 failed=0 lines=4 | pass | 4 corpus lines, 0 failed |
<!-- release-gate:end merge-gate -->

## Precompiled headers: the release sweep

<!-- release-gate:begin pch commit=49015a109 version=1.4.0 mode=release fnv64=619b8cd50fb5ee02 -->
| step | host | commit | units | counts | verdict | detail |
|---|---|---|---:|---|---|---|
| `pch-sweep` | aarch64 | `49015a109` | 4299 | libcxx_pair_tests=4299 | pass | pch-release-gate: pass |
<!-- release-gate:end pch -->

## C mode: gcc.c-torture

<!-- release-gate:begin torture commit=49015a109 version=1.4.0 mode=release fnv64=8ae25ebe2527a120 -->
| step | host | commit | units | counts | verdict | detail |
|---|---|---|---:|---|---|---|
| `torture-gnu23` | aarch64 | `49015a109` | 7572 | pass=6940 run=7572 expect_unknown=0 | pass | not below the stored baseline (1 counts) |
| `torture-gnu17` | aarch64 | `49015a109` | 7572 | pass=7100 run=7572 expect_unknown=0 | pass | not below the stored baseline (1 counts) |
<!-- release-gate:end torture -->

## libc++ 22.1.8 test suite

<!-- release-gate:begin libcxx commit=49015a109 version=1.4.0 mode=release fnv64=ef061f50699db1a0 -->
| step | host | commit | units | counts | verdict | detail |
|---|---|---|---:|---|---|---|
| `libcxx-aarch64` | aarch64 | `49015a109` | 9247 | pass=8749 fail=5 xfail=44 xpass=2 unsupported=446 killed=0 timeout=1 error=0 total=9247 | pass | not below the stored baseline (1 counts) |
| `libcxx-x86_64` | x86_64 (hosted) | `49015a109` | 9247 | pass=8750 fail=5 xfail=43 xpass=2 unsupported=446 killed=0 timeout=1 error=0 total=9247 | pass | not below the stored baseline (1 counts); kiln++: PGO build, profile sha256 aa580fec1fddf592 (44 training cases, llvm-profdata 22.1.8; 0 of kiln's functions without profile data) |
<!-- release-gate:end libcxx -->

## GCC C++ testsuite (g++.dg)

<!-- release-gate:begin gxx-dg commit=49015a109 version=1.4.0 mode=release fnv64=078ff5b1187ad233 -->
| step | host | commit | units | counts | verdict | detail |
|---|---|---|---:|---|---|---|
| `gxx-dg-aarch64` | aarch64 | `49015a109` | 56766 | pass=50499 decided=56568 run=56766 | pass | gate: 64 explained, 0 unexplained pass -> failing; 57552 cases run: pass |
| `gxx-dg-x86_64` | x86_64 (hosted) | `49015a109` | 57070 | pass=50717 decided=56870 run=57070 | pass | gate: 64 explained, 0 unexplained pass -> failing; 57749 cases run: pass; kiln++: PGO build, profile sha256 aa580fec1fddf592 (44 training cases, llvm-profdata 22.1.8; 0 of kiln's functions without profile data) |

Explained pass-to-failing cases (docs/status/gxx-dg-explained.txt): 64
- c-c++-common/attributes-enum-2.c [-std=c++20] WP-1879: 'flatten' is now a known attribute; on an enumerator it is clang 19/22's error "only applies to functions" (GCC: warning)
- c-c++-common/attributes-enum-2.c [-std=c++26] WP-1879: 'flatten' is now a known attribute; on an enumerator it is clang 19/22's error "only applies to functions" (GCC: warning)
- c-c++-common/attributes-enum-2.c [-std=c++98] WP-1879: 'flatten' is now a known attribute; on an enumerator it is clang 19/22's error "only applies to functions" (GCC: warning)
- g++.dg/concepts/pr84423-1.C [-std=c++11] WP-2173: an invalid alias-declaration declares nothing (clang 19/22), so the later use is 'use of undeclared identifier' as in clang
- g++.dg/concepts/pr84423-1.C [-std=c++20] WP-2173: an invalid alias-declaration declares nothing (clang 19/22), so the later use is 'use of undeclared identifier' as in clang
- g++.dg/concepts/pr84423-1.C [-std=c++26] WP-2173: an invalid alias-declaration declares nothing (clang 19/22), so the later use is 'use of undeclared identifier' as in clang
- g++.dg/cpp/embed-25.C [-std=gnu++11] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp/embed-25.C [-std=gnu++20] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp/embed-25.C [-std=gnu++26] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp/embed-26.C [-std=gnu++11] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp/embed-26.C [-std=gnu++20] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp/embed-26.C [-std=gnu++26] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/initlist-array12.C [-std=c++11] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/initlist-array12.C [-std=c++20] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/initlist-array12.C [-std=c++26] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/initlist-opt2.C [-std=c++11] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/initlist-opt2.C [-std=c++20] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/initlist-opt2.C [-std=c++26] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/noexcept46.C [-std=c++11] clang-parity recovery: a friend redeclaration already diagnosed for its exception specification is not diagnosed again on later redeclarations (clang 19/22 identical)
- g++.dg/cpp0x/noexcept46.C [-std=c++20] clang-parity recovery: a friend redeclaration already diagnosed for its exception specification is not diagnosed again on later redeclarations (clang 19/22 identical)
- g++.dg/cpp0x/noexcept46.C [-std=c++26] clang-parity recovery: a friend redeclaration already diagnosed for its exception specification is not diagnosed again on later redeclarations (clang 19/22 identical)
- g++.dg/cpp0x/pr118671.C [-std=gnu++11] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/pr118671.C [-std=gnu++20] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/pr118671.C [-std=gnu++26] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/pr119563.C [-std=gnu++11] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/pr119563.C [-std=gnu++20] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/pr119563.C [-std=gnu++26] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/pr57101.C [-std=gnu++11] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/pr57101.C [-std=gnu++20] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/pr57101.C [-std=gnu++26] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/cpp0x/pr58563.C [-std=c++11] WP-1737 (GAP-042..051): dependent destructor names in an uninstantiated template are not checked at definition (clang 19/22 accept; [temp.res.general]/6 no diagnostic required)
- g++.dg/cpp0x/pr58563.C [-std=c++20] WP-1737 (GAP-042..051): dependent destructor names in an uninstantiated template are not checked at definition (clang 19/22 accept; [temp.res.general]/6 no diagnostic required)
- g++.dg/cpp0x/pr58563.C [-std=c++26] WP-1737 (GAP-042..051): dependent destructor names in an uninstantiated template are not checked at definition (clang 19/22 accept; [temp.res.general]/6 no diagnostic required)
- g++.dg/cpp26/constexpr-eh16.C [-std=gnu++11] WP-3845/WP-3860: P3068's throw arm is compiled, so pre-C++23 a constexpr function that always throws is clang's 'constexpr function never produces a constant expression' error at L11 ([dcl.constexpr]/5 in C++11: ill-formed, no diagnostic required; clang 19/22 identical line and wording; GCC warns)
- g++.dg/cpp26/constexpr-eh16.C [-std=gnu++20] WP-3845/WP-3860: P3068's throw arm is compiled, so pre-C++23 a constexpr function that always throws is clang's 'constexpr function never produces a constant expression' error at L11 ([dcl.constexpr]/6 in C++20: ill-formed, no diagnostic required; clang 19/22 identical line and wording; GCC warns)
- g++.dg/cpp26/delete-reason2.C [-std=gnu++11] WP-1807: an encoding prefix on a pre-C++26 '= delete("reason")' extension string is clang's -Winvalid-unevaluated-string warning, an error only in C++26 (clang 19/22 identical)
- g++.dg/cpp26/delete-reason2.C [-std=gnu++20] WP-1807: an encoding prefix on a pre-C++26 '= delete("reason")' extension string is clang's -Winvalid-unevaluated-string warning, an error only in C++26 (clang 19/22 identical)
- g++.dg/cpp26/delete-reason2.C [-std=gnu++23] WP-1807: an encoding prefix on a pre-C++26 '= delete("reason")' extension string is clang's -Winvalid-unevaluated-string warning, an error only in C++26 (clang 19/22 identical)
- g++.dg/cpp2a/lambda-uneval16.C [-std=c++20] WP-3860: kiln matches clang 19/22, which reject this; GCC accepts (GCC PR 101181); the standard does not settle whether a lambda in a default template argument is dependent; tracked as a follow-up row
- g++.dg/cpp2a/lambda-uneval16.C [-std=c++23] WP-3860: kiln matches clang 19/22, which reject this; GCC accepts (GCC PR 101181); the standard does not settle whether a lambda in a default template argument is dependent; tracked as a follow-up row
- g++.dg/cpp2a/lambda-uneval16.C [-std=c++26] WP-3860: kiln matches clang 19/22, which reject this; GCC accepts (GCC PR 101181); the standard does not settle whether a lambda in a default template argument is dependent; tracked as a follow-up row
- g++.dg/cpp2a/pr89913.C [-std=c++20] WP-2173: an invalid alias-declaration declares nothing (clang 19/22), so the later use is 'no template named' as in clang
- g++.dg/cpp2a/pr89913.C [-std=c++23] WP-2173: an invalid alias-declaration declares nothing (clang 19/22), so the later use is 'no template named' as in clang
- g++.dg/cpp2a/pr89913.C [-std=c++26] WP-2173: an invalid alias-declaration declares nothing (clang 19/22), so the later use is 'no template named' as in clang
- g++.dg/ext/attr-alias-1.C [-std=c++20] WP-1834: an out-of-line member declaration that is not a definition is ill-formed ([class.mfct]); clang 19/22 reject the same way, GCC accepts with alias
- g++.dg/ext/attr-alias-1.C [-std=c++26] WP-1834: an out-of-line member declaration that is not a definition is ill-formed ([class.mfct]); clang 19/22 reject the same way, GCC accepts with alias
- g++.dg/ext/attr-alias-1.C [-std=c++98] WP-1834: an out-of-line member declaration that is not a definition is ill-formed ([class.mfct]); clang 19/22 reject the same way, GCC accepts with alias
- g++.dg/opt/pr65554.C [-std=gnu++11] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/opt/pr65554.C [-std=gnu++20] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/opt/pr65554.C [-std=gnu++26] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/parse/crash31.C [-std=c++20] WP-1735 (GAP-020..040): no 'not supported yet' error for the value-initialized class temporary; remaining diagnostics identical to clang 19/22, which also has none at L5
- g++.dg/parse/crash31.C [-std=c++26] WP-1735 (GAP-020..040): no 'not supported yet' error for the value-initialized class temporary; remaining diagnostics identical to clang 19/22, which also has none at L5
- g++.dg/parse/crash31.C [-std=c++98] WP-1735 (GAP-020..040): no 'not supported yet' error for the value-initialized class temporary; remaining diagnostics identical to clang 19/22, which also has none at L5
- g++.dg/parse/pr84263.C [-std=c++11] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/parse/pr84263.C [-std=c++20] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/parse/pr84263.C [-std=c++26] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/pr102796.C [-] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/warn/Wdangling-pointer-3.C [-std=gnu++11] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/warn/Wdangling-pointer-3.C [-std=gnu++20] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.dg/warn/Wdangling-pointer-3.C [-std=gnu++26] WP-1741 (GAP-112): sema checks the std::initializer_list layout as clang 19/22 do (err_std_initializer_list_malformed); the test's own initializer_list is not {const E*, size_t} / {const E*, const E*}; clang rejects too
- g++.old-deja/g++.ext/namedret1.C [-std=gnu++20] clang-parity recovery: the invalid named-return-value declarator declares nothing, later uses are 'undeclared identifier', identical to clang 19/22
- g++.old-deja/g++.ext/namedret1.C [-std=gnu++26] clang-parity recovery: the invalid named-return-value declarator declares nothing, later uses are 'undeclared identifier', identical to clang 19/22
- g++.old-deja/g++.ext/namedret1.C [-std=gnu++98] clang-parity recovery: the invalid named-return-value declarator declares nothing, later uses are 'undeclared identifier', identical to clang 19/22
- g++.dg/reflect/compat1.C [-std=gnu++26] WP-1906: after the malformed `[[using CC:]]` (`:]` is the C++26 splice closer) kiln skips to the end of the file as clang does; its end-of-file 'expected unqualified-id' is on the last line (L13, WP-3846: clang's end-of-file location), where GCC expects nothing
<!-- release-gate:end gxx-dg -->

## Open-source projects

<!-- release-gate:begin oss commit=49015a109 version=1.4.0 mode=release fnv64=dc691867da153a56 -->
| step | host | commit | units | counts | verdict | detail |
|---|---|---|---:|---|---|---|
| `oss-x86_64` | x86_64 (hosted) | `49015a109` | 14 | projects=14 reported=14 below_baseline=0 | pass | all 14 sweep rows at their baseline; kiln++: PGO build, profile sha256 aa580fec1fddf592 (44 training cases, llvm-profdata 22.1.8; 0 of kiln's functions without profile data) |
| `oss-fmt` | aarch64 | `49015a109` | 50 | tus_ok=50 tus_total=50 tests_passed=21 tests_total=21 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-fmt_module` | aarch64 | `49015a109` | 2 | tus_ok=2 tus_total=2 tests_passed=1 tests_total=1 | pass | at or above the oss.md baseline |
| `oss-cmake_modules` | aarch64 | `49015a109` | 4 | tus_ok=4 tus_total=4 tests_passed=0 tests_total=0 | pass | at or above the oss.md baseline |
| `oss-c_demo` | aarch64 | `49015a109` | 3 | tus_ok=3 tus_total=3 tests_passed=0 tests_total=0 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-nlohmann_json` | aarch64 | `49015a109` | 93 | tus_ok=93 tus_total=93 tests_passed=97 tests_total=97 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-spdlog` | aarch64 | `49015a109` | 140 | tus_ok=140 tus_total=140 tests_passed=1 tests_total=1 | pass | at or above the oss.md baseline |
| `oss-catch2` | aarch64 | `49015a109` | 167 | tus_ok=167 tus_total=167 tests_passed=81 tests_total=81 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-catch2_cxx23` | aarch64 | `49015a109` | 167 | tus_ok=167 tus_total=167 tests_passed=81 tests_total=81 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-catch2_werror` | aarch64 | `49015a109` | 167 | tus_ok=167 tus_total=167 tests_passed=81 tests_total=81 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-googletest` | aarch64 | `49015a109` | 85 | tus_ok=85 tus_total=85 tests_passed=63 tests_total=63 | pass | at or above the oss.md baseline |
| `oss-doctest` | aarch64 | `49015a109` | 121 | tus_ok=121 tus_total=121 tests_passed=193 tests_total=193 | pass | at or above the oss.md baseline |
| `oss-magic_enum` | aarch64 | `49015a109` | 22 | tus_ok=22 tus_total=22 tests_passed=15 tests_total=15 | pass | at or above the oss.md baseline |
| `oss-cli11` | aarch64 | `49015a109` | 65 | tus_ok=65 tus_total=65 tests_passed=86 tests_total=86 | pass | at or above the oss.md baseline |
| `oss-tl_expected` | aarch64 | `49015a109` | 13 | tus_ok=13 tus_total=13 tests_passed=1 tests_total=1 | pass | at or above the oss.md baseline |
| `oss-range_v3` | aarch64 | `49015a109` | 257 | tus_ok=256 tus_total=257 tests_passed=254 tests_total=255 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-abseil` | aarch64 | `49015a109` | 413 | tus_ok=413 tus_total=413 tests_passed=232 tests_total=232 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-re2` | aarch64 | `49015a109` | 51 | tus_ok=51 tus_total=51 tests_passed=20 tests_total=20 | pass | at or above the oss.md baseline |
| `oss-benchmark` | aarch64 | `49015a109` | 73 | tus_ok=73 tus_total=73 tests_passed=84 tests_total=84 | pass | at or above the oss.md baseline |
| `oss-glog` | aarch64 | `49015a109` | 23 | tus_ok=23 tus_total=23 tests_passed=23 tests_total=24 | pass | at or above the oss.md baseline |
| `oss-yaml_cpp` | aarch64 | `49015a109` | 51 | tus_ok=51 tus_total=51 tests_passed=1 tests_total=1 | pass | at or above the oss.md baseline |
| `oss-simdjson` | aarch64 | `49015a109` | 135 | tus_ok=135 tus_total=135 tests_passed=117 tests_total=117 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-eigen` | aarch64 | `49015a109` | 539 | tus_ok=539 tus_total=539 tests_passed=539 tests_total=539 | pass | at or above the oss.md baseline |
| `oss-entt` | aarch64 | `49015a109` | 73 | tus_ok=73 tus_total=73 tests_passed=68 tests_total=68 | pass | at or above the oss.md baseline |
| `oss-taskflow` | aarch64 | `49015a109` | 27 | tus_ok=27 tus_total=27 tests_passed=2462 tests_total=2462 | pass | at or above the oss.md baseline |
| `oss-cereal` | aarch64 | `49015a109` | 39 | tus_ok=39 tus_total=39 tests_passed=40 tests_total=40 | pass | at or above the oss.md baseline |
| `oss-protobuf` | aarch64 | `49015a109` | 653 | tus_ok=653 tus_total=653 tests_passed=4 tests_total=4 | pass | at or above the oss.md baseline |
| `oss-leveldb` | aarch64 | `49015a109` | 121 | tus_ok=121 tus_total=121 tests_passed=30 tests_total=30 | pass | at or above the oss.md baseline |
| `oss-rocksdb` | aarch64 | `49015a109` | 573 | tus_ok=573 tus_total=573 tests_passed=2158 tests_total=2158 | pass | at or above the oss.md baseline |
| `oss-llvm_project` | aarch64 | `49015a109` | 1504 | tus_ok=1504 tus_total=1504 tests_passed=0 tests_total=0 | pass | at or above the oss.md baseline |
| `oss-llvm_full` | aarch64 | `49015a109` | 2780 | tus_ok=2780 tus_total=2780 tests_passed=60705 tests_total=60705 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-llvm_clang` | aarch64 | `49015a109` | 3573 | tus_ok=3573 tus_total=3573 tests_passed=2961 tests_total=2961 | pass | at or above the oss.md baseline |
| `oss-llvm_selfhost` | aarch64 | `49015a109` | 3573 | tus_ok=3573 tus_total=3573 tests_passed=2961 tests_total=2961 | pass | at or above the oss.md baseline |
| `oss-folly` | aarch64 | `49015a109` | 726 | tus_ok=724 tus_total=726 tests_passed=3705 tests_total=3773 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-duckdb` | aarch64 | `49015a109` | 421 | tus_ok=421 tus_total=421 tests_passed=4617 tests_total=4628 | pass | at or above the oss.md baseline |
| `oss-z3` | aarch64 | `49015a109` | 972 | tus_ok=972 tus_total=972 tests_passed=0 tests_total=0 | pass | at or above the oss.md baseline |
| `oss-stdexec` | aarch64 | `49015a109` | 231 | tus_ok=231 tus_total=231 tests_passed=907 tests_total=907 | pass | at or above the oss.md baseline |
| `oss-libunifex` | aarch64 | `49015a109` | 114 | tus_ok=114 tus_total=114 tests_passed=91 tests_total=94 | pass | at or above the oss.md baseline |
| `oss-folly_coro` | aarch64 | `49015a109` | 429 | tus_ok=429 tus_total=429 tests_passed=603 tests_total=618 | pass | at or above the oss.md baseline |
| `oss-ctre` | aarch64 | `49015a109` | 25 | tus_ok=25 tus_total=25 tests_passed=0 tests_total=0 | pass | at or above the oss.md baseline |
| `oss-glaze` | aarch64 | `49015a109` | 89 | tus_ok=87 tus_total=89 tests_passed=100 tests_total=102 | pass | at or above the oss.md baseline |
| `oss-mp_units` | aarch64 | `49015a109` | 64 | tus_ok=64 tus_total=64 tests_passed=25 tests_total=25 | pass | at or above the oss.md baseline |
| `oss-scnlib` | aarch64 | `49015a109` | 47 | tus_ok=47 tus_total=47 tests_passed=25 tests_total=25 | pass | at or above the oss.md baseline |
| `oss-daw_json_link` | aarch64 | `49015a109` | 159 | tus_ok=159 tus_total=159 tests_passed=147 tests_total=147 | pass | at or above the oss.md baseline |
| `oss-reflect_cpp` | aarch64 | `49015a109` | 327 | tus_ok=327 tus_total=327 tests_passed=484 tests_total=484 | pass | at or above the oss.md baseline |
| `oss-boost_heavy` | aarch64 | `49015a109` | 1374 | tus_ok=1370 tus_total=1374 tests_passed=602 tests_total=602 | pass | at or above the oss.md baseline |
| `oss-boost_meta` | aarch64 | `49015a109` | 2253 | tus_ok=2235 tus_total=2253 tests_passed=2082 tests_total=2087 | pass | at or above the oss.md baseline |
| `oss-boost_compiled` | aarch64 | `49015a109` | 1923 | tus_ok=1904 tus_total=1923 tests_passed=1326 tests_total=1330 | pass | at or above the oss.md baseline |
| `oss-onetbb` | aarch64 | `49015a109` | 184 | tus_ok=184 tus_total=184 tests_passed=139 tests_total=139 | pass | at or above the oss.md baseline |
| `oss-opencv` | aarch64 | `49015a109` | 635 | tus_ok=635 tus_total=635 tests_passed=7 tests_total=7 | pass | at or above the oss.md baseline |
| `oss-cmake_app` | aarch64 | `49015a109` | 587 | tus_ok=587 tus_total=587 tests_passed=701 tests_total=714 | pass | at or above the oss.md baseline |
| `oss-bitcoin_core` | aarch64 | `49015a109` | 477 | tus_ok=477 tus_total=477 tests_passed=357 tests_total=357 | pass | at or above the oss.md baseline |
| `oss-grpc` | aarch64 | `49015a109` | 5732 | tus_ok=5732 tus_total=5732 tests_passed=117 tests_total=118 | pass | at or above the oss.md baseline |
| `oss-jsoncpp_meson` | aarch64 | `49015a109` | 7 | tus_ok=7 tus_total=7 tests_passed=3 tests_total=3 | pass | at or above the oss.md baseline |
| `oss-hunspell_autotools` | aarch64 | `49015a109` | 36 | tus_ok=36 tus_total=36 tests_passed=130 tests_total=130 | pass | at or above the oss.md baseline |
| `oss-zlib` | aarch64 | `49015a109` | 37 | tus_ok=37 tus_total=37 tests_passed=6 tests_total=6 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-sqlite` | aarch64 | `49015a109` | 2 | tus_ok=2 tus_total=2 tests_passed=0 tests_total=0 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-lua` | aarch64 | `49015a109` | 34 | tus_ok=34 tus_total=34 tests_passed=0 tests_total=0 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-c_ares` | aarch64 | `49015a109` | 126 | tus_ok=126 tus_total=126 tests_passed=2 tests_total=2 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
| `oss-zstd` | aarch64 | `49015a109` | 118 | tus_ok=118 tus_total=118 tests_passed=3 tests_total=3 | pass | no docs/status/oss.md section: counts recorded, nothing to compare |
<!-- release-gate:end oss -->

leveldb ran twice. The first build compiled all 121 translation units and
passed 29 of its 30 tests, in 301 s on a loaded host (it usually takes
about 125 s); the run above passed 30 of 30 in 147 s. The failing test,
`DBTest.HiddenValuesAreRemoved` (db_test.cc:1372), depends on when a
background compaction runs. A control built leveldb with the candidate
and with 1.3.0 and ran its tests six times each; the candidate missed once
and 1.3.0 not at all, which does not decide it. A sequential stress run
then repeated the test 400 times with each build: the candidate failed 11
times and 1.3.0 8 times, with the same assertion, so the miss is not a
regression.

llvm_selfhost first failed in 0 s: the gate removed the llvm_clang build
tree after that row, and the self-host step builds with the clang++ it
produced. The gate now keeps a step's parent tree while a dependent step
still needs it (WP-3949). For this candidate the llvm_clang stage was
rebuilt with the release `kiln++` and the self-host step was run again;
it is the row above, 3573 of 3573 translation units and 2961 of 2961
tests.

## Downstream build

<!-- release-gate:begin external commit=49015a109 version=1.4.0 mode=release fnv64=7d84fca086f0a5ec -->
| step | host | commit | units | counts | verdict | detail |
|---|---|---|---:|---|---|---|
| `external-downstream` | aarch64 | `49015a109` | 945 | units=945 | pass | downstream: PASS at 49015a109 (source build in the peer image, kiln version 1.4.0): diagnostics lane 945/945 on both passes, 944/944 consumers restored, 0 replayed, 377 non-PCH compiles, 0 -Wpch-snapshot-unused, PCH 102611312 bytes (+2.3% vs 1.3.0), peak 296 MiB per compile, oom_kill 0, diag log byte-identical to 1.3.0; plain-pass wall 396.4 s vs 1.3.0 372.7 s same hour (+6.4%, quiet host; known issue WP-3843) units=945 |
<!-- release-gate:end external -->
