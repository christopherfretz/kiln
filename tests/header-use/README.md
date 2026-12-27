# Programs that use libstdc++ in the GNU dialect (WP-5911)

Each file is a small program that uses one public header, or a few that belong
together, and prints what it computed. The `instantiate-*.cpp` files hold
explicit instantiations instead, which compile every member of a template. All
of them compile with `-std=gnu++23 -stdlib=libstdc++ -fPIC`: the GNU dialect
leaves out `__STRICT_ANSI__`, so libstdc++ takes its extension paths
(`__int128` and `__float128` as arithmetic types, `<ext/...>`, `<tr1/...>`).
The expected output is the output of g++ 13.

A header can pass a sweep that only includes it (`cargo xtask libstdcxx`) and
still fail in a program that uses it. These programs find that.

## Running them

```
cargo build --release -p kiln_driver
cargo xtask test --compiler <release kiln++> tests/header-use
```

`cargo xtask stress` runs them too, with the other stress suites. They add
about 340 seconds of CPU time to it, 371 in all (release kiln, measured under
load, libstdc++ 14). About half of that is clang, which compiles the programs
as the oracle. Use a release kiln: a debug build compiles them about 13 times
as slowly.

**CI does not run this directory.** 18 more programs of the same set are in
`tests/conformance/` as `<section>/gnu23-*.cpp`, and every CI run takes those.

## What was measured, and what was not

- Libraries: libstdc++ 13, 14 and 16.1 as installed, where every program is
  compiled, linked and run; and libstdc++ 13 in a vendor toolset layout (a GCC
  toolchain under a sysroot), where the programs are only compiled. CI's images
  have libstdc++ 14 and 16.1, not 13.
- A few outputs differ between these libraries, for example the values that a
  distribution draws or the shortest digits of a `std::float16_t`. The programs
  check a property there that holds for all of them, not the value.
- **All of that was measured on x86-64. The programs of this directory were not
  run on aarch64.** Of the 18 in `tests/conformance/`, CI runs 16 there, and 2
  need x86-64. These 19
  programs of the set depend on the format of `long double`, on `__int128` or
  on `__float128`, so their output on aarch64 is unknown. They carry
  `requires: target-x86_64`: unmeasured there, not passing:
  `bfloat16-limits`, `float128-cmath`, `float128-format`, `float128-limits`,
  `float128-misc`, `float16-limits`, `float32-builtin-limits`,
  `gnu-cstdlib128`, `gnu-extnumeric`, `gnu-format-ld`, `gnu-format128`,
  `gnu-iota128`, `gnu-random-int128`, `gnu-stdfloattypes`, `gnu-traitsf128`,
  `limits`, `numbers`, and in `tests/conformance/` `gnu23-float128-charconv`
  and `gnu23-gnu-charconv128`.
- `<experimental/simd>` has no program yet: kiln does not compile it. Its
  programs are added after WP-5928.
- The parallel mode (`<parallel/...>`) has none: most of its headers include
  `omp.h`, which g++ has in a directory of its own. Kiln searches as clang
  does and does not find it there (WP-6089).
- `<experimental/contract>` has none either: GCC 16.1 no longer has the header.
- Clang rejects 19 of the 164 programs of the set. Most need the extended
  floating-point types (`std::float16_t` and the others), which it does not
  have. Each says so in a `skip(clang)` line.

## Adding a program

Write the output of g++ 13 into `stdout:` lines, or into a file under `Inputs/`
when it has blanks at the end of a line. Check that g++ 14 and 16.1 print the
same. Print nothing that depends on the time, the address space or the host.
A static library goes into `args:` as
`-Wl,--whole-archive,-lstdc++exp,--no-whole-archive`, because `args:` comes
before the source file on the command line.

Then compile the program with g++ 13 twice more and run it: with
`-fsanitize=address,undefined`, and with `-D_GLIBCXX_DEBUG`. Both must end with
exit status 0 and the same output. The first finds undefined behaviour, the
second a broken precondition of the library, such as an unsorted range given to
`std::inplace_merge`; the output of such a program proves nothing, even when
all compilers agree on it. All 164 programs were checked so. One exception:
`cxxabi.cpp` prints another type name with `_GLIBCXX_DEBUG`, where
`std::vector` is `std::__debug::vector`.

Print a result of every call: with the call deleted, the output must change.
