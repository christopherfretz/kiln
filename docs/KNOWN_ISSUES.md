# Known issues

This page lists what kiln does not do yet, or does differently, as of
the release this file ships with (on `main`, as of the current commit).
Each item names the work package that tracks it in
[BACKLOG.md](BACKLOG.md), where one exists. How to use the parts that do
work is in the [user guide](USER_GUIDE.md). Measured results for each
library and project are in [COMPATIBILITY.md](COMPATIBILITY.md).

If you hit something not listed here, please
[report it](REPORTING-BUGS.md).

## Platforms

- **Linux on aarch64 and x86_64 only.** Any other `--target` (macOS,
  Windows, 32-bit, other architectures) is `unsupported target`. Support
  for other platforms is not planned.
- **glibc 2.39 or newer** is needed to run the release binaries. Building
  them on an older-glibc image is [WP-943](BACKLOG.md).
- **x86 code-generation flags.** `-msoft-float`, `-mretpoline` and a few
  other x86 code-generation flags are `unknown argument` (spec/driver.md
  "x86-64 target features"); `-mgeneral-regs-only` works on both
  targets. The `-m<feature>` flags, `target("...")`
  functions and x86 function multiversioning (`target_clones`) work.
- **OpenCV on x86_64: fixed.** The final release candidate's x86_64
  sweep ([status/x86_64-sweep.md](status/x86_64-sweep.md)) passes
  OpenCV's 7 tests, as clang. In the first release candidate's sweep 12
  of its `modules/core/*.avx2.cpp` dispatch TUs used x86 builtins kiln
  did not lower (`__builtin_ia32_extract128i256` and others), so 0 of 7
  ran. WP-1242 lowers every x86 builtin clang lowers to generic IR.
- **x86 builtins** lower as clang 22's: `_mm_maskmove_si64` and the Key
  Locker intrinsics compile, and `__has_builtin` answers 0 for
  `__builtin_ia32_maskmovq`, the Key Locker builtins and the AMX
  `t*_internal` tile builtins, as clang 22 does (re-checked by WP-1797;
  spec/landed/codegen/WP-630.md "Generic x86 lowering").
- **LLVM 19 and 22 only.** LLVM 20 and 21 are not supported.
- **Identification.** `--version` prints `kiln version <v>` without the
  git commit ([WP-942](BACKLOG.md)). The `-v` output of a link step
  repeats the backing clang's "Debian clang version" line
  ([WP-976](BACKLOG.md)).

## LLVM code generator bugs

kiln hands its IR to the system `llc`; these are LLVM bugs that clang
has too (WP-1354, found by the hod project).

- **AArch64, a 3-byte vector store at -O1 and above writes the wrong
  bytes.** Converting a 3-lane `ext_vector_type` of 64- or 128-bit
  integers to 3 lanes of `char` (`__builtin_convertvector`) and copying
  those 3 bytes out (`memcpy(p, &t, 3)`) is optimized into
  `trunc <3 x i64>` (or `<3 x i128>`) `to <3 x i8>` plus
  `store <3 x i8>`, which SelectionDAG lowers so that lane 2 lands in
  byte 1 and byte 2 is never written. `-O0` (GlobalISel) is right; clang
  19 and 22 are wrong too. Test (expected failure):
  `tests/c/c23/llc-o2-vec3-trunc-store-run.c`.
- **AArch64 FastISel, unsigned compare of an `i1`.** An `i1` produced by
  a shift or multiply (`unsigned _BitInt(1)` shifted, then compared with
  `<` or `>=`) is compared as a whole register, so the result can be
  wrong. AArch64 `-O0` uses GlobalISel and is correct; the bug shows in
  functions marked `optnone` at `-O1` and above (FastISel), in kiln and
  clang 19/22 alike. Test (expected failure):
  `tests/c/c23/llc-o2-optnone-i1-compare-run.c`.
- **AArch64 GlobalISel, narrow load extended both ways.** `llc -O0`
  can turn a zero-extended narrow load into a sign-extending load when
  the value also has a sign-extending use and a zero extension through
  an odd integer width. Neither kiln nor clang produces that IR shape
  from C or C++ source that we found; the guard test is
  `tests/c/c23/llc-o0-narrow-load-sext-run.c`.
- **Coroutines, `get_return_object()` throws.** When the ramp's call to
  `get_return_object()` throws and the coroutine's final awaiter has an
  `await_suspend` returning a handle (symmetric transfer), CoroSplit
  keeps the ramp's exception-object and selector slots in the coroutine
  frame. The ramp frees the frame and then reads those slots to resume
  unwinding: a use after free (garbage or a crash under heap
  perturbation, an AddressSanitizer report). clang 19 and 22 emit the
  same IR (clang 22 does not mark those slots `!coro.outside.frame`
  either), so kiln does not work around it (WP-1374). Test (expected
  failure):
  `tests/conformance/dcl.fct.def.coroutine/gro-throws-frame-slots-asan-run.cpp`.
- **`llc` 19 and 22 abort** on `llvm.minimum`/`llvm.maximum` of `fp128`
  and on `llvm.llround`/`llvm.llrint` returning `i32`. kiln emits
  neither: it has no `__builtin_elementwise_minimum`/`maximum`, its
  `fminimum_num` builtins use `llvm.minimumnum`, and `llround`/`llrint`
  are library calls returning a 64-bit value. Nor does kiln emit the
  inputs of three other `llc` crashes: `llvm.vector.insert` of a
  non-power-of-two fixed vector (llc 19; kiln inserts only the
  power-of-two lengths `-msve-vector-bits` allows), `llvm.ldexp` of
  `<1 x half>` (llc 19 and 22; kiln has no
  `__builtin_elementwise_ldexp`), and variable records in a
  line-tables-only compile unit (llc 19 and 22; `-gline-tables-only`
  and `-g1` emit no variable records or globals).

## C mode

`kiln` compiles C from 1.1.0 (`.c`, `.h`, `.i`, or `-x c`; `-std=c89`
to `c23` and the `gnu` dialects, default `gnu17`), with C's own
semantics where C differs from C++ and the GNU C extensions clang
implements ([CHANGELOG.md](../CHANGELOG.md)). `kiln++` compiles a `.c`
file as C++, with a warning, as `clang++` does. zlib, sqlite, Lua,
c-ares and zstd build with kiln and pass their tests, and on GCC 16.1's
`gcc.c-torture` suites at `-std=gnu23` kiln fails no case that clang 19
passes ([status/c-mode.md](status/c-mode.md)). The `-std=gnu17` table on
that page was measured before the C semantics landed and is not a
current figure. What is not done yet:

- **Found during release review:**
  - A `wb` / `uwb` literal over 128 bits (x86-64 allows up to 8388608)
    is "integer literal is too large"; clang types it as `_BitInt(N)`
    (`tests/c/c23/bitint-literal-wide-x86_64.c`, xfail;
    [WP-1338](BACKLOG.md)).
  - `-Wunused-function`, `-Wparentheses`, `-Wsign-compare`,
    `-Wfortify-source` and `-Warray-bounds` on a constant out-of-range
    index are not emitted, in C and C++ ([WP-1333](BACKLOG.md)).
- **C++ syntax in a C file** (references, `template`, `namespace`,
  `::`, `class`, lambdas) is rejected, but with the C++ parser's errors
  and recovery, not clang's (`tests/c/cxx-only/cxx-syntax-rejected.c`).
- **Driver:**
  - CMake reports the ASM compiler identification as "unknown", since
    `--version` does not say "clang version" (no build of the C rows
    depends on it). A link error prints the backing `clang++:` line
    before kiln's own ([WP-1298](BACKLOG.md)).
  - `-fms-extensions` is `unknown argument` ([WP-896](BACKLOG.md)).
- **Diagnostics:**
  - some C warnings are missing: `-Wdeclaration-after-statement` (C89),
    `-Wmissing-prototypes`, `-Wmissing-variable-declarations`,
    `-Wgnu-folding-constant` and `-Wvla` on `sizeof(int[n])`
    ([WP-1319](BACKLOG.md));
  - after an invalid redefinition of an enumeration, its new
    enumerators are also reported as undeclared ([WP-1317](BACKLOG.md)).
- **Implicitly declared `setjmp` and `vfork`** (called without their
  header) are not marked as returning twice ([WP-1317](BACKLOG.md));
  with `<setjmp.h>` included they are.
- **GNU C extensions that clang does not implement either**, and that
  kiln rejects with clang's errors: nested functions ("function
  definition is not allowed here"), variable length arrays in a
  structure ("fields must have a constant size"), and initializing the
  flexible array member of an automatic object.
- **Limits:** the very deeply nested structures of
  `gcc.c-torture/compile/limits-structnest.c` take more than 120 s to
  compile, where clang stops at its bracket-nesting limit; an
  initialized array of 10^17 structures
  (`struct S { int f; } a[100000000000000001][3] = {0};`,
  `compile/pr65680.c`) exhausts memory instead of being diagnosed or
  emitted sparsely, as clang does ([WP-1298](BACKLOG.md)).

## Reflection

- **`std::meta::reflect_constant`, `reflect_constant_array` and
  `define_static_array` of a reflection of a constexpr member function
  of a class template specialization** do not instantiate that member's
  definition. GCC 16.1 instantiates it when the reflection comes from
  `members_of`, but not for the equal `^^C<2>::f`. The standard
  instantiates nothing here (the value is an `info`, and no expression
  names the function), so kiln keeps its behavior; a member whose body is
  ill-formed for the specialization stays uninstantiated. Found in
  downstream code; decided in 1.0.1
  ([WP-1252](../spec/landed/reflection/WP-1252.md)).

## Uninitialized variables at C++26

kiln implements C++26 erroneous behaviour (P2795) and clang 22 does not.
At `-std=c++26`, an automatic variable of at most 4096 bytes that has no
initializer is zero-filled at its declaration, so a program that reads
it sees zero where the clang 22 binary sees whatever was on the stack.
The fill costs a store or a `memset` per declaration. To get clang's
behaviour, mark the variable `[[indeterminate]]` or compile with
`-ftrivial-auto-var-init=uninitialized`
(`-ftrivial-auto-var-init-max-size=N` moves the size limit). A variable
whose declaration a `goto` or `switch` jumps over is not written, as in
clang. This is by design, not a gap
([USER_GUIDE.md](USER_GUIDE.md#language-modes)).

## Build systems

- **Meson** requires the word `clang` in `--version` output and rejects
  kiln. Use the wrapper in the
  [user guide](USER_GUIDE.md#using-kiln-from-a-build-system). kiln does
  not ship one. CMake and autotools work unchanged
  ([COMPATIBILITY.md](COMPATIBILITY.md#build-systems)).
- **`cargo install`**: kiln is not on crates.io, and
  `cargo install --path crates/kiln_driver` installs the `kiln` binary
  without the `kiln++` symlink or the resource directory. Use the release
  archive or `cargo xtask dist`
  ([STABILITY.md](STABILITY.md#cratesio-not-published)).
- **LTO with an older linker**: with `-flto`, kiln's objects are LLVM
  bitcode of the selected LLVM (22 when it is installed), so the link
  needs the same LLVM's driver, linker plugin or `lld`. A target linked
  by an older driver, such as a C library linked by clang-19, fails with
  `Unknown attribute kind ... (Producer: 'LLVM22...' Reader: 'LLVM 19...')`.
  clang has the same rule. In a mixed C/C++ build, use a C compiler of
  the same LLVM ([USER_GUIDE.md](USER_GUIDE.md#targets-and-llvm-versions)).

## Modules

Module files (`--precompile`, `-fmodule-output`) work. They are kiln's
own format; see the [user guide](USER_GUIDE.md#modules). CMake's C++20
module support works through `kiln-scan-deps` (`FILE_SET CXX_MODULES`,
3.28+ with Ninja), and so does `import std;` (`CXX_MODULE_STD`). What is
missing (spec/modules.md §11.10):

- **Module files hold the module's source, not a serialised AST**, so an
  importer re-parses the module's text. Since WP-985 the file also
  carries the module's constant-evaluation results, so the importer does
  not evaluate those again (spec/modules.md §11.11). The declaration
  image that replaces the re-parse (`-fkiln-bmi-image`) is an
  experimental opt-in: it is off by default and does not cover `std`
  yet. Making it the default is [WP-1070](BACKLOG.md). Importing
  libc++'s `std` module file costs about what compiling `std.cppm`
  in-process costs ([COMPATIBILITY.md](COMPATIBILITY.md#c20-modules)).
- In libc++ 22's suite, one test fails because `std.compat` imported over
  `std` does not keep the two global module fragments apart
  ([status/libcxx-m5.md](status/libcxx-m5.md)). WP-460 fixed it, but the
  full suite has not been re-run since.

## Precompiled headers

PCHs work (`-x c++-header`, `-x c-header`, `-emit-pch`, `-include-pch`;
[COMPATIBILITY.md](COMPATIBILITY.md#precompiled-headers)). Since 1.2.0 a
consumer restores the PCH's snapshot (spec/pch.md); the
limits are:

- A consumer whose configuration differs from the producer's in any way
  the snapshot records (including an extra `-D`, which clang accepts
  silently, or another working directory for a prefix named by a
  relative path) replays the header and warns once per compile with
  `-Wpch-snapshot-unused`. A plain `-Werror` leaves that warning a
  warning; `-Werror=pch-snapshot-unused` makes it an error. Rebuild the
  PCH with the consumers' flags, or pass `-Wno-pch-snapshot-unused`.
- A snapshot PCH is larger than clang's (35.2 MB against 26.7 MB for
  `<bits/stdc++.h>`), is read whole where clang maps its file (slow on a
  slow file system, [status/pch.md](status/pch.md)), and is tied to the
  exact kiln binary.
- Two builds of the same PCH are not byte-identical: a few bytes of the
  snapshot section differ from run to run, so a PCH cannot be compared
  or cached by its hash. Both restore to the same state.
- Module units, `-E` and `-M` always replay the header.
- The producer's single pass is not used for a C header, with `-v` or
  `-verify`, or when the header writes diagnostics; those builds run the
  header twice ([status/pch-snapshot-gates.md](status/pch-snapshot-gates.md)).
- `-fkiln-pch-image`, kiln 1.1's experimental declaration image, was
  retired in 1.2.0: it is accepted and ignored with a warning.

## Sanitizers and coverage

- **Source-based coverage mapping** (`-fcoverage-mapping`) writes
  clang 19's mapping in every `-fclang-compat` mode, so against clang 20+
  `llvm-cov` shows fewer regions around `&&`/`||` and constant
  conditions. A function template specialization used only in constant
  evaluation is missing from the report instead of showing as 0%; a few
  generic-lambda and macro `#x` regions differ. Line and function
  counts match clang 19's on the comparison programs. Details and rows:
  [spec/landed/codegen/WP-1003.md](../spec/landed/codegen/WP-1003.md).
- **gcov filters** `-fprofile-filter-files` and `-fprofile-exclude-files`
  are rejected: [WP-1004](BACKLOG.md).
- **Profile-guided optimization of the program being compiled** is not
  supported (kiln's own PGO build, `cargo xtask build --pgo`, is
  unrelated).
  `-fprofile-generate`, `-fcs-profile-generate`, `-fprofile-use`,
  `-fprofile-instr-use` and `-fprofile-sample-use` are rejected with an
  error that says so.
- **UBSan.** `-fsanitize=vptr` and `-fsanitize=function`
  ([WP-934](BACKLOG.md)), the nullability checks ([WP-935](BACKLOG.md))
  and `local-bounds` ([WP-936](BACKLOG.md)) are accepted but emit no
  check. Other small gaps: [WP-937](BACKLOG.md). The umbrella is
  [WP-852](BACKLOG.md).
- **Sanitizer coverage.** `indirect-calls` together with the `func` or
  `bb` insertion point (for example `-fsanitize=fuzzer
  -fno-sanitize-coverage=inline-8bit-counters`) does not trace indirect
  calls: LLVM's `opt` cannot ask for that combination. With `edge`, the
  default, it works. `-fsanitize-coverage-stack-depth-callback-min=` has
  no effect when kiln uses LLVM 19, whose `SanitizerCoverage` lacks it.
- Smaller differences from clang's sanitizer IR (value names, ASan module
  name, constructor details) are [WP-858](BACKLOG.md),
  [WP-859](BACKLOG.md) and [WP-861](BACKLOG.md).
  They do not change what the sanitizers report.

## Flags and attributes

kiln rejects a clang flag it does not implement instead of ignoring it.
These flags are the exceptions: they are accepted and have no effect.

| Flag | What happens | WP |
|---|---|---|
| `-fno-fat-lto-objects` | accepted; with `-flto` objects are bitcode only anyway | — |
| `-f[no-]vectorize`, `-f[no-]slp-vectorize`, `-fstrict-vtable-pointers` | accepted; LLVM's defaults apply | [WP-900](BACKLOG.md) (deferred) |
| `-fdiagnostics-show-template-tree` | accepted; diagnostics are printed without the tree | [WP-901](BACKLOG.md) (deferred) |
| `-f[no-]merge-all-constants` | accepted; a `const` local array or class is still copied to the stack (clang makes it a static global), which only shares less constant data | WP-1417 |
| `-F <dir>` | warning; framework directories do not exist on Linux | — |
| `-fstack-usage`, `-m64`, `-pipe` and a few more | accepted silently; listed in spec/driver.md, "Codegen flags" (`-f[no-]common` takes effect in C, for tentative definitions) | — |

`-ffat-lto-objects` is rejected: fat objects are [WP-899](BACKLOG.md).

`kiln++ --help` lists the flags a user is likely to need, grouped as in
clang's help; spec/driver.md, "Options", is the complete list.

**Attributes.** Every attribute clang knows is in one of three classes
(`crates/kiln_sema/src/attr_triage.rs`, audit in
[status/silent-drops.md](status/silent-drops.md)):

- Class A attributes would change semantics, the ABI or layout. kiln
  implements them all except two that clang also rejects for every
  target kiln supports: `matrix_type` (it needs `-fenable-matrix`) and
  `riscv_rvv_vector_bits` (RISC-V only). Those give clang's own error,
  which is not silenced by `-w` or in system headers, and
  `__has_attribute` answers as clang does.
- Class B attributes steer only optimization, instrumentation or debug
  information. Class C attributes feed only diagnostics or analyses kiln
  does not run. Both are accepted. Most of class B is implemented
  (WP-813). Where it is not, the cost is a missed optimization or
  diagnostic, never wrong code.

## Diagnostics and accepts-invalid

kiln is measured on clang 22.1.8's own negative tests
([status/accepts-invalid.md](status/accepts-invalid.md), run on the
first 1.0 release candidate `e6199e693`; the final release candidate
`ae54fd2fa` differs from it only by WP-1242 to WP-1246):

- In 4.6% of test files (57 of 1250) where clang expects an error, kiln
  reports none in some configuration.
- 12.1% of `expected-error` lines (3384 of 28065) have no kiln error on
  them.
- 6.2% of `expected-no-diagnostics` configurations (26 of 418) get an
  error from kiln (rejects-valid).
- 0 crashes, timeouts or out-of-memory results in 2850 cases (2767 ran;
  the driver skipped 83 for clang flags it does not accept).

The first triage run (`321baa9de`) found mostly declaration rules: types
defined where the grammar forbids them, members named after their class,
union and static member rules, redeclarations, and attribute checks. The
clusters are [WP-945](BACKLOG.md) to [WP-960](BACKLOG.md), and most of
them are fixed in 1.0; the largest remaining cluster is
[WP-960](BACKLOG.md) (`-pedantic-errors` extension diagnostics). Valid
code is not affected.
Code that clang rejects may compile with kiln, so build with clang or GCC
in CI too if you rely on rejection.

A member class template of a dependent class (`template <class O> struct M {
template <class T> struct G { G(T); }; };`), named without `typename`:

- A declaration `M<Q>::G g(x);` in a function is accepted (WP-6463). clang
  and GCC reject it.
- A member declaration needs no `typename`, so `static inline M<Q *>::G g =
  x;` in a class template is valid. kiln deduces it in the class with the
  template's own arguments, `M<Q>` (WP-6539). With a constraint on `G` the
  valid program is rejected ("... is not supported yet"), also where both
  classes would give the same value; so is `new M<Q *>::G(x)`, and in the
  signature of an overload or a `requires` it is an error, not a fallback.
  Without one the type and the value can be wrong, without a message.
  `typename` does not help; `M<Q *>::template G<Z> g = x;` does.
- `M<decltype(n)>::G(x)` in a class template with its own `static constexpr
  int n = 1;` is valid too. kiln deduces it in the wrong class (WP-6539): with
  a constraint on `G` it is rejected ("... is not supported yet"), in the
  signature of an overload too; without one the type and the value can be
  wrong, without a message.
- `M<decltype(sizeof(Q))>::G(x)` is taken for a type where `G` has no
  constraint, and the type can be wrong: the arguments are deduced in
  `M<Q>`, not in `M<unsigned long>` (WP-6539). clang and GCC reject it. In
  the signature of an overload they drop that overload; kiln keeps it and
  can call another function than they do, without a message.
  `typename M<decltype(sizeof(Q))>::G g(x);` is right.
- `M<decltype(val<Always<Q>>())>::G(x)`, with `template <class> using Always
  = Y;` and a function template `val`, is taken for the type in `M<Y>`, with
  or without a constraint on `G` (WP-6581). clang and GCC reject it. In the
  signature of an overload they drop that overload; kiln keeps it and can
  call another function than they do, without a message. The class and its
  value are right.

Diagnostic wording follows clang's but is not always identical, and some
warnings clang has are missing. Wording is not covered by
[STABILITY.md](STABILITY.md).

## libc++ 22 test suite

kiln passes 99.4% of libc++ 22.1.8's suite (9247 tests, `-std=c++26`):
8748 of the 8801 tests that apply on aarch64 and 8749 on x86_64 at the
1.3.0 release gate, 2026-11-19/20
([status/release-1.3.0.md](status/release-1.3.0.md)), as on the 1.0
release candidate ([status/libcxx-1.0.md](status/libcxx-1.0.md)).
The 9 correctness failures of the M5 run
([status/libcxx-m5.md](status/libcxx-m5.md); WP-460, WP-491) all pass.
What is left:

- **4 filesystem permission tests** that cannot pass when the suite runs
  as root (an environment limit, not a kiln failure).
- **1 failure from a recorded deviation**:
  `std/utilities/meta/meta.const.eval/is_within_lifetime.compile.pass.cpp`.
  kiln follows P4101R1, under which a default template argument may not
  point to an escalated immediate function. clang 22 applies the older
  rule; GCC 16.1 agrees with kiln
  ([status/deviations.md](status/deviations.md)). The other failure new at
  1.3.0, `std/containers/views/mdspan/mdspan/mapping.verify.cpp`, is fixed
  on main (WP-1889).
- **Expected failures for missing or reworded warnings**, none of them
  wrong code:
  - `-Wnonnull` ×5 ([WP-433](BACKLOG.md))
  - `-Wthread-safety` ×2
  - deprecation warnings on `rel_ops` and the C++17 adaptor typedefs ×2
  - `alloc_align` power-of-two check ×1
  - constraint-note wording ×1

  The `std::hash<std::monostate>` wording test that was on this list now
  passes.
- **2 long tests**, `offset_range` and `lost_wakeup`, that time out
  under heavy host load and pass when run alone.

## Open-source projects with gaps

Of the 47 projects in [COMPATIBILITY.md](COMPATIBILITY.md#libraries-and-applications),
46 pass everything clang passes in the 1.0 release run
([status/release-1.0.md](status/release-1.0.md) "(d)"). Among them,
folly (3772 of 3773, as clang), folly::coro (616 of 618, as clang),
simdjson (117 of 117; its one earlier failure needed `-Wuninitialized`,
WP-696), mp-units (25 of 25) and oneTBB (139 of 139, with a clang-22 C
driver for its LTO link; see [Build systems](#build-systems)) were
re-run at parity for the release. On x86_64, OpenCV did not build in
the first release candidate's sweep and is fixed in the final one (see
[Platforms](#platforms)). The other:

- **Boost metaprogramming libraries**: 2235 of 2253 TUs (clang 19:
  2240). Of the 18 TUs that fail, 13 also fail under clang 19; the other
  5 are rejected by clang 22 too, so kiln follows clang 22 there.

## Open expected-failure tests

Each gap below has a test in kiln's corpus marked `xfail(kiln)`: the test
passes under clang 19 (or GCC 16.1 for reflection) and the harness
expects it to fail under kiln until the fix lands. The list is every such
test on `main`, from `git grep -l 'xfail(kiln)' tests/`; the WP is the
one the test names (the work package it was found in, or the open row
that tracks it). Paths are under `tests/conformance/` unless shown.

Templates, lookup and overloading:

- `ast/class.implicit/eager.cpp`: injected-class-names are not declared
  as members yet (spec/sema-class.md §2.2). WP-171.
- `ast/namespace.udecl/instantiated-shadow-order.cpp`: the same cause.
  WP-171.
- `over.match.best/perfect-match-reversed-member.cpp`: a member
  `operator==` beside its own reversed form is a unique perfect match in
  clang 22.1. [WP-635](BACKLOG.md) (deferred).
- `temp.expl.spec/in-class-member-template-spec-of-class-template-run.cpp`:
  instantiating an in-class explicit specialization of a member class
  template redeclares the member as a different kind of symbol.
  WP-1178.
- `temp.deduct.call/explicit-args-trailing-return-sfinae-before-nondep-conversion.cpp`:
  a trailing return type is substituted only after the CWG1391
  conversion check. WP-804.
- `temp.dep.type/out-of-line-current-instantiation-var-template-unqualified-run.cpp`:
  a variable template-id keeps its written qualifier. WP-1169.
- `basic.scope.scope/member-function-after-variable-template.cpp`: a
  member function declared after a member variable template of the same
  name is not diagnosed as a conflict. [WP-1756](BACKLOG.md).
- `class.friend/local-class-friend-class-names-typedef.cpp`: a local
  class's `friend struct Z;` naming a block-scope typedef `Z` is
  accepted. [WP-1748](BACKLOG.md).
- `enum.udecl/using-enum-redeclared-in-class.cpp`: a second `using enum
  E;` in one class scope is not diagnosed. [WP-1747](BACKLOG.md).
- `over.match.class.deduct/implicit-guide-dependent-explicit-bool-copy-list-run.cpp`:
  an implicit deduction guide keeps its constructor's dependent
  `explicit(b)` as explicit. [WP-1752](BACKLOG.md).
- `stmt.ambig/template-id-qualified-declarator-in-block.cpp`: a
  template-id functional cast whose operand is a qualified-id is parsed
  as an expression, not a declaration. [WP-1746](BACKLOG.md).

Constant evaluation and reflection:

- `ext.clang.pass.object.size/pass-object-size-lenient-xfail.cpp`: no
  lenient designator for object-size folds. WP-808.

Attributes, calling conventions and extensions:

- `dcl.attr.cconv/override-cc-clang22.cpp`: a written calling convention
  prints after the type (clang 19's form). WP-808.
- `dcl.attr.class-b/ir-likely-branch-weights-O1-19.cpp`: no branch
  weights for `[[likely]]`, `[[unlikely]]` or `__builtin_expect` when
  optimizing. WP-813.
- `dcl.attr.class-b/ir-noescape-function-pointer-19.cpp`: `noescape` on a
  function type's parameter is not kept in the type. WP-813.
- `dcl.attr.class-b/malloc-span-22.cpp`: `malloc_span` has no subject or
  argument checks. WP-813.
- `dcl.attr.grammar/gnu-attribute-before-statement.cpp`: GNU attributes
  before a statement parse only when a declaration or `;` follows.
  WP-805.
- `ext.gnu.restrict/restrict-reference-is-a-distinct-type.cpp`:
  `__restrict` on a reference type is dropped, so `int &__restrict` and
  `int &` are one type. [WP-1688](BACKLOG.md) (low priority).

Code generation, ABI and sanitizers:

- `driver.sanitize/ubsan-desc-identity-ir.cpp`: UBSan type descriptors
  are keyed by name, not by the sugared type. WP-871.
- `driver.sanitize/ubsan-noreturn-asan-ir.cpp`: value names and clang
  22's `alloca_name_altered` annotation under ASan. WP-871.

Diagnostics and dumps:

- `dcl.fct.def.delete/use-uncalled-argument-no-match.cpp`: a deleted
  function used as a call argument also draws "no matching function".
  WP-1170.
- `dcl.fct.def.delete/use-uncalled-comma-operand.cpp`: a deleted
  function as a comma operand also draws two `-Wunused-value` warnings.
  WP-1170.
- `tests/stress/dump-friend-template-cycle.cpp`: `-fdump-ast` prints a
  befriended class template's pattern where clang prints it
  instantiated. [WP-129](BACKLOG.md).

C mode:

- `tests/c/cxx-only/cxx-syntax-rejected.c`: C++-only syntax in a C file
  gets the C++ parser's errors and recovery, not clang's
  ([C mode](#c-mode)). WP-1276 follow-up.
- `tests/c/c23/bitint-literal-wide-x86_64.c`: a `wb` literal over 128
  bits is "too large". [WP-1338](BACKLOG.md).
- `tests/c/expr/struct-argument-uncopied-ir.c`: an lvalue aggregate
  argument is copied into a temporary before the call.
  [WP-1773](BACKLOG.md).
- `tests/c/expr/va-list-record-name-aarch64-ir.c`: the AArch64
  `va_list` record is named `%"struct.std::__va_list"` in C too.
  [WP-1774](BACKLOG.md).
- `tests/c/run/builtin-va-arg-pack-run.c`: `__builtin_va_arg_pack` and
  `__builtin_va_arg_pack_len` are unknown, as in clang 22 (GAP-171,
  excluded; WP-1550).

## Crashes

kiln reports an internal compiler error instead of crashing silently, and
writes a reproducer ([REPORTING-BUGS.md](REPORTING-BUGS.md)). The known
internal-error sites were turned into diagnostics (WP-971 to WP-973).
The reproducer of a C input (a preprocessed `.i`) is not tested yet:
[WP-974](BACKLOG.md).
