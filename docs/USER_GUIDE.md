# kiln user guide

This guide covers using kiln: installing it, using it from a build system,
choosing a language mode, working with the Oven's limits, and the flags
and environment variables that differ from clang. The complete
command-line contract is [spec/driver.md](../spec/driver.md). What a
version number promises is in [STABILITY.md](STABILITY.md). What does not
work yet is in [KNOWN_ISSUES.md](KNOWN_ISSUES.md).

## Install

kiln supports Linux on aarch64 and x86_64 and nothing else. Each
[GitHub release](https://github.com/christopherfretz/kiln/releases) has
two archives per architecture and a checksum file:

- `kiln-<version>-<triple>.tar.xz`: the compiler. `bin/kiln` has its debug
  information stripped but keeps its symbol table, so crash reports name
  functions.
- `kiln-<version>-<triple>-symbols.tar.xz`: the same tree with the
  unstripped binary. You only need it to debug kiln itself.
- `SHA256SUMS`.

```sh
sha256sum -c --ignore-missing SHA256SUMS
tar -xJf kiln-<version>-<triple>.tar.xz
export PATH=$PWD/kiln-<version>-<triple>/bin:$PATH
kiln++ --version
```

The tree is relocatable, so you can unpack it anywhere:

```
bin/kiln                      the C driver: .c, .h and .i inputs are C
bin/kiln++ -> kiln            kiln++ compiles every input as C++
bin/kiln-scan-deps -> kiln    the dependency scanner, also linked as
                              clang-scan-deps-22 and clang-scan-deps
lib/kiln/<major>/include/     clang's builtin headers, <contracts>
lib/kiln/<major>/predefines/  predefined macro sets
lib/kiln/<major>/share/       default sanitizer ignorelists
share/doc/kiln/               README, CHANGELOG, CONTRIBUTING, SECURITY,
                              licenses, COMPATIBILITY, KNOWN_ISSUES,
                              STABILITY, USER_GUIDE
```

kiln finds `lib/kiln/<major>` next to the binary on its own.
`-resource-dir=<dir>` or `KILN_RESOURCE_DIR` override that location (see
spec/driver.md, "Toolchain").

The released binaries are profile-guided builds: kiln was built once
instrumented, compiled a fixed training corpus, and was built again with
that profile (see [README.md](../README.md#profile-guided-build)). They
behave exactly like a plain build and compile faster: about 0.82x the
time of a plain build on both aarch64 and x86_64 (a geometric mean over
19 bench programs, in [status/perf.md](status/perf.md#pgo-build)).

To build the same archives from a checkout, run `cargo xtask dist --pgo`
(about three times as long as a plain build; it needs LLVM 22's
`llvm-profdata`). `cargo xtask dist` and `cargo build --release` build a
plain kiln. A packager whose own build is a stock `cargo build --release`
gets a profile-guided one with the `cargo xtask pgo-profile` pre-step
(README.md, "For packagers"). See
[CONTRIBUTING.md](../CONTRIBUTING.md).

### Run-time dependencies

kiln writes LLVM IR and runs LLVM's tools to finish the job, so you need:

- **LLVM 22 or LLVM 19, with clang**: kiln runs `opt`, `llc`,
  `llvm-as` and `clang++` from it. The `clang++` performs the link, so
  its linker, crt files and runtime libraries are the ones used. kiln
  writes IR in the selected LLVM's dialect. LLVM 20 and 21 are refused
  (`unsupported LLVM major N; kiln supports LLVM 19 and 22`). kiln takes
  the first usable installation of
  ([spec/driver.md](../spec/driver.md), "LLVM discovery"):
  1. `--llvm-dir=<dir>`;
  2. `KILN_LLVM_DIR`;
  3. a default compiled into the build by a packager
     (`KILN_DEFAULT_LLVM_DIR`);
  4. for LLVM 22, then LLVM 19: `llvm-config` or `llvm-config-<N>` on
     `PATH`, `/usr/lib/llvm-<N>` (Debian, Ubuntu), `/usr/lib64/llvm<N>`
     (Fedora), Homebrew on Linux's `llvm@<N>` and `llvm`, `/usr`, then
     `opt-<N>` or `clang++-<N>` on `PATH`.

  An installation is usable when it has `bin/opt`, `bin/llc` and
  `bin/clang++` and is LLVM 19 or 22. A directory you name with
  `--llvm-dir` or `KILN_LLVM_DIR` that is not usable is an error; kiln
  does not fall back to another one. When nothing is found, kiln lists
  the places it looked. `-fsyntax-only`, `-E` and `-S -emit-llvm` work
  without LLVM. `kiln++ --version` and `-v` print the choice as
  `LLVM backend: <major> (<dir>)`.
- **A C++ standard library.** The default is the system libstdc++ from
  the GCC installation clang would pick (GCC 14 is what kiln is tested
  with). For libc++, pass `-stdlib=libc++`; it comes from the LLVM
  directory. For reflection's `<meta>`, use GCC 16.1's libstdc++ with
  `--gcc-toolchain=` (see [Language modes](#language-modes)).
- **glibc 2.39 or newer** for the binary itself (Debian 13, Ubuntu
  24.04). Lowering that floor is tracked as
  [WP-943](BACKLOG.md).
- For coverage and sanitizers, also LLVM's compiler-rt runtimes (Debian:
  `libclang-rt-<N>-dev`).

On Debian 13, LLVM 19 is in Debian's own archive:
`sudo apt install clang-19 llvm-19 g++` (add `libclang-rt-19-dev` for
coverage or sanitizers). LLVM 22 comes from
[apt.llvm.org](https://apt.llvm.org). The packages for each
distribution, Fedora included, are in
[COMPATIBILITY.md](COMPATIBILITY.md#runtime-dependencies).

## Using kiln from a build system

`kiln++` accepts clang's command line and defines clang's predefined
macros (`__clang__`, `__clang_major__` 22, `__GNUC__` 4.2.1). In text,
`--version` says `kiln version <v>`. It never claims to be clang. Detail
for each build system, with the projects that validate it, is in
[COMPATIBILITY.md](COMPATIBILITY.md#build-systems).

- **CMake** works unchanged. It reports
  `The CXX compiler identification is Clang 22.1.8` and uses its Clang
  rules:

  ```sh
  CXX=kiln++ cmake -S . -B build
  # or: cmake -DCMAKE_CXX_COMPILER=kiln++ ...
  # C, too: CC=kiln (The C compiler identification is Clang 22.1.8)
  ```

  C++20 modules (`FILE_SET CXX_MODULES`) need CMake 3.28 or newer and
  the Ninja generator, as with clang. See [Modules](#modules).

- **Autotools** works unchanged: `./configure CC=kiln CXX=kiln++`. `AC_PROG_CXX`
  sees a GNU-compatible compiler through `__GNUC__`, and libtool
  queries the linker through `-print-prog-name=ld` and `-shared -v`, both
  of which kiln answers as clang does.
- **Meson** does not accept kiln directly. Meson requires the word
  `clang` in `--version` output, and kiln's banner does not contain it,
  so configure stops with `Unknown compiler(s)`. Use a wrapper that
  prints a clang-compatible line first, as kiln's own OSS harness does
  (`scripts/oss/kiln-cxx`):

  ```sh
  #!/bin/sh
  # kiln-meson: lets Meson recognise kiln++ as Clang
  [ "$1" = --version ] && echo "clang-compatible $(kiln++ -dumpversion) (kiln wrapper)"
  exec kiln++ "$@"
  ```

  Then run `CXX=kiln-meson meson setup build`. Meson reads this as
  Clang 22.1.8. See [KNOWN_ISSUES.md](KNOWN_ISSUES.md#build-systems).

Probe flags behave as clang 22.1.8's: `-dumpversion` prints `22.1.8`,
and `-dumpmachine`, `-print-search-dirs`, `-print-file-name=`,
`-print-prog-name=`, `-print-resource-dir`, `-print-target-triple` and
`-print-libgcc-file-name` are implemented (spec/driver.md, "Toolchain
probes"). For code that must tell kiln apart, test `__KILN__` and
`__KILN_MAJOR__`, `__KILN_MINOR__`, `__KILN_PATCH__`.

## Language modes

- **`-std=`**: `c++98` to `c++26` and their `gnu++` forms, with clang's
  aliases (`c++2c`, `c++23`/`c++2b`, ...). The default is clang 22's,
  `gnu++17`. Feature status per standard is in
  [STANDARD_SUPPORT.md](STANDARD_SUPPORT.md). kiln targets the C++26
  Croydon DIS draft.
- **Reflection** (P2996, `^^`, splices, `<meta>`) is on by default at
  `-std=c++26`. Turn it off with `-fno-reflection`. Below C++26 it is
  always off, and an explicit `-freflection` is accepted and ignored.
  The `<meta>` header itself comes from GCC 16.1's libstdc++ (neither
  libstdc++ 14 nor libc++ 22 ships one), so a program that includes it
  names that installation:
  `kiln++ -std=c++26 --gcc-toolchain=<GCC 16.1 prefix> refl.cpp`, where
  the prefix is the directory holding `lib/gcc/<triple>/16.1.0`. `^^`
  and splices need no header. Without it, the `'meta' file not found`
  error at C++26 carries a note naming the GCC installation (or libc++)
  kiln selected, and the prefix of a GCC 16 installation that `g++-16`
  or `g++` on `PATH` reports, if any.
  `-fkiln-reflection-mangling=gcc|kiln|kiln-hashed` chooses how a
  `std::meta::info` template argument is mangled. The default is `gcc`,
  GCC 16.1's `L Dm … E` form: objects that use reflections link with
  objects built by GCC 16.1. `kiln` (kiln's vendor `L u6__info … E` form)
  and `kiln-hashed` are experimental opt-ins (see
  [STABILITY.md](STABILITY.md)).
- **Contracts** (P2900: `pre`, `post`, `contract_assert`) are supported
  at C++26, and in earlier modes with `-fcontracts` (GCC 16.1's flag;
  `-fno-contracts` turns them off, `contract_assert` stays a C++26
  keyword). `-fcontract-evaluation-semantic=ignore|observe|enforce|quick_enforce`
  (GCC's spelling) selects the semantic for the translation unit. The
  default is `enforce`. A violation calls your own
  `handle_contract_violation` or the default one: libstdc++ 16's (in
  `libstdc++exp.a`, which kiln++ links when the GCC installation has it,
  at C++26 always and in earlier modes, as `g++` does, when `-fcontracts`
  or `-fno-contracts` is given; unlike g++, which needs the flag even at
  C++26; the same archive holds `<stacktrace>` and the other parts of
  libstdc++ whose ABI is not frozen, and `-nostdlib++` turns it off), or, with
  libc++ and older libstdc++, the one from kiln's `<contracts>`. By
  default a function checks its own preconditions and postconditions.
  GCC's `-fcontracts-client-check=pre` (or `all`) also checks the
  preconditions (or both kinds) at each direct call, in the caller, and
  `-fcontracts-definition-check=off` stops the function checking its
  own. Neither changes any symbol, and a PCH may be used with other
  values. `-fcontract-checks-outlined`,
  `-fcontract-disable-optimized-checks` and
  `-fcontracts-conservative-ipa` are not supported.
- **Allocation flags** (clang's and GCC's): `-fcheck-new` makes every
  new-expression test the allocation's result for null before it
  constructs the object. `-fno-aligned-new` (or
  `-fno-aligned-allocation`) stops over-aligned types from using the
  `std::align_val_t` forms of `operator new`; aligned allocation is on
  by default from C++17 and `-faligned-new` turns it on earlier.
  `-fnew-alignment=N` (or GCC's `-faligned-new=N`) sets the alignment
  plain `operator new` guarantees, which decides which types count as
  over-aligned. A PCH must be built with the same aligned-allocation
  flags as its users; `-fcheck-new` may differ.
- **Erroneous behaviour** (P2795) at C++26: an automatic variable of at
  most 4096 bytes that has no initializer is zero-filled at its
  declaration, so reading it gives zero instead of an indeterminate
  value. This differs from clang 22, which leaves it uninitialized.
  `[[indeterminate]]` on the variable opts that variable out, and
  `-ftrivial-auto-var-init=uninitialized` opts out the whole translation
  unit. Below C++26 nothing changes. Erroneous reads are still not
  constant expressions.
- **clang compatibility level.** kiln reproduces clang 22's observable
  behaviour by default: predefined macros, `__has_*` answers and the IR
  details that differ between releases. `-fclang-compat=19` selects
  clang 19's instead. This flag is independent of which LLVM installation
  is used.
- **clang extensions in C++** are accepted as clang accepts them, warned
  only under `-pedantic`. One example is C11 `_Generic(e, T: x, default: y)`,
  which also takes clang's type-operand form `_Generic(T, ...)`
  (`__has_extension(c_generic_selections)` is 1). Only the selected
  association is evaluated, including in constant expressions.
- **C**: `kiln` (not `kiln++`) treats `.c`, `.h` and `.i` as C and
  compiles them (`-std=c89`, `c99`, `c11`, `c17`, `c23` and `gnuNN`;
  default `gnu17`, as clang), with C's own rules where C differs from
  C++ and the GNU C extensions clang implements. C and C++ objects link
  together: C names are not mangled. `kiln` links as `clang` does (no
  libstdc++, no libm without `-lm`), so link C++ objects with `kiln++`.
  What C mode covers is in [CHANGELOG.md](../CHANGELOG.md), its gaps in
  [KNOWN_ISSUES.md](KNOWN_ISSUES.md#c-mode), and its measurements in
  [status/c-mode.md](status/c-mode.md).
- **Precompiled headers**: `-x c++-header` (or `-x c-header`) writes a
  PCH and `-include-pch` uses it, with clang's flags; since 1.2.0 the PCH
  carries a snapshot of the compiler's state. See
  [Precompiled headers](#precompiled-headers).

### Modules

C++20 modules work for `-fsyntax-only` and code generation from
`-std=c++20` on. They work in one invocation, where an importer compiles
the interface source it is given, and in clang's two-step build with
module files. kiln's module files use the `.pcm` extension and clang's
flags, but the format is kiln's own (spec/modules.md §11): kiln refuses
clang's module files with a diagnostic, and clang refuses kiln's.

- `--precompile m.cppm [-o m.pcm]` writes the module file of an interface
  or partition unit, and nothing else.
- `-c m.cppm -fmodule-output[=path]` writes the object and the module
  file in one compile. Without a path the module file goes next to the
  object (`-o x/m.o` gives `x/m.pcm`).
- `-c m.pcm` compiles a module file into the interface's object.
- `-fmodule-file=<name>=<path>` maps a module (or partition) name to a
  module file or to its interface source. kiln tells them apart by
  content, not by extension.
- `-fprebuilt-module-path=<dir>` searches `<dir>` for `<name>.pcm`, then
  `<name>.cppm`, `.ixx` or `.cpp` (a partition `M:P` as `M-P.*`).
- `import std;` and `import std.compat;` (with `-stdlib=libc++`) are
  built from libc++'s `std.cppm` and `std.compat.cppm` in
  `<prefix>/share/libc++/v1/`, beside the libc++ headers kiln uses (else
  in the LLVM directory's), and cached (see
  [The `std` module cache](#the-std-module-cache)).
- Header units (`import <h>;`) are found like `#include`.

To link, compile every module unit whose definitions you use, either as
an input of the same command or separately:

```sh
# one invocation
kiln++ -std=c++20 -fmodule-file=m=m.cppm m.cppm main.cpp -o prog
# two steps
kiln++ -std=c++20 -c m.cppm -fmodule-output -o m.o
kiln++ -std=c++20 -fmodule-file=m=m.pcm main.cpp m.o -o prog
```

A module file records the options it was built with that change meaning
(standard, target, language and codegen options). Importing it into a
compile with different options is an error naming each option, as in
clang. A missing, damaged or clang-built module file is a fatal error,
never a crash. Module files may only be read by the kiln build that wrote
them ([STABILITY.md](STABILITY.md#not-covered-may-change-in-any-release)).
Rebuild them when you upgrade kiln: another build's file is the fatal
error `module file 'm.pcm' was written by another build of kiln (...)`.

**Dependency scanning.** `kiln-scan-deps` is kiln's clang-scan-deps:
`kiln-scan-deps -format=p1689 -- kiln++ <flags> -c m.cppm` prints the
module dependencies as P1689r5 JSON, the same output as clang-scan-deps
22 (spec/driver.md, "Dependency scanning"). It is installed beside
`kiln++`, also as `clang-scan-deps-22` and `clang-scan-deps`, which is
where CMake looks first. CMake 3.28 or newer with Ninja therefore builds
`FILE_SET CXX_MODULES` targets with kiln and no extra configuration. To
name the scanner explicitly, for example behind a compiler wrapper, pass
`-DCMAKE_CXX_COMPILER_CLANG_SCAN_DEPS=<prefix>/bin/kiln-scan-deps`.

CMake's `import std;` support (`CXX_MODULE_STD`, 3.30+) also works: kiln
answers `-print-file-name=libc++.modules.json`, and CMake builds
`std.cppm` with kiln like any other module. It needs CMake's
experimental gate, `-stdlib=libc++` and `CXX_STANDARD 23`; the gate
values per CMake version are in
[COMPATIBILITY.md](COMPATIBILITY.md#c20-modules).

Header units work as in clang: `kiln++ -std=c++20 -fmodule-header h.h`
writes `h.pcm`, `-fmodule-header=user` or `=system` looks the header up
on the include path, and `-fmodule-file=h.pcm` imports it at
`import "h.h";`. Without a module file, kiln builds an imported header
unit from its source (clang requires the module file).

**The declaration image (experimental).** `-fkiln-bmi-image` is an
opt-in, off by default. At `--precompile` or `-fmodule-output` it also
writes a serialized image of the module's declarations into the module
file, and an import of that file builds the module from the image instead
of replaying the interface. Pass it on both the producing and the
importing compiles. Either side alone is harmless: no image is written,
or a present one is ignored. `-v` says whether an image was written and,
if not, why. It does not cover `import std;` yet, and the flag and the
format may change in any release
([STABILITY.md](STABILITY.md#not-covered-may-change-in-any-release)).

#### The `std` module cache

`import std;` and `import std.compat;` need no flags. The first compile
builds libc++'s module into a per-user cache, and later compiles with the
same configuration import it from there (spec/driver.md, "Module cache";
spec/modules.md §11.12).

- **Location.** `-fmodules-cache-path=<dir>`, else
  `$XDG_CACHE_HOME/kiln/modules` if `XDG_CACHE_HOME` is an absolute
  path, else `$HOME/.cache/kiln/modules`. Each configuration has its own
  entry, `<root>/<32 hex digits>/std.pcm` plus `std.stamp`.
- **Configuration.** `-std=`, `-fno-exceptions`, `-O` levels, `-D`/`-U`,
  the target, the libc++ headers and the kiln build each select a
  separate entry. `-g`, `-fPIC` and warning flags do not.
- **Turning it off.** `-fno-kiln-module-cache` (`-fkiln-module-cache`
  turns it back on; the last one wins) or an empty
  `-fmodules-cache-path=`. Without a home directory there is no cache.
  With the cache off, kiln builds the module from its source in every
  compile, as it does on a miss.
- **Precedence.** `-fmodule-file=std=<file>` or a `std.pcm` in a
  `-fprebuilt-module-path` directory wins over the cache.
- **Staleness.** An edited libc++ header is a miss, and the entry is
  rebuilt. So is an entry whose module file is damaged or was written by
  another build of kiln.
- **Failure is not an error.** An unwritable cache directory or a failed
  build falls back to building the module from its source.
- **Parallel builds** share the cache. One compile builds a missing
  entry and the others wait for it, for at most 120 seconds, then build
  the module themselves.
- **`-v`** says on standard error what became of each lookup:

  ```
  kiln++: module cache: using '<entry>/std.pcm' for 'std'
  kiln++: module cache: building 'std' into '<entry>/std.pcm'
  kiln++: module cache: module file '<entry>/std.pcm' is corrupt: <reason>; building 'std' from its source
  kiln++: module cache: cannot create '<dir>': <reason>; building 'std' from its source
  kiln++: module cache: waiting for another compile building 'std'
  kiln++: module cache: pruning '<root>'
  kiln++: module cache: removed unused '<entry>'
  ```

- **`-MD`/`-MMD`** list the entry's `std.pcm`, and `-MD` also lists the
  libc++ files it was built from.
- **Pruning.** Each entry is about 9 MiB. As clang does with its module
  cache, kiln prunes the cache: at most once per
  `-fmodules-prune-interval=<seconds>` (default 604800, 7 days), a
  compile removes every entry unused for
  `-fmodules-prune-after=<seconds>` (default 2678400, 31 days), such as
  those of an older kiln. 0 for either turns pruning off. Deleting the
  directory by hand (`rm -r ~/.cache/kiln/modules`) is safe when no
  compile is running.

A cached `std` costs about what building it in the compile costs, 1.5 s
and about 96 MiB for `import std;` plus a small `main`. The compile that
fills the cache takes about 2.5 s and 140 MiB (aarch64, spec/modules.md
§11.12 "Cost"). Module files hold sources, so importing one re-parses
them ([KNOWN_ISSUES.md](KNOWN_ISSUES.md#modules)).

## Precompiled headers

kiln takes clang's PCH command lines, so CMake's
`target_precompile_headers` works unchanged. By hand:

```sh
kiln++ -std=c++26 -x c++-header pch.h -o pch.h.pch      # build
kiln++ -std=c++26 -include-pch pch.h.pch -c main.cpp    # use
kiln++ -std=c++26 -include pch.h -c main.cpp            # finds pch.h.pch too
```

**What a PCH holds.** Since 1.2.0 a kiln PCH carries a *snapshot* of the
whole front end at the end of its header: macros, declarations,
templates and their instantiations, constant-evaluation results and
pragma state. A consumer restores it instead of processing the header
again. On `<bits/stdc++.h>` a `-fsyntax-only` consumer takes 0.57 s,
against 1.48 s without the snapshot and 0.67 s with clang 19's PCH
([status/pch.md](status/pch.md)). The file is larger (35.2 MB for
`<bits/stdc++.h>`; clang's is 26.7 MB). As with clang, a consumer that
restores does not show the header's warnings again; they were shown
when the PCH was built.

**When the snapshot is not used.** The consumer then processes the
header again (*replay*), as kiln 1.1 always did. A replay gives the same
result as including the header, so the build still succeeds; only the
time is lost.

- If the configuration differs from the PCH's (another `-std`, target,
  `-D` list, warning options or other options that change the header's
  meaning; a changed input file; a PCH from another kiln build), kiln
  warns once:
  `warning: precompiled header 'p.pch' was built with a different
  configuration (<why>); the header is processed again
  [-Wpch-snapshot-unused]`. Rebuild the PCH with the consumer's flags.
  An extra `-I` directory is fine as long as it does not change which
  file any of the header's `#include`s finds.
- A header whose state cannot be saved (for example one that ends inside
  a global module fragment) still gets its PCH, with `warning:
  precompiled header 'p.pch' cannot carry a snapshot (<why>); its
  consumers process the header again [-Wpch-snapshot-unused]`.
- Some consumers always replay without a warning: `-E` and `-M`, a
  module unit, a `-verify` compile whose header had diagnostics, and a
  PCH built with `-fno-kiln-pch-snapshot`. `-v` names the reason for any
  replay (`note: precompiled header 'p.pch': snapshot not used: <why>`).

**`-Werror`.** `-Wpch-snapshot-unused` is not turned into an error by a
plain `-Werror`, because it only reports lost time; it stays a warning
and the PCH is still written and used. Ask for it explicitly with
`-Werror=pch-snapshot-unused` (a producer that cannot save the snapshot
then fails and writes no PCH, and a consumer that would replay fails).
`-Wno-pch-snapshot-unused` silences it.

**Errors.** A PCH whose record does not match the compile is an error,
with clang's wording: another `-fclang-compat` level (`PCH file built
from a different branch`), other language options, another target, a `-D`
that the PCH defines differently, or a non-system header that changed
(`has been modified since the precompiled header was built`). Rebuild
the PCH. A PCH from kiln 1.0 or 1.1 is rejected as `uses an older
format`, and one from a later record format as newer. A PCH from another
kiln build, of the same version or not, is no error when nothing else
differs: kiln warns (`-Wpch-snapshot-unused`), names both builds and
processes the header again, so the result is that of including the
header. None is ever misread.
With `-include-pch <directory>`, kiln takes the first matching PCH of its
own build in the directory, by file name, and one of another build, with
that warning, only when there is no such PCH.
kiln never reads a clang PCH, nor clang a kiln one.

**Trust.** A PCH is a trusted build artifact, as clang's is: it is tied
to the exact kiln build that wrote it and to its input files, which kiln
checks (`-fkiln-pch-validate=mtime`, the default, compares size and
modification time and then content; `=content` always compares
content). Do not use a PCH from a source you would not take a compiler
from.

**Options.**

| Option | Effect |
|---|---|
| `-f[no-]kiln-pch-snapshot` | write and restore the snapshot (default on); `-fno-` writes none and always replays |
| `-fkiln-pch-snapshot=write\|load\|check` | write only, restore only, or restore *and* replay and report the first difference (debugging; three front-end runs) |
| `-fkiln-pch-validate=mtime\|content` | how a PCH's input files are checked |
| `-fkiln-pch-image[=...]`, `-fno-kiln-pch-image` | kiln 1.1's experimental declaration image, retired in 1.2.0: accepted and ignored, with `warning: '-fkiln-pch-image' is ignored: the precompiled header snapshot replaced it [-Woption-ignored]` |
| `KILN_SNAP_TIMING=1` (environment) | print `snapshot-timing:` lines: where the producer's and the consumer's time goes, and every restore or replay reason |
| `KILN_PCH_SNAPSHOT_PASSES=2` (environment) | make the producer take two passes (for comparing producer shapes) |

The full contract is spec/pch.md; the differences from clang's PCH are in
[COMPATIBILITY.md](COMPATIBILITY.md#precompiled-headers), and the open
items in [KNOWN_ISSUES.md](KNOWN_ISSUES.md#precompiled-headers).

## The Oven: compile-time evaluation

The Oven evaluates every constant expression: `constexpr` and `consteval`
calls, `static_assert`, template arguments, and reflection. Its budgets
are per evaluation and exact. When one is exceeded, the expression is not
a constant expression and kiln reports an error with a note at the point
where the limit hit, plus up to `-fconstexpr-backtrace-limit` call
frames.

| Flag | Limits | Default |
|---|---|---|
| `-fconstexpr-steps=N` | evaluation steps (statements, loop iterations, calls) | 1048576 |
| `-fconstexpr-ops-limit=N` | GCC's spelling; sets the same step budget | — |
| `-fconstexpr-depth=N` | call depth | 512 |
| `-fconstexpr-memory=N[k\|m\|g]` | live abstract memory per evaluation (kiln only) | 256 MiB |
| `-fconstexpr-backtrace-limit=N` | frames in the note backtrace; 0 shows all | 10 |
| `-ftemplate-depth=N` | template instantiation depth | 1024 |
| `-ftemplate-depth-N` | GCC's spelling of `-ftemplate-depth=N` (clang accepts it too) | — |
| `-fkiln-stack-size=N[k\|m\|g]` | the compiling thread's stack (kiln only; at least 4 MiB) | up to 1 GiB |

On Linux with a finite soft address-space limit, Kiln defaults to one
quarter of that limit for the compiling thread's stack, clamped to
4 MiB–1 GiB. Builds that raise `-ftemplate-depth` can reach the stack guard
sooner under a memory cap, with a clean fatal diagnostic.
`-fkiln-stack-size=1g` restores the 1 GiB reservation given sufficient
address space for both the stack and the compile.

For example, hitting the memory budget looks like this:

```
x.cpp:2:15: error: static assertion expression is not an integral constant expression
x.cpp:1:37: note: constexpr evaluation exceeded the memory limit of 1048576 bytes
```

The step limit prints `note: constexpr evaluation hit maximum step limit;
possible infinite loop?`, as clang does. Memory freed during an
evaluation is reclaimed during that evaluation, so the memory budget
counts live bytes, not total allocation. Running out of stack never
crashes kiln. It is a fatal `kiln: stack exhausted during …` error;
raise `-fkiln-stack-size` if you hit it.

### Reports and profiling

- `-fconstexpr-report=<path>` writes one NDJSON line per top-level
  evaluation of the translation unit (its location and kind, steps,
  bytes, peak memory, calls, allocations, wall time) and a final `total`
  line. The format is in spec/oven.md, "Reporting protocol".
- `-fkiln-instantiation-report[=all|json|text]` prints per-template
  instantiation counts, AST nodes, bytes and self/inclusive time. Use it
  to find which templates dominate a slow TU.
- `-fkiln-memory-report` prints kiln's arena usage by subsystem.
- `-ftime-trace` writes a Chrome trace of each compile, as clang's
  does: see [Time traces](#time-traces).
- `-fconstexpr-stats` and `-fconstexpr-profile` summarize where constant
  evaluation spent its time and memory, per function and per
  evaluation site: see [Constexpr profile](#constexpr-profile).

### Time traces

`-ftime-trace` writes a JSON trace of where a compile spends its time,
in the format of clang's `-ftime-trace`. Open it in
[Perfetto](https://ui.perfetto.dev) or `chrome://tracing`.

```
kiln++ -std=c++26 -c -ftime-trace foo.cpp           # writes foo.json
kiln++ -c -ftime-trace foo.cpp -o out/foo.o         # writes out/foo.json
kiln++ -c -ftime-trace=traces/ foo.cpp              # writes traces/foo.json
kiln++ -c -ftime-trace=t.json foo.cpp               # writes t.json
kiln++ -ftime-trace foo.cpp -o app                  # links; writes app-foo.json
kiln++ -ftime-trace=traces/ a.cpp b.cpp -o app      # links; traces/a-<hex>.json, traces/b-<hex>.json
kiln++ --precompile -ftime-trace m.cppm -o m.pcm    # writes m.json
```

- `-ftime-trace-granularity=<us>` drops events shorter than `<us>`
  microseconds (default 500; `0` keeps everything). The `Total <name>`
  rows still count the dropped events.
- `-ftime-trace-verbose` adds the file and line of each instantiated
  template and, for kiln's constant evaluator, one event per
  `consteval` / `constexpr` call (`ConstevalCall`, `ConstexprCall`)
  with the callee's name. Per-call events slow a call-heavy constant
  evaluation, so they are off by default.
- With `-fsyntax-only` no trace is written, and `-ftime-trace` warns
  `argument unused during compilation`, as clang does.
- A trace that cannot be written is reported (`unable to open output
  file`) without failing the compile, as clang does.

The events are clang's where kiln has the same phase: `ExecuteCompiler`,
`Frontend`, `Source` (one per included header), `ParseClass`,
`ParseFunctionDefinition`, `InstantiateClass`, `InstantiateFunction`,
`PerformPendingInstantiations`, `CheckConstraintSatisfaction`,
`BuildCFG`, `CodeGen Function`, `DebugType` and `DebugGlobalVariable`
(with `-g`), `WriteAST` (a module file or PCH), `Backend`, `Optimizer`,
`CodeGenPasses` and the LLVM passes inside them. Sema's own folds are
clang's `EvaluateForOverflow`, `EvaluateAsInt`, `EvaluateAsRValue` and
`EvaluateAsBooleanCondition`. Constant
evaluation appears as clang's `EvaluateAsInitializer` (a `constexpr`
variable; the detail is its name), `EvaluateAsRValue` (a
`static_assert`) and `EvaluateAsConstantExpr` (anything else, such as a
`consteval` call; the detail is the source range), plus kiln's
`OvenCompile` (a function compiled for the evaluator) and `OvenMetaOp`
(a reflection operation). To find the expensive `static_assert`s and
`constexpr` variables of a TU, sort the `EvaluateAs*` events by
duration, or read the `Total` rows. The event table is in
spec/driver.md, "Time trace".

### Constexpr profile

`-fconstexpr-stats` prints a short summary of the TU's constant
evaluation on stderr, one stable `constexpr: <group> key=value ...` line
per group, so it is easy to grep or diff between builds:

```
$ kiln++ -std=c++26 -fsyntax-only -fconstexpr-stats fib.cpp
constexpr: evaluations count=3 failed=0 immediate=1 wall-us=1858
constexpr: steps count=476
constexpr: calls count=179 memo-hits=8 memo-misses=13 memo-hit-rate=38.1%
constexpr: memory allocs=1 bytes=40 peak-live=40 reclaimed=40 peak-arena=40
constexpr: interned frozen-bytes=48 refl-bytes=0 static-bytes=16
constexpr: meta-ops count=0 splice-fast=0
constexpr: trials count=0 failed=0 steps=0 wall-us=0
constexpr: compile functions=3 wall-us=196
```

- `evaluations`: the TU's constant evaluations (`static_assert`s,
  `constexpr` variables, `consteval` calls, template arguments, ...),
  how many were not constant, how many were immediate (`consteval`)
  invocations, and their total time.
- `steps`, `calls`: the evaluator's steps (what `-fconstexpr-steps`
  limits) and calls, and how often a call's result was reused from the
  memo table.
- `memory`: constexpr `new` allocations, their bytes, the most bytes
  live at once in one evaluation, the bytes freed before the evaluation
  ended, and the evaluator's largest arena.
- `interned`, `meta-ops`: constant data kept for code generation, and
  reflection operations.
- `trials`: evaluations kiln attempted without the program asking (to
  decide whether an initializer is constant, or to fold an expression)
  and how many of them were not constant.
- `compile`: functions compiled to the evaluator's bytecode.

`-fconstexpr-profile` prints the top functions and the top evaluation
sites, ranked by steps:

```
$ kiln++ -std=c++26 -fsyntax-only -fconstexpr-profile fib.cpp
===-- kiln constexpr profile: fib.cpp --===
functions (top 3 of 3, by inclusive steps):
   calls    memo   incl steps   self steps    incl ms    self ms  peak bytes  functions
      19       8          354          354      0.053      0.053           0  fib [consteval]   (fib.cpp:1:15)
       1       0          105          105      0.039      0.039           0  sum   (fib.cpp:2:15)
       1       0           17           17      0.021      0.021          40  heap   (fib.cpp:3:15)
evaluation sites (top 3 of 3, by inclusive steps):
   evals  failed   incl steps   self steps    incl ms    self ms  peak bytes  evaluation sites
       1       0          354            0      2.477      2.417           0  consteval   (fib.cpp:5:9)
       1       0          105            0      0.107      0.067           0  init b   (fib.cpp:6:15)
       1       0           17            0      0.084      0.063          40  init c   (fib.cpp:7:15)
  total: 3 evaluations, 476 steps, 2.668 ms; 0 trials, 0 steps; 21 calls
```

- "incl" counts a function's callees, "self" does not. `memo` is how
  many of the calls were answered from the memo table without running.
  `peak bytes` is the most constexpr heap live during one call.
- `-fconstexpr-profile=json` writes the same rows as NDJSON on stderr;
  `-fconstexpr-profile=<file>` writes to a file, as JSON when the name
  ends in `.json`.
- `-fconstexpr-profile-limit=N` shows N rows per table (default 20;
  `0` shows all).

Step and call counts are exact and the same on every run; times are
wall-clock. Without either flag kiln keeps no profile, so it costs
nothing. With `-fconstexpr-stats` the cost is negligible;
`-fconstexpr-profile` times every constexpr call, which slows a
call-heavy evaluation (see spec/landed/oven/WP-1116.md). A module
importer reports only its own evaluations, not the module's. The
format is in spec/driver.md, "Constexpr profile".

The `-fkiln-*` report flags and their formats are experimental and may
change in a minor release ([STABILITY.md](STABILITY.md)).

## Flags

kiln implements clang's driver flags for the Linux targets. A flag clang
has and kiln does not is an error (`unknown argument`, or `'<flag>' is
not supported by kiln`), so a build never silently loses a flag's
effect. The few flags that are accepted with no effect are listed in
[KNOWN_ISSUES.md](KNOWN_ISSUES.md#flags-and-attributes). `kiln++ --help`
lists the common flags by group and marks the kiln-only ones `[kiln]`.
The full list is spec/driver.md, "Options".

### kiln-only flags

| Flag | Effect |
|---|---|
| `-fconstexpr-memory=N[k\|m\|g]` | Oven memory budget (above) |
| `-fkiln-stack-size=N[k\|m\|g]` | compiling thread's stack (above) |
| `-fclang-compat=19\|22` | which clang release's behaviour to reproduce (default 22) |
| `--llvm-dir=<dir>` | the LLVM installation to use (see [Run-time dependencies](#run-time-dependencies)) |
| `-fkiln-reflection-mangling=gcc\|kiln\|kiln-hashed` | mangling of reflection template arguments (default `gcc`, link-compatible with GCC 16.1) |
| `-fkiln-instantiation-report[=all\|json\|text]`, `-fkiln-memory-report` | reports (above) |
| `-fconstexpr-stats`, `-fconstexpr-profile[=text\|json\|<file>]`, `-fconstexpr-profile-limit=N` | constexpr profile (above) |
| `-f[no-]kiln-module-cache` | use the `std` module cache (default on; see [The `std` module cache](#the-std-module-cache)) |
| `-f[no-]kiln-rtti-local-marker` | GCC's `*` in front of the `type_info` name of a type local to the translation unit (one in an unnamed namespace, a local class of a non-inline function, ...), so that libstdc++ never takes two units' same-named local types for one type in `==`, `catch` or `dynamic_cast`; default: on with libstdc++, off with `-stdlib=libc++`. Use it when the driver cannot see which library you use (`-nostdinc++` with your own include path) |
| `-fkiln-source-path-style=clang\|gcc` | how `__builtin_FILE()` and `std::source_location` spell a file name: as clang does (default) or as GCC does |
| `-f[no-]kiln-pch-snapshot[=write\|load\|check]` | the PCH snapshot (default on; see [Precompiled headers](#precompiled-headers)) |
| `-fkiln-pch-validate=mtime\|content` | how a PCH's input files are checked (default `mtime`: size and time, then content) |
| `-f[no-]kiln-bmi-image` | experimental, off by default: write and use the declaration image in module files (see [Modules](#modules)) |
| `-f[no-]kiln-debug-source-checksum` | MD5 checksums of source files in the DWARF 5 line table (default on; see [Debug information](#debug-information)) |
| `-fmason-metadata[=min\|default\|detail\|all]`, `-fno-mason-metadata` | off by default: write a `.mason.meta` section of metadata for the mortar linker's link-time checks into each object (today a summary of the translation unit's ABI-affecting options, a row for each inline function or variable, template instantiation and explicit specialization the object defines, with a hash of its type (the body is not hashed yet), and, from `default` up, the type of every external function and variable the object defines or uses, and a hash of the layout of the C++ classes it uses and the enumerations it refers to; `default` stores C++ functions' types as hashes only, `detail` and `all` also as text for the linker's messages, and add each class's and enumeration's members, bases, vtable slots and enumerators, so the linker can name the first difference); other linkers drop it |
| `-f[no-]mason-metadata-system-unit` | off by default; with `-fmason-metadata`, treat this translation unit as part of the implementation: every definition and type row of `.mason.meta` is marked as coming from a system header, so the mortar linker treats it as it treats the standard library's own rows (for building a standard library such as libc++ and libc++abi from its sources, whose headers are user headers there), and the unit summary says `unit.system` = `yes`; nothing else in the section and no diagnostic changes |
| `-fkiln-reproducible-time` | fixed `__DATE__`/`__TIME__`/`__TIMESTAMP__` (see [Environment variables](#environment-variables)) |
| `-fkiln-outline-expansions=N`, `-fkiln-dump-cfg`, `-fkiln-cfg-stats`, `-fkiln-cfg-max-elems=N` | internal tuning and debugging of the codegen CFG |

All `-fkiln-*` flags are experimental, except the PCH snapshot and validation flags (1.2.0).

### Flags that behave differently from clang

- `-f[no-]contracts` and `-fcontract-evaluation-semantic=` are GCC's
  options. clang 22 has no P2900 contracts.
- `-fconstexpr-ops-limit=` (GCC's) is accepted and sets the step budget.
- At `-std=c++26`, uninitialized automatic variables are zero-filled
  (P2795 erroneous behaviour; see [Language modes](#language-modes)), as
  if `-ftrivial-auto-var-init=zero` were given. clang 22 does not do
  this. `-ftrivial-auto-var-init=uninitialized` and `[[indeterminate]]`
  opt out.
- The PGO flags are rejected (see [Coverage](#coverage)).
- `--target=` accepts only aarch64 and x86_64 Linux triples.
- `kiln++` warns about a `.c` input and compiles it as C++, as
  `clang++` does; `kiln`, or `-x c`, compiles it as C.
- The full list of intentional differences is spec/driver.md,
  "Deviations from clang 19".

### Floating-point flags

`-ffp-model=precise|strict|fast|aggressive`, `-f[no-]fast-math`,
`-Ofast`, `-ffp-contract=`, `-f[no-]honor-nans` and the other value
flags behave as in clang 22 (at `-fclang-compat=19`, as in clang 19,
which has no `aggressive`). The complex-arithmetic flags work too:
`-fcomplex-arithmetic=full|improved|promoted|basic`,
`-f[no-]cx-limited-range` and `-f[no-]cx-fortran-rules`, with clang's
`-Woverriding-complex-range` warnings (clang 19's
`-Woverriding-option` at `-fclang-compat=19`). `promoted`, which
`-ffp-model=fast` selects, divides complex numbers in the next wider
floating type (`_Float16` in `float`, `float` in `double`, `double` in
`long double`). `long double` has no wider type, so its division uses
Smith's algorithm, and kiln warns once per such type at the end of the
file (`-Whigher-precision-for-complex-division`), as clang 22 does.

## Environment variables

| Variable | Effect |
|---|---|
| `KILN_LLVM_DIR` | LLVM installation to use, if `--llvm-dir` is not given; otherwise kiln searches (see [Run-time dependencies](#run-time-dependencies)) |
| `KILN_BACKEND`, `KILN_HOD`, `KILN_HOD_STRICT` | experimental: the object back end (`llvm`, the default, or `hod`) if `-fkiln-backend=` is not given, the hod executable if `--hod=` is not given, and `1` to make a hod failure an error instead of a fallback to `llc`; the fallback's warning, `-Whod-fallback`, is not turned into an error by a plain `-Werror`, only by `-Werror=hod-fallback` (spec/driver.md, "Back-end selection") |
| `KILN_RESOURCE_DIR` | resource directory (builtin headers, predefines), if `-resource-dir` is not given |
| `KILN_REPRODUCIBLE_TIME`, `SOURCE_DATE_EPOCH` | fixed values for `__DATE__`, `__TIME__`, `__TIMESTAMP__` (spec/driver.md, "Reproducible time") |
| `XDG_CACHE_HOME`, `HOME` | where the `std` module cache lives when `-fmodules-cache-path=` is not given (see [The `std` module cache](#the-std-module-cache)) |
| `TMPDIR` | where crash reproducers go when `-fcrash-diagnostics-dir` is not given (default `/tmp`) |
| `KILN_BACKTRACE=1` (or `RUST_BACKTRACE=1`) | add kiln's own backtrace to a crash report |
| `LLVM_PROFILE_FILE` | at run time, where an `-fprofile-instr-generate` program writes its profile (LLVM's runtime) |

Packagers can set `KILN_DEFAULT_LLVM_DIR` and `KILN_DEFAULT_GCC` when
building kiln, to compile in an LLVM directory to try before the search
or a GCC driver outside `/usr` (spec/driver.md, "LLVM discovery" and
"GCC installation"). When kiln is started under the name of a GCC driver
(`argv[0]` is `/opt/gcc-16/bin/g++`, as a tool that replays a compilation
database does), it uses that driver's own GCC instead. Such a command may
also have GCC's code-generation options. kiln does what
`-fno-lifetime-dse`, `-fstack-reuse=`, `-falign-functions=` and
`-malign-functions=` ask for. With `-fstack-reuse=none` no two objects of a
function share a place, variable length arrays excepted; a store that nothing
reads by the language's rules can still be removed, as in g++. kiln ignores an
option that only chooses how GCC optimizes; `-v` lists those. Any other option
of GCC's that kiln does not know is an `unknown argument` error, as it is with
every other program (spec/driver.md, "Options of a GCC driver's command", has
both lists).

`KILN_GIT_SHA` is the
commit that `--version` and a crash report name (7 to 40 hex digits). Without
it the build takes the commit of the checkout it is in, and a build from a
source archive says `unknown`. A checkout whose git directory is named only by
`GIT_DIR`, `GIT_WORK_TREE` or `GIT_COMMON_DIR` needs `KILN_GIT_SHA`: the build
ignores those variables.

Experimental: `cargo xtask kiln-hod build --profile release` builds a
`kiln`/`kiln++` with the hod back end linked in (the `kiln_hod/`
workspace; it fetches hod from GitHub at a pinned revision). With
`-fkiln-backend=hod` it compiles objects in its own process instead of
running a `hod` executable; without the flag it is the stock compiler.
`--version` names the built-in back end, a module hod declines takes the
`llc` route as before, and `KILN_HOD_STRICT` and `-Whod-fallback` work
as for the external route (spec/driver.md, "In-process back end").

## Debugging, sanitizers and coverage

### Debug information

`-g` and its levels (`-g1`, `-gline-tables-only`, `-g2`, `-g3`), `-gdwarf-2`
to `-gdwarf-5`, `-fstandalone-debug`, `-fdebug-prefix-map=` and the other
clang debug flags emit DWARF that gdb and lldb read as they read
clang's. A flag kiln cannot honour is an error, not ignored. The details
are in spec/driver.md, "Debug information flags", and
[status/debuginfo.md](status/debuginfo.md).

`-fno-kiln-debug-source-checksum` (kiln only) leaves the MD5 checksum of
each source file out of the DWARF 5 line table. With it, an edit that
does not move any line, such as changing a comment in a header, leaves
the objects that include the header byte-identical, so an incremental
linker such as mortar does not process them again. What is lost: a
debugger can no longer tell that a source file changed after the build
(lldb compares the checksum to warn about stale sources). Use it for
development builds; the default, `-fkiln-debug-source-checksum`, keeps
the checksums as clang does.

### Sanitizers

`-fsanitize=` supports `address`, `hwaddress`, `thread`, `memory`,
`leak`, `fuzzer`, `fuzzer-no-link`, `undefined`,
`unsigned-integer-overflow` and `unsigned-shift-base`, with clang's
groups and the `-fsanitize-recover`/`-fsanitize-trap` options. The
runtime is the linking `clang++`'s. Other sanitizers (cfi, dataflow,
safe-stack, kcfi, memtag, ...) are rejected. `-fsanitize-ignorelist=`,
`-ftrapv` and `-fsanitize-merge=` work. A few `undefined` checks are not
done yet; see [KNOWN_ISSUES.md](KNOWN_ISSUES.md#sanitizers-and-coverage).

Sanitizer coverage works as in clang: `-fsanitize-coverage=` with any of
clang's features (`trace-pc-guard`, `trace-pc`, `inline-8bit-counters`,
`inline-bool-flag`, `pc-table`, `trace-cmp`, `trace-div`, `trace-gep`,
`trace-loads`, `trace-stores`, `stack-depth`, `control-flow`,
`indirect-calls`, `no-prune`, and the `func`/`bb`/`edge` insertion
points), `-fno-sanitize-coverage=` to take features back, and
`-fsanitize-coverage-allowlist=`/`-fsanitize-coverage-ignorelist=` to
limit it to, or keep it from, some files (`src:`) and functions
(`fun:`). `-fsanitize=fuzzer` turns on libFuzzer's feature set, which
these flags adjust. `__attribute__((no_sanitize("coverage")))` exempts a
function. A callback-based feature (`trace-pc-guard`, `trace-cmp`, ...)
needs no runtime when the program defines the callbacks itself:

```sh
kiln++ -fsanitize-coverage=trace-pc-guard app.cpp callbacks.cpp -o app
```

The deprecated forms (`-fsanitize-coverage=1`, `trace-bb`,
`8bit-counters`, an insertion point alone) warn as in clang.
`-fsanitize-coverage-stack-depth-callback-min=<n>` (clang 22) works
when kiln uses LLVM 22; with LLVM 19, which lacks it, it has no effect.
See spec/driver.md, "Sanitizers".

### Coverage

- `--coverage` (gcov line coverage) works. `llvm-cov gcov` reports the
  same line counts as for clang 19.
- `-fprofile-instr-generate[=<file>]` (source-based coverage counters)
  works. `llvm-profdata show --counts` matches clang 19.
- `-fprofile-instr-generate -fcoverage-mapping` (source-based coverage
  with `llvm-cov show`/`report`/`export`) works as with clang:

  ```sh
  kiln++ -fprofile-instr-generate -fcoverage-mapping -O0 app.cpp -o app
  LLVM_PROFILE_FILE=app.profraw ./app
  llvm-profdata merge -o app.profdata app.profraw
  llvm-cov report ./app -instr-profile=app.profdata
  llvm-cov show ./app -instr-profile=app.profdata
  ```

  The mapping is clang 19's in every `-fclang-compat` mode; use the
  `llvm-profdata`/`llvm-cov` of the LLVM you link with.
  `-fcoverage-compilation-dir=` and `-fcoverage-prefix-map=` behave as in
  clang. Unused inline and static functions show as 0%.
- Profile-guided optimization (`-fprofile-generate`, `-fprofile-use`,
  `-fprofile-instr-use`, `-fprofile-sample-use`, `-fcs-profile-generate`)
  is not part of 1.0 and is rejected with an error that says so.

Both coverage modes link LLVM's profile runtime (Debian:
`libclang-rt-<N>-dev`).
See [COMPATIBILITY.md](COMPATIBILITY.md#coverage-and-profiling).

## Targets and LLVM versions

- **Targets:** `aarch64-unknown-linux-gnu` and `x86_64-unknown-linux-gnu`
  (and their clang aliases). The default is the host. Any other `--target`
  is `unsupported target`. `-march=`, `-mcpu=`, AArch64's feature flags
  and x86 `-m<feature>` flags such as `-mavx2` work, as do x86 function
  multiversioning and `-mgeneral-regs-only` (no floating-point or vector
  registers, as clang: on AArch64 a function or call that passes a
  floating-point value is an error, on x86-64 `long double` is). A few x86 code-generation flags do not yet; see
  [KNOWN_ISSUES.md](KNOWN_ISSUES.md#platforms).
- **LLVM:** 22 (preferred when both are installed) and 19, chosen as in
  [Run-time dependencies](#run-time-dependencies). The LLVM major version
  selects the IR dialect kiln writes. It does not change the language:
  language and macro behaviour follow `-fclang-compat`, which defaults to
  22 whichever LLVM is used. LTO (`-flto`, `-flto=thin`) works with the
  selected LLVM.
- **LTO objects:** with `-flto`, kiln's object files are LLVM bitcode of
  the selected LLVM (22 when it is installed). Link them with the same
  LLVM's driver, linker plugin or `lld`. A target linked by an older
  driver, for example a C library linked by clang-19, fails with
  `Unknown attribute kind ... (Producer: 'LLVM22...' Reader: 'LLVM 19...')`.
  clang has the same rule: bitcode is read only by the same or a newer
  LLVM. See [KNOWN_ISSUES.md](KNOWN_ISSUES.md#build-systems).

## Crashes

When kiln crashes it prints an internal compiler error report instead of
a panic:

```
kiln++: error: internal compiler error: <message>
kiln++: note: while compiling 'foo.cpp' (phase: parse, at foo.cpp:12:1)
...
kiln++: note: preprocessed source and associated run script are located at:
kiln++: note: diagnostic msg: /tmp/foo-3fa9c1.ii
kiln++: note: diagnostic msg: /tmp/foo-3fa9c1.sh
```

The `.ii` and `.sh` are a reproducer. Please attach both, with the whole
report, to an issue. [REPORTING-BUGS.md](REPORTING-BUGS.md) explains the
report, how to reduce a reproducer, and the controls:
`-fcrash-diagnostics-dir=<dir>`, `-fno-crash-diagnostics` and
`KILN_BACKTRACE=1`.

Exit status: 0 on success, 1 when an error was reported (including after
a crash), and 70 after a crash under `-fno-crash-diagnostics` or when
kiln cannot create its compile thread (lower `-fkiln-stack-size=`).

If a crash looks security-relevant, for example it is triggered by
untrusted input in a service that compiles it, follow
[SECURITY.md](../SECURITY.md) instead of filing a public issue.
