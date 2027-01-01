# spec: kiln_driver — the `kiln` and `kiln++` command lines

`kiln` is a clang-compatible driver. Like clang and clang++ it is one
driver under two names: `kiln++` compiles every input as C++, `kiln` picks
the language by extension (see "Driver modes"). C++ is kiln's language, so
`kiln++` is the name to use; xtask, the docs and the examples here invoke
it. A command line that clang 19 accepts
for preprocessing means the same thing to kiln. An option kiln does not
implement is an error, never silently ignored (the exceptions are listed
where they apply: "Codegen flags" class 2, the debug flags with no effect,
the PCH flags with no effect, `-target-feature` on x86-64 and the options
the dependency scanner ignores). The oracle is Debian's
`clang++-19` / `clang-19` on aarch64 and x86_64 Linux.

Three actions are implemented:

- preprocessing: `-E`, `-M`, `-MM`, and `-MD`/`-MMD` alongside `-E`
  (`-MD`/`-MMD` also go with the other actions: "Dependency output");
- `-fsyntax-only [-fdump-ast] [-fdump-record-layouts]
  [-fdump-vtable-layouts]`, which runs
  WP-048's parser and Sema;
- code generation (WP-052b): `-S -emit-llvm`, `-c -emit-llvm`, `-S`, `-c`
  and linking (see "Code generation").

Crate layout (each part is replaceable on its own):

| module | job |
|---|---|
| `args` | parse argv into `Args`: no diagnostics, and no file system but for the program of a command with an option of GCC's that kiln does not know ("Options of a GCC driver's command") |
| `toolchain` | target, `-std=`, resource dir, GCC/libc++ detection, the system search directories |
| `pp_cmd` | one `-E` job: predefines, search list, preprocessor (WP-015's `IfEval` and `ClangFeatures`), printer, dependency list |
| `syntax_cmd` | one `-fsyntax-only` job: parser, Sema, record-layout dump, AST dump |
| `codegen_cmd` | the codegen path: phases, output names, the step plan, `-###`, the in-process frontend (parser, Sema, `kiln_codegen::emit`) |
| `link` | the external commands (`llc`, `llvm-as`, `clang++`): rendering and running them |
| `constexpr_opts` | the `-fconstexpr-*` flags: Oven limits for the parser's Sema, the report |
| `deps` | Make-style dependency output |
| `time` | reproducible `__DATE__`/`__TIME__`/`__TIMESTAMP__` |
| `lib` (`run`, `run_as`) | orchestration, driver diagnostics, outputs, exit status |
| `main` | the `kiln` binary: `run_as(argv[0], ...)` on a big-stack thread |

## Options

Options are parsed the way clang parses them. A valued option takes its
value joined (`-Ifoo`, `-std=c++20`, `--target=x`) or as the next argument
(`-I foo`, `-target x`). `-std`, `--sysroot`, `-resource-dir`, and
`-target`/`--target` also accept `=`. A lone `-` and any argument not
starting with `-` are inputs. Linker inputs (`-l<lib>`, `-Wl,<args>`,
`-Xlinker <arg>`, `-rpath <dir>`, `-z <arg>`, `-r`) count as inputs for `no input files`, as clang's: with
nothing else, `kiln++ -Wl,--version` runs the link step alone (the
linker prints its version; Meson's linker probe, WP-920), and `-c
-Wl,--version` warns `'linker' input unused`.

| option | effect |
|---|---|
| `-E` | preprocess to standard output (or `-o`) |
| `-P` | no line markers |
| `-C`, `-CC` | keep comments (`-CC`: also in macro expansions) |
| `-dM` | print the macro table at the end instead of the text |
| `-o <file>` | output file (`-` is standard output) |
| `--driver-mode=g++`, `--driver-mode=gcc` | hidden (not in `--help`): the driver mode, overriding the program name; the last wins, wherever it is (see "Driver modes") |
| `-x <lang>` | language of the following inputs: `c`, `c-header`, `cpp-output` -> C; `c++`, `c++-header`, `c++-cpp-output`, `c++-module` -> C++; `none` resets |
| `-std=<std>` | `c++98`..`c++26`, `gnu++NN`, the `0x/1y/1z/2a/2b/2c` aliases; C: `c89/c99/c11/c17/c23/c2y`, `gnuNN`, `iso9899:*` (clang's whole list; "Language mode") |
| `-ansi`, `--ansi` | `-std=c89` for C, `-std=c++98` for C++; the last of it and `-std=` wins |
| `-D`, `-U` | command-line macros, in order |
| `-include <file>` (joined or separate) | `#include "<file>"` at the end of the predefines' `<command line>` section, after the `-D`/`-U` macros, in order (clang `AddImplicitInclude`); found from the working directory first, then the `"..."` search chain |
| `-imacros <file>` (joined or separate; `--imacros <file>`, `--imacros<file>`, `--imacros=<file>`; `-imacros=f` names the file `=f`) | the file is read for its macros only: its directives run, its text is discarded (spec/pp.md "`-imacros`"). All `-imacros` come before all `-include`s, whatever the order, each as `#__include_macros "<file>"` and `##` in the predefines (clang `AddImplicitIncludeMacros`); found as an `-include` is; in the dependency output and the lookup log as an `-include` is. A PCH consumer with `-imacros` replays the PCH (the snapshot restore is refused quietly: the `-imacros` come before the PCH) |
| `-I`, `-iquote`, `-isystem`, `-idirafter`, `-cxx-isystem` | user search directories; `-I=dir` is relative to the sysroot |
| `-iprefix <p>`, `-iwithprefix <dir>`, `-iwithprefixbefore <dir>` (each joined or separate; `-iprefix=p` is the prefix `=p`); GCC's `--include-prefix`, `--include-with-prefix`, `--include-with-prefix-after`, `--include-with-prefix-before` (separate or `=`-joined) | `-iprefix` sets the prefix (initially empty) that each later `-iwithprefix`/`-iwithprefixbefore` joins onto its directory as written (no sysroot `=`). `-iwithprefix` adds `<p><dir>` to the `-idirafter` group (a system directory), after the system directories and before every `-idirafter` wherever written; `-iwithprefixbefore` adds it to the `-I` group, after every `-I` wherever written (clang `ParseHeaderSearchArgs`, whose loops add `-I`, then these in order, then `-idirafter`). `-MJ` writes the aliases as the option they stand for |
| `-nostdinc`, `-nostdinc++`, `-nostdlibinc`, `-nobuiltininc` | drop toolchain directories (see "Toolchain") |
| `--sysroot`, `-isysroot` | sysroot (`-isysroot` wins for headers) |
| `-resource-dir <dir>` | the builtin headers are in `<dir>/include` |
| `-stdlib=libstdc++` / `libc++` | C++ standard library headers (default libstdc++) |
| `--gcc-toolchain=<dir>` | joined only: the GCC installation search looks under `<dir>`, before the command's own GCC and `<sysroot>/usr` (see "GCC installation") |
| `--gcc-install-dir=<dir>` | joined only: `<dir>` (`.../lib/gcc/<triple>/<version>`) is the GCC installation; wins over `--gcc-toolchain=`; without a `crtbegin.o` in it, `'<dir>' does not contain a GCC installation` and no GCC |
| `--llvm-dir=<dir>` | joined only, last wins (WP-1016): `<dir>` is the LLVM installation kiln drives ("LLVM discovery"); not one, or not LLVM 19 or 22, is an error |
| `-fexperimental-library`, `-fno-experimental-library` | libc++'s experimental library: `__has_feature(experimental_library)` and `__has_extension(experimental_library)` are 1 (a `kiln_pp` feature overlay, as clang's cc1 flag; libc++ derives `_LIBCPP_ENABLE_EXPERIMENTAL` from it), and the link step gets `-fexperimental-library` (clang adds `-lc++experimental`); the last wins (`Args::experimental_library`, WP-461) |
| `--target=<triple>` | `aarch64`/`arm64` or `x86_64`/`amd64` Linux; anything else is an error |
| `-march=<arch>[+ext...]`, `-mcpu=<cpu>[+ext...]`, `-msve-vector-bits=<N\|scalable>`, `-target-feature <±feat>` (usually via `-Xclang`) | AArch64 target features and the `__ARM_*` predefines ("Target features" below, WP-459, WP-469) |
| `-mgeneral-regs-only` | no floating-point or vector registers: AArch64 disables `fp` and its dependents ("Target features"), x86-64 adds `-x87,-mmx,-sse` in place ("x86-64 target features"; WP-1804) |
| `--embed-dir=<dir>` | `#embed` search directory |
| `-M`, `-MM`, `-MD`, `-MMD`, `-MF`, `-MT`, `-MQ`, `-MP`, `-MG` | dependency output (see below) |
| `-fmodule-file-deps`, `-fno-module-file-deps` | list the module files imports read in the dependency output (on by default for `--precompile`; "Dependency output", WP-1051); the last wins |
| `-MJ <file>` | the JSON compilation-database fragment (see "`-MJ`", WP-920) |
| `-dumpversion`, `-dumpmachine`, `-print-*` | toolchain probes (see "Toolchain probes", WP-920) |
| `-trigraphs`, `-ftrigraphs`, `-fno-trigraphs` | trigraphs (default: on only for strict C and C++ before 17) |
| `-f[no-]dollars-in-identifiers` | `$` in identifiers (default on) |
| `-O*` | also selects `llc`'s level and the `opt` pipeline, and is passed to the link (see "Code generation") |
| `-disable-llvm-passes` (usually after `-Xclang`) | no `opt` run: `-emit-llvm` writes the frontend's IR (see "IR optimization") |
| `-O*`, `-f[no-]exceptions`, `-f[no-]cxx-exceptions`, `-f[no-]rtti`, `-f[no-]char8_t`, `-ffreestanding`, `-fhosted`, `-pthread`, `-f[no-]threadsafe-statics`, `-f[no-]sized-deallocation` | change predefined macros only (see "Predefines"); `-f[no-]char8_t` also reaches the lexer, the parser and sema (`ParseOptions::char8`, `PpOptions::char8`: the `char8_t` keyword and the type of `u8` literals, spec/lex.md "-fno-char8_t", WP-808); `-fno-sized-deallocation` also reaches sema (`ParseOptions::sized_deallocation`: no implicit sized global `operator delete`, none preferred, spec/sema.md "`-fno-sized-deallocation`", WP-808); `-fno-rtti` also makes sema reject `typeid` and `dynamic_cast` to a class, and codegen leave vtables' RTTI slots null (`CodegenOptions::rtti`, spec/codegen.md "RTTI", WP-720) |
| `-f[no-]access-control` | `ParseOptions::access_control` (default on, last wins): off, sema treats every member, base and friend redeclaration as accessible, in SFINAE too (clang `LangOptions::AccessControl`, which returns `AR_accessible` from every check). It is in the PCH/BMI fingerprint ("C++ access control"); reflection's `access_context` queries are unaffected (WP-1467) |
| `-f[no-]short-enums` (WP-1461) | the last wins (default off, as clang and GCC on the Linux targets): `ParseOptions::short_enums` lays out every enumeration without a fixed underlying type as `__attribute__((packed))` does (the smallest of `signed char`/`short`/`int`/... or `unsigned char`/`unsigned short`/`unsigned int`/... that holds its values, promoting to `int`; clang `ActOnEnumBody`), in C and C++. It is part of the module-file fingerprint and the PCH language options (`short enum types`), so units built with and without it do not mix (spec/modules.md §11.4). No predefined macro changes (clang 19 defines none) |
| `-f[no-]builtin`, `-fno-builtin-<name>` (repeatable), `-ffreestanding`, `-fhosted` | clang's library-builtin switches (WP-808): `Args::no_builtin()` is the last `-f[no-]builtin` negative or the last `-ffreestanding` / `-fhosted` freestanding (`-fbuiltin` does not cancel `-ffreestanding`); `Args::no_builtin_fns()` the sorted `-fno-builtin-<name>` names, none under `no_builtin()` (the clang driver drops them). They reach sema (`ParseOptions::no_builtin{,_fns}`: no library-builtin recognition, spec/sema.md §5.4), codegen (`CodegenOptions::no_builtin{,_fns}`, spec/codegen.md "no-builtin") and the feature queries (`__has_builtin` of a library builtin is 0, spec/pp.md) |
| `-fsigned-char`, `-funsigned-char` (`-fno-unsigned-char`, `-fno-signed-char` are their synonyms; the last one wins) | the signedness of plain `char` ([basic.fundamental]/7), overriding the target's (signed on x86-64, unsigned on AArch64): it sets `TargetTypes::char_signed` of the `kiln_abi::Target` the parser, sema, the Oven and codegen use, the `#if` evaluator's character type ([cpp.cond]), and adds or removes `__CHAR_UNSIGNED__` as clang 19 does (see "Predefines") |
| `-finput-charset=<v>`, `-fexec-charset=<v>` | the source and execution character sets ([lex.charset]/1, [lex.phases]/1.1): kiln reads source as UTF-8 and encodes ordinary literals as UTF-8, so, as clang's driver, it accepts only `UTF-8` (any letter case) and changes nothing; another value is the driver error `invalid value '<v>' in '-finput-charset=<v>'` (WP-726; folly passes `-finput-charset=UTF-8`) |
| `-fclang-compat=<major>` | kiln: which clang release's observable output to reproduce, `19` or `22` (default `22` since WP-394, the oracle switch; the library-level defaults, `ClangCompat::default()` and every crate's `clang_compat`, follow it since WP-413; without the flag, a versioned clang driver name `[<triple>-](clang|clang++|clang-cpp|clang-c++|clang-g++)-NN` or scanner alias `[<triple>-]clang-scan-deps-NN` with a supported `NN` infers `NN`, WP-4725, WP-4729): predefined macros and `__has_*` answers (spec/pp.md "clang compatibility level"), diagnostic text and names, AST dump types and deprecation warnings (spec/sema.md §1.1, spec/ast-dump.md §2, spec/codegen.md); any other value is an error |
| `-W...`, `-w`, `-pedantic`, `-ferror-limit=`, `-fdiagnostics-format=`, `-f[no-]color-diagnostics`, `-f[no-]caret-diagnostics`, ... | diagnostic options, validated and applied by `kiln_diag::DiagOptions` (`spec/diag.md`) |
| `-fkiln-reproducible-time` | see "Reproducible time" |
| `-fkiln-source-path-style=<clang\|gcc>` | kiln: how `__builtin_FILE()`, `__builtin_FILE_NAME()`, `std::source_location::current()` (also as a default argument) and `std::meta::source_location_of` spell a file (`SourcePathStyle`, `SourceManager::presumed_file_name`; WP-636). `clang` (the default): the presumed name as written, as clang 19 and 22 (`SourceLocExpr::EvaluateInContext`), so `-I /p//inc/./` gives `/p//inc/./x.h`; `gcc`: GCC 16.1's, an included file named by the path GCC's header search built, not normalized (`-I /p//inc/./` gives `/p//inc/./x.h`, `-I inc//` gives `inc//x.h`), and by its realpath when found through a system directory and that is shorter (`-isystem /p//inc/./` gives `/p/inc/x.h`; spec/reflection.md §3.9, WP-1262). `-fmacro-prefix-map=` applies after either; `__FILE__` and `__BASE_FILE__` keep clang's spelling under both. Any other value is an error, printed as `language not recognized: '<v>'` (the `lib.rs:146` wording defect, see `-fmacro-prefix-map=`); the last one wins |
| `-fconstexpr-steps=N`, `-fconstexpr-depth=N`, `-fconstexpr-backtrace-limit=N` | constant-evaluation limits, as clang's (defaults 1048576, 512, 10; a backtrace limit of 0 shows every frame); `constexpr_opts`, spec/oven.md "Integration". GCC's `-fconstexpr-ops-limit=N` (passed by real reflection-heavy builds) sets the step budget too |
| `-ffile-prefix-map=<old>=<new>`, `-fmacro-prefix-map=<old>=<new>` | `__FILE__`, `__BASE_FILE__`, `__builtin_FILE()`, `std::source_location` and `std::meta::source_location_of` spell a path starting with `<old>` with `<new>` instead (`SourceManager::remap_macro_path`; clang `processPathForFileMacro`). Entries are tried in descending order of `<old>`, the first match wins, and the match is a plain string prefix. A value without `=` is an error, printed as `language not recognized: '<v>'` (clang: `invalid argument '<v>' to -fmacro-prefix-map=`; a wording defect, `crates/kiln_driver/src/lib.rs:146` renders every `ArgError::InvalidValue` so; deviation 20). `-ffile-prefix-map=` also remaps debug information file names, as `-fdebug-prefix-map=` does ("Debug information flags") |
| `-f[no-]contracts` | GCC 16.1's: contracts in any C++ mode / none at C++26 (default: on exactly at C++26; the last one wins; spec/contracts.md §1). Either one also adds `-lstdc++exp` to the link, as `g++` does; at C++26 kiln++ adds it without them ("Link options") |
| `-fcontracts-client-check=none\|pre\|all`, `-fcontracts-definition-check=on\|off` | GCC 16.1's: whether the caller checks the preconditions (`pre`) or the pre- and postconditions (`all`) of a function it calls directly, and whether a function checks its own (`Args::contract_checks`, `CodegenOptions::contract_checks`, `Sema::contract_checks`; spec/contracts.md §6.1, WP-1485). Defaults `none` and `on`; the last of each wins. Not part of the PCH configuration (GCC does not record them either): code generation and later constant evaluations use the consumer's values; a constant evaluation done while the PCH was built keeps the producer's, as with `-fcontract-evaluation-semantic=`. `-fcontract-checks-outlined`, `-fcontract-disable-optimized-checks` and `-fcontracts-conservative-ipa` (and `-fno-`) are `'<opt>' is not supported by kiln`; an unknown value is `unsupported argument` (spec/contracts.md §6.1) |
| `-fcontract-evaluation-semantic=<ignore\|observe\|enforce\|quick_enforce>` | the contract evaluation semantic of the translation unit (GCC's spelling; `quick-enforce` also accepted; default `enforce`; `ParseOptions::contract_semantic`, `Ast::contract_semantic`); any other value is `unsupported argument`. All four semantics compile to IR and are evaluated in the Oven (spec/contracts.md §6, WP-707) |
| `-fconstexpr-memory=N[k\|m\|g]` | kiln: live abstract-memory bytes per evaluation (default 256 MiB; binary suffixes) |
| `-f[no-]reflection` | P2996 reflection (WP-267; on by default at C++26 since WP-920, operator decision Q7; the last one wins; below C++26 off whatever the flag, an explicit `-freflection` accepted and ignored; spec/reflection.md §1.4): `^^`, `[:`, `:]` are lexed, and `^^`, type splices and the kiln intrinsics are accepted (spec/sema.md §8a, spec/parse.md §5.2). `__cpp_reflection` is not predefined. Passed to the preprocessor, the parser and sema for `-E`, `-fsyntax-only` and codegen jobs |
| `-fkiln-reflection-mangling=<gcc\|kiln\|kiln-hashed>` | kiln: how a `std::meta::info` template argument is spelled in a symbol (`kiln_abi::ReflectionMangling`, `CodegenOptions::reflection_mangling`; WP-501). `gcc` (the default, WP-909): GCC 16.1's `L Dm <kind> <operand> E` with `info` itself `Dm`, link-compatible with `g++-16`; `kiln`: `L u6__info <kind> <operand> E`; `kiln-hashed`: `L u6__info h<32 hex> E`, a prototype. All three give the reflection its reflectee's linkage (spec/reflection.md §8.3). Any other value is `invalid value`; the last one wins. Codegen jobs only |
| `-f[no-]coro-aligned-allocation` | aligned coroutine frame allocation (default off, as clang; the last one wins): sema looks up the `std::align_val_t` forms of the frame's `operator new`/`delete` first (spec/sema.md §7.13). Passed to sema for `-fsyntax-only` and codegen jobs |
| `-fconstexpr-report=<path>` | kiln: write the per-TU NDJSON constant-evaluation report (spec/oven.md "Reporting protocol"); `-fsyntax-only` and every codegen job |
| `-fconstexpr-stats`, `-fconstexpr-profile[=text\|json\|<file>]`, `-fconstexpr-profile-limit=N`, `-fconstexpr-profile-split` | kiln: after the translation unit, the constant-evaluation summary and the per-function / per-site profile (see "Constexpr profile"; WP-1116), and with `-fconstexpr-profile-split` the sampled cost split (WP-1864); `-fsyntax-only` and every codegen job. `-fconstexpr-profile-split` takes no value (`-fconstexpr-profile-split=…` is an unknown argument). An empty `-fconstexpr-profile=` is `drv_missing_value`; a limit that is not an unsigned integer is `drv_invalid_int_value` |
| `-ftemplate-depth=N` (GCC's `-ftemplate-depth-N` too, as clang), `-ftemplate-backtrace-limit=N`, `-fkiln-instantiation-report[=all\|json\|text]` | template limits and the instantiation report (spec/sema-templates.md §10.3, §11.3) |
| `-fcheck-new`, `-fno-check-new` | clang 22's and GCC 16.1's: every new-expression tests the allocation function's result against null before initializing the object, whatever the allocation function's exception specification (the reserved placement form included, as both compilers do; nothing is tested without an initializer or a class type), and the replaceable `operator new` loses `nonnull` on its declaration and calls (`CodegenOptions::check_new`, spec/codegen.md "Null check"; WP-1485). Off by default; the last one wins. Codegen jobs only. Not part of the PCH configuration (clang does not record it either), so a PCH built with either value is used by the other |
| `-faligned-allocation`, `-fno-aligned-allocation`, `-faligned-new`, `-fno-aligned-new`, `-faligned-new=N`, `-fnew-alignment=N` | clang 22's (`-faligned-new*` also GCC 16.1's): whether a new-expression of a type with new-extended alignment calls the `std::align_val_t` allocation functions ([expr.new]/19; on by default from C++17, `ParseOptions::aligned_allocation`, spec/sema.md "Implicit global operators") and `__cpp_aligned_new`; `-fnew-alignment=N` sets the alignment `::operator new(size_t)` guarantees (`__STDCPP_DEFAULT_NEW_ALIGNMENT__`, the threshold; 0 restores the target's). `-faligned-new=N` is `-faligned-allocation -fnew-alignment=N`, except that N = 0 is `-fno-aligned-allocation` and N = 1 keeps the target's threshold (GCC's meaning; clang 22 takes 0 as no override and 1 as an alignment of 1). N not a power of 2 is clang's `invalid value 'N' in '<arg>'; alignment must be a power of 2`. `-fno-aligned-new` leaves `__STDCPP_DEFAULT_NEW_ALIGNMENT__` defined, as clang does (GCC undefines it). The last flag of each kind wins (WP-1485). Both are in the PCH configuration, as clang's "aligned allocation" and "maximum alignment guaranteed by '::operator new(size_t)'": a PCH built with another value is not used |
| `-felide-constructors`, `-fno-elide-constructors` | Optional copy elision (`CodegenOptions::elide_constructors`, spec/codegen.md "Elidable copies"; WP-1484). On by default; off, from C++17, a named return value is copied or moved into the return slot and the elidable copies of a temporary are made, as clang does (guaranteed elision is not affected; constant evaluation always elides). Before C++17 it also makes the copy of every temporary that may be elided there (`S s = S();`, `return S();`, an argument, a thrown object; sema builds them as elidable constructor calls, spec/sema-class.md §5.5; WP-1503). Ignored in C. The last one wins |
| `-fkiln-new-bound-check`, `-fno-kiln-new-bound-check` | kiln: whether an invalid run-time array bound of a new-expression throws `std::bad_array_new_length` (or yields null for a non-throwing allocation function) without calling the allocation function, [expr.new]/8 (`CodegenOptions::bad_array_new_length`, spec/codegen.md "Invalid bound"; WP-1460). On by default from C++11; off (and always before C++11) the allocation function is passed `SIZE_MAX`, as clang does. The last one wins. Codegen jobs only |
| `-fkiln-rtti-local-marker`, `-fno-kiln-rtti-local-marker` | kiln: whether the `type_info` name (`_ZTS`) of a type local to the unit starts with GCC's `*`, so that libstdc++ compares its `type_info` by address only (`CodegenOptions::rtti_local_name_marker`, spec/landed/abi/WP-1651.md). Unset, it follows the C++ standard library: on with libstdc++ (`-stdlib=libstdc++`, the default), off with `-stdlib=libc++` (which compares addresses already and would print the `*` in `name()`); the switch is for a library the driver cannot see (`-nostdinc++` with one's own include path). The last one wins. C++ codegen jobs only (C has no `type_info`); not part of a PCH or module file's flags |
| `-fkiln-stack-size=N[k\|m\|g]` | kiln: the stack reserved for the compiling thread (default up to 1 GiB; at least 4 MiB; the last valid value wins). Running out is the fatal "kiln: stack exhausted during …" (spec/sema-templates.md §10.3), never a crash |
| `-v`, `--verbose`, `--version`, `--help` | see below |
| `-F <dir>` | accepted; warns `ignoring framework directory '<dir>' (kiln does not search frameworks)` (`drv_framework_dir_ignored`, no `-W` group: `-w` silences it, `-Qunused-arguments` does not) |
| `-ftime-trace[=<path>]`, `-ftime-trace-granularity=<n>`, `-ftime-trace-verbose` | write a Chrome trace per compiled input where clang writes it (see "Time trace"; WP-1115). Without a compiler job that writes one (`-fsyntax-only`), each spelling is `argument unused during compilation` (`-Wunused-command-line-argument`, silenced by `-Qunused-arguments`), as clang; granularity and verbose are unused without `-ftime-trace`. A granularity that is not an unsigned integer is `invalid integral value '<v>' in '<flag>'` (`drv_invalid_int_value`) |
| `-fsyntax-only` | parse and check (see "Syntax checking") |
| `-verify[=<prefixes>]`, `-verify-ignore-unexpected[=<levels>]` | check the diagnostics of any job against `expected-*` comments (see "-verify") |
| `-Xclang <arg>` | `<arg>` is parsed as a driver option (kiln has no separate `cc1`), so `-Xclang -verify` is `-verify` |
| `-fdump-ast[=ids,locs,canonical,implicit,all-files,lexical]`, `-fdump-ast-filter=<s>` | the AST dump (`spec/ast-dump.md`) to the output. `-fdump-ast` is an action, as clang's `-cc1 -ast-dump`: with `-E`, `-M`, `-c`, `-S` or a link the job is `-fsyntax-only`, its dump goes to standard output whatever the `-o`, and nothing else is written or linked (WP-1745). `-fdump-ast-filter=` alone dumps nothing |
| `-fkiln-cfg-stats` | with `-fsyntax-only` (to the output) or codegen (to standard output, before the IR; WP-1745); `-E` has no CFG: one line per function body sema analyzes, `cfg-stats: '<function>' status=<Ok\|TooLarge\|...> blocks=N elems=N edges=N bytes=N build_ns=N`, to the output (spec/sema.md §7.5.1); a measurement aid, not a stable format |
| `-fkiln-memory-report` | with `-fsyntax-only` or codegen: after the diagnostics (and after `-fkiln-instantiation-report`'s rows), one line per memory row to stderr, `memory: <name> count=N live=N reserved=N`, then `memory: total live=N reserved=N` (the sum over the rows, leaving out the derived `instantiation.*` rows and the `.capacity` rows, which are shown for information: `oven.mem.capacity`, whose bytes the exact `oven.heap-peak` and `oven.static-peak` rows stand for, spec/oven.md "Memory report: the Oven's peaks"). `-E` prints no report (a follow-up). The rows are their producers' (`Ast::memory` with the type context's `types.*`, `Sema::memory`, `Oven::memory`), in that order; the driver adds one itself, `pp.record` (count the expansions, bytes `PpRecord::bytes`, capacity), when the preprocessing record is kept (WP-2110). Taken when parsing ends, before codegen. A measurement aid, not a stable format (WP-663) |
| `-fpermissive` | GCC's; its effects: `C::C` used as a type names the class with no diagnostic (GCC's permerror, clang's error by default; [class.qual]/2, WP-1539), and in C++26 the arithmetic between different enumeration types, or an enumeration and a floating type (P2864, an error), is diagnosed with the C++20/23 deprecation warning and its group (`-Wdeprecated-enum-enum-conversion`, ...) instead. GCC 16.1 makes it a pedwarn (a warning even without the flag); kiln keeps clang's error by default |
| `-frange-for-ext-temps`, `-fno-range-for-ext-temps` | GCC's (the last wins): the temporaries of a range-based `for`'s for-range-initializer persist until the end of the loop (P2718R0, [class.temporary]/7) in every standard, or, with `-fno-`, only the one bound to `__range` even from C++23. Default: from C++23. `__cpp_range_based_for` follows the flag from C++17 on, as GCC 16.1's does: `202211L` with the extension, `201603L` without; C++11/14 keep `200907L` |
| `-fkiln-dump-cfg` | with `-fsyntax-only` (to the output) or codegen (to standard output, before the IR; WP-1745); `-E` has no CFG: the control-flow graph of every function body sema analyzes (spec/sema.md §7.5.1), in clang's `DumpCFG` layout, to the output (after the diagnostics, before an AST dump) |
| `-fkiln-dump-used-but-undefined` | with `-fsyntax-only` (to the output) or codegen (to standard output, before the IR): prints the final translation unit's used-but-undefined inventory (WP-4517). A PCH producer with it takes two passes. |
| `-fkiln-dump-written-refs` | with `-fsyntax-only` (to the output, after a CFG dump) or codegen (to standard output, before the IR): records the written-reference table (spec/ast.md §18; off otherwise) and prints one line per entry in the §18.6 layout; a PCH producer with it takes two passes; sets `-fkiln-written-refs`; checks every entry's range first (an error per fault, spec/ast.md §18.2.1; `KILN_VERIFY_WRITTEN_REFS=1` does the same without the dump) |
| `-fkiln-dump-selection-coverage` | kiln: implies `-fkiln-written-refs` and `-fkiln-written-ref-keys`. With `-fsyntax-only` it prints to the output, and with codegen to standard output before the IR. It prints the selection coverage of every dependent entry of the written-reference table and the census (spec/ast.md §18.19). A PCH producer with it takes two passes, and a module build does not print it |
| `-fkiln-dump-written-ref-spellings` | `-fkiln-dump-written-refs` with `-fkiln-written-ref-keys`, and after each substitution key's root lines one line per converted argument and `decltype` type with its spelling: written, formed, or canonical-only with a reason, marked `order-dependent` when another run of the key spelled it differently (spec/ast.md §18.14.13); a PCH producer or module build does not print it |
| `-fkiln-dump-deduction-inputs` | implies `-fkiln-written-refs` and `-fkiln-written-ref-keys`; with `-fsyntax-only` (to the output) or codegen (to standard output, before the IR), prints one sorted line per live function-template deduction-input provenance record (`deduction-input  place=... template=... complete=... params=[...]`, spec/ast.md §18.14.12); does not alter `-fkiln-dump-written-refs`; outside PCH identity; a PCH producer with it takes two passes and an implicit module build clears it |
| `-fkiln-written-refs` | records the written-reference table (spec/ast.md §18) without printing it, for a tooling client of the library API and for PCH and module-file producers: a snapshot or declaration image made with it carries the table to consumers that record (spec/ast.md §18.10); part of neither identity |
| `-fkiln-written-ref-keys` | records the written-reference table's substitution keys too (spec/ast.md §18.14) and sets `-fkiln-written-refs`; a snapshot or declaration image made with it carries the keys to consumers that record them, and one made without lists the gap (§18.14.5); outside the PCH identity, part of an implicit module's cache key |
| `-fkiln-written-ref-marks` | records the written-reference table's lookup-time marks, block-directive bits and directive index too (spec/ast.md §18.17, WP-3918) and sets `-fkiln-written-refs`; the dump prints them; a snapshot made with it carries the marks (one made without gives its rows `mark=none`), a module image carries none (its rows are `mark=imported`); outside the PCH identity and an implicit module's cache key |
| `-fkiln-discard-marks=on\|off` | kiln: controls whether `-fkiln-written-ref-keys` records discarded-only marks on substitution keys (spec/ast.md §18.14.14; default `on` when keys are recorded, `off` skips the use graph and marks; `FrontEndOptions::discard_marks` is the library form — an explicit `Some(_)` replaces whatever the command line selected, the two hidden two-pass switches included). Without `-fkiln-written-ref-keys`, has no effect and emits no diagnostic. Any other value is `invalid value`; the last one wins. Outside the PCH identity and an implicit module's cache key (WP-5127, WP-5473) |
| `-fkiln-decl-extents` | records the declaration-extent table (spec/ast.md §19; off otherwise) for a tooling client of the library API; part of the PCH and module-file identity, and its rows are carried in PCH snapshots and module images |
| `-fkiln-dump-decl-extents` | implies `-fkiln-decl-extents`; with `-fsyntax-only` (to the output) or codegen (to standard output, before the IR): prints one line per declaration with a row in the §19.7 layout; a PCH producer with it takes two passes |
| `-fkiln-fn-names` | kiln: records the function-name span table (spec/ast.md §24; off otherwise) without printing it, for a tooling client of the library API; part of neither identity; a snapshot does not carry the table (a consumer that records marks the prefix unrecorded) and a module built in process for an importer records nothing. `KILN_FN_NAMES_VERIFY=1` in the environment implies it and self-checks every record (an error on a failure, spec/ast.md §24.7) |
| `-fkiln-dump-fn-names` | kiln: implies `-fkiln-fn-names`; with `-fsyntax-only` (to the output, after a declaration-extent dump) or codegen (to standard output, before the IR): prints one record per (string, function) in the spec/ast.md §24.6 layout; a PCH producer with it takes two passes |
| `-fkiln-odr-uses` | kiln: records the per-entity odr-use records behind `Ast::odr_use` (spec/ast.md §29.6; off otherwise) without printing them, for a tooling client of the library API. It is part of neither identity as an option. Whether the producer recorded is the PCH identity component "odr-use records": a snapshot carries the records, a consumer that records refuses a snapshot without them (`-Wpch-snapshot-unused`, "odr-use records differ") and processes the header again, and one that does not record accepts either (spec/ast.md §29.6.11). A module built in process for an importer records nothing |
| `-fkiln-dump-odr-uses` | kiln: implies `-fkiln-odr-uses`. With `-fsyntax-only` it prints to the output, and with codegen to standard output before the IR. It prints one line per function and variable of the main file in the spec/ast.md §29.6.8 layout. It also runs the checks of `KILN_VERIFY_ODR_USES`. A PCH producer with it takes two passes |
| `-fkiln-static-init-facts` | kiln: records, at the end of the unit, each static or thread variable's static-initialization fact (constant, early static, dynamic, or not evaluated and why; trivial, constant or registered destruction; the plain grade under the conditions of spec/ast.md §25.8) and makes code generation read it (spec/ast.md §25; off otherwise, and off changes nothing); `FrontEndOptions::static_init_facts` is the library form; the AST dump shows the fact; part of neither identity (a prefix records none, a module image carries none). `KILN_STATIC_INIT_FACTS=1` in the environment turns it on for a compile to code (spec/ast.md §25.6) |
| `-fkiln-dump-expr-extents` | kiln: with `-fsyntax-only` (to the output, after a declaration-extent dump): prints the written extent of every expression of the written bodies and initializers, one line per node in the spec/ast.md §21.4 layout (the input of `cargo xtask extents`, spec/harness.md "Expression extents"); records nothing, part of neither identity; a PCH producer with it takes two passes |
| `-fkiln-dump-friend-forms` | kiln: with `-fsyntax-only` (to the output, after the expression-extent dump): prints every friend's written form, one line per `FriendForm` row in declaration order in the spec/ast.md §23.6 layout; not part of the written-reference dump; records nothing (the rows are always kept), part of neither identity; a PCH producer with it takes two passes |
| `-fkiln-dump-pp-record` | kiln: records the preprocessing record (spec/pp.md "Preprocessing record"; off otherwise) and prints it, one line per entry: with `-E` in place of the preprocessed text, after one `tok` line per output token at a macro location (omitted in `Structure` scope); with `-fsyntax-only` (to the output, after a written-reference dump) or codegen (to standard output, before the IR), the entries only. Combined with `-fkiln-pp-record=structure` (in either order), prints only the kept structure sections (`inc`, `skipped-inc`, `cond`, `once`, `image`, and status; WP-3729). A PCH producer with it (or with `-fkiln-pp-record[=full|structure]`) takes two passes and carries the header's record in its snapshot, which a recording consumer goes on from (narrowing `Full` to `Structure` when the consumer asks for `Structure`, or marking `restored` with a `-v` note when the header had no record or only `Structure` for a `Full` consumer; spec/pp.md "Preprocessing record", stage 4 & "Record scope", WP-2113, WP-3729). `=source-order` prints each condition's reads in source order (WP-2301). The harness's `pp-record:` directive runs it (spec/harness.md; WP-2110) |
| `-fkiln-pp-record[=full\|structure]` | kiln: records the preprocessing record and drops it (to measure its cost, or to select the scope for `-fkiln-dump-pp-record` or PCH carriage; WP-2110, WP-3729). Bare `-fkiln-pp-record` and `-fkiln-pp-record=full` keep every table (default); `-fkiln-pp-record=structure` keeps inclusions, skipped-group inclusions, conditionals (with nesting), `#pragma once`, `#embed` resources, and declaration-image imports only; any other value is `invalid value`. Last scope flag wins; cleared for implicit module-cache unit builds; outside PCH identity. No output changes, except the `pp.record` row of `-fkiln-memory-report` |
| `-fkiln-pp-shadow-volatile=<prefix>` | kiln: turns on shadow preprocessing, as either flag below does (spec/pp.md "Shadow preprocessing", WP-3906): every file reached by a path under `<prefix>` is volatile (compared at path-component boundaries, both resolved lexically against the working directory, `-working-directory` included, and, separately, with symbolic links resolved; either match counts, so a volatile file reached through a link stays volatile), verified case variants of the canonical prefix also match, as does a hard-link alias of a file prefix (device and inode for regular files with multiple links); one volatile spelling makes the file volatile for the rest of the run; the prefixes are resolved once at startup (a missing prefix matches lexically), and each read of the preprocessing record says whether it may differ without the volatile files' directives (`div=` in `-fkiln-dump-pp-record`). Repeatable. Needs the full record: without `-fkiln-pp-record[=full]` or `-fkiln-dump-pp-record` (or with `=structure`) it is `only allowed with '-fkiln-pp-record=full'`. Cleared for implicit module-cache unit builds and a PCH producer's header pass; outside PCH identity. No output changes |
| `-fkiln-pp-shadow-havoc=f1\|all` | kiln: shadow preprocessing's havoc mode (default `f1`); any other value is `invalid value`; needs the full record as above. Step 1 computes no havoc (its stand-ins make every mode answer alike); the mode is printed on the dump's `shadow` line |
| `-fkiln-pp-shadow-params` | kiln: shadow preprocessing treats `-D`/`-U` as variant too (V4). Reserved: param roots are not computed yet; printed on the dump's `shadow` line; needs the full record as above |
| `-fkiln-builtin-literals` | kiln: keeps the builtin-macro literal table (spec/ast.md §22, WP-2821): which builtin macro (`__LINE__`, `__FILE__`, ...) each literal came from, directly, through macros, pasted or stringized. `-fdump-ast` then appends ` from <name>` to a marked literal; otherwise no output changes, except the `builtin_literals` row of `-fkiln-memory-report`. Outside the PCH identity; a snapshot and a module file carry no table |
| `-fkiln-cfg-max-elems=N` | kiln: the element budget of one body's graph (default 33554432); a body over it builds no graph and its CFG-based warnings are skipped (spec/sema.md §7.5.1). A value that is not an integer is `invalid integral value` |
| `-fkiln-outline-expansions=N` | kiln: the size threshold, in AST nodes summed over the elements, above which an expansion statement's elements are emitted as separate internal helpers at `-O1` and above (default 2048; `0` disables; spec/landed/codegen/WP-793.md). A value that is not an integer is `invalid integral value` |
| `-fdump-record-layouts`, `-fdump-record-layouts-complete` | the record layouts (`spec/abi.md` §6, §8.4): to the output with `-fsyntax-only`, to standard output before the IR or object with codegen, as clang (WP-1745); unused by `-E` (clang's preprocessor job has no Sema) |
| `-fdump-vtable-layouts` | the vtable groups (`spec/abi.md` §8.5): to the output with `-fsyntax-only`, to standard output before the IR or object with codegen (WP-1745); unused by `-E` |
| `-c`, `-S`, `-emit-llvm` | code generation (see "Code generation") |
| `-###` | print the steps instead of running them (with `-E`, `-M` and `-fsyntax-only` too, WP-1745) |
| `-moutline-atomics`, `-mno-outline-atomics` | AArch64: `+outline-atomics` or `-outline-atomics` in every function's `target-features` (spec/codegen.md); the last wins. Without either, `+outline-atomics` only when the GCC installation ("Toolchain") is 9.3.1 or later, else neither feature (clang 19/22 `Linux::IsAArch64OutlineAtomicsDefault`, the libgcc runtime, `GCCVersion::isOlderThan`), so a cross compile with no AArch64 GCC has inline atomics as clang's (WP-808). Ignored on x86-64 with clang's warning `'x86_64' does not support '<last spelling>'; flag ignored [-Woption-ignored]`, once per source input (clang warns once per compile job) and in every mode; `-Werror` makes it an error and no job runs (WP-228) |
| `-fomit-frame-pointer`, `-fno-omit-frame-pointer`, `-momit-leaf-frame-pointer`, `-mno-omit-leaf-frame-pointer` | the frame-pointer kind of every function and the `frame-pointer` module flag (spec/codegen.md "Frame pointer"); the last of each pair wins (WP-405) |
| `-fstrict-aliasing`, `-fno-strict-aliasing` | whether loads and stores carry `!tbaa` above `-O0` (`CodegenOptions::strict_aliasing`, spec/codegen.md "TBAA"); the last wins, strict by default (WP-412) |
| `-flax-vector-conversions[=none\|integer\|all]`, `-fno-lax-vector-conversions` | which same-size vector bitcasts are implicit conversions (`Sema::lax_vector_conversions`, spec/types.md `Vector`): `all` without a flag, `integer` for the bare flag, `none` for the negative; the last wins. An unknown value is `invalid value '<v>' in '-flax-vector-conversions=<v>'` (WP-445) |
| `-fcx-limited-range`, `-fno-cx-limited-range`, `-fcx-fortran-rules`, `-fno-cx-fortran-rules`, `-fcomplex-arithmetic=full\|improved\|promoted\|basic` | the `_Complex` multiply/divide algorithm (`CodegenOptions::complex_range`, spec/codegen.md §7n): basic, full, improved, full, or the named one; the last of these and the fast-math flags (basic; clang 22's `-ffp-model=fast` promoted; "Floating-point flags") wins, and without any it is full. At `-fclang-compat=19`, `-fno-fast-math` leaves it alone; at 22 it clears it, and `-ffp-model=precise\|strict` set full. An unknown value is `unsupported argument '<v>' to option '-fcomplex-arithmetic='`. clang 22's `-Woverriding-complex-range` warnings are issued ("Floating-point flags"), and at `-fclang-compat=19` clang 19's `-Woverriding-option` ones |
| `-ftrivial-auto-var-init=uninitialized\|zero\|pattern`, `-ftrivial-auto-var-init-max-size=N` | the erroneous value of an uninitialized automatic variable (`CodegenOptions::auto_var_init` / `auto_var_init_max_size`, spec/codegen.md §7r, §7y, WP-448, WP-452): `zero` fills with zero bytes, `pattern` with clang's pattern (`0xAA` bytes, all-ones floating point), `uninitialized` does not; the last wins, and without either it is `zero` under C++26 and later, `uninitialized` before. `N` bytes is the largest variable filled (default 4096, 0 = no limit); a non-integer is `invalid integral value '<v>' in '<arg>'`. An unknown value is `unsupported argument '<v>' to option '-ftrivial-auto-var-init='` |
| `-fpic`, `-fPIC`, `-fpie`, `-fPIE`, `-fno-pic` (and `-fno-PIC`/`-fno-pie`/`-fno-PIE`) | the relocation model, the last one winning (default `-fPIE`, as clang on Linux): the `__pic__`/`__pie__` predefines, `llc`'s `-relocation-model=`, the `PIC Level`/`PIE Level` module flags and which globals are `dso_local` (spec/codegen.md "Symbol visibility and `dso_local`", WP-544) |
| `-f[no-]semantic-interposition`, `-f[no-]direct-access-external-data` | the `dso_local` inputs of clang's `shouldAssumeDSOLocal` (spec/codegen.md "Symbol visibility and `dso_local`"): under `-fPIC`, `-fno-semantic-interposition` makes external non-COMDAT function definitions `dso_local` and `-fsemantic-interposition` adds the `SemanticInterposition` module flag; `-fdirect-access-external-data` (default only with `-fno-pic`) makes non-TLS variable declarations (and, under `-fno-pic`, function declarations) `dso_local` under `-fPIE`/`-fno-pic`, and a value other than the relocation model's default adds the `direct-access-external-data` module flag. The last of each pair wins |
| `-fvisibility=default\|hidden\|protected\|internal`, `-fvisibility-ms-compat`, `-f[no-]visibility-inlines-hidden` | the default symbol visibility (`CodegenOptions::visibility` / `type_visibility` / `inlines_hidden`, spec/codegen.md "Symbol visibility and `dso_local`", WP-544): the last `-fvisibility=` or `-fvisibility-ms-compat` wins; `internal` is `hidden`, as clang; `-fvisibility-ms-compat` is hidden value visibility with default type visibility (vtables, RTTI), accepted silently as by clang. `-fvisibility-inlines-hidden` hides inline functions that are not explicit instantiations (the last of the pair wins). An unknown value is clang's `-cc1` error `invalid value '<v>' in '-fvisibility=<v>'` (no `kiln++:` prefix, once per input, as the `-std=` one), unless a later `-fvisibility=`/`-fvisibility-ms-compat` replaces it (clang forwards only the last) |
| `-g`, `-g0`..`-g3`, `-ggdb*`, `-gline-tables-only`, `-gdwarf-N`, `-gsplit-dwarf`, `-gz`, `-f[no-]kiln-debug-source-checksum`, ... | DWARF debug information; see "Debug information flags" below (WP-814) |
| `-l<lib>`, `-L<dir>`, `-B<dir>`, `-Wl,<args>`, `-Xlinker <arg>`, `-rpath <dir>`, `-z <arg>`, `-u <sym>`, `-T <script>`, `-fuse-ld=<ld>`, `-static`, `-nostdlib`, `-nodefaultlibs`, `-nostartfiles`, `-nolibc`, `-nostdlib++`, `-static-pie`, `-static-libgcc`, `-static-libstdc++`, `-shared-libgcc`, `-r`, `-shared`, `-rdynamic`, `-pie`, `-no-pie` | passed to the link command, in command-line order relative to the inputs (`-rpath` takes a separate value only, as clang's; WP-1288); see "Link options" (WP-1453) |
| `-Wa,<a>[,<b>...]`, `-Xassembler <a>` | assembler options (WP-1288). For a C or C++ source kiln has no assembler step (`llc` writes the object, and marks the stack non-executable with `.note.GNU-stack` already), so the values are checked against what clang's integrated assembler accepts on Linux and otherwise have no effect; an assembly input's assembler receives them as written ("Assembler inputs", WP-1331). The accepted values: `--noexecstack`, `-L`, `--fatal-warnings`, `--no-warn`, `-W`, `-I<dir>` / `-I <dir>`, `-gdwarf-*`, `-force_cpusubtype_ALL`, `--allow-experimental-crel`, `--no-crel`, `-march=`/`-mcpu=`/`-mfpu=<v>`, `-mrelax-relocations=yes\|no`. `--compress-debug-sections[=none\|zlib\|zstd]` (also `-compress-...`) acts as `-gz[=...]` when there is no `-gz` (an unknown type is `invalid value '<t>' in '<v>'`). Any other value is `unsupported argument '<v>' to option '-Wa,'` (or `'-Xassembler'`), as in clang, and is checked only when a source is assembled (`-c` or a link); `-E`, `-fsyntax-only`, `-S` and `-emit-llvm` ignore them. Without a source to assemble, `-Wa,` is `argument unused during compilation: '-Wa,...'`, and `-Xassembler <a>` too under `-c` (clang's link job claims it silently). Not accepted, unlike clang: `--crel`, `--defsym`, `--version` |
| `-dD` | with `-E`: the text, plus every `#define`/`#undef` where it occurs, the predefines' and command line's first (as clang's; WP-920) |
| `-dI` | with `-E`: the text, plus every `#include`/`#include_next`/`#import` directive as `#include "x.h" /* clang -E -dI */` before the header's text (clang's spelling, WP-920) |
| `-fmodule-file=<name>=<path>`, `-fprebuilt-module-path=<dir>` | C++20 modules: where module interface sources are found (see "Modules"); `-fmodule-file=<path>` without a name names a module file whose header gives the module (spec/modules.md §11.6) |
| `-fmodules-cache-path=<dir>`, `-f[no-]kiln-module-cache` | where the `std` / `std.compat` module cache lives, and turning it off (see "Module cache") |
| `-fmodules-prune-interval=<seconds>`, `-fmodules-prune-after=<seconds>` | how often the module cache is pruned, and after how long unused an entry is removed (clang's flags and defaults; 0 turns pruning off; see "Module cache") |
| `-f[no-]fast-math`, its parts, `-ffp-model=`, `-ffp-contract=`, `-fdenormal-fp-math=`, the FP environment flags | see "Floating-point flags" (WP-806) |
| `-fstack-protector*`, `-f[no-]unwind-tables`, `-f[no-]asynchronous-unwind-tables`, `-f[no-]plt`, `-ffunction-sections`, `-fdata-sections`, `-mtune=`, `-f[no-]wrapv`, `-f[no-]strict-overflow`, `-f[no-]delete-null-pointer-checks`, `-f[no-]finite-loops`, `-f[no-]optimize-sibling-calls`, `-falign-functions=`, `-Wp,<list>`, `-Xpreprocessor <arg>`, and the ignored and rejected sets | see "Codegen flags" (WP-605) |
| `-fcrash-diagnostics[=compiler\|all\|off]`, `-fno-crash-diagnostics` | whether an internal compiler error writes the crash reproducer (default on; `=off` and the negative turn it off, the last wins); see "Internal compiler errors" (WP-911) |
| `-fcrash-diagnostics-dir=<dir>` | where the crash reproducer is written (default `$TMPDIR`, else `/tmp`) (WP-911) |
| `-fkiln-crash-for-testing=<phase>` | hidden (kiln's tests): panic on purpose in `<phase>`; see "Internal compiler errors" (WP-911) |
| `-fkiln-omit-completion-places-for-testing` | hidden (kiln's tests): the choice of a partial specialization made by a completion that no type names (`++p`, `p[1]`; spec/ast.md §18.14.12) gets no place of its own; see "Omitted completion places" (WP-5819) |
| `-fkiln-host-call-test-handler` | hidden (kiln's tests only, not a supported interface): register the test host-call handler, which makes `__builtin_kiln_host_call` visible (spec/host-calls.md §7). An error with a precompiled header or module interface output (WP-1990) |
| `-fkiln-bmi-kind=<1\|2>` | hidden (kiln's tests and measurements): the kind of module file `--precompile` / `-fmodule-output` writes. `1`: the source capsule only; `2` (the default): the capsule plus the carried constant results when at least one is carried, else kind 1. `-v` names the kind written and why (spec/modules.md §11.11). Any other value is `invalid value`; the last one wins (WP-985) |
| `-fkiln-discard-trials-log=<path>`, `-fkiln-discard-trials-skip=<path>` | hidden (kiln's tests and measurements): the two passes of the discarded-only marks' over-mark check (spec/ast.md §18.14.14); `-log` writes the identity of every overload trial, `D|` discarded or `V|` viable, and `-skip` reads such a log and skips every trial that was discarded and never viable. Nothing is written without `-fkiln-written-ref-keys`. Outside the PCH identity and an implicit module's cache key; the last one (with `-fkiln-discard-marks=`) wins (WP-5127) |
| `-fkiln-bmi-image`, `-fno-kiln-bmi-image` | hidden, **off by default** (kiln's tests and measurements): at `--precompile` / `-fmodule-output`, also write the declaration image section when the unit qualifies (the file is then kind 2 even with no constant result carried; `-v` adds ", with a declaration image of N declarations" or "(no declaration image: <reason>)"); at an import, build a module whose file has an image from the image instead of replaying its capsule. Either side alone is harmless: no section is written, or a present one is ignored. Not part of the flags fingerprint. The last one wins (spec/modules.md §11.11 "Part 2a", WP-1048) |
| `-fkiln-bmi-image-census` | hidden (kiln's measurements): with `--precompile` / `-fmodule-output`, also print on stderr how much of the unit the declaration image carries: per fallback reason, how many top-level declarations it refuses first and the first example, and the attributes of those refused for their attributes; the module file is unchanged. `=all` also lists every refused declaration with its reason (WP-1320). See spec/modules.md §11.11 "Fallback census" (WP-1070) |

### Link options (WP-1453)

kiln links by running clang++ (clang with `--driver-mode=gcc` for the C
driver `kiln`; "Code generation"), so a link option reaches the linker
the way clang's does: kiln passes it to that command as written (a
joined `-u<sym>` / `-T<file>` as two arguments), at its place among the
inputs, `-l`, `-L` and `-Wl,` options, and clang++ builds the linker's
command line. The start files and default libraries are therefore
clang's: `-nodefaultlibs` drops the default libraries and keeps the
start files, `-nostartfiles` the reverse, `-nostdlib` both; `-nolibc`
drops only `-lc`; `-nostdlib++` only the C++ standard library, which the
C driver never adds (`-nodefaultlibs` drops it too). `-z` takes a
separate value only (`-znow` is an unknown argument, as in clang); `-u`
and `-T` take a joined or separate one (`-undef`, `-Tbss`, `-Tdata`,
`-Ttext` are other clang options, unknown to kiln). The compile-only
warnings are in "Code generation", "Unused inputs".

Audit against clang 19 and 22 and GCC 16.1 (link line: what clang puts
on the linker's command line; compile-only: what `-c`, `-S`, `-E`,
`-fsyntax-only` say):

| option | clang 19 / 22 | GCC 16.1 | kiln before WP-1453 | kiln |
|---|---|---|---|---|
| `-nodefaultlibs` | no default libraries, start files kept; silent when compiling | same | unknown argument | as clang |
| `-nostartfiles` | no start files, libraries kept; `argument unused` | same | unknown argument | as clang |
| `-nostdlib` | neither; silent | same | as clang | as clang |
| `-nolibc` | no `-lc`; `argument unused` | same | unknown argument | as clang |
| `-nostdlib++` | no C++ library; silent | `g++` only (`gcc`: unrecognized) | unknown argument | as clang, both drivers |
| `-static-pie` | `-static -pie`, `rcrt1.o`; `argument unused` | same | unknown argument | as clang |
| `-static-libgcc`, `-shared-libgcc` | `-lgcc -lgcc_eh` / `-lgcc_s`; `argument unused` | same | unknown argument | as clang |
| `-static-libstdc++` | `-Bstatic -lstdc++ -Bdynamic`; `argument unused` | same | unknown argument | as clang |
| `-r` | relocatable link, no start files or libraries; `'linker' input unused` | same | unknown argument | as clang |
| `-symbolic` | unknown argument | `-Bsymbolic` | unknown argument | unknown argument (as clang) |
| `-pthread` | `-lpthread` at link; macros when compiling | same | as clang | as clang |
| `-Wl,`, `-Xlinker` | to the linker in order; `'linker' input unused` | same | as clang | as clang |
| `-z <arg>` | `-z <arg>` to the linker; `'linker' input unused` | same | unknown argument | as clang |
| `-u <sym>`, `-T <file>` | to the linker; `argument unused: '-u <sym>'` | same | unknown argument | as clang |
| `--unwindlib=<lib>` (also `-unwindlib=`; WP-1633) | the unwinder clang links: `libgcc`, `platform` (libgcc on Linux) and `none` (no `-lgcc_s`/`-lgcc_eh`) pass on; when linking, `libunwind` is `--rtlib=libgcc requires --unwindlib=libgcc` (kiln links libgcc and has no `--rtlib=`) and another value `invalid unwind library name in argument '<arg>'`; `argument unused` when compiling | unrecognized | unknown argument | as clang, passed on (test added) |
| `--start-no-unused-arguments`, `--end-no-unused-arguments` (WP-1633) | no unused-argument warning for any argument between them (linker inputs, link and assembler options, the claimed driver options); unmatched markers are accepted | unrecognized | unknown argument | as clang (`Args::no_unused`; test added) |
| `-fuse-ld=lld\|bfd\|gold\|mold\|<path>` | picks the linker (clang checks the name when linking); `argument unused` | accepted | passed on | passed on (test added) |
| `--sysroot` at link | the sysroot of the linker's search | same | passed on (`toolchain_link_args`) | unchanged (test added) |
| `-print-file-name=`, `-print-prog-name=`, `-print-libgcc-file-name`, `-print-search-dirs` | the answer | same | "Toolchain probes" | unchanged |
| `-print-multiarch` | `unsupported option` | Debian multiarch name | GCC's answer ("Toolchain probes") | unchanged |
| `-print-multi-os-directory` | `unsupported option` | the multilib OS directory (`../lib64`) | unknown argument | unchanged (follow-up) |

**`libstdc++exp` (WP-1463).** A violated contract assertion calls
`handle_contract_violation(const std::contracts::contract_violation&)`
(`_Z25handle_contract_violationRKNSt9contracts18contract_violationE`;
spec/contracts.md §6.3). With libc++ and with libstdc++ before 16 (no
`<contracts>`) kiln's codegen emits a weak default and nothing is
linked. libstdc++ 16 ships the default in the static archive
`libstdc++exp.a`, and GCC 16.1's `g++` links it (`-lstdc++exp` right
before `-lstdc++`) exactly when `-fcontracts` or `-fno-contracts` is on
the command line, whatever the `-std=` (measured with `g++-16 -###`;
`-fcontract-evaluation-semantic=` and the other contract options do not
add it, and `-nostdlib++` drops it with `-lstdc++`). kiln++ adds
`-lstdc++exp` after the inputs and link options (so clang++ puts its
`-lstdc++` right after it) under the same condition, and also, without
either flag, when the standard is C++26 or later (`-std=c++26`,
`gnu++26`, `c++2c`, `gnu++2c`; WP-1485), once; in every case only when the
C++ driver links (not `kiln`), the standard library is libstdc++,
none of `-nostdlib`, `-nodefaultlibs`, `-nostdlib++` is given, and the
selected GCC installation has `libstdc++exp.a` (in its version
directory, Debian's layout, or in `<prefix>/lib64`, `lib`,
`<prefix>/<triple>/lib64`, `lib`; `Toolchain::libstdcxx_exp_archive`).
Without the archive nothing is added and nothing is said. A static
archive adds nothing to a program that does not reference it: a
contract-free program linked with and without `-fcontracts` against
GCC 16.1 is byte-identical (`codegen_cmd.rs` `link_libstdcxx_exp`).
The C++26 default is a deliberate difference from g++ 16.1, which does
not add the library at a plain `-std=c++26`, so there a program with a
`pre(...)` and no handler of its own fails to link (undefined
`handle_contract_violation`). The archive holds the parts of libstdc++
whose ABI is not frozen: the default contract-violation handler,
`<stacktrace>`, `std::text_encoding::environment`, `<debugging>` and
the Filesystem TS; only the members a program references are linked,
so a program that uses none of them links to the same binary.
`-nostdlib++` (or an installation without the archive) leaves the link
line as before. The decision is made at link time only and is not
part of the PCH compatibility key (spec/pch.md).

### Response files (WP-799)

An argument `@file` is replaced by the arguments read from `file`
before parsing a GNU driver command. The executable uses these same words
to size the compiler thread and start the compilation. The front-end
library expands them unless its `response_files` option is off. An
evaluation session uses the words as supplied (WP-2411). With the GNU
tokenizer from clang's `ExpansionContext::expandResponseFiles` and
`RelativeNames` off, space, tab, carriage return and line
feed separate arguments. Single and double quotes protect their contents,
and a backslash takes the next character literally, also inside quotes.
An empty token is discarded, and a final backslash is literal. A token
containing a NUL is truncated at the first NUL before it is passed as an
argument, including when truncation leaves an empty argument. A leading
UTF-8 byte-order mark is removed, and a UTF-16 byte-order mark selects
strict decoding in the specified byte order. Checked expansion rejects
files that cannot be decoded as UTF-8 or marked UTF-16. A nested
`@file` is expanded in turn, relative to the current directory (not to
the file naming it). An `@` alone names the working directory and fails
with `Is a directory`. CMake's Makefile generator links through
`@CMakeFiles/<target>.dir/objects1.rsp` when a target has many objects.

The compiler entry points choose quoting from the original arguments,
including option operands and words after `--`. The last
`--rsp-quoting=posix` or `--rsp-quoting=windows` wins. Without one,
Clang selects Windows quoting for CL mode, from the last raw
`--driver-mode=` or the invocation name. Kiln leaves response files
unexpanded for Windows quoting and refuses the command. It also refuses
Clang's MSVC-compatible driver mode, including a `clang-cl` invocation,
even with POSIX quoting. The Linux dependency scanner expands its
command line and database commands using the GNU tokenizer.

What a file that cannot be read does is clang's (19 and 22 agree):

- one that does not exist (`stat` fails with "no such file") is left as
  written, so it is an input that does not exist (`no such file or
  directory: '@x'`);
- one that exists but cannot be read (a directory, no permission, a
  path through a regular file) stops the driver: it prints `cannot not
  open file '<path>': <reason>` (clang's wording, its typo included;
  `<path>` the name joined onto the working directory, `<reason>`
  `strerror`'s text: `Is a directory`, `Not a directory`) with no
  prefix, and exits with 1;
- one that names itself, directly or through other files, stops the
  driver the same way with `recursive expansion of: '<path>'`, the path
  of the `@file` that would be read again. Files are compared by path
  (with `.` components dropped; clang compares file identities).

Kiln also limits the nesting of distinct response files, which is its
own limit, not clang's: a chain of more than 512 files stops the driver
the same way with `response file nesting exceeds 512 files at '<path>'`,
the path of the `@file` that would be read beyond the limit.

The library API (WP-2826): `rsp::expand_with(argv, dir, read)` asks the
hook `read` for each response file, its name joined onto `dir` (an
empty `dir` joins nothing); the hook answers `RspFile::Bytes`,
`RspFile::Missing` (left as written) or `RspFile::Unreadable(reason)`
(the error above). It returns an `Expansion`: the words, and the
response files read, in the order read (a nested one after the file
naming it), as the paths the hook was asked for, or an `RspError` for a
failed read, cycle, nesting limit or decoding error. `rsp::expand_checked(argv, work_dir)`
uses the host's file system and an absolute working directory.
`run_as` prints its error and exits with 1, and the front-end library entry returns
`FrontEndError::ResponseFile`. `rsp::expand` and `rsp::expand_in` are
lenient wrappers that return the original words on an error. The
compilation-database scanner also retains the raw words after an
expansion error. With no adjacent config candidate, its normal checks
continue without the unread response-file contents. A
caller that supplies the files (an edited tree) expands with the hook
and turns the library entry's `response_files` off.

### Codegen flags (WP-605)

The common GCC/clang code-generation and hardening flags production builds
pass (CMake presets, distribution `CFLAGS`). `CodegenFlags`
(`crates/kiln_driver/src/codegen_flags.rs`) parses them; within each
`-fX`/`-fno-X` pair the last wins. Every flag falls in one of three classes.

**1. Honoured** (each matches clang 19's IR for the same flag, pinned by
`tests/codegen/`):

| flag | effect |
|---|---|
| `-fno-inline`, `-finline` | the last wins; `-fno-inline` keeps `__NO_INLINE__` defined at every `-O` level and makes every definition but an `always_inline` one `noinline` (clang `CodeGenOptions::OnlyAlwaysInlining`; at `-O0` that is already the case) |
| `-mcmodel=<model>`, `-mlarge-data-threshold=<n>` (WP-1419) | the last `-mcmodel=` is checked as clang's driver (`addMCModel`) checks it, once per invocation, before the `-mtls-dialect=` check: AArch64 accepts `tiny`, `small` and `large`, x86-64 `small`, `kernel`, `medium` and `large` (kernel needs nothing else; `large` with PIE or PIC is fine); every other value (`medlow`, `medany`, a misspelling, an empty one) is `unsupported argument '<v>' to option '-mcmodel=' for target '<normalized triple>'`. On AArch64 `large` needs a static relocation model: with the default PIE, `-fpic`/`-fPIC`/`-fpie`/`-fPIE` as the last of the family, or `-static` (which keeps PIE), it is `invalid argument '-mcmodel=large' only allowed with '-fno-pic'`. An accepted model gives the `Code Model` module flag (LLVM's enumerator, 0 to 4) and `llc -code-model=<model>`; on x86-64, `medium` and `large` also add the `Large Data Threshold` module flag (`i64`): the last `-mlarge-data-threshold=` (read as `-cc1` reads it: an unsigned 32-bit integer in LLVM's radix 0, `0x`/`0b`/`0o`/leading-`0` prefixes; another value, the empty one included, is `-cc1`'s `invalid integral value '<v>' in '-mlarge-data-threshold=<v>'`, the first `-cc1` error), else clang's driver defaults 65536 and 0. No `-mcmodel=`, no flag. On x86-64 `-mlarge-data-threshold=` with no `-mcmodel=`, or with another model, is clang's warning `'mlarge-data-threshold=' only applies to medium and large code models` (`-Wunused-command-line-argument`; not silenced by `-Qunused-arguments`), once per compile job; on AArch64 it is `unsupported option '-mlarge-data-threshold=' for target '<--target as written>'`, which clang 19 reports only when the driver saw no other error and clang 22 with the target's other errors (by `-fclang-compat`). Deviations: clang 19's driver passes x86-64 `tiny` on and its backend then stops with a fatal error, kiln reports clang 22's `unsupported argument` at both levels; clang reports the `-mcmodel=` errors (and clang 22 the AArch64 threshold error) once per compile job, kiln once, as for `-mtls-dialect=`. Test: `crates/kiln_driver/tests/code_model.rs` (every value, target and relocation model against clang++-19 and clang++-22), `tests/codegen/code_model_*.cpp` |
| `-fstack-protector`, `-fstack-protector-strong`, `-fstack-protector-all`, `-fno-stack-protector` | function attribute `ssp`, `sspstrong`, `sspreq`, or none (the default) on every function kiln defines (`CodegenOptions::stack_protector`); the last of the four wins. A `no_stack_protector` function gets none of them (WP-813) |
| `-f[no-]asynchronous-unwind-tables`, `-f[no-]unwind-tables` | `CodegenOptions::unwind_tables`: asynchronous (`uwtable`, `"uwtable"` module flag 2) unless the last `-f[no-]asynchronous-unwind-tables` is the negative (default: asynchronous, except under `-ffreestanding`); otherwise synchronous (`uwtable(sync)`, flag 1) with `-funwind-tables`, else none (no attribute, no flag). So the flags never remove the default `uwtable` alone |
| `-fno-plt`, `-fplt` | `nonlazybind` on every function declared but not defined in the TU, the `"RtLibUseGOT"` module flag, and under `-fno-pic` function declarations are not assumed `dso_local` (clang `shouldAssumeDSOLocal`) (`CodegenOptions::no_plt`) |
| `-ffunction-sections`, `-fdata-sections` | `llc -function-sections` / `-data-sections` (see "Code generation") |
| `-fc++-static-destructors[=all\|thread-local\|none]`, `-fno-c++-static-destructors` | which static and thread-local variables register their destructors (`CodegenOptions::static_destructors`, clang `RegisterStaticDestructorsKind`; WP-805): `all` (the default, and the bare flag), `thread-local` (only `thread_local` ones), `none` (= `-fno-`; `[[clang::always_destroy]]` variables still register); the last wins; another value is `invalid value '<v>' in '-fc++-static-destructors=<v>'`. spec/landed/sema/WP-805.md |
| `-march=<cpu>` (x86-64), `-march=native`, `-mcpu=native` (AArch64, without `-march=`), `-mtune=<cpu>` | x86-64: `-march=` names one of clang's x86 CPUs (`x86-64`, `x86-64-v2`..`v4`, `skylake`, `znver4`, ...; clang 22 adds `wildcatlake`, `novalake`, `diamondrapids`) and sets `"target-cpu"` (the default `"tune-cpu"="generic"` is then omitted, as clang); its features and predefined macros are clang 19's or clang 22's ("x86-64 target features"; spec/landed/driver/WP-630.md, WP-1000.md, table layout spec/landed/codegen/WP-660.md; `wildcatlake` and `novalake` are not expanded, deviation). `native` on either target emits no `"target-cpu"` and passes `llc -mcpu=native` (the IR attribute would override `-mcpu`); on a Linux x86-64 host x86 `-march=native` takes its features from `/proc/cpuinfo`, otherwise kiln does not inspect the host. `-mtune=<cpu>` sets `"tune-cpu"` to any non-empty value as written, unchecked against a CPU list; `-mtune=native` is accepted and adds nothing. The triple is unchanged |
| `-fwrapv`, `-fno-wrapv`, `-f[no-]wrapv-pointer`, `-fno-strict-overflow`, `-fstrict-overflow` | signed overflow wraps (`CodegenOptions::wrapv`): the last of `-f[no-]wrapv`, else `-fno-strict-overflow`; no `nsw` on signed arithmetic, increments, negation, shifts or VLA sizes. Pointer overflow wraps (`wrapv_pointer`): at `-fclang-compat=19` exactly when `wrapv`; at 22 the last of `-f[no-]wrapv-pointer`, else `-fno-strict-overflow`; no `inbounds` on pointer arithmetic and subscripts, and at 22 none on field GEPs either. The Oven is unchanged: signed overflow in a constant expression stays non-constant ([expr.const]/5), unlike GCC, which folds it as wrapping under `-fwrapv` (deliberate divergence, deferred) |
| `-ftrapv`, `-ftrapv-handler=<name>`, `-ftrapv-handler <name>` (WP-1032, WP-1044) | `CodegenOptions::trapv` / `trapv_handler`, clang's `SOB_Trapping`. clang 19 and 22 have no `-fno-trapv` (GCC's spelling): it is `unknown argument '-fno-trapv'; did you mean '-fno-wrapv'?`. Signed `+ - *`, unary `-` (checked as `0 - x`), `++`/`--` and compound assignment use `llvm.s{add,sub,mul}.with.overflow` and, on overflow, a bare `@llvm.ubsantrap(<id>)` (clang `EmitTrapCheck`: add 0, sub 21, mul 12), with no handler call and no `.src` data; `-ftrapv` beats `-fwrapv` and `-fno-strict-overflow`. Under `-fsanitize=signed-integer-overflow` the sanitizer's check wins for the signed operations it covers. An `_Atomic` signed operand takes the compare-exchange loop. `-ftrapv-handler=<name>`, with `-ftrapv` (alone it has no effect, as clang), replaces the trap or `__ubsan_handle_*` call of every overflow check, `-ftrapv`'s and signed/unsigned-integer-overflow's, by `<name>(i64 sext l, i64 sext r, i8 op, i8 width, ...)` in a block at the function's end whose `i64` result, truncated, is the operation's value (`op` is add 1, sub 2, mul 3, shifted left once, plus 1 when signed); an operation wider than 64 bits (`__int128`) keeps its check without the handler (clang emits an invalid `sext i128` to `i64` and crashes). The handler is the last `-ftrapv-handler=`, unless a cc1 `-Xclang -ftrapv-handler -Xclang <name>` is given: that one wins whatever the order (clang appends `-Xclang` arguments after the ones it renders). The separate `-ftrapv-handler <name>` is cc1-only in clang: as a driver option it takes its value and is `argument unused during compilation: '-ftrapv-handler <name>'` (silenced by `-Qunused-arguments`), and a trailing one is `argument to '-ftrapv-handler' is missing (expected 1 value)`. Test: `tests/conformance/driver.sanitize/trapv-*.cpp`, `crates/kiln_driver/tests/codegen.rs`, `driver.rs` `trapv_spellings_like_clang` |
| `-fno-delete-null-pointer-checks`, `-fdelete-null-pointer-checks` | `CodegenOptions::null_pointer_is_valid`: every definition gets `null_pointer_is_valid`; reference parameters, returns and `this` lose `nonnull` (`this` gets `dereferenceable_or_null`), `nonnull`/`returns_nonnull` attributes, the `operator new` result and loaded references lose `nonnull` (and `!nonnull` metadata), as clang |
| `-ffinite-loops`, `-fno-finite-loops` (WP-6267) | `CodegenOptions::finite_loops`, the last one: whether LLVM may take a loop without an effect to end, and remove it. Without either, as the language says: `mustprogress` on C++ functions and `llvm.loop.mustprogress` on loops, in C from C11 on loops whose condition is not constant. `-ffinite-loops` puts it on C's other loops too; `-fno-finite-loops` leaves out both, but for a coroutine's `__await_suspend_wrapper__` functions. clang 19 and 22 agree. LLVM's inliner drops the function attribute of a caller that takes in a loop without it. Test: `tests/codegen/finite_loops*.cpp`, `tests/c/stmt/finite-loops*-ir.c` |
| `-fno-optimize-sibling-calls`, `-foptimize-sibling-calls` (WP-6144) | `CodegenOptions::disable_tail_calls`, the last one: `"disable-tail-calls"="true"` on every function, declared, defined or made by the compiler, as clang 19 and 22. A call in tail position returns to its caller. Test: `tests/codegen/no_sibling_calls.cpp` |
| `-falign-functions=<n>` (WP-6144) | `CodegenOptions::function_align`, the last one: a function without an `aligned` attribute, a thunk too, has the next power of two as its alignment, and not the functions that initialize variables, as clang 19 and 22. 0 and 1 ask for none. More than 65536, or no number: `invalid integral value '<v>' in '-falign-functions=<v>'`. GCC's `<n>:<m>` is read in a GCC driver's command only, and `-f[no-]align-functions` is known there only (clang has them for every program). Test: `tests/codegen/align_functions.cpp` |
| `-fpatchable-function-entry=N[,M]`, `-fzero-call-used-regs=<kind>`, `-mfunction-return=keep\|thunk-extern` (x86), `-fcf-protection[=full\|branch\|return\|none]` (x86), `-mspeculative-load-hardening`, `-fsplit-stack`, `-finstrument-functions`, `-finstrument-functions-after-inlining`, `-finstrument-function-entry-bare`, `-fxray-instrument`, `-fxray-instruction-threshold=N`, `-fxray-ignore-loops` (WP-813) | `CodegenOptions::hardening` (`kiln_codegen::Hardening`): the function attributes and module flags clang 19 emits for each, with the class B attributes overriding them per function (spec/landed/codegen/WP-813.md). `-mspeculative-load-hardening` on x86 also adds `+retpoline-indirect-calls` to the target features; `-finstrument-functions*` at `-O0` runs `default<O0>` so ee-instrument emits the calls; `-fxray-instrument` is passed on to the link. Errors as clang: a bad `-fpatchable-function-entry=` (`invalid argument 'x' to -fpatchable-function-entry=`, or the offset larger than the count), `-fxray-instrument` with `-fpatchable-function-entry=`, a bad `-fxray-instruction-threshold=` under `-fxray-instrument` are driver errors; a bad `-mfunction-return=` / `-fzero-call-used-regs=` / `-fcf-protection=` value (the last of each wins), `-mfunction-return=` off x86 and (when generating code) `-fcf-protection` off x86 are clang's `-cc1` errors, printed without the `kiln++:` prefix and in cc1's order (an invalid `-mfunction-return=` on x86 is reported twice, as clang 19 does). Without `-fxray-instrument` the other `-fxray-*` options are `argument unused during compilation` |
| `-mbranches-within-32B-boundaries` (x86; WP-961) | `llc -x86-branches-within-32B-boundaries`, as clang 19's `addX86AlignBranchArgs`: the integrated assembler pads so no branch (fused, `jcc`, `jmp`) crosses or ends on a 32-byte boundary. Off x86, clang's driver error `unsupported option '-mbranches-within-32B-boundaries' for target '<triple>'`. There is no negative form (clang has none). Test: `crates/kiln_driver/tests/hardening.rs` `branches_within_32b_boundaries`, `flag_errors` |
| `-flto`, `-flto=full\|thin\|auto\|jobserver`, `-fno-lto`, `-f[no-]split-lto-unit` (WP-873) | the last of `-flto[=...]` / `-fno-lto` decides (clang `getLTOMode`: `auto` and `jobserver` are full LTO; another value is `unsupported argument`). The module is an LTO unit (spec/codegen.md "LTO": the `ThinLTO` / `EnableSplitLTOUnit` module flags and vtable `!type` metadata); `opt` runs the level's pre-link pipeline (`lto-pre-link<Ox>` / `thinlto-pre-link<Ox>`, at `-O0` too) instead of `default<Ox>`. `-c` (and each compile before a link) writes a bitcode-only `.o` through `opt`: full LTO with `-module-summary`, thin LTO with `--thinlto-bc` (plus `--thinlto-split-lto-unit` under `-fsplit-lto-unit`, default off for thin, always on for full), as clang; `-S -emit-llvm` carries the summary too; `-S` alone writes textual IR as clang does. `-flto[=thin]` is passed on to the link (lld or the system linker with the LLVM gold plugin). `-disable-llvm-passes` runs no pipeline and writes no summary. `-ffat-lto-objects` is rejected, `'-ffat-lto-objects' is not supported by kiln` (class 3 below; fat objects are a WP-899 follow-up); `-fno-fat-lto-objects`, the default, is accepted and ignored (class 2) |
| `-mbranch-protection=<spec>`, `-msign-return-address=none\|non-leaf\|all` (AArch64; WP-846) | `CodegenOptions::branch_protection` (`kiln_abi::BranchProtection`, clang 19 `CollectARMPACBTIOptions` and `ARM::parseBranchProtection`): the last of the two wins. `<spec>` is `none`, `standard` (`pac-ret+bti+gcs`) or a `+`-separated list of `bti`, `gcs` and `pac-ret` followed by any of `leaf`, `b-key`, `pc`; `-msign-return-address=` signs with the A key only. Every definition, declaration and call site gets clang's `"sign-return-address"`/`"sign-return-address-key"`, `"branch-target-enforcement"`, `"branch-protection-pauth-lr"` and `"guarded-control-stack"` attributes, the module gets the matching `Min` flags (value 1; 2 at `-fclang-compat=22`, as clang 22), and the predefines gain `__ARM_FEATURE_PAC_DEFAULT` (bit 0 A key, 1 B key, 2 leaf, 3 PAuth-LR), `__ARM_FEATURE_BTI_DEFAULT` and `__ARM_FEATURE_GCS_DEFAULT` (spec/pp.md "AArch64 target macros"). `__attribute__((target("branch-protection=<spec>")))` replaces the function's attributes (an invalid spec is `invalid or misplaced branch protection specification '<item>'`; off AArch64 the attribute is ignored with `unsupported 'branch-protection' in the 'target' attribute string`). An invalid spec is `unsupported argument '<item>' to option '-mbranch-protection='`; off AArch64 `-mbranch-protection=` is `unsupported option '-mbranch-protection=' for target '<triple>'` and `-msign-return-address=` is unused. kiln models no `-march=` extension enabling PAuth-LR, so `standard` never adds `pc` (spec/landed/codegen/WP-846.md) |
| `-fstack-clash-protection`, `-fno-stack-clash-protection`, `-mstack-probe-size=<n>` (WP-1411) | the last of the pair wins: `"probe-stack"="inline-asm"` on every definition (thunks and initialization functions too; clang 19 `StartFunction`), on both targets, as clang 19 does on AArch64 and x86-64. `-mstack-probe-size=<n>` (the last one) adds `"stack-probe-size"="<n>"` to every definition, with or without clash protection, unless `n` is 0 (also an empty value) or the default 4096 (clang `addStackProbeTargetAttributes`). The module gets the matching flags, as clang `CodeGenModule::Release`: `!{i32 4, !"probe-stack", !"inline-asm"}` and `!{i32 8, !"stack-probe-size", i32 <n>}` (the 32 bits read as `i32`), after the branch protection flags; `n` is read as LLVM's `getAsInteger` radix 0 reads it (`0x` hex, `0b` binary, `0o` or a leading `0` octal) into 32 bits, anything else is clang's `-cc1` error `invalid integral value '<v>' in '-mstack-probe-size=<v>'`. Neither is a hod route trigger: hod accepts the attributes on both targets. Tests: `tests/codegen/stack_clash_protection*.cpp`, `crates/kiln_driver/tests/hod_backend.rs` `stack_clash_protection_is_offered`, `hardening.rs` `stack_probe_size_values` |
| `-mtls-dialect=gnu\|gnu2` (x86-64; WP-1411) | the last one: `gnu2` (TLS descriptors) passes `llc -enable-tlsdesc` (clang's `-cc1 -enable-tlsdesc`, `TargetOptions::EnableTLSDESC`; the IR is unchanged), and with `-flto` the link gets `-mtls-dialect=gnu2` (clang turns it into `-plugin-opt=-enable-tlsdesc`); `gnu`, the default, adds nothing. Another value is clang 19's `unsupported argument '<v>' to option '-mtls-dialect=' for target '<normalized triple>'`; on AArch64 the option itself is `unsupported option '-mtls-dialect=' for target 'aarch64-unknown-linux-gnu'` (clang 19 and 22 accept it only on x86, RISC-V and LoongArch; AArch64's general-dynamic TLS is always descriptors). hod receives `llc`'s arguments: it declines `-enable-tlsdesc` as an unknown option, so a `gnu2` unit takes the LLVM route. Test: `crates/kiln_driver/tests/hardening.rs` `tls_dialect` |
| `-ftls-model=global-dynamic\|local-dynamic\|initial-exec\|local-exec` (WP-1422) | `CodegenOptions::tls_model`: the model of every thread-local variable without a `tls_model` attribute (the attribute wins), of its guard variable and of `__tls_guard` (clang 19 `setTLSMode` / `GetDefaultTLSModel`), the last value winning; `global-dynamic` is the default and is written without a model, as clang's. An invalid last value (an earlier one is overridden, as clang's) is clang 19's cc1 error `invalid value '<v>' in '-ftls-model=<v>'` (no driver prefix), in clang's order among the other value errors (after `-mfunction-return=`, before `-fzero-call-used-regs=`). hod receives the IR's models as clang's. Test: `crates/kiln_driver/tests/hardening.rs` `tls_model_values` |
| `-moutline`, `-mno-outline` (WP-1422) | the last one: `llc -enable-machine-outliner` / `-enable-machine-outliner=never` (clang 19 `addMachineOutlinerArgs`; `=never` on x86-64 too). `-moutline` on x86-64 is clang's `'x86_64' does not support '-moutline'; flag ignored [-Woption-ignored]`, once per source input and in every mode, and adds nothing. Neither reaches `llc` at `-O0` (LLVM runs no outliner there, so the object is the same; hod, which takes only `-O0`, never sees the option). With `-flto` the link gets the flag (clang's `-plugin-opt=-enable-machine-outliner[=never]`); a non-LTO link nothing. Without either, LLVM's default (AArch64 outlines `minsize` functions at `-O1` and above). Test: `crates/kiln_driver/tests/hardening.rs` `machine_outliner_flags` |
| `-fmason-metadata`, `-fmason-metadata=min\|default\|detail\|all`, `-fno-mason-metadata` (WP-1557; kiln only) | the last one decides; off by default; `-fmason-metadata` is `=default`, and another level is the usual `invalid value '<v>' in '-fmason-metadata=<v>'`. Each compile to IR or an object (C and C++) gets one `.mason.meta` unit for the mortar linker's link-time checks: spec/codegen.md "Link-time metadata (`.mason.meta`)". The level is recorded in `CodegenOptions::mason_meta`; `min` writes record kind 1 and, in C++, kind 2, a row per vague-linkage or specialized definition the object defines (WP-1581); `default`, `detail` and `all` add kind 3, the class and enumeration layouts (WP-1566, WP-1576; C++ only), and kind 5, the declarations (WP-1564); `default` leaves out the type strings of C++-linkage functions' rows (their type hashes stay), `detail` and `all` write them (WP-1565) and add kind 4, the layout details of every kind 3 row (WP-1576). The front end never reads it: `-E`, `-fsyntax-only`, the AST, a PCH and a module file are the same with and without it, and the PCH identity leaves it out (`pch_snapshot::excluded`), so a PCH or BMI built with the flag serves a compile without it and the reverse. The standard library rows are read from the preprocessor's macro table at the end of the TU (`crates/kiln_driver/src/mason_meta.rs`). Test: `crates/kiln_driver/tests/mason_meta.rs`, `mason_defs.rs`, `codegen_flags.rs` `mason_metadata_levels` |
| `-fmason-metadata-system-unit`, `-fno-mason-metadata-system-unit` (WP-1619; kiln only) | the last one decides; off by default. Marks the translation unit as part of the implementation: every kind 2 and kind 3 row of its `.mason.meta` unit is `SYSTEM` (spec/codegen.md "Link-time metadata (`.mason.meta`)", "`SYSTEM`"); nothing else in the section, no diagnostic and no PCH or module file changes, and it is left out of the PCH identity with the level (`pch_snapshot::excluded`). Without `-fmason-metadata` it has no effect and is accepted silently, as `-ftrapv-handler=` without `-ftrapv`. `CodegenFlags::mason_system_unit`, passed as `MasonMetaOptions::system_unit`. Test: `crates/kiln_driver/tests/mason_system_unit.rs`, `codegen_flags.rs` `mason_metadata_system_unit` |
| `-Wp,<a>,<b>,...`, `-Xpreprocessor <arg>` | spliced into the argument list before parsing (`codegen_flags::splice_preprocessor_args`), as GCC: `-Wp,-MD,<f>` / `-Wp,-MMD,<f>` become `-MD -MF <f>` / `-MMD -MF <f>`, any other list is split at commas (empty pieces dropped), so `-Wp,-D_FORTIFY_SOURCE=2` is `-D_FORTIFY_SOURCE=2`; `-Xpreprocessor <arg>` is `<arg>` |

**2. Accepted and ignored silently** (no observable effect in kiln today;
do not add a diagnostic): `-f[no-]common`, `-fstack-usage`,
`-m64` (every kiln target is 64-bit;
`-m32` stays unknown) and `-pipe`.
WP-677 (configure scripts and CMake probe them; clang 19 accepts them):
`-fdiagnostics-show-template-tree` (kiln prints template diffs inline,
as clang without it), `-f[no-]vectorize`, `-f[no-]slp-vectorize`,
`-f[no-]tree-vectorize`, `-f[no-]tree-slp-vectorize` (clang turns the loop
and SLP vectorizers on or off in its pass pipeline; kiln runs `opt`'s
default pipeline, which decides itself by `-O` level) and
`-f[no-]strict-vtable-pointers` (clang adds `invariant.group` loads and
`launder.invariant.group` barriers; deliberately ignored: the IR without
them is valid, only less optimized). Each is a deviation from clang's IR
for that flag (WP-873 follow-ups). WP-982: `-f[no-]modules-reduced-bmi`
(clang 18+ writes a smaller BMI; kiln's module file has one form, the
source capsule, spec/modules.md §11.9). WP-873: `-fno-fat-lto-objects`
(the default; an LTO object is bitcode only). WP-1417:
`-f[no-]merge-all-constants` (clang `CodeGenOptions::MergeAllConstants`,
default off: with it clang 19 emits a constant-initialized `const` local
array or class, not an NRVO candidate, as an internal static global named
like a static local, `@_ZZ1fiE1a`, in place of an `alloca` copied from a
private `unnamed_addr` `__const.<fn>.<var>` global; kiln always emits the
copy, so distinct objects keep distinct addresses, as without the flag;
found building open-source SIMD libraries). An empty `-mtune=` is `unsupported argument '<v>' to option '<opt>'`.
(`-fexcess-precision=`, `-f[no-]math-errno` and `-ffp-model=` are in
"Floating-point flags", WP-806.)

**3. Rejected** with `drv_unsupported_flag`, the error `'<flag>' is not
supported by kiln` (exit 1, no job runs; not the generic `unknown argument`):
`-ffat-lto-objects` (WP-873; bitcode plus object code in
one `.o` is WP-899), the `-fsanitize*` and `-fno-sanitize*`
options "Sanitizers" below does not list (`-fsanitize-cfi-*`,
`-fsanitize-minimal-runtime`, ...), and under
`-fxray-instrument` every `-fxray-*` option but the threshold and
`-fxray-ignore-loops` (`-fxray-modes=`, `-fxray-always-instrument=`, ...;
WP-813). The coverage and profile flags are in "Coverage flags" (WP-941).

### Debug information flags (WP-814)

`DebugFlags` (`crates/kiln_driver/src/debug_flags.rs`) reads the debug
flags as clang 19's driver does on Linux and gives codegen its
`DebugOptions` (spec/codegen.md §5.1, spec/landed/codegen/WP-814.md).
Every `-g` flag is implemented, accepted as clang's default, or an error.

- **Level** (the last one wins): `-g`, `-g2`, `-g3`, `-ggdb`, `-ggdb2`,
  `-ggdb3`, `-gfull`, `-gused` give clang's default kind (`Constructor`:
  limited debug information with constructor type homing); `-g1`,
  `-ggdb1`, `-gmlt`, `-gline-tables-only` give line tables only;
  `-gline-directives-only` gives `DebugDirectivesOnly`; `-g0`, `-ggdb0`
  and no flag give none. `-gdwarf-2`..`-gdwarf-5` and `-gdwarf` set
  the `"Dwarf Version"` module flag and also enable `-g`.
- **DWARF version** (WP-1138, clang 19/22 `getDwarfVersion` and
  `ParseDebugDefaultVersion`; same in both): the last of `-gdwarf-N` /
  `-gdwarf` counts, `-gdwarf` meaning the default version; the default
  version is the last `-fdebug-default-version=N`, else 5. A `-gdwarf-N`
  wins over `-fdebug-default-version=` in either order. Neither applies,
  and no `"Dwarf Version"` flag is emitted, unless DWARF is (a `-g`
  level other than none, or any `-gdwarf*`), so `-fdebug-default-version=4`
  alone and `-fdebug-default-version=4 -g -g0` give no debug information.
  The last `-fdebug-default-version=` value is checked only then, and
  only it: anything but the decimal digits of 2..5 (`05` is valid, `+4`
  and `7` are not) is `invalid integral value '<v>' in
  '-fdebug-default-version=<v>'`, also when a `-gdwarf-N` overrides it.
  Tests: `debug_flags.rs` `debug_default_version`,
  `crates/kiln_driver/tests/driver.rs` `debug_default_version_last_wins`.
- **Kind modifiers:** `-fstandalone-debug` / `-fno-limit-debug-info`
  (every used type in full) and `-fno-standalone-debug` /
  `-flimit-debug-info`, the last wins;
  `-fno-eliminate-unused-debug-types` (also unused types);
  `-g[no-]column-info`.
- **Paths:** `-fdebug-prefix-map=<old>=<new>` and
  `-ffile-prefix-map=<old>=<new>` remap file and directory names (clang
  `remapDIPath`: the last matching entry wins); a value without `=` is
  an error, printed as `language not recognized: '<v>'` (clang:
  `invalid argument '<v>' to -fdebug-prefix-map=`; the `lib.rs:146`
  wording defect, deviation 20). `-fdebug-compilation-dir=` /
  `-ffile-compilation-dir=` name the compilation directory (default:
  the working directory).
- **Output:** `-gsplit-dwarf[=split]` writes the `.dwo` next to the
  object (`llc -split-dwarf-file=` / `-split-dwarf-output=`; clang's
  names: `<output stem>.dwo`, or `<a.out stem>-<input stem>.dwo` when
  linking), `-gno-split-dwarf` turns it off. `-gz`, `-gz=zlib`,
  `-gz=zstd` compress the object's debug sections (`llc` cannot, so
  `objcopy --compress-debug-sections=` runs on the object after `-c`, and
  the link gets `-gz=<type>`; `.s` output is not compressed); `-gz=none` turns it off; another value is `unsupported
  argument`. Every `llc` run under `-g` gets `-debugger-tune=gdb`, as
  clang on Linux.
- **`-grecord-command-line`, `-grecord-gcc-switches`** (WP-1411; the
  last of these and `-gno-record-command-line` /
  `-gno-record-gcc-switches` wins, off by default): the compile unit's
  `flags:` field holds the command line, as clang's
  `-dwarf-debug-flags`: the executable's path (`kiln` for `kiln++`, then
  `--driver-mode=g++`, as clang writes `clang --driver-mode=g++`, and
  `-fclang-compat=<major>` when inferred from a versioned clang program
  name, WP-4725), then
  each argument, a space or backslash escaped with a backslash. clang
  re-renders each argument from its option table (`-DX` as `-D X`,
  `-grecord-gcc-switches` as `-grecord-command-line`); kiln writes them
  as given. Without debug information (`-g0`, or no `-g`) there is no
  compile unit and nothing is recorded. Test:
  `crates/kiln_driver/tests/driver.rs` `record_command_line_in_the_compile_unit`.
- **Pubnames** (WP-1422, clang 19 `RenderDebugOptions`): the last of
  `-ggnu-pubnames`, `-gno-gnu-pubnames`, `-gpubnames` and
  `-gno-pubnames` decides the compile unit's `nameTableKind`:
  `-ggnu-pubnames` gives `GNU` (`.debug_gnu_pubnames` /
  `.debug_gnu_pubtypes`), `-gpubnames` the default (the field omitted:
  `.debug_names` under DWARF 5), a negative `None`. With none of them,
  `-gsplit-dwarf` gives `GNU`, as clang's; otherwise `None`, the
  default. With `-fkiln-backend=hod` the `nameTableKind` is still
  written in the IR, but hod writes no name index sections (a
  documented difference of that backend). Test:
  `crates/kiln_driver/tests/driver.rs`
  `pubnames_name_table_kind`, `debug_flags.rs`
  `pubnames_name_table_kind`.
- **Source checksums** (WP-1488, kiln only: clang 22's driver has no
  spelling for this; `-gsrc-hash=` is `-cc1`/clang-cl only):
  `-fno-kiln-debug-source-checksum` leaves `checksumkind`/`checksum`
  off every `DIFile` of the unit (the compile unit's, included files,
  files named by `#line`), so the DWARF 5 line table has no MD5 and an
  edit that keeps every line number (a comment) leaves the object's
  bytes unchanged: stable objects for incremental links (mortar). No
  file is hashed then. `-fkiln-debug-source-checksum` is the default;
  the last of the pair wins. Accepted without `-g` (no effect) and at
  DWARF 4 (which has no checksum anyway). It acts on the IR, so `llc`
  and `-fkiln-backend=hod` both follow; a PCH or module built either
  way serves a compilation with the other setting (the checksum is
  computed at code generation, never stored). Tests: `debug_flags.rs`
  `source_checksum_last_wins`, `crates/kiln_driver/tests/codegen.rs`
  `debug_source_checksum_off`.
- **Accepted with no effect** (each spells clang's Linux default):
  `-gcolumn-info`, `-gdwarf32`, `-gno-embed-source`, `-gno-codeview`,
  `-ggnu-pubnames-none`,
  `-gno-simple-template-names`, `-gno-strict-dwarf`, `-gno-modules`,
  `-gno-inline-line-tables`, `-gno-template-alias`,
  `-feliminate-unused-debug-types`, `-fno-debug-macro`,
  `-fno-debug-types-section`, `-fno-split-dwarf-inlining`,
  `-f[no-]dwarf-directory-asm`.
- **Rejected** with `'<flag>' is not supported by kiln` (exit 1):
  `-gembed-source`, `-gcodeview`, `-gcodeview-ghash`,
  `-gsimple-template-names[=simple|mangled]`,
  `-gstrict-dwarf`,
  `-gdwarf64`, `-gmodules`, `-glldb`, `-gsce`, `-gdbx`,
  `-gtemplate-alias`, `-ginline-line-tables`, `-gsplit-dwarf=single`,
  `-fdebug-macro`, `-fdebug-types-section`, `-fsplit-dwarf-inlining`,
  `-fdebug-info-for-profiling`.

Tests: `debug_flags.rs` unit tests; `crates/kiln_driver/tests/driver.rs`
`debug_info_flags_reach_the_ir`.

### Floating-point flags (WP-806, WP-1798)

`FpFlags` (`crates/kiln_driver/src/fp_flags.rs`) records the FP flags in
command-line order and runs clang's `RenderFloatingPointOptions` state
machine over them (clang 19's, or clang 22's at `-fclang-compat=22`).
The result, `FpModel`, gives codegen its `FpOptions`
(spec/codegen.md §3.2, spec/landed/codegen/WP-806.md), the predefined
macros, the `llc` flags and the link's `crtfastmath.o`. Every flag is
implemented or an error; none is accepted and ignored.

- **Implemented:** `-f[no-]fast-math`, `-f[no-]unsafe-math-optimizations`,
  `-f[no-]finite-math-only`, `-f[no-]honor-infinities`,
  `-f[no-]honor-nans`, `-f[no-]approx-func`, `-f[no-]math-errno`,
  `-f[no-]associative-math`, `-f[no-]reciprocal-math`,
  `-f[no-]signed-zeros`, `-f[no-]trapping-math`, `-f[no-]rounding-math`,
  `-ffp-contract=on|off|fast|fast-honor-pragmas`,
  `-ffp-model=precise|fast|strict` (and `aggressive` at compat 22),
  `-ffp-exception-behavior=ignore|maytrap|strict`,
  `-ffp-eval-method=source|double|extended`,
  `-fexcess-precision=fast|standard`, `-fdenormal-fp-math=<m>[,<m>]`
  (`ieee`, `preserve-sign`, `positive-zero`, `dynamic`: the
  `denormal-fp-math` attribute), and `-Ofast` when it is the last `-O`
  (`-ffast-math`). Another value is `unsupported argument '<v>' to
  option '<opt>'` (`-fdenormal-fp-math=`: `invalid value`).
- **The state machine.** `-ffast-math` (and `-Ofast`) sets every
  value-changing flag, no `errno`, `contract` fast and the basic complex
  range. Each part sets its own field. `-fno-fast-math` /
  `-fno-unsafe-math-optimizations` restore the defaults and the last
  `-ffp-contract=` (else `on` after a fast-math flag). Every
  `-ffp-model=` starts from the defaults (rounding and trapping stay):
  `precise` is them, `fast` is `-ffast-math`, `strict` adds trapping,
  rounding and `contract` off.
- **clang 22 (`-fclang-compat=22`).** `-ffp-model=fast` keeps NaNs and
  infinities (no `__FAST_MATH__`, no `__FINITE_MATH_ONLY__`) and selects
  promoted complex division (WP-1795, spec/codegen.md §7n).
  `-ffp-model=aggressive` is clang 19's `fast`; at compat 19 it is
  `unsupported argument 'aggressive' to option '-ffp-model='`. A model
  no longer resets `-ffp-contract=` itself (each sets its own).
- **Complex-range warnings (clang 22, WP-1795).** clang's
  `tools::setComplexRange`: every flag that sets a range (the
  complex-range flags, `-ffast-math`/`-Ofast` basic, `-ffp-model=fast`
  promoted, `aggressive` basic, `precise`/`strict` full,
  `-fno-fast-math` none) remembers itself. A change of a set range warns
  `drv_overriding_complex_range` (`'<new>' sets complex range to "<r>"
  overriding the setting of "<old>" that was implied by '<flag>'`,
  `-Woverriding-complex-range`), except for the same flag, a
  `-f[no-]cx-*` flag and its negation, `-ffast-math` then
  `-fno-fast-math`, a `-ffp-model=` then `-ffast-math`, `-fno-fast-math`
  or another model, and two `-fcomplex-arithmetic=`. `-fno-fast-math`
  clears the range (silently when it was full) and the remembered flag.
  At `-fclang-compat=19` clang 19's own complex-range warnings are
  issued instead: `-Woverriding-option` (`overriding '<a>' option with
  '<b>'`) with its spellings (`-complex-range=<r>` for a range set by
  another flag, `-fcomplex-arithmetic=<r>`, the last `-f[no-]cx-*`
  flag), by its rules (`State::set_range_19`; `-ffast-math` warns over
  a full, improved or promoted range). clang 19 keeps the range at
  `-fno-fast-math` and `-ffp-model=precise|strict`.
- **`-ffp-model=` overrides (both levels, WP-1795).** With `-Ofast` as
  the optimization level, a model other than clang 22's `aggressive`
  (clang 19's `fast`) is ignored after its reset of the value flags, with
  `drv_overriding_option` (`overriding '-ffp-model=<v>' option with
  '-Ofast'`, `-Woverriding-option`); clang 19 also resets `contract` to
  `on` there. A model that replaces a different earlier one warns
  `overriding '-ffp-model=<old>' option with '-ffp-model=<new>'`.
- **Other `-Woverriding-option` FP warnings (both levels, WP-1809).**
  As clang's `RenderFloatingPointOptions`, in command-line order:
  - After `-ffp-model=strict`, each later FP flag that leaves one of its
    settings (rounding math, strict exceptions, no fast math part,
    contraction off) warns `overriding '-ffp-model=strict' option with
    '<flag>'`; clang 22 does not check `-ffp-contract=` here.
  - `-ffp-exception-behavior=<v>`, `-ftrapping-math` and
    `-fno-trapping-math` warn `overriding
    '-ffp-exception-behavior=<old>' option with '<flag>'` over a
    different behavior an earlier `-ffp-exception-behavior=` or
    `-ffp-model=` set, unless `-f[no-]trapping-math` came first.
  - clang 22: `-ffp-contract=<v>` warns `overriding '<flag>' option with
    '-ffp-contract=<v>'` against a different contraction that
    `-Ofast`, `-ffast-math`, `-funsafe-math-optimizations` or a
    `-ffp-model=` set (`-fno-fast-math` restores it silently).
  - clang 19: after the loop, a `-ffp-model=fast` whose full fast math
    is in effect with a contraction other than `fast` warns
    `overriding '-ffp-model=fast' option with '-ffp-contract=<c>'`.
  clang's `-Wdeprecated-ofast` is not issued.
  The driver warnings are emitted once per compile job, as clang's
  `RenderFloatingPointOptions` runs per job (not for a `.s` input).
- **The floating-point environment (WP-1798).** These flags set the
  unit's FP state, which the FP pragmas then change per scope
  (spec/codegen.md §3.2). The resulting cc1 state matches clang 19's and
  22's `-###`:
  - `-ffp-exception-behavior=` gives `FpOptions::except`.
    `-ftrapping-math` gives `strict` and `-fno-trapping-math` gives
    `ignore`. The fast-math flags and `-funsafe-math-optimizations`
    reset it to unset. An explicit `ignore` holds under `FENV_ACCESS ON`
    too, while an unset one is `strict` there.
  - `-frounding-math` gives `FpOptions::rounding_math`, so `FE_DYNAMIC`
    is the dynamic mode everywhere. The fast-math flags clear it.
  - `-ffp-model=strict` sets both (`strict`, rounding math) and
    `contract` off. A later `-ffp-model=precise` keeps the rounding and
    the exceptions, as in clang.
  - Strict exceptions (clang's `TrappingMath`) turn off reassociation,
    and so the unsafe and fast math (`-mreassociate`,
    `-funsafe-math-optimizations`, `__FAST_MATH__`). May-trap ones do
    not.
  - `-ffp-eval-method=` gives `FpOptions::eval` and
    `FpModel::eval_on_command_line` (sema's `fp_eval_on_command_line`):
    `__FLT_EVAL_METHOD__` is its value, and `#pragma clang fp
    reassociate(on)` / `reciprocal(on)` are errors. With `-fapprox-func`,
    reassociation or `-freciprocal-math` in effect, each one gives the
    error `option 'ffp-eval-method' cannot be used with option
    'fapprox-func'|'mreassociate'|'freciprocal'`
    (`drv_incompatible_fp_eval_method_options`). A `#pragma
    float_control(pop)` (or the end of a namespace's pushes) back to a
    state without an eval method gives `source`, not the command line's
    (clang applies the popped state to `FPOptions(LangOpts)`; both
    clang 19 and 22, WP-1808); `__FLT_EVAL_METHOD__` is unchanged.
  - `-fexcess-precision=16` stays the error `'-fexcess-precision=16' is
    not supported by kiln`.
  - The `overriding '<a>' option with '<b>'` warnings are listed above.
  The command line's options reach sema (`ParseOptions::fp`) for the
  pragmas' precise checks: under `-ffast-math`, `#pragma STDC
  FENV_ACCESS ON` is an error, as in clang.
- **Macros.**
  - `__FAST_MATH__`: every fast-math flag (finite, no `errno`, unsafe).
  - `__FINITE_MATH_ONLY__ 1`: no infinities and no NaNs.
  - `__NO_MATH_ERRNO__`: `-fno-math-errno`.
  - AArch64 `__ARM_FP_FAST`: unsafe math.
  - `__FLT_EVAL_METHOD__`: the `-ffp-eval-method=` value (0, 1, 2),
    else the target's (0).
- **Backend.** Function attributes carry the semantics. `llc` gets
  `-fp-contract=fast` only for exactly `-ffp-contract=fast` (clang's
  `AllowFPOpFusion`; `fast-honor-pragmas` does not), except x86 with
  LLVM 22 or newer: that `llc` warns its X86 backend ignores the option
  and fuses on the IR's `contract` flags, which every FP operation
  carries under `-ffp-contract=fast` (the object code is the same;
  WP-1016).
- **Link and denormals.** The link passes the last of `-ffast-math`,
  `-funsafe-math-optimizations` and `-ffp-model=fast|aggressive` (unless
  a negation follows) to `clang++`, which adds GCC's `crtfastmath.o`.
  The denormal mode comes only from the last `-fdenormal-fp-math=`; no
  other flag changes it, and every target defaults to IEEE (no
  attribute). This holds on x86-64 too when `crtfastmath.o` is linked:
  clang 19 and 22 then emit no `denormal-fp-math` (checked with a fake
  GCC installation).
- **Tests:**
  - `kiln_driver` `fp_flags` unit tests;
  - `tests/driver.rs` `fast_math_x86_64_crtfastmath_keeps_ieee_denormals`;
  - `tests/codegen.rs` `fp_environment_flags_rejected`;
  - `tests/codegen/fp_*.cpp`.

### Sanitizers (WP-675)

`SanitizeFlags` (`crates/kiln_driver/src/sanitize.rs`; design:
docs/design/sanitizers.md) reads the sanitizer options as clang 19's
`SanitizerArgs` does on Linux and gives codegen a `SanitizeOptions`
(enabled, recover and trap sets, plus the per-sanitizer options):

- `-f[no-]sanitize=`, `-f[no-]sanitize-recover[=]`,
  `-f[no-]sanitize-trap[=]`, `-f[no-]sanitize-undefined-trap-on-error`:
  comma lists read left to right, with clang's groups (`undefined`,
  `integer`, `shift`, `bounds`, `all`), its silent drops (vptr under
  `-fno-rtti`, object-size at `-O0`), its default recover set and its
  errors: `unsupported argument '<v>' to option '<opt>'` for an unknown
  name or one the list may not take, `invalid argument '<a>' not allowed
  with '<b>'` for an incompatible pair (each side the last argument that
  enabled it), `unsupported option '<opt><v>' for target '<triple>'`.
- Target support (WP-1138, clang 19/22 `getSupportedSanitizers` for
  Linux; same in both): x86-64 lacks the `memtag` group (`memtag-stack`,
  `memtag-heap`, `memtag-globals`) and `objc-cast`; `AArch64` lacks
  `numerical`, `kernel-memory` and `objc-cast`. Both have every other
  sanitizer in kiln's table (x86-64 has `shadow-call-stack`). As
  `SanitizerArgs::setGroupBits`, a group none of whose members the
  target has is unsupported by name: its bit is diagnosed apart from its
  members' (`-fsanitize=memtag-heap,memtag-stack
  -fsanitize=address,memtag` on x86-64 gives two errors, `memtag` first),
  each error names the values of that argument that enable a diagnosed
  kind, and a later `-fno-sanitize=` removes the group only if it names
  the group or `all`. On `AArch64`, `memtag` and `memtag-stack` also need
  the `mte` target feature (`-march=...+memtag`, or a `-mcpu=` CPU that
  has it, e.g. `cortex-x2`; WP-1151: clang's `hasTargetFeatureMTE` reads
  the driver's own `-target-feature` list, so `-mcpu=cortex-x2+nomemtag`
  lacks it; `-Xclang -target-feature -Xclang +mte` counts at
  `-fclang-compat=22` only, any `+mte` item even before a later `-mte`,
  as clang 22 appends the `-Xclang` items to that list and clang 19 checks
  before it does; "Target features"): without it, after the option
  errors and the incompatible pairs,
  `'-fsanitize=memtag-stack' requires hardware support (+memtag). For
  Armv8 or Armv9, try compiling with -march=armv8a+memtag or
  -march=armv9a+memtag` (`drv_stack_tagging_requires_hardware_feature`),
  also under `-fsyntax-only` and `-E`; `memtag-heap` and `memtag-globals`
  need no feature. Tests: `sanitize.rs` `memtag_target_support`,
  `crates/kiln_driver/tests/driver.rs` `memtag_sanitizers_by_target`.
- Sanitizers clang checks that kiln does not implement (WP-1151, clang
  19/22 `SanitizerArgs`, same in both). `memtag*`, `shadow-call-stack`,
  `kernel-address`, `kernel-hwaddress`, `kernel-memory`, `scudo`,
  `safe-stack` and `kcfi` take part in the checks below
  as clang's enabled kinds (after `-fno-sanitize=` and target support),
  besides their "not supported by kiln" error:
  - after the per-option errors (`vptr` with `-fno-rtti`, target
    support) and before the incompatible pairs,
    `-fsanitize=shadow-call-stack` on `AArch64` is `invalid argument
    '<arg>' only allowed with '-ffixed-x18'` (`drv_argument_only_allowed_with`;
    `<arg>` the last argument that enabled it) unless `-ffixed-x18` is
    given or the `--target=` OS reserves x18 (LLVM
    `AArch64::isX18ReservedByDefault`: Android, OpenHarmony, Fuchsia,
    Darwin, Windows; `sanitize::x18_reserved_by_default`). x86-64 has no
    such rule.
  - the incompatible pairs are clang's whole `IncompatibleGroups` table
    in its order: after the `address`, `thread`, `leak`,
    `kernel-address` and `hwaddress` rows, `scudo` and `safe-stack`
    (Linux: with `leak` too) with the address family, `thread`, `memory`;
    `kernel-hwaddress` with those and `safe-stack`; `kernel-memory` with
    those and `scudo`; `memtag` (any member) with `address`,
    `kernel-address`, `hwaddress`, `kernel-hwaddress`; `kcfi` with
    `function` (so with `undefined`). Each
    removes the kinds of its right side, so a later pair does not see
    them (`-fsanitize=memtag,kernel-hwaddress,address` gives the
    `kernel-hwaddress`/`address` error, then `memtag`/`kernel-hwaddress`,
    then the hardware error), and a kiln sanitizer removed by a pair is
    not enabled.
  - `-ffixed-x18` adds `+reserve-x18` to the `AArch64` target features;
    on x86-64 it is `unsupported option '-ffixed-x18' for target
    '<triple>'` (the `--target` as written).
  Tests: `sanitize.rs` `clang_checked_pairs`, `crates/kiln_driver/tests/driver.rs`
  `memtag_pairs_and_shadow_call_stack` and
  `xclang_target_feature_mte_by_compat` (both against clang++-19/22
  where installed).
- Sanitizers kiln implements: address, hwaddress, thread, memory, leak,
  fuzzer, fuzzer-no-link, the `undefined` group, unsigned-integer-overflow
  and unsigned-shift-base. Any other clang sanitizer (cfi, dataflow,
  safe-stack, kcfi, memtag, shadow-call-stack, the kernel variants, ...)
  the target supports is `drv_unsupported_flag` (`'-fsanitize=<x>' is
  not supported by kiln`); on `AArch64` without `mte`, memtag-stack gets
  that and the hardware error.
  Of `undefined`, codegen emits signed-integer-overflow,
  integer-divide-by-zero, shift-base, shift-exponent, return,
  unreachable, vla-bound, null, alignment, object-size, array-bounds,
  bool, enum, float-cast-overflow, pointer-overflow, nonnull-attribute,
  returns-nonnull-attribute and builtin checks, and the implicit
  conversion checks (spec/codegen.md §5.2; WP-675, WP-871). vptr and
  function are accepted and emit no check yet
  (spec/landed/codegen/WP-871.md). The nullability checks
  (`nullability-arg`, `-assign`, `-return`, the `nullability` group),
  `local-bounds` and so `bounds` are not in `KILN_SUPPORTED`
  (`crates/kiln_ast/src/sanitize.rs`): each is `'-fsanitize=<name>' is
  not supported by kiln`.
- `-f[no-]sanitize-merge[=<list>]` (WP-1032, clang 20+): the checks whose
  traps and handler calls may merge, read like the recover list (no
  value is `all`; default the `undefined` group at `-fclang-compat=22`,
  every check at 19). A check outside the set gets its own trap block
  even above `-O0`, and its trap or handler call `nomerge`; `nomerge`
  is emitted at `-fclang-compat=22`. At `-fclang-compat=19` each
  spelling is clang 19's `unknown argument: '<flag>'`, wherever
  `-fclang-compat=` stands (WP-1044, `args.rs` `is_sanitize_merge`).
- `-fsanitize-ignorelist=<f>`/`-fsanitize-blacklist=<f>` (WP-1032;
  `kiln_codegen::ignorelist`, clang's `NoSanitizeList`): LLVM special
  case lists, `prefix:glob[=category]` lines under optional
  `[<sanitizer glob>]` sections (none: every sanitizer), `#` comments,
  LLVM's `GlobPattern` (`*`, `?`, `[...]`, `{a,b}`, `\`). A file's
  version comes from its first line (WP-1043): at `-fclang-compat=19`
  it is 1 when the file starts with exactly `#!special-case-list-v1`
  and a newline, else 2; at `-fclang-compat=22` (LLVM 20+) the decimal
  digits after a leading `#!special-case-list-v` (`consumeUnsignedInteger`:
  no digit is 0, so `-vx` is 1's regex mode; `-v1\r`, `-v1x`, `-v01` are
  1), 2 without that prefix. Version 0 and 1 patterns, section names
  included, are POSIX extended regular expressions (`llvm::Regex`): each
  `*` becomes `.*` and the whole is anchored `^(...)$`, so `[undef]`
  names no sanitizer while `[address|thread]` names two. From version 3
  (clang 22) the `src:` and `mainfile:` queries lose their leading `./`
  (`sys::path::remove_leading_dotslash`), so `src:t.cpp` matches
  `./t.cpp` and `src:./t.cpp` no longer does. Every file is
  read; a later `=sanitize` category entry takes an earlier match back
  (clang 20+ precedence, at `-fclang-compat=22`). What each prefix
  suppresses, per sanitizer the section names:
  - `fun:<mangled name>`, `src:<file>` (the presumed file of the
    function's expansion location) and `mainfile:<file>`: every
    instrumentation of the function, as `no_sanitize`: its `sanitize_*`
    attributes and its UBSan checks;
  - `global:<mangled name>`, `src:`, `mainfile:` and `type:<record>` (the
    canonical, fully scoped class of the variable, arrays drilled) on a
    global: `no_sanitize_address`/`no_sanitize_hwaddress`, and memtag;
    `=init` on any of them (under `[address]`) drops only
    `sanitize_address_dyninit`;
  - `global:` (the global's name: `.str`, `.str.N`,
    `__func__.<mangled>`), `src:` (the file of the literal's expansion)
    and `mainfile:` on a string-literal global, checked when the
    literal creates it (a reused one is not) (WP-1043);
  - `fun:<wrapper symbol>` (`<coroutine>.__await_suspend_wrapper__<kind>`),
    `src:`/`mainfile:` (the main file) on an `await_suspend` wrapper,
    which otherwise carries the module's sanitizers (WP-1043);
  - at `-fclang-compat=22`, `type:<integer type>` also elides the
    signed/unsigned-integer-overflow checks of arithmetic in that type
    and the implicit truncation and sign-change checks into it (clang
    20+ `isTypeIgnoredBySanitizer`).
  The resource directory's `share/asan_ignorelist.txt`,
  `hwasan_ignorelist.txt` and `msan_ignorelist.txt` (clang's, shipped in
  `resource/share/`) load first for their sanitizer, when present;
  `-fno-sanitize-ignorelist` drops those and every earlier
  `-fsanitize-ignorelist=`. Errors, as clang 19: a missing file is
  `no such file or directory: '<f>'`, a malformed one `malformed
  sanitizer ignorelist: 'error parsing file '<f>': <LLVM message>'`
  (`malformed line <n>: '<line>'`, `malformed section header on line
  <n>: <text>`, `malformed glob in line <n>: '<glob>': <reason>`,
  `malformed regex in line <n>: '<re>': <regerror>` (`parentheses not
  balanced`, ...), `Supplied regex was blank`, ...).
- `-f[no-]sanitize-address-use-after-scope`,
  `-fsanitize-address-use-after-return=never|runtime|always`,
  `-f[no-]sanitize-memory-track-origins[=0|1|2]`, `-shared-libsan`,
  `-static-libsan`.
- The pass sanitizers (address, hwaddress, thread, memory) run clang's
  `opt` pipeline extension points at every `-O` level, with clang's
  `cl::opt` flags. The link passes the final set on to the linking
  `clang++` (`-fsanitize=<enabled>`, plus `-shared-libsan`/`-static-libsan`),
  so the runtime is the one in its resource directory; with every
  enabled UB check in trap mode and no pass sanitizer, nothing is passed
  on and no runtime is linked.
- `__has_feature(address_sanitizer)` and friends follow the enabled set;
  `__SANITIZE_ADDRESS__`, `__SANITIZE_THREAD__` and
  `__SANITIZE_HWADDRESS__` are predefined from `-fclang-compat=22`.
- Sanitizer coverage (WP-1863; clang `SanitizerArgs`, the same in 19
  and 22; `sanitize.rs` `coverage_features`): `-fsanitize-coverage=` and
  `-fno-sanitize-coverage=` take comma lists of `func`, `bb`, `edge`,
  `indirect-calls`, `trace-bb`, `trace-cmp`, `trace-div`, `trace-gep`,
  `8bit-counters`, `trace-pc`, `trace-pc-guard`, `no-prune`,
  `inline-8bit-counters`, `inline-bool-flag`, `pc-table`, `stack-depth`,
  `trace-loads`, `trace-stores`, `control-flow` (empty items dropped).
  The features start as `-fsanitize=fuzzer`'s or `fuzzer-no-link`'s when
  one is enabled after `-fno-sanitize=` (`inline-8bit-counters`,
  `indirect-calls`, `trace-cmp`, `pc-table`, `stack-depth`), then the
  options apply in order. A `-fsanitize-coverage=` whose only item is an
  integer (`StringRef::getAsInteger` with radix 0: `0x2`, `010`, ...) is
  the legacy form: it clears the features, and a non-zero one warns
  `argument '-fsanitize-coverage=<n>' is deprecated, use
  '-fsanitize-coverage=trace-pc-guard' instead [-Wdeprecated]`
  (`drv_deprecated_arg`). In clang's order: an unknown item is
  `unsupported argument '<v>' to option '-f[no-]sanitize-coverage='`;
  two insertion points are `invalid argument
  '-fsanitize-coverage=func' not allowed with
  '-fsanitize-coverage=bb'` (and `func`/`edge`, `bb`/`edge`); `trace-bb`
  and `8bit-counters` warn deprecated (use `trace-pc-guard`); an
  insertion point without `trace-pc`, `trace-pc-guard`,
  `inline-8bit-counters`, `inline-bool-flag`, `trace-loads`,
  `trace-stores` or `control-flow` warns `argument
  '-fsanitize-coverage=[func|bb|edge]' is deprecated, use
  '-fsanitize-coverage=[func|bb|edge],[trace-pc-guard|trace-pc],[control-flow]'
  instead`. Without an insertion point, `trace-pc`, `trace-pc-guard`,
  the inline counters and `control-flow` imply `edge`, and
  `stack-depth` `func`.
  `-fsanitize-coverage-stack-depth-callback-min=<n>` (clang 22; clang
  19's `unknown argument` at `-fclang-compat=19`): the last one counts;
  a value that is not an `int` by `getAsInteger(0)` or is negative is
  `invalid value '<v>' in '<arg>'`, checked before the coverage options
  whether or not coverage is on. `-fsanitize-coverage-allowlist=<f>` and
  `-fsanitize-coverage-ignorelist=<f>` are read (as special case lists,
  with the `-fclang-compat` level's version rules above) only when some
  feature is on: a missing file is `no such file or directory: '<f>'`,
  a malformed one `malformed sanitizer coverage allowlist: '<message>'`
  (`ignorelist`; `drv_malformed_sanitizer_coverage_allowlist`/`_ignorelist`);
  with no feature they are `argument unused during compilation`. The
  old `-fsanitize-coverage-whitelist=`/`-blacklist=` spellings are
  `unknown argument`, as in clang. The instrumentation and the lists'
  effect are spec/codegen.md "Sanitizer coverage".
  `__has_feature(coverage_sanitizer)` is 1 when an insertion point,
  `indirect-calls`, `trace-cmp`, `trace-loads`, `trace-stores` or
  `control-flow` is on (clang `hasSanitizeCoverage`).
- `-fsanitize=fuzzer` and `fuzzer-no-link` add clang's
  `-fno-builtin-{bcmp,memcmp,strncmp,strcmp,strncasecmp,strcasecmp,strstr,strcasestr,memmem}`
  (unless `-fno-builtin`). As for every `-fno-builtin-<name>` (WP-1863,
  `Args::no_builtin_fns`), only the names clang's
  `Builtin::Context::isBuiltinFunc` knows are kept: library builtins of
  any dialect (`bcmp`, `alloca`, ...), the `std::` ones only with their
  `std-` prefix; `memmem`, `strcasestr` and unknown names are dropped.

Tests: `sanitize.rs` and `kiln_codegen::ignorelist` unit tests;
`crates/kiln_driver/tests/sanitize_coverage.rs` (coverage, against
clang++-22/19);
`crates/kiln_driver/tests/codegen.rs` `sanitizer_frontend_attributes`,
`sanitizer_ignorelist_asan`, `sanitizer_ignorelist_errors`;
`tests/conformance/driver.sanitize/` (the `*-run.cpp` tests that link
a runtime need `requires: sanitizer-runtime`, spec/harness.md).

### Coverage flags (WP-941, WP-1003)

`CoverageFlags` (`crates/kiln_driver/src/coverage_flags.rs`) reads the
coverage flags as clang 19's driver does (`addPGOAndCoverageFlags`) and
gives codegen its `CoverageOptions` (spec/codegen.md "Instrumentation",
spec/landed/codegen/WP-941.md). Each flag below is implemented or an
error; none is ignored.

| flag | kiln |
|---|---|
| `--coverage` (`-coverage`) | gcov notes and counters: `-fprofile-arcs -ftest-coverage` |
| `-f[no-]profile-arcs` | gcov counters (`.gcda`); `opt`'s pass writes the notes too |
| `-f[no-]test-coverage` | gcov notes (`.gcno`); without counters, `drv_unsupported_flag` (`opt`'s gcov pass always writes both) |
| `-fprofile-dir=<dir>` | the `.gcda` file goes under `<dir>` (clang's absolute-path join) |
| `-fprofile-update=single\|atomic\|prefer-atomic` | atomic counter updates (`--gcov-atomic-counter`, `--instrprof-atomic-counter-update-all`); another value: `unsupported argument '<v>' to option '-fprofile-update='` |
| `-f[no-]profile-instr-generate[=<path>]` | source-based coverage counters (`llvm.instrprof.increment`), written at exit to `default.profraw`, `<path>`, or `LLVM_PROFILE_FILE` (which wins) |
| `-f[no-]coverage-mapping` | with `-fprofile-instr-generate`: the coverage mapping (`__llvm_covmap` / `__llvm_covfun`, read by `llvm-cov show` / `report` / `export`; spec/codegen.md §5.4); without it: `'-fcoverage-mapping' only allowed with '-fprofile-instr-generate'` |
| `-fcoverage-compilation-dir=<dir>` (also `-ffile-compilation-dir=`) | the mapping's compilation directory, its first filename (default: the working directory) |
| `-fcoverage-prefix-map=<old>=<new>` (also `-ffile-prefix-map=`) | rewrites the mapping's filenames after `.`/`..` removal; the last matching pair wins (clang `normalizeFilename`); without `=`: `invalid argument '<v>' to -fcoverage-prefix-map=` |
| `-fprofile-filter-files=`, `-fprofile-exclude-files=` | with `--coverage`: `drv_unsupported_flag` (the `opt` pass takes no filter); without: `only allowed with '--coverage'` |
| `-fprofile-generate[=<dir>]`, `-fcs-profile-generate[=<dir>]` | `drv_unsupported_flag`: "IR profile-guided optimization instrumentation is a known kiln 1.0 limitation" |
| `-fprofile-use[=]`, `-fprofile-instr-use[=]`, `-fprofile-sample-use[=]`, `-fauto-profile[=]`, `-fprofile-remapping-file=` | `drv_unsupported_flag`: "profile-guided optimization is a known kiln 1.0 limitation" |

A rejected profile-guided optimization flag reads
`'<flag> (<what> is a known kiln 1.0 limitation; for coverage use
--coverage or -fprofile-instr-generate)' is not supported by kiln`.
`-fprofile-generate` is classified with PGO, not coverage: clang turns it
into IR-level PGO instrumentation (`PGOInstrumentationGen`), whose
`.profraw` feeds `-fprofile-use` and that `llvm-cov` does not read.

- **gcov.** The `.gcno`/`.gcda` names are clang's: `${dumpdir}${base}`
  under `-dumpdir` (a compile-and-link defaults it to `<output>-`, `a-`
  without `-o`), else the `-o` output, else the input's base name; made
  absolute against the working directory, extension replaced. Codegen
  names them in `!llvm.gcov` and, with no `-g`, emits clang's
  location-tracking-only debug information (`emissionKind: NoDebug`), which
  `GCOVProfiling` needs; with `-g` the debug information is the `-g`
  one.
- **Passes.** `opt` runs `insert-gcov-profiling` (gcov) and `instrprof`
  (counters) at `--passes-ep-pipeline-start`, as clang's
  `GCOVProfilerPass` and `InstrProfilingLoweringPass`, at every `-O`
  level (`-O0` runs `default<O0>`). Under `-Xclang -disable-llvm-passes`
  no pass runs: gcov leaves only `!llvm.gcov`, and InstrProf the
  unlowered `llvm.instrprof.increment` calls (without
  `@__llvm_profile_filename`, which the lowering creates).
- **Mapping.** `-fcoverage-mapping` sets `CoverageOptions::mapping`
  and collects, through `kiln_pp::PpCallbacks`, the skipped groups and
  the macro invocations the mapping needs; codegen does the rest. The
  flag changes nothing but the mapping globals: without it the IR is
  the same, byte for byte.
- **Link.** The linking `clang++` gets `--coverage` and/or
  `-fprofile-instr-generate`, so it adds the profile runtime
  `<resource-dir>/lib/linux/libclang_rt.profile-<arch>.a` (from the
  LLVM 19 compiler-rt package, `libclang-rt-19-dev` on Debian; without it
  the link fails with clang's "cannot find" error). Both gcov and InstrProf
  use the same runtime.

Tests: `coverage_flags.rs` unit tests; `crates/kiln_driver/tests/codegen.rs`
`coverage_flags_rejected`, `coverage_mapping_end_to_end` (compile, run,
`llvm-profdata merge`, `llvm-cov report/show` at `-fclang-compat=19` and
`22` with that LLVM's tools); `tests/codegen/{gcov,instrprof,coverage}_*.cpp`
(IR against clang, `ir_vs_clang`); `scripts/coverage-compare.py`
(end-to-end `.gcov`, `llvm-profdata` and `llvm-cov export` equality with
clang).

## Driver modes

One binary, two names, as clang/clang++ (WP-244). Cargo cannot build a
binary target named `kiln++` (a target name must be a crate name), so
`kiln_driver`'s build script makes `kiln++` a relative symlink to `kiln`
in the profile directory (`target/<profile>/kiln++ -> kiln`); xtask's
`build_kiln` makes it again if it is missing and returns its path. The
build script adds no link arguments: WP-653's `-z pack-relative-relocs`
(RELR) was reverted by WP-662: it tied the `kiln` binary to GNU ld 2.38+ /
lld 15+ and, at run time, glibc 2.36+ (`GLIBC_ABI_DT_RELR`), and failed on
the first older glibc it met, for about 0.2–0.5 MB of start-up RSS. Any
future link flag that constrains the build or run-time environment needs
the operator's explicit approval first.

The mode comes from the program name (`argv[0]`), as clang's driver name
parsing: take the basename, drop a `.exe`; if that does not end in `++`,
also drop a trailing version (`[0-9.]*` and then one `-`: `kiln++-0.1`,
`clang++-19`) and look again. A name ending in `++` (`kiln++`, `c++`) is
C++ mode (clang's `g++` mode); every other name is `kiln` mode (clang's
`gcc` mode). The hidden
`--driver-mode=g++|gcc` overrides the name (the last one wins);
any other value is the error `unsupported argument '<v>' to option
'--driver-mode='`. `kiln_driver::run` runs as `kiln++`;
`kiln_driver::run_as(argv0, ...)` takes the name.

**Compiler launchers** (WP-5681). In `<launcher> <compiler> <arguments>`,
as a compilation database has it when the build runs its compiler through
a cache, the compiler is the program for every rule of this section and
for "GCC installation". The launchers are the programs with the file name
`ccache`, `sccache`, `distcc` or `icecc`. One launcher is skipped, and
`Args::launcher` holds it as written. The settings that ccache takes
before the compiler (`ccache debug=true g++ ...`: words `<key>=<value>`
whose key is of lower-case letters and `_`) are skipped with it. The first
argument after that is the compiler unless it is an option, an `@file` or a file with the extension
of a source, assembly, object or library file. In that case, and for any
other program, nothing is skipped.

The program name also supplies a default `-fclang-compat` level when no
explicit `-fclang-compat=` appears anywhere on the command line (WP-4725,
WP-4729, `clang_compat_from_program_name`): take the basename, strip `.exe`,
and if it is `[<triple>-](clang|clang++|clang-cpp|clang-c++|clang-g++)-NN`
where `NN` is all ASCII digits and a supported major
(`ClangCompat::from_major`), select `NN`. Target prefixes (`<triple>`) may
contain ASCII letters, digits, dashes, underscores, and dots (e.g.
`x86_64-linux-gnu-clang++-19`, `aarch64-apple-darwin24-clang-c++-19`,
`armv7a-linux-gnueabihf-clang-19`). Unversioned names (`clang`, `clang++`,
`x86_64-linux-gnu-clang++`), non-clang names (`kiln++-0.1`, `kiln++-19`,
`c++-14`, `x86_64-linux-gnu-g++-19`, `x86_64-linux-gnu-gcc-19`, `foo-19`),
and unsupported majors silently keep the default (`22`). An explicit
`-fclang-compat=` always wins regardless of position.

A third mode is the dependency scanner: a basename `kiln-scan-deps`,
`[<triple>-]clang-scan-deps` or `[<triple>-]clang-scan-deps-<version>`
(stripping `.exe`) runs `kiln_driver::scan_deps` instead of the compiler
("Dependency scanning"; the build script makes these links too, WP-982).
`[<triple>-]clang-scan-deps-19` (and `-19.<minor>`) scans as
clang-scan-deps 19 does: its error wording and its
`-format=experimental-full` shape (WP-1148, spec/modules.md §11.9
"Flavour"). A versioned scanner name `[<triple>-]clang-scan-deps-NN`
(WP-4729, `clang_compat_from_scanner_name`) also supplies compat `NN` to
entries with unversioned compilers (`clang`, `clang++`, `c++`, `cc`,
`kiln`, `kiln++`) when no explicit `-fclang-compat=` appears in the entry,
without overriding versioned clang compilers (e.g. `clang++-22`) or
explicit `-fclang-compat=` flags; unsupported scanner majors (e.g.
`clang-scan-deps-20`) silently keep the default (`22`).

The program's basename, as invoked, prefixes the driver diagnostics
(`kiln++: error: no input files`, `kiln: warning: ...`), as clang prints
`clang++-19: error:`; `--driver-mode=` does not change it. `--version`
prints the same text under both names.

The binary reads the process command line through `std::env::args_os()`
(WP-4728). `argv[0]` is decoded lossily (`to_string_lossy`) before
basename extraction, driver-mode selection, scanner detection, default
`-fclang-compat` inference, and diagnostic or crash-report prefixing, so
invoking kiln through a symlink or directory containing non-UTF-8 bytes
never panics or aborts. Any later command-line argument that is not valid
UTF-8 is rejected before compilation with
`<program>: error: command-line argument '<lossy>' is not valid UTF-8`
and exit status 1.

The mode also picks the link (WP-1282), as clang's driver name does:
`kiln` mode passes `--driver-mode=gcc` first to the linking `clang++`,
which then links as `clang` (no `-lstdc++ -lm`, so a C program does not
need libstdc++ and a configure probe for a libm function without `-lm`
fails as it does under clang); `kiln++` mode links as `clang++`. The
inputs' languages do not matter: `kiln a.o` with a C++ `a.o` links no
C++ library, as `clang a.o` does not.

## Input languages

An input's language is its `-x` (the last one before it; `-x none`
resets), else its extension and the mode. Extensions are case-sensitive,
as in clang's table:

| extension | clang's type | `kiln` | `kiln++` |
|---|---|---|---|
| `.c` | `c` | C | C++, with the warning below |
| `.h` | `c-header` | C | C++ (`c++-header`), with the warning |
| `.i` | `cpp-output` | C | C++ (`c++-cpp-output`), with the warning |
| `.cc`, `.cp`, `.cpp`, `.CPP`, `.cxx`, `.c++`, `.C`, `.ii`, `.cppm`, `.ixx`, `.hh`, `.hpp`, `.hxx`, `.H`, `.inc` | C++ types | C++ | C++ |
| `.s` | `assembler` | assembly (below) | same |
| `.S`, `.sx` | `assembler-with-cpp` | assembly, preprocessed (below) | same |
| standard input (`-`) | | C | C++ |
| anything else | | C++ for `-E`/`-fsyntax-only`; a linker input for codegen | same |

In C++ mode a `.c`, `.h` or `.i` input without `-x` gets clang++'s
driver warning, once per input, before any job runs:
`treating '<c type>' input as '<c++ type>' when in C++ mode, this
behavior is deprecated [-Wdeprecated]`. The `-W` options apply to it
(`-w` and `-Wno-deprecated` silence it); under `-Werror` it is an error
and no job runs. A C input runs the whole pipeline (`-E`,
`-fsyntax-only`, codegen, link) in its language mode (below, WP-1275);
the C semantics beyond the subset C shares with C++ are WP-1276's.

### Assembler inputs (WP-1331)

An assembly input is a `.s` (`-x assembler`) or `.S` / `.sx` (`-x
assembler-with-cpp`) file, as clang types them; the driver mode does not
matter. clang's phases apply, so no assembly input is ever silently
dropped:

| action | `.s` | `.S` |
|---|---|---|
| `-E`, `-M`, `-fsyntax-only` | `<f>: 'assembler' input unused` (`-Wunused-command-line-argument`), nothing else | preprocessed (`-E`, `-fsyntax-only`: the text to `-o` or standard output; `-M`: the rule) |
| `-S`, `-S -emit-llvm` | `<f>: 'assembler' input unused` | preprocessed text to `-o`, else standard output |
| `-c` (also with `-emit-llvm` or `-flto`) | assembled to `-o`, else `<stem>.o` | preprocessed to a temporary `.s`, then assembled |
| link | assembled to a temporary object, linked in command-line order | preprocessed, assembled, linked |

A `.S` is preprocessed by kiln's preprocessor in assembler-with-cpp mode
(spec/pp.md "Assembler-with-cpp"): as C (gnu17 by default; a C++
`-std=` preprocesses it as that C++ standard, as clang does), with
`__ASSEMBLER__` defined as `1` and `$` not an identifier character
(`-fdollars-in-identifiers` overrides). `-MD` / `-MMD` write its
dependency file as for a C input. The line markers in the temporary file
make the assembler's diagnostics name the `.S` and its lines.

The assembler is the selected LLVM installation's `clang++` run as
`clang++ --target=<triple> [-march=] [-mcpu=] [-I<dir>...] [-g
-gdwarf-<N>] [-gz=<t>] [-fno-pic] [-Wa,... | -Xassembler <a>...]
-Qunused-arguments -c -x assembler <file> -o <object>`: clang's
integrated assembler (`cc1as`), which kiln does not reimplement. The
`-Wa,` and `-Xassembler` values are checked first ("Assembler options"
above) and then passed on unchanged. With no LLVM installation the step
is the usual missing-tool error, naming `clang++`. A failing assembly is
the assembler's diagnostics followed by `assembler command failed with
exit code <n> (use -v to see invocation)`, exit status 1 and no object;
the link does not run. `-###` and `-v` print the steps (`(in-process)
preprocessor "<f>.S" -> "<tmp>.s"`, then the `clang++` command).
Test: `crates/kiln_driver/tests/asm_inputs.rs`.

### Language mode (WP-1275)

The driver derives one language mode per input from its language and
`-std=` (`LangStd`, `input_std`): `LangStd::c` is `Some(CStd)` for a C
input and `None` for C++. Everything below the driver receives it from
that one place: `PpOptions::c` (and through it `LexOptions::c`),
`ParseOptions::c` (and through it `Sema::c`) and `CodegenOptions::c`.
`kiln_lex::CStd` is ordered `C89 < C99 < C11 < C17 < C23`; the `gnu`
dialects are the same `CStd` with `LangStd::gnu` set. `-std=` spellings:

| `CStd` | spellings |
|---|---|
| `C89` | `c89`, `c90`, `iso9899:1990`, `gnu89`, `gnu90`; `iso9899:199409` (C94) |
| `C99` | `c99`, `c9x`, `iso9899:1999`, `iso9899:199x`, `gnu99`, `gnu9x` |
| `C11` | `c11`, `c1x`, `iso9899:2011`, `iso9899:201x`, `gnu11`, `gnu1x` |
| `C17` | `c17`, `c18`, `iso9899:2017`, `iso9899:2018`, `gnu17`, `gnu18` |
| `C23` | `c23`, `c2x`, `iso9899:2024`, `gnu23`, `gnu2x`; `c2y`, `gnu2y` (C2y) |

Without `-std=` a C input is `gnu17` (clang 19's default).

WP-1331 completes the list against clang 19 and 22 (`LangStandards.def`,
aliases included); every spelling clang accepts means what it means to
clang, and nothing else is accepted:

- **C94** (`iso9899:199409`, C90 with amendment 1; there is no `gnu94`)
  is `CStd::C89` with `LangStd::base` `c94`: C89's predefines file with
  `__STDC_VERSION__ 199409L` (`LangStd::stdc_version`,
  `PredefConfig::stdc_version`) and digraphs.
- **Digraphs** (`LangStd::digraphs`, `PpOptions::digraphs`,
  `LexOptions::digraphs`) are tokens everywhere but strict `c89`: there
  `<:` `:>` `<%` `%>` `%:` `%:%:` are their separate characters, so
  `%:define` is no directive (clang's `c89` has no `Digraphs`; `gnu89`
  and C94 do).
- **C2y** (`c2y`, `gnu2y`, the working draft) is `CStd::C23` with base
  `c2y`: C23's predefines with `__STDC_VERSION__ 202400L`, exactly as
  clang 19/22 differ. kiln has none of clang 22's C2y-only features
  (`_Countof`, `if` declarations, ...) yet; source using one is
  diagnosed, never compiled as something else.
- **`iso9899:2024`** is clang 20's alias for `c23`: at
  `-fclang-compat=19` it is an invalid value, as in clang 19.
- **`-ansi` / `--ansi`** is `-std=c89` for a C input and `-std=c++98`
  for a C++ input (in `kiln` and `kiln++` alike, per input); the last of
  `-ansi` and `-std=` wins (`Args::ansi`).
- **OpenCL and HLSL** standards (`cl`, `CL`, `cl1.0`..`cl3.0`, their
  `CL` aliases, `clc++`, `clc++1.0`, `clc++2021` and their `CLC++`
  aliases, `hlsl`, `hlsl2015`..`hlsl202x`, and clang 22's `hlsl202y`):
  kiln compiles neither language, and clang rejects them for a C or C++
  input with `invalid argument '-std=<v>' not allowed with 'C'` (or
  `'C++'`); kiln does the same (`toolchain::foreign_std`).
- An **invalid value** (`invalid value '<v>' in '-std=<v>'`) is followed
  by clang's notes listing the input language's standards
  (`note: use 'c89', 'c90', or 'iso9899:1990' for 'ISO C 1990'
  standard`, ...; `drv_note_use_std`, `toolchain::std_notes`), with
  clang 19's C23 entry (`'c23'` for `'Working Draft for ISO C23'`) at
  `-fclang-compat=19`. clang lists every language's standards for an
  assembler input; kiln lists C's there.

## Installation layout

`cargo xtask dist` (spec/harness.md "Dist") packages kiln as a
relocatable tree, unpacked anywhere as `<prefix>` (WP-927):

```
<prefix>/bin/kiln
<prefix>/bin/kiln++ -> kiln              relative symlink ("Driver modes")
<prefix>/bin/kiln-scan-deps -> kiln      the dependency scanner, also as
<prefix>/bin/clang-scan-deps-22 -> kiln  the names CMake looks for
<prefix>/bin/clang-scan-deps-19 -> kiln  ("Dependency scanning"; -19 scans
<prefix>/bin/clang-scan-deps -> kiln     with clang 19's shapes, WP-1148)
<prefix>/lib/kiln/<major>/include/       resource/include: clang 19's builtin
                                         headers, contracts, module.modulemap
<prefix>/lib/kiln/<major>/include-clang22/  resource/include-clang22: clang
                                         22's arm_sve.h, arm_sme.h and
                                         arm_vector_types.h (WP-1842)
<prefix>/lib/kiln/<major>/predefines/    resource/predefines/*.txt
<prefix>/lib/kiln/<major>/share/         resource/share/*.txt: the default
                                         sanitizer ignorelists (WP-1032)
<prefix>/share/doc/kiln/                 README.md, CHANGELOG.md, CONTRIBUTING.md,
                                         SECURITY.md, LICENSE-MIT, LICENSE-APACHE,
                                         COMPATIBILITY.md, KNOWN_ISSUES.md,
                                         STABILITY.md, USER_GUIDE.md (flat; links
                                         rewritten, spec/harness.md "Dist")
```

- `<major>` is the major version ("Version"): two major versions install
  side by side under one prefix, each binary finding its own resource
  directory. `lib/kiln/<major>` is the resource directory: `kiln
  -print-resource-dir` prints it ("Toolchain", step 3), and it holds what
  a source checkout's `resource/` holds except the test-only reference
  data (`include-paths/`, `predefines/structure.diff`).
- Nothing else is read from the tree, and nothing in it names the build
  host: the `dist` build compiles the source-tree fallback out and remaps
  the checkout, target directory, `$CARGO_HOME` and `$RUSTUP_HOME`
  prefixes in panic locations and debug information
  (`--remap-path-prefix` to `/kiln`, `/kiln/target`, `/cargo`, `/rustup`).
  `--version`'s `InstalledDir:` is the directory the executable was run
  from.
- `bin/kiln` is stripped of debug information but keeps its symbol table
  (so backtraces and the ICE report name functions) and carries a
  `.gnu_debuglink` to `kiln.debug`. The `-symbols` archive is the same
  tree with the unstripped binary; `objcopy --only-keep-debug
  <symbols>/bin/kiln <prefix>/bin/kiln.debug` makes the file the link
  names (its CRC matches; `cargo xtask dist --check` checks it), or the
  symbols tree can be used directly.
- **Run-time dependencies.** kiln runs LLVM's tools and links through
  `clang++` ("Code generation", "Tools"): an LLVM 22 or 19 installation
  with `opt`, `llc`, `llvm-as` and `clang++`, found as "LLVM discovery"
  says (docs/COMPATIBILITY.md "Runtime dependencies" is the user-facing
  list). The C++ standard
  library is the system's libstdc++ (GCC's installation, "Toolchain") or
  libc++ (`-stdlib=libc++`, from the LLVM directory). The binary itself
  needs only the C library: the newest glibc symbol version it references
  (`readelf -V bin/kiln`) is the floor, GLIBC_2.39 for the aarch64 build
  of WP-927 (Rust's `std::process` uses `pidfd_spawnp`), built in the CI
  container (Debian trixie, glibc 2.41).

## Toolchain

`Toolchain::new(target, sysroot, resource_dir, llvm_dir)` locates:

- **Resource directory:** the first of (WP-927; "Installation layout"):
  1. `-resource-dir=<dir>` (or `-resource-dir <dir>`);
  2. `$KILN_RESOURCE_DIR`, when set and not empty;
  3. the install layout's `<prefix>/lib/kiln/<major>`, where `<prefix>` is
     the parent of the directory holding the executable after resolving
     every symlink (`std::env::current_exe`, then canonicalized: a
     `kiln++` symlink, a symlink to it on `PATH` and a hard link all find
     the tree they belong to), when it has a `predefines/` directory;
  4. the nearest `resource/` with a `predefines/` directory above the
     executable (a source checkout whose target directory is inside it);
  5. in a source build, the source tree's `resource/` (compiled in from
     `CARGO_MANIFEST_DIR`). A `dist` build (`kiln_driver`'s cargo feature
     `dist`, which `cargo xtask dist` sets) has no such path, so that a
     release binary never holds or prints the build host's checkout; its
     last resort is step 3's directory even though it is missing, so that
     the error names where the files belong.

  `toolchain::default_resource_dir` is steps 2-5;
  `toolchain::install_resource_dir(exe)` is step 3's path. kiln's
  predefines base files are `<resource>/predefines/<triple>.<std>.txt`
  and its builtin headers `<resource>/include`. Test:
  `crates/kiln_driver/tests/install_layout.rs`.
- **LLVM:** the installation "LLVM discovery" (below) selects
  (`Toolchain::llvm`, a `llvm::LlvmSelection`). This is where kiln's
  tools and libc++'s headers are found. `Toolchain::clang_driver()` returns
  `<llvm>/bin/clang++` of the selected installation, or `None` if there is
  none (WP-4219; the same path `find_tool(Tool::Linker)` returns). Its major
  (`Toolchain::llvm_major`;
  22 when none was found, `llvm::DEFAULT_LLVM_MAJOR`) selects the IR that
  differs between LLVM 19 and 22 (spec/codegen.md, coroutines and §6).
- **GCC:** "GCC installation" (below) says which installation a command
  uses. The search is clang 19/22 `GCCInstallationDetector::init`. The
  prefix is `--gcc-toolchain=<dir>` (a trailing `/` dropped) if given,
  else `<sysroot>/usr`. Under it, for `lib64` then `lib` and the target's
  candidate triples in clang's order, every `<prefix>/<lib>/gcc/<triple>/<version>`
  and then `<prefix>/<lib>/gcc-cross/<triple>/<version>` (Debian's cross
  compilers, such as `libstdc++-14-dev-amd64-cross`; WP-1002)
  whose name parses as a GCC version is a candidate (`-v`: `Found
  candidate GCC installation: <path>` for each, sorted, as clang's
  `CandidateGCCInstallPaths` set); the newest with a `crtbegin.o` and a
  version of at least 4.1.1 is selected (ties: the first found;
  `Selected GCC installation: <path>`). `--gcc-install-dir=<dir>` skips
  the search and names the installation (triple and version are the
  names of `<dir>`'s parent and of `<dir>`). Test:
  `crates/kiln_driver/tests/driver.rs` `gcc_toolchain_matches_clang` and
  `gcc_cross_toolchain_matches_clang` (fake trees; `-v` compared with
  clang 19). A build with
  `KILN_DEFAULT_GCC=<driver>` in its environment (`toolchain::DEFAULT_GCC`;
  for a distribution whose C++ compiler is a GCC outside `/usr` behind a
  wrapper, such as RHEL's gcc-toolset) has a build default: the
  `install:` directory of `<driver> -print-search-dirs`, used as if it
  were given to `--gcc-install-dir` (no candidates). It is not used when
  the driver fails or names another target's installation.

The search list is the user's directories in command-line order, then the
toolchain's (clang 19 `Linux::AddClangCXXStdlibIncludeArgs` followed by
`AddClangSystemIncludeArgs`):

1. C++ only, unless `-nostdinc++` or `-nostdlibinc`:
   - **libstdc++:** if `<gcc>/../../../../<triple>/include/c++/<v>`
     exists (a cross GCC's), it, `.../<v>/<triple>` and `.../backward`
     (clang `addGCCLibStdCxxIncludePaths`'s first form; WP-1002). Else
     `<gcc>/../../../../include/c++/<v>`, then
     `.../<v>/<triple>` if it exists (Debian multiarch), else
     `.../<v>/<triple>/<multilib>` (listed even when missing, as clang
     `addLibStdCXXIncludePaths`), and `.../backward`. With
     `--gcc-toolchain=<gcc 16.1 root>/usr/local` this is GCC 16.1's own
     libstdc++ (docs/VALIDATION.md "GCC 16.1 header sweep").
   - **libc++:** the first of `<llvm>/bin/../include`,
     `<sysroot>/usr/local/include` or `<sysroot>/usr/include` that has a
     `c++/v1`. Its per-target `<triple>/c++/v1` comes first if it exists.
2. Unless `-nobuiltininc`: `<resource>/include`. At `-fclang-compat=22`
   (the default) `<resource>/include-clang22` comes first when it exists
   (WP-1842): clang 22's `arm_sve.h`, `arm_sme.h` and
   `arm_vector_types.h`, verbatim, so the clang 22-only SVE/SME
   intrinsics (the FP8 ones, WP-1791) are declared and `<arm_neon.h>`
   gets clang 22's `mfloat8_t` types; at compat 19 the clang 19 copies in
   `<resource>/include` serve. clang's own resource directories
   (`-resource-dir /usr/lib/llvm-19/lib/clang/19`) have no such
   directory, so their search list is clang's.
3. Unless `-nostdlibinc`:
   - `<sysroot>/usr/local/include`;
   - `<gcc>/../../../../<triple>/include`;
   - then extern-C system directories (line-marker flags `3 4`):
     `<sysroot>/usr/include/<multiarch>` (if it exists),
     `<sysroot>/include`, and `<sysroot>/usr/include`.

`-nostdinc` drops all of them. `-cxx-isystem` applies only to C++. The
list is realized by `kiln_pp::SearchList::build` (`spec/pp.md` "Header
search"), which drops nonexistent and duplicate directories.

**Search directory origins (WP-4218) and `kiln_driver::search_list`
(WP-4220).** Each requested directory (`SearchDirSpec::origin`), realized
directory (`SearchDir::origin`), and entry of the lookup log's search list
(`LookupLog::list_origins`, one per entry in `LookupLog::list`) records its
`kiln_pp::SearchDirOrigin`: `User` for directories from the command line,
`CxxStdlib` for step 1 (libstdc++ or libc++), `ResourceDir` for step 2
(`<resource>/include-clang22` and `<resource>/include`), `System` for step
3's non-extern-C system directories (`<sysroot>/usr/local/include` and
`<gcc>/../../../../<triple>/include`), and `ExternCSystem` for step 3's
extern-C system directories (`<sysroot>/usr/include/<multiarch>`,
`<sysroot>/include`, `<sysroot>/usr/include`).
`kiln_driver::search_list(&args) -> kiln_pp::SearchList` builds the
realized search list (with these origins) directly from parsed `Args`,
using the driver's own `toolchain_of` and the same builder implementation
used by compile jobs; C++ vs C mode follows the first input's language
(`Args::input_lang`), else `-std=`, else `Args::mode`.

`Toolchain::cxx_stdlib_dirs(lib)` exposes the ordered C++ standard
library paths in step 1, with their driver spelling, before header search
drops nonexistent or duplicate directories. It returns an empty list when
the toolchain finds no headers for that library. This query is independent
of the invocation's include switches, which `Toolchain::system_include_specs`
applies. `Toolchain::libcxx_include_base()` exposes the selected libc++
include base. The ordered list includes the target-specific directory
holding `__config_site` when present.

**Dropped directories** (WP-3275). The directories `build` drops are
kept beside the list, `SearchList::dropped()`, one `DroppedDir` each:
the path as given, its group (`Quoted`, `Angled`, `System`,
`ExternCSystem`, `CSystem`, `CxxSystem`, `After`, ...), whether it is
one of the toolchain's (the directories above, given as
`SearchDirSpec::of_toolchain`; the user's are `SearchDirSpec::new`),
its index among the requested directories (`spec`: the order of the
command line, then the toolchain's), the index in the list it would
have been searched at (`position`), why it was dropped (`Nonexistent`;
`Duplicate`, the same directory by identity as an earlier one, as a
symbolic link to it is; `DuplicatesSystem`, a user directory that a
later system one duplicates, which is searched instead) and, for a
duplicate, the index of the directory searched in its place (`kept`).
The list, and so every lookup and `-v`'s notes, are unchanged: clang
reports nothing of this beyond those notes. The lookup log carries it
(`LookupLog::dropped`, spec/pp.md "Lookup log") to tooling clients of
the front-end library entry.

**No environment search lists** (WP-2026). The search list comes from
the command line and the toolchain alone: kiln reads none of `CPATH`,
`C_INCLUDE_PATH`, `CPLUS_INCLUDE_PATH`, `OBJC_INCLUDE_PATH` (clang adds
their directories after `-I` and, for the language-specific ones, as
`-isystem`) and `SDKROOT` (clang's sysroot default on Darwin, a target
kiln does not support). A build that sets them gets the same search list
as one that does not; pass the directories as `-I`/`-isystem` (or
`--sysroot`) instead. This is a deviation from clang 19 ("Deviations
from clang 19").

### GCC installation (WP-5681)

A command whose program (`argv[0]`) is a GCC driver uses the installation
that driver belongs to: `/opt/gcc-16/bin/g++ -c a.cpp` reads GCC 16's
libstdc++ whatever is in `/usr`. The first step that applies decides, for
each command by itself:

1. `--gcc-install-dir=<dir>`, else `--gcc-toolchain=<dir>`.
2. The installation of the command's program, also with `--sysroot`
   ("With `--sysroot`" below).
3. With `--sysroot`, the search below `<sysroot>/usr`.
4. The build default (`KILN_DEFAULT_GCC`). Its driver runs only when this
   step is reached.
5. The search below `/usr`.

**Which programs.** Both of these hold:

- the file name of the program as invoked, or of the file it leads to
  with every symbolic link followed, is
  `[<triple>-](g++|gcc|c++|cc)[-<version>]`;
- that file is a GCC driver by its contents (the ELF evidence of
  "Compiler identity of a compile command"). A `cc` that is Clang and a
  `g++` that is a shell script are not.

The program is found as the command's shell finds it. A name with a slash
is relative to the directory the command was started in
(`FrontEndOptions::working_directory` for the library entry, not
`-working-directory`). A bare name is looked up on the `PATH` of the
command's environment (`FrontEndOptions::environment`). No process is
started, and the file is read once per command, also for the
configuration check of "Clang configuration files". "Options of a GCC
driver's command" reads it a second time when such an option is there.

**Which installation.** The prefix is the parent of the directory that
holds the resolved file. Below it the search above runs, limited to

- the target triple stored in the driver's file. It has to be one of the
  command's target, and so has a triple in either name;
- the driver's own version: the one stored in its file, else the version
  its resolved name ends in, else any (the newest is taken). The directory
  `14` is the installation of 14.2.0. Another version is never taken.

**With `--sysroot`.** That `--sysroot` comes after the command's program,
and not before it with the other flags, is a deliberate deviation from
Clang and from kiln before WP-5681, where `P/bin/g++ --sysroot=S` took the
GCC below `S/usr`. The real driver decides it: `g++ --sysroot=S` keeps its
own GCC. `crtbegin.o`, libgcc and, for most GCCs, the C++ headers (see
below) are that GCC's, and
`S/usr/include` and the libraries come from the sysroot. The command reads
as its compiler reads it, also when S holds another GCC or none. To choose
another GCC, pass `--gcc-toolchain=` or `--gcc-install-dir=`.

**Where its C++ headers are.** The options a GCC was configured with decide
this. The driver's file stores them (what `g++ -v` prints after
`Configured with: `), and kiln reads them there. There are three answers:

1. *The installation's own directory*, `include/c++/<version>` below the
   prefix. This holds when the line has no `--with-gxx-include-dir`, or one
   that names this directory. A directory of the configured `--prefix`
   moves with the driver.
2. *The command's sysroot.* A GCC from 4.7 on whose
   `--with-gxx-include-dir` is inside its `--with-sysroot` looks for them
   below the sysroot in use, so
   `--sysroot=S` moves them. With `/` as the configured sysroot every
   directory is inside it (Debian 8's GCC 4.9 is configured like this). As
   in GCC, `-isysroot` decides over `--sysroot` here. The C++ directories
   are then
   - `S/<path>`, where `<path>` is the configured directory without the
     configured sysroot;
   - the target's directory: `S/<path>/<triple>` in GCC, and
     `S/usr/include/<multiarch>/c++/<version>` for
     `<path>` = `/usr/include/c++/<version>` in Debian's GCC. The
     second place is taken for a GCC of Debian's that was configured with
     `--enable-multiarch` (4.7.3 in Ubuntu and 4.8 in Debian are the first
     ones seen). A GCC counts as Debian's when its package version (the text
     in parentheses in `--version`) begins with `Debian` or `Ubuntu`, or
     when its configured sysroot is `/`, which works only with Debian's
     change to GCC's `configure`;
   - `S/<path>/backward`.

   None comes from below the prefix. If S has no `<path>`, there are no C++
   headers. libgcc and `crtbegin.o` stay with the installation.
3. *Anything else falls back* (`HeadersElsewhere`), and `-v` prints why. The
   headers are in another directory:
   - a `--with-gxx-include-dir` that is neither of the above;
   - for a GCC of the second kind without `--sysroot` or `-isysroot`, the
     configured directory, unless it is the installation's own;
   - `--enable-version-specific-runtime-libs`, which puts them into the GCC
     installation itself.

   Or it cannot be told where they are:
   - no stored string, or more than one, is a configure line. The first
     word of one is `configure` or a path that ends in `/configure`;
   - one of these options is spelled in a way kiln does not know, or its
     value is not a plain absolute directory;
   - the configured sysroot is only a part of a directory name (`/R` and
     `/Rest/c++`), or has characters that are special in the regular
     expression GCC's `configure` makes of it;
   - S has the target's directory in the other GCC's place, alone or beside
     its own. The real driver does not read that one, or the GCC is one of
     Debian's without the signs above.

The options are read as GCC's `configure` reads them: the last of a repeated
one counts, `--without-<x>` is `--with-<x>=no`, and of a build that was
configured again only the last line counts. The rule for the sysroot is the
one of `gcc/configure.ac`.

Compared with the real driver: Debian's GCC 4.4, 4.6, 4.7, 4.8 and 4.9 as
shipped, and Debian's GCC 13 and 14 and GCC 16.1 whose built-in directories
and stored line were changed to this layout. Not covered:

- `/usr/include` of a built-in sysroot. For a GCC configured with a sysroot
  and used without `--sysroot`, kiln reads `/usr/include`.
- `-isysroot` does not move `/usr/include`, for any program.
- A driver whose packager changed the options in the stored line to others
  that are also valid.
- A target's directory in the other GCC's place in a prefix. Only a sysroot
  is checked for it. For a GCC with its headers in its own prefix kiln takes
  the directories that exist, as Clang does, and `-v` has no note where the
  real driver chooses otherwise (WP-6120): Debian's GCC 4.6, whose target
  headers are nested, in a prefix that also has
  `include/x86_64-linux-gnu/c++/4.6` (kiln reads that one); Debian's
  `g++-13` with only the nested directory (the real driver stops, kiln
  compiles); and a native `g++-13` with the amd64 cross library package in
  the same prefix (kiln reads the cross package's directory, which has the
  same content today).

**`<prefix>/include`.** A GCC whose prefix is neither `/usr` nor
`/usr/local` also lists its `<prefix>/include`, just before `/usr/include`.
kiln does not (WP-5861). In a vendor toolset such as `gcc-toolset-13` on an
Enterprise Linux 9 base, the compiler's own packages put only the C++
headers there, and those are found.

**Falling back.** If step 2 finds no installation the later steps run as
for kiln under its own name, and the reason is kept
(`gcc_selection::ProgramGccUnused`):

| reason | when |
|---|---|
| `NotResolved` | the name leads to no executable file, such as a bare `g++` that is not on `PATH` |
| `Launcher` | the file is a compiler launcher (`g++ -> ccache`) |
| `NotGcc` | the file is not a GCC driver by its contents |
| `TripleMismatch` | the driver's target, or a triple in one of its names, is not one that kiln searches for the command's target (a cross GCC without `--target=`); it names that triple |
| `HeadersElsewhere` | the driver's C++ headers are in another directory, which it names, or kiln cannot tell where they are ("Where its C++ headers are") |
| `NoInstallation` | there is no installation below the prefix |
| `VersionMissing` | the driver's version is not installed below the prefix |

`-v` then prints, before the GCC lines,

```
GCC of the command's program '<program>' not used: <reason>
```

Layouts that keep the installation elsewhere or wrap the driver in a
script fall back. Conda, musl, Nix and Gentoo toolchains are among those
not examined.

**What follows the installation:** the libstdc++ directories and
`<gcc>/../../../../<triple>/include` of the search list,
`libstdc++exp.a`, the outline-atomics default, and, through
`--gcc-install-dir=<installation>` for steps 2 and 4, everything that asks
the linking `clang++` (the link, `-print-search-dirs`,
`-print-file-name=`, `-print-libgcc-file-name`). A `-MJ` fragment names
kiln as its program, so for step 2 it has that option too. When
the C++ headers are the command's sysroot's, it also ends in `-nostdinc++`
and their directories as `-cxx-isystem`.

**Reading it back.** `FrontEnd::gcc` and `PreprocessUnit::gcc` give a
unit's `gcc_selection::GccSelection`, and
`gcc_selection::gcc_selection(&args)` gives it for parsed arguments
without compiling, as `search_list(&args)` does for the search list:

- `gcc`: the installation of the `Selected GCC installation:` line;
- `libstdcxx_dir` and `libgcc_dir`: the directory of its C++ headers and
  the one of its libgcc and `crtbegin.o`;
- `origin`: the step that supplied it, `Flag` (steps 1 and 3), `Program`,
  `BuildDefault` or `Search`. A program that falls back under `--sysroot`
  reads `Flag`, whether `<sysroot>/usr` has a GCC or not;
- `program_unused`: the reason above. A client that warns about a GCC
  driver that was not used tests this field, not `origin`. It is `None`
  when the program's installation was used, when step 1 decided, and when
  the program has no GCC driver's name;
- `launcher`: the launcher that was skipped ("Compiler launchers");
- `ignored_options`: the options that kiln read and ignored because the
  program is a GCC driver ("Options of a GCC driver's command").

Tests: `crates/kiln_driver/tests/gcc_selection.rs`, and
`gcc_selection::tests::build_default_gcc` for step 4.

### Options of a GCC driver's command (WP-6144, WP-6267, WP-6866)

A compilation database written for g++ 13 has options that only GCC knows,
such as `-fno-lifetime-dse` on every unit. When the command's program is a
GCC driver, kiln does what some of them ask for, reads and ignores those that
only choose how GCC generates code, and records the ignored ones. Under any
other program an option that kiln has only from this section is an
`unknown argument`, at both levels. clang does not refuse
all of them: some it knows itself, for others it warns that the optimization
flag is not supported or that the argument is unused, and some it takes
silently (`-funroll-loops`, `-fno-jump-tables`).

**Warning options (WP-6866).** The program test below also selects the
warning rules for direct driver options. kiln keeps its own diagnostic
controls and groups at the final compatibility level. For a name that
kiln does not implement, `-Wno-<name>` and `-Wno-error=<name>` are
ignored and recorded. So are `-W<name>` and `-Werror=<name>` if the name
appears in `crates/kiln_driver/src/gcc_warnings.txt`. For any other
positive setting kiln keeps its usual unknown-warning diagnostic and
promotion or suppression rules. For example, g++ 13.3 rejects `-Wmade-up`
as an unrecognized command-line option, while kiln warns and succeeds
unless the warning is promoted to an error. A value or level for a listed
GCC spelling is unchecked and activates no kiln warning (for example,
`-Wshadow=locl` is accepted and `-Wimplicit-fallthrough=3` does not enable
fallthrough warnings). The list adds no group to `__has_warning` and does
not change commands of clang.

`scripts/gen-gcc-warnings.py` takes GCC warning names across front ends.
It reads `--help=warnings` and `-Q --help=warnings -fsyntax-only -x <lang>
/dev/null` for C++ and C, keeping entries marked available in other
languages. It also reads `--help=Modula-2` for names listed only there.
The checked-in list uses GCC 13 and 14 for AArch64 and x86-64 and GCC
16.1 for AArch64. No driver is run to parse a command. For example, with
`-Werror`, g++ 13.3 and kiln accept `-Wno-error=maybe-uninitialized` and
`-Wno-made-up`. kiln also accepts `-Wno-error=made-up`, which g++ 13.3
rejects.

**When.** For the code-generation options all of these hold:

- kiln does not know the option. One that kiln implements, ignores or
  refuses by name keeps that meaning with every program
  (`-fno-tree-vectorize`, `-ffast-math`, the suggestion for `-fno-trapv`).
- The table `crates/kiln_driver/src/gcc_options.txt` has the option as
  `honoured` or `ignored`, in the form it is written in: `plain`, `no`
  (`-fno-<x>`, `-mno-<x>`) or `value` (`<name>=<value>`). The value has to be there, and
  that of an ignored option is not checked. `value=<v>` in the table is that one value
  only (`-fmalloc-dce=2`, not `-fmalloc-dce=1`). The versions and the
  target do not matter: an option of any of the GCCs below is taken with every
  GCC driver.
- The program is a GCC driver: "Which programs" of "GCC installation" says
  so, whether its installation is then used or not. Its file is looked at
  only for an option that passes the two tests above.

`--param=<name>=<value>` and `--param <name>=<value>` are both read, and the
second one takes the next word. No other option of the table has a separate
value. `--param` as the last word of a GCC driver's command is
`argument to '--param' is missing (expected 1 value)`. With a name that is
not in the table it stays unknown, and the next word an input.

The options are those of the driver, so words handed on (`-Xclang`, `-Wp,`,
`-Xpreprocessor`, `-Wa,`, `-Xassembler`) are not looked up. The words of a
response file are.

**Three classes.** An option that only chooses between correct ways to compile
the same program is ignored. For every other one that kiln does not know, a
program can tell whether the compiler does what it asks for. Each form and
value of such an option is in one of three classes, and the table says in
which:

1. `honoured`: kiln does it ("Options that kiln does").
2. `refused`: it is an error ("Forms that are refused"). This is the rule for
   an option that is rare in the commands of a build.
3. `ignored`, with `:limit` behind the form: kiln does not do it, the limit is
   named ("Ignored with a limit"), and `-v` points at it. This is only for an
   option that whole builds have on every unit, where a refusal would refuse
   all their commands.

`scripts/gen-gcc-options.py` gives each name of
GCC's listing one verdict, by the first of these that applies:

1. A family that is written down in the script is `refused`. The table names
   it: optimization levels, `floating-point`, `semantics` (what is undefined
   or traps: `-fstrict-enums`), `exceptions`, `abi` (layout, calls, symbols,
   position independence, the machine), `isa`, `asm`, `hardening`, `sanitizer`,
   `instrumentation`, `output` (dumps, reports and other actions),
   `debug-info`, `diagnostics`, `language` and `lto`.
2. An option that GCC lists for C++, for C or as a warning is `refused`
   by this table, except for the code-generation choices
   `-fimplement-inlines` and `-fno-implement-inlines`. Warning names have
   their own rule above.
3. An option with a measured effect is `refused`: in some form, for some value
   tried, at `-O0` or `-O2` (parameters at `-O2`), `g++ <option>` predefines
   other macros, or answers one of the script's questions about the program
   differently (sizes and alignments, constant evaluation, floating-point
   values, exception specifications, feature tests). So is one that no GCC
   accepted when it was measured.
4. An option that `--help=optimizers` or `--help=params` lists is `ignored`,
   and so is one that every GCC with it says does nothing. For certain names this
   applies only to selected forms or values (`KEPT` in the script, "Forms that are refused"),
   and of one name a form has a limit (`LIMITED`).
5. The options chosen by name in the script are `ignored`, including
   `-fvect-cost-model`, `-mbranch-cost=`, `-frecord-gcc-switches` and
   `-fno-record-gcc-switches` (recording the command in the object),
   `-fimplement-inlines` and `-fno-implement-inlines` (emission of
   out-of-line copies).
6. Every other one is `refused`.

The seven names in the script's `HONOURED` pass the same rules and are then
`honoured`. A refused option that kiln does not know stays an error with every
program.

**Options that kiln does.** They stay in the command and are not among the
ignored ones that `-v` lists, so another value is another build: a precompiled
header's snapshot is not used, a session does not go on, and the scanner's
`clang-context-hash` differs. A module file is taken with any value, and its
inline functions get the importer's (spec/modules.md §11.4). The last one of a
name's forms wins.

| Option | What kiln does |
|---|---|
| `-f[no-]finite-loops` | whether a loop without an effect may be taken to end, with every program ("Codegen flags") |
| `-fno-lifetime-dse`, `-flifetime-dse=0` | A `new` or `delete` calls a replaceable global function as it calls any other one (spec/codegen.md "Calls"). So what a replacement wrote before the constructor and what the destructor wrote stay |
| `-flifetime-dse=1` | the same for `new` only |
| `-flifetime-dse`, `=2` | nothing: the default |
| `-fstack-reuse=none` | kiln writes no lifetime marker for a variable or a temporary, and the code generator puts no two in one place (`llc -no-stack-coloring`), inlined functions' and coroutines' too, but for variable length arrays. An address, hardware-address or memory sanitizer keeps its markers |
| `-fstack-reuse=named_vars` | temporaries have no markers; variables do, and with them temporaries bound to a reference variable, as g++ 13, 14 and 16 treat them. The code generator puts no two objects in one place here either, but for variable length arrays; two variables of a coroutine that live across a suspension can still share a place in its frame |
| `-fstack-reuse=all` | nothing: the default |
| `-fno-optimize-sibling-calls` | a call in tail position returns to its caller, with every program ("Codegen flags") |
| `-falign-functions=<n>` | the alignment of functions, with every program ("Codegen flags") |
| `-falign-functions=<n>:<m>[:<n2>[:<m2>]]` | as `<n>`. GCC aligns to `<n>` only where that skips fewer than `<m>` bytes; kiln always does, which is more than is asked for |
| `-malign-functions=<n>`, 0 to 16 | as `-falign-functions=` with 2 to the power of `<n>`; any `-falign-functions=` beats it, as in GCC |

`-falign-functions` and `-fno-align-functions` are ignored: g++ 13 and 14 keep
the alignment of an `-falign-functions=<n>` with either of them after it. With
`-Os` GCC does not align; kiln does. `-falign-functions=0` is GCC's default of
16 on x86-64, where kiln's functions are 16-aligned without an option.

With a class's own functions, placement new and storage that is read after a
destructor, kiln keeps such stores with every value. Differences from GCC:

- With `-fno-lifetime-dse` kiln removes no `new` with its `delete`. GCC does
  (`-fallocation-dce`, a pass of its own), so a replacement can see calls that
  GCC leaves out.
- With `named_vars` variables take as much stack as with `none`. LLVM's inliner
  gives the temporaries of an inlined function markers of its own, and the code
  generator cannot tell them from the variables'.
- GCC reads the value of `-flifetime-dse=` as a number and takes `--` before an
  `f` option's name. In kiln `-flifetime-dse=00` and `--stack-reuse=none` are
  `unknown argument` (WP-6456).
- With `-flto` the link's own `-fstack-reuse=` says whether the code generator
  puts two objects in one place, in all of its files.

`-fstack-reuse=` does not keep every store. With `none` kiln writes no lifetime
end, and no two objects share a place but variable length arrays, whose storage
ends with their scope as in g++. LLVM's inliner still gives the objects of an
inlined function an end of their own. The code generator does not share their
storage (with `-flto`: when the link has the option), but LLVM can remove a store
that nothing reads by the language's rules, as g++ can. The value is then not
kept, and need not be 0:

| `int *g;`, `*g` read after a call of the inlined function | g++ 13 | g++ 14, 16 | kiln |
|---|---|---|---|
| `void f(int v) { int x = v; g = &x; }` | lost from `-O1` on | lost from `-O1` on | lost from `-O1` on |
| `void f(int v) { int x; fill(&x, v); g = &x; }`, `fill` not inlined, its body in the file | lost from `-O1` on, but see below | lost from `-O1` on | lost from `-O2` on |
| the same, but the compiler cannot see which function `fill` is | kept | kept | kept |

The answers are the same for `void f`, `static void f`, `inline void f`,
`static inline void f` and `inline __attribute__((always_inline)) void f`. Only
with `static inline __attribute__((always_inline)) void f` and a `fill` that has
external linkage or is marked `used` does g++ 13 keep the store of the second
row, at every level, and not when the program also takes the address of `fill`.
Keeping it there is WP-6399.

**Forms that are refused.** An option is refused when it withdraws an
assumption that kiln makes, or promises something that a program can observe,
kiln does not do it, and builds seldom have it. A difference in size, speed or
a dump does not count, nor does an option that only turns off a pass whose
assumption has an option of its own that kiln does (`-fno-tree-vrp`: signed
overflow, `-fwrapv`).

| Refused | What a program can observe |
|---|---|
| `-fno-toplevel-reorder`, `-fno-unit-at-a-time` | variables and top-level `asm` keep the order they are written in; kiln emits the `asm` first |
| `-fno-allocation-dce` | a replaced `operator new` counts a call whose result is not used; kiln removes the call |
| `-fno-malloc-dce`, `-fmalloc-dce=0`, `=1` | the same for `malloc`, and its failure is seen |
| `-fno-tree-loop-distribute-patterns` | a loop that fills memory stays a loop. kiln makes it a call of `memset`, so a program's own `memset` never returns when its loop is in a function of its own that `memset` calls and that is not inlined. A loop in `memset` itself stays a loop in kiln |
| `-fno-tree-dce` | a loop without an effect does not end, and a replaced `operator new[]` counts a call whose result is not used; kiln removes both. The options for these assumptions are `-fno-finite-loops`, which kiln does, and `-fno-allocation-dce`, which is refused too |
| `-flive-patching`, `-flive-patching=` | a function is replaced while the program runs, and its callers have assumed nothing about it; kiln's callers have |
| `-fno-inline-atomics` | an atomic operation calls a function such as `__atomic_fetch_add_4`, which the program can define; kiln emits the instruction |
| `-fisolate-erroneous-paths-attribute` | a null argument for a `nonnull` parameter traps; kiln goes on |
| `-f[no-]isolate-erroneous-paths-dereference` | whether a null dereference or a division by zero traps, and what runs before; kiln does neither as GCC |
| `-fkeep-gc-roots-live` | a garbage collector finds a pointer to the start of each object |
| `-fmin-function-alignment=` | the address of a function |
| `--param=aarch64-double-recp-precision=`, `--param=aarch64-float-recp-precision=` | how exact an approximated division is |

An option that kiln knows is not looked up in the table
(`-fno-strict-aliasing`).

**Ignored with a limit.** One option, which is in
[KNOWN_ISSUES.md](../docs/KNOWN_ISSUES.md) too, with what a program sees. kiln
treats such a program the same with and without the option, and the language
gives it no meaning.

*`-fno-aggressive-loop-optimizations`*. Builds that still have loops which run
past the end of an array give it to every unit. The option asks GCC not to
conclude from an array's bound how often a loop runs. kiln, at `-O2` and
above, does conclude it, for some loops: in one that writes past
`int a[4]` and leaves at `i >= 6`, it drops that exit.

**Where the table comes from.** The names are what these commands list, for
GCC 13, 14, 15 and 16, each for x86-64 and for AArch64:

```
g++ --help=optimizers
g++ --help=params
g++ --help=common
g++ --help=target
```

The entry for `-fimplement-inlines` comes from `g++ --help=c++` on the
same versions and targets as the warning list.

Only names, forms and versions are stored, no text of GCC's. To make it again, or
to add a version, give the script all the compilers. `--check` compares
the checked-in file with some of them or all, and writes nothing:

```
scripts/gen-gcc-options.py x86:13=g++-13 x86:14=g++-14 ... arm:16=<g++>
scripts/gen-gcc-options.py --check x86:14=g++-14
```

With some of them, `--check` leaves out a verdict that depends on the listing
of one that is not given: another version can list as an optimizer option
what this one lists only under `common`.

The test `every_listed_option_is_classified` asks the installed GCCs and the
one `KILN_GCC` names for their listings, and fails for a name that has no row.

**The record.** `Args::gcc_ignored_options` and
`GccSelection::ignored_options` have the ignored options as written, in the
order of the command, one entry for each time an option is there. A parameter with a
separate value is one entry, `--param inline-unit-growth=40`. `-v` prints
for each

```
GCC option '<option>' of the command's program read and ignored
```

and adds `; see the limit in docs/KNOWN_ISSUES.md, "Flags and attributes"` for
a form with a limit.

There is no warning. `Args::argv` does not have these options, so nothing
else depends on them: precompiled headers, modules and the exact path
are reused between commands that differ only in them, their
`clang-context-hash` is the same, and a `-MJ` fragment, which names kiln as
its program, leaves them out. It leaves out `-flifetime-dse` and
`-fstack-reuse=` too, and writes `-falign-functions=<n>:<m>` and
`-malign-functions=<n>` as the `-falign-functions=<bytes>` that they mean (the
latter only when the command has no `-falign-functions=`, which beats it). The
run script of a crash report has the command as it was written.

`Args::parse_command` parses a command in an environment and a directory
other than the process's, which a bare `g++` needs.

Tests: `crates/kiln_driver/tests/gcc_options.rs`, `gcc_options::tests`.

### LLVM discovery (WP-1016)

kiln 1.0 supports LLVM **22 and 19** (`llvm::SUPPORTED_LLVM_MAJORS`, in
preference order; 22 is the default, operator decision Q6). Supporting
another major is one entry there plus its tests; LLVM 20 and 21 are
refused. `llvm::Search::run` takes the first valid candidate of:

1. `--llvm-dir=<dir>` (joined form only; the last one wins);
2. `$KILN_LLVM_DIR`, when set and not empty;
3. the build's `KILN_DEFAULT_LLVM_DIR` (a compile-time environment
   variable, for a distribution package whose LLVM lives elsewhere);
4. for each supported major `N` in preference order (all of 22's
   candidates before any of 19's):
   1. `llvm-config` on `PATH` when its installation has major `N`, then
      `llvm-config-N`; the installation is the directory above the one
      holding the tool after resolving symlinks (what `llvm-config
      --prefix` prints; nothing is run);
   2. `/usr/lib/llvm-N` (Debian, Ubuntu, apt.llvm.org),
      `/usr/lib64/llvmN` (Fedora's versioned compat packages),
      `/home/linuxbrew/.linuxbrew/opt/llvm@N`,
      `/home/linuxbrew/.linuxbrew/opt/llvm` (Homebrew on Linux), `/usr`
      (Fedora's main `llvm`/`clang` packages);
   3. `opt-N`, then `clang++-N`, on `PATH`: the installation above its
      resolved location.

A directory is a valid installation when `bin/opt`, `bin/llc` and
`bin/clang++` exist and its major is supported. The major
(`llvm::dir_major`) is the single numeric entry of `lib/clang/` (clang's
resource directory, so normally nothing is run), else the leading integer
of `bin/llvm-config --version` (run once per directory per process), else
the `N` of a directory named `llvm-N`, `llvmN` or `llvm@N` (before or
after resolving symlinks). The same directory is checked once.

- An explicit choice (1 or 2) that is not valid is an error before
  anything runs, whatever the action (`--help` excepted), exit status 1;
  the search does not fall through:
  `error: '<dir>' (from --llvm-dir) is not a usable LLVM installation: <why>`
  (`no such directory`, `no 'bin/llc'`, `cannot tell its version (...)`),
  or `error: unsupported LLVM major 21 at '<dir>' (from KILN_LLVM_DIR);
  kiln supports LLVM 19 and 22`.
- An implicit candidate that is not valid is skipped. When none is valid,
  the first command that needs a tool (a link, `-c`, a probe delegated to
  `clang++`) reports `error: no supported LLVM installation found (kiln
  supports LLVM 19 and 22)` with a note `skipped '<dir>': <why>` per
  directory that exists or was looked at, a note `not found on PATH:
  <names>`, and a note saying what to install and how to name an
  installation. Actions that need no tool (`-fsyntax-only`, `-E`,
  `-S -emit-llvm`, which writes LLVM 22 IR) still work, using
  `/usr/share/libc++/v1` for `-stdlib=libc++` headers.
- **`-fclang-compat` and the backend are independent.** The default
  `-fclang-compat` stays 22 whatever LLVM is selected: the compat level
  is what the program sees (`__clang_major__`, clang-version-specific
  semantics and diagnostics), the backend is how its IR is spelled
  (`Toolchain::llvm_major`), and every pairing works
  (`-fclang-compat=19` with LLVM 22 and `-fclang-compat=22` with LLVM 19
  are tested). Making the default follow the backend would change a
  program's meaning with whatever LLVM happens to be installed.
- `--version` and `-v` print the selection on the line after
  `InstalledDir:` ("`-v`, `--version`, `--help`").

Library callers can use `Toolchain::try_llvm_dir()` to obtain the
selected prefix or borrow the `llvm::LlvmError` from the selection.
`LlvmError` implements `Display` and `std::error::Error`. Its text
describes the explicit choice and reason, or the searched directories and
missing `PATH` tools. `Display` writes the CLI diagnostic message and
its note messages as plain text, one per line. This includes the full
installation hint (WP-4161). `Toolchain::llvm_dir()` returns the same
prefix as an `Option`.

Tests: `crates/kiln_driver/src/llvm.rs` (the search on fake trees: the
precedence, each step, per-major preference, skipped and explicit
invalid candidates, unsupported majors, nothing found, the messages) and
`crates/kiln_driver/tests/llvm_discovery.rs` (the driver with fake
installations through the flag and the variable: errors, precedence,
delegated probes, `-v`/`--version`).

## Target features

`features::resolve` (WP-459, WP-469) turns `-march=`, `-mcpu=`,
`-msve-vector-bits=` and `-target-feature` into the AArch64 target state
the way clang's AArch64 driver does (`getAArch64TargetFeatures`, LLVM's
`AArch64::ExtensionSet`); `run_as` reports its errors once, the `-E`,
`-fsyntax-only` and codegen paths read the result. Both oracles are
modelled: clang 22 by default, clang 19 at `-fclang-compat=19`.

- **Base.** The last `-march=` wins: an architecture level, then `+ext`
  modifiers. The levels are `armv8-a`, `armv8.1-a` ... `armv8.9-a`,
  `armv9-a`, `armv9.1-a` ... `armv9.5-a`, and with clang 22 also
  `armv9.6-a`/`armv9.7-a`; spelling is case-insensitive and the `-` before
  `a` optional (`armv8a`), as clang's. Each level enables its default
  extensions (those of every lower level, plus its own: `crc`, `lse`,
  `rdm` at v8.1, ..., `sve2` at v9.0, ...; `armv9.N-a` also includes
  `armv8.(N+5)-a`, up to 8.9), from the plain-data table
  `crates/kiln_driver/src/aarch64_levels.rs` (`LEVELS_19`, `LEVELS_22`;
  one line per level: `8.N`/`9.N`, the features it adds), generated by
  `scripts/gen-aarch64-cpus.py` from each clang's `-march=armv8.N-a`
  `"target-features"` (WP-1187); a level absent from the table is
  unsupported. Without `-march=`, the last
  `-mcpu=` is used: a CPU followed by `+ext` modifiers (below). When
  `-march=` is present, the `-mcpu=` CPU is still checked (an unknown one
  is the error below) and is still the `"target-cpu"`, but contributes no
  features, except clang 19's `+zcm,+zcz` of the Apple CPUs (clang's
  `getAArch64TargetFeatures` / `getAArch64TargetCPU`).
- **CPUs** (WP-1151). `-mcpu=<cpu>` takes the CPUs of clang's
  `AArch64TargetParser`, per oracle (81 at clang 19, 98 at clang 22, the
  A-profile ones `--print-supported-cpus` lists; case-insensitive), from
  the plain-data table `crates/kiln_driver/src/aarch64_cpus.rs`
  (`CPUS_19`, `CPUS_22`; one line per CPU: name, canonical CPU,
  architecture feature, the driver's extension list, the
  `"target-features"` closure, the `-march=`-proof features), generated
  by `scripts/gen-aarch64-cpus.py` from both clangs' `-###` and `-S
  -emit-llvm` output. The CPU's extensions are the touched set of LLVM's
  `ExtensionSet::addCPUDefaults` (`cortex-x2` has `+mte`, `+sve2`, ...);
  the `+ext` modifiers apply over them with the CPU's architecture's
  special cases and the dependencies (including SME and FP8: `sme` needs
  `bf16`, and at clang 22 `fullfp16`; `fp8` needs `bf16`, `faminmax`,
  `lut` at clang 19 and `neon` at clang 22). An alias names its
  canonical CPU in `"target-cpu"` (clang 22's `apple-a18` is `apple-m4`);
  `generic` is `"target-cpu"="generic"` with `+ete,+trbe`. The
  function's `"target-features"` are the CPU's architecture closure
  overridden by the driver's list (clang's `-target-feature`s), and the
  predefines follow (`__ARM_FEATURE_SME`, `__ARM_FEATURE_FP8`, ... in
  spec/pp.md "AArch64 target macros"). Tests: `features.rs`
  `mcpu_cpu_table`, `crates/kiln_driver/tests/driver.rs`
  `mcpu_target_features_match_clang` and `mcpu_table_covers_clang`
  (against clang++-19/22 where installed). Deviation: the Armv8-R CPUs
  (`cortex-r82`, `cortex-r82ae`) are unsupported values, as
  `-march=armv8-r` is.
- **Extensions** are case-insensitive and applied left to right (empty
  `+` segments are skipped): `+x` enables `x` and, transitively, its
  dependencies; `+nox` disables `x` if it is enabled and, transitively,
  everything depending on it (LLVM's `ExtensionDependencies`; e.g. `sve`
  needs `fullfp16`, which needs `fp`, so `+nofp` removes `sve`). The
  modifiers are exactly clang's `--print-supported-extensions` plus the
  alias `rdma` (WP-1167): 80 at clang 19, 117 at clang 22 (`fp`, `simd`,
  `fp16`, `crypto`, ..., `sme`, `sme2`, `sme-f8f16`, `fp8`, `fp8dot2`,
  `ssve-fp8fma`, `pauth-lr`, ...). They come from the plain-data table
  `crates/kiln_driver/src/aarch64_extensions.rs` (`EXTENSIONS_19`,
  `EXTENSIONS_22`; one line per LLVM feature: the feature, its modifier
  names, its direct dependencies), generated by
  `scripts/gen-aarch64-cpus.py` from each clang's `-S -emit-llvm`
  closures of `+x`, `+nox` and `-mcpu=<cpu>+nox` (the features without a
  modifier, such as `rcpc-immo`, are derived from what removes them) and
  checked against every measurement by a model of `ExtensionSet`. Tests:
  `crates/kiln_driver/tests/driver.rs` `march_modifiers_match_clang`
  (every modifier on `armv8-a`, removed from the newest level and from
  all of them, and on `-mcpu=cortex-a53`; `"target-features"` and the
  `__ARM_*` predefines against clang++-19/22 where installed). The
  special cases are LLVM's: `+crypto` is
  `aes`+`sha2`, and from v8.4 also `sha3`+`sm4`; `+fp16` on v8.4 .. v8.9
  also enables `fp16fml`; `+nocrypto` disables `aes`, `sha2`, `sha3` and
  `sm4`. clang 22 splits each `sve2-x` into `sve2` + `sve-x` (and accepts
  `sve-aes`, `sve-bitperm`, `sve-sha3`, `sve-sm4`, `sve2p2`, `sve2p3`,
  `fprcvt`, `f16f32dot`, ...), drops `tme`; clang 19 has no `sve-x`.
- **`-mgeneral-regs-only`** (WP-1804; clang
  `getAArch64TargetFeatures`, the same in clang 19 and 22) disables `fp`
  after the `-march=` / `-mcpu=` extensions (without either, on the
  default `armv8-a` set), with everything depending on it: `neon`, `sve`,
  `fullfp16`, `aes`, `sha2`, `crypto`, `rdm`, `dotprod`, ... are `-x`, so
  `__ARM_FP`, `__ARM_NEON`, `__ARM_NEON_FP` and the dependent
  `__ARM_FEATURE_*` predefines are not defined. A function returning or
  taking a floating-point, vector or homogeneous floating-point aggregate
  type, and each call of one, is then clang's codegen error (spec/codegen.md
  "Calls"). Tests: `tests/conformance/cpp.predefined/arm-feature-macros-general-regs-only.cpp`,
  `target.neon/ir-general-regs-only.cpp`, `features.rs`
  `general_regs_only`, `crates/kiln_driver/tests/codegen.rs`
  `general_regs_only_abi_errors`.
- **`target("...")` attribute** (WP-1187; clang
  `AArch64TargetInfo::parseTargetAttr`, `ASTContext::getFunctionFeatureMap`,
  `CodeGenModule::GetCPUAndFeaturesAttributes`, `Sema::checkTargetAttr`;
  the same in clang 19 and 22). The module's features seed an extension
  set (LLVM `reconstructFromParsedFeatures`), then the comma-separated
  items, trimmed, apply in order:
  - `arch=<level>[+ext...]`: the level (case-sensitive, `armv8.2-a` or
    `armv8.2a`; an unknown one such as `armv7-a` or `ARMv8.2-a` does
    nothing, without a diagnostic) becomes the base architecture and its
    default extensions are enabled (`addArchDefaults`), then the `+ext`
    modifiers apply (`+noext` disables);
  - `cpu=<cpu>[+ext...]`: a CPU of the CPU table, case-sensitive and
    with the R-profile ones, is the function's `"target-cpu"` as written
    (an alias is not resolved), drops the `-mtune=` `"tune-cpu"`, becomes
    the base architecture and enables its extensions
    (`addCPUDefaults`), then its `+ext`; a second `cpu=` is ignored;
  - `tune=<cpu>`: a known CPU is the function's `"tune-cpu"`;
  - `+ext+...`: modifiers; `fpmath=` and `branch-protection=` (above):
    no features;
  - any other item: an extension name enables it, `no<ext>`/`no-<ext>`
    disables it, a sub-architecture `v8.Na`/`v9.Na` adds its level's
    features; anything else is passed through as `-x` for `no-x`, else
    `+x`, so raw LLVM features such as `spe`, `perfmon` and unknown names
    reach `"target-features"` (clang's `isValidFeatureName` accepts every
    name on `AArch64`). An unparsed `+ext` modifier passes through as
    `-x` for `nox`, else `+x`.

  The function's features are the module's, then the passed-through
  items, then the base architecture's feature with what it implies
  (`setFeatureEnabled`: the earlier levels and the default extensions,
  for a CPU its table closure), then every touched extension with its
  final state, last wins. So `arch=armv8.4-a,cpu=cortex-a57` keeps the
  v8.4 extensions but has `+v8a` as its base, and the command line's
  `-march=armv9-a` levels stay under `cpu=cortex-a57`. The
  `always_inline` feature check and the builtin gating read the same
  map. At clang 22 a function whose map has `sve` gets
  `vscale_range(1,16)` (`getVScaleRange` reads the function's map; clang
  19 only the module's). Sema ignores the attribute with a warning
  (`-Wignored-attributes`), in clang's order: `unsupported 'fpmath=' in
  the 'target' attribute string; 'target' attribute ignored` (every
  target), then on `AArch64` `unknown CPU '<cpu>'` (`cpu=native`, a
  case mismatch, a CPU newer than the `-fclang-compat=` clang), `unknown
  tune CPU '<cpu>'` and `duplicate 'arch='` / `'cpu='` / `'tune='`, each
  `in the 'target' attribute string; 'target' attribute ignored`. Tests:
  `features.rs` `target_attribute`,
  `conformance/target.neon/ir-target-attribute-arch-cpu*.cpp`,
  `target-attribute-invalid.cpp`, `dotprod-target-attribute-arch-run.cpp`.
  Deviation: `arch=armv8-r` adds nothing (kiln has no `v8r` level), and
  a `cpu=` R-profile CPU gets its table features only.
- **`-target-feature ±name`** applies after the base, in order, last
  wins, with no dependency closure; `+sve` alone adds only `+sve`. `-Xclang
  -target-feature -Xclang +sve` is accepted: an `-Xclang` before a
  separate value is skipped.
- **`-msve-vector-bits=N`** (`128`, `256`, `512`, `1024`, `2048` or
  `scalable`, the default) fixes the SVE vector length: `vscale_range(N/128,
  N/128)` on every definition and `__ARM_FEATURE_SVE_BITS N`, with or
  without `sve` (clang alike).
- **Result.** `TargetFeatures { sve, extra, arch, sve_vector_bits, cpu, memtag_hw, ... }`
  (`cpu`: the canonical CPU, the `AArch64` `"target-cpu"`, `generic` when none):
  - `sve` sets `ParseOptions::sve` / `Sema::sve` (SVE types usable,
    spec/types.md §5.1) and `CodegenOptions::sve` (`vscale_range(1,16)`,
    spec/codegen.md §7aa; at `-fclang-compat=19` only with NEON too, as
    clang 19's `SveMode`);
  - `memtag_hw`: clang's `hasTargetFeatureMTE` ("Sanitizers");
  - `extra` (the touched features, `+` if on, `-` if off, minus the
    base's `fp-armv8`, `neon` and `v8a`) overrides the default AArch64
    `"target-features"` entries (`CodegenOptions::target_features`), which
    print as clang's: sorted `+` entries, then sorted `-` entries;
  - `TargetFeatures::enabled()` with `arch` and `sve_vector_bits` is
    `PredefConfig::arm` (`kiln_pp::ArmTarget`), from which the
    `__ARM_ARCH`, `__ARM_FP`, `__ARM_NEON*` and `__ARM_FEATURE_*`
    predefines derive (spec/pp.md "AArch64 target macros").
- **Errors.** Any other architecture, CPU or extension (`armv8.0-a`,
  `armv7-a`, `cortex-a1`, `sme`, ...) is `unsupported argument '<v>' to
  option '-march='` (`-mcpu=` alike), and so is a `-msve-vector-bits=`
  value outside the list (`'<v>' to option '-msve-vector-bits='`).
  `native` is accepted (no features; "Codegen flags"). On
  x86-64 ("x86-64 target features" below), `-march=` takes `native` or
  one of clang's x86 CPU names and any other value is the same error;
  `-mcpu=` and `-msve-vector-bits=` are
  `unsupported option '<opt>' for target '<triple>'` (the
  `--target` as written; `drv_unsupported_opt_for_target`) and
  `-target-feature` is ignored, whatever its value. On AArch64 a
  `-target-feature` value without a sign is `unsupported argument`, and an
  unknown `+name` is passed through to `"target-features"`.

## x86-64 target features (WP-1000)

On an x86-64 target `features::resolve` builds the feature map clang's
x86 driver and `X86TargetInfo::initFeatureMap` build, modelling clang 22
by default and clang 19 at `-fclang-compat=19`
(`crates/kiln_driver/src/x86_features.rs`; implication graph: the
generated clang 21 table `x86_targets` with the measured clang 19 / 22
differences).

- **Flags.** `-m<feature>` / `-mno-<feature>` for every name of clang's
  `m_x86_Features_Group`: the 104 both versions accept
  (`x86_features::FLAGS`: `sse`..`sse4.2`, `sse4a`, `ssse3`, `avx`,
  `avx2`, the `avx512*` family, `avxvnni*`, `avxifma`, `fma`, `fma4`,
  `f16c`, `bmi`, `bmi2`, `lzcnt`, `popcnt`, `pclmul`, `aes`, `sha`,
  `sha512`, `sm3`, `sm4`, `rdrnd`, `rdseed`, `adx`, `movbe`, `xsave*`,
  `cx16`, `crc32`, `gfni`, `vaes`, `vpclmulqdq`, `amx-*`, `apxf`, ...),
  clang 19's `avx10.1-256`, `avx10.1-512`, `evex512` and clang 22's
  `amx-avx512`, `amx-fp8`, `amx-movrs`, `amx-tf32`, `avx10.2`, `movrs`;
  a name the selected clang lacks is `unknown argument`. Also
  `-m[no-]apx-features=<list>` (`egpr`, `push2pop2`, `ppx`, `ndd`,
  `ccmp`, `nf`, `cf`, `zu`; any other value is `unsupported argument
  '<v>' to option '-m[no-]apx-features='`) and
  `-mapx-inline-asm-use-gpr32` (`+inline-asm-use-gpr32`).
- **Spellings.** As clang's driver: `-msse4` is `+sse4.2` and
  `-mno-sse4` `-sse4.1`; `-m80387` is `x87`; `-mapxf` is the APX list
  (clang 19: `egpr,push2pop2,ppx,ndd,ccmp,nf,cf,zu`; clang 22 without
  `cf`); clang 19's `-mavx10.1` is `avx10.1-256`; `-m3dnow` / `-m3dnowa`
  add nothing and warn `the clang compiler does not support '-m3dnow'`.
  The items are deduplicated as clang's `unifyTargetFeatures`: the last
  item naming a feature wins.
- **CPU.** `-march=<cpu>` (clang 19's list, plus clang 22's
  `wildcatlake`, `novalake`, `diamondrapids` at 22) gives the CPU's
  features: the clang 21 row with clang 19's / clang 22's differences
  (`x86_features::CPU_19` / `CPU_22`); `wildcatlake` and `novalake` are
  not expanded (deviation). `-march=native` on a Linux x86-64 host takes
  the features of `/proc/cpuinfo`'s first `flags` line clang knows, over
  `x86-64`'s; on another host none. Without `-march=` the base is
  `x86-64` (`cmov,cx8,fxsr,mmx,sse,sse2,x87`).
- **Map.** clang's `initFeatureMap`: `sse2`, then the CPU's features
  (each with what it implies), then each item (`+f` enables `f` and what
  it implies; `-f` disables `f` and every feature implying it), then
  `sse4.2` adds `popcnt` and `crc32`, `sse` `mmx` and `avx` `xsave`
  unless an item disabled that feature. clang 19 applies the `evex512`
  items after the others and adds `+evex512` when an AVX-512 feature is
  on (clang 22 has no `evex512`). `-mspeculative-load-hardening` adds
  `+retpoline-indirect-calls` ("Codegen flags").
- **Effects.** The map's macros (`x86_features::feature_macros`, clang's
  `getTargetDefines`: `__AVX2__`, `__SSE4_1__`, `__PCLMUL__`, `__SHA__`,
  `__SSE_MATH__`/`__SSE2_MATH__`, the `_Float16` macros with `sse2`,
  `__GCC_HAVE_SYNC_COMPARE_AND_SWAP_16` with `cx16`, `__LAHF_SAHF__`,
  clang 19's `__EVEX256__`/`__EVEX512__`, `__AVX10_*__`, `__APX_F__`
  with every APX feature) replace the default ones; the map is every
  function's `"target-features"` and the `-march=` CPU its
  `"target-cpu"`, as clang prints them (`CodegenOptions::target_features`,
  `target_cpu_features`, `target_features_written`). The intrinsic and
  builtin gating, `target("...")` attributes and the AVX calling
  convention checks of spec/codegen.md read the same map; a `target`
  attribute's map starts from the `arch=` CPU (else the `-march=` CPU),
  then the command line's items as written, then the attribute's own
  (clang `getFunctionFeatureMap`).
- **Other targets.** On AArch64 every x86 feature flag is `unsupported
  option '<flag>' for target '<triple>'` (`-mno-sse4` names
  `-mno-sse4.1`, `-m80387` `-mx87`, clang 19's `-mapxf`
  `-mapx-features=`), except `-msse4`, `-msse4.2` and `-m[no-]3dnow[a]`,
  which clang claims: `argument unused during compilation`. A non-x86
  `-march=` value on x86-64 (or an x86 CPU on AArch64) is `unsupported
  argument`.
- **`-mgeneral-regs-only`** (WP-1804) is the items `-x87`, `-mmx`, `-sse`
  where it stands among the feature flags (clang `getX86TargetFeatures`):
  a later `-msse2` turns `sse` and `sse2` back on, an earlier `-mavx2` is
  undone. The map then has no `sse` (no `__SSE*__`, `__SSE*_MATH__`,
  `__MMX__` or `_Float16` macros) and, without `x87`, the target has no
  `long double` (spec/sema.md "Target type support"). With `sse`, `x87`
  and `mmx` all off, `-Wexcessive-regsave` is not given. Tests:
  `tests/conformance/cpp.predefined/x86-feature-macros-general-regs-only*.cpp`,
  `target.x86/ir-target-features-general-regs-only*.cpp`,
  `target.x86/general-regs-only-long-double.cpp`,
  `target.x86/general-regs-only-regsave.cpp`.
- **Not modelled.** `-msoft-float`,
  `-mfp-ret-in-387`, `-mretpoline`, `-mretpoline-external-thunk`,
  `-mlvi-cfi`, `-mseses`, `-mx32` stay unknown arguments; `-Xclang
  -target-feature` is ignored; clang's `-Winvalid-feature-combination`
  is not emitted; a bad `-march=` CPU is the driver's
  `unsupported argument` (clang: cc1 `unknown target CPU` with a note).
  `-mtune=` is not checked: any non-empty value is accepted and becomes
  `"tune-cpu"` as written (an empty one is `unsupported argument`;
  "Codegen flags").
- Tests: `tests/conformance/cpp.predefined/x86-feature-macros-*.cpp`
  (per CPU level and flag combination, `-19` siblings),
  `tests/conformance/target.x86/ir-target-features-*.cpp`,
  `target.x86/m-feature-flags.cpp`, `crates/kiln_driver/tests/codegen.rs`
  `x86_target_feature_gating`, `x86_avx_calling_convention`,
  `x86_flag_driver_diagnostics`, and the `features` / `x86_features`
  unit tests.

## Predefines

The `<built-in>` buffer is `kiln_pp::build_predefines(base, cfg, -D/-U)`.

- `base` is the clang 19 `-dM` output for the target and strict standard,
  recorded in `resource/predefines/`.
- `cfg` applies the measured flag effects (`resource/README.md`):
  - the GNU dialect;
  - `-O` levels;
  - exceptions and RTTI;
  - char8_t;
  - plain `char` signedness (`__CHAR_UNSIGNED__`);
  - PIC/PIE (Debian default PIE 2);
  - fast-math;
  - freestanding;
  - `-pthread`;
  - thread-safe statics;
  - sized deallocation;
  - aligned allocation (`__cpp_aligned_new`) and `-fnew-alignment=`
    (`__STDCPP_DEFAULT_NEW_ALIGNMENT__`) (WP-1485);
  - on AArch64, the target state of "Target features" (`PredefConfig::arm`;
    the `__ARM_*` target macros, spec/pp.md "AArch64 target macros");
  - `-stdlib=libc++`: no `__STDCPP_FLOAT16_T__` ... `__STDCPP_BFLOAT16_T__`
    (`std_float_aliases`; libc++ has no `<stdfloat>`, spec/pp.md P1467
    macros).
- Reflection on (the default at C++26 unless `-fno-reflection`, WP-920;
  never below C++26): `__cpp_impl_reflection 202603L` (GCC 16.1's value,
  `g++-16 -std=c++26 -freflection -dM -E`; libstdc++ 16's `<meta>` keys on
  it; spec/reflection.md §1 item 4-5).
- kiln adds `__KILN__ 1`, `__KILN_MAJOR__`, `__KILN_MINOR__` and
  `__KILN_PATCH__` (WP-927), the components of the version ("Version"). kiln
  defines `__clang__` and the clang version macros exactly as clang 19 does,
  so headers take their clang paths.

**Parity with `clang++-N -E -dM` (WP-4221).** For `-fclang-compat=N`
(`19` or `22`), `kiln++ -E -dM` matches `clang++-N -E -dM` except for
these intended classes:

- the 102 extended floating-point macros of GCC, which clang does not
  define: in every mode the 97 limit macros (`__BFLT16_*`,
  `__FLT32/64/128/32X/64X_*`, `__FLT16_IS_IEC_60559__`; WP-361/380), and
  from C++23 under default libstdc++ the 5 P1467 alias macros
  (`__STDCPP_FLOAT16_T__`, `__STDCPP_FLOAT32_T__`, `__STDCPP_FLOAT64_T__`,
  `__STDCPP_FLOAT128_T__`, `__STDCPP_BFLOAT16_T__`). Their values are those
  of g++ 13.3 (below);
- `__cpp_*` feature-test macros match `clang++-22`'s set at every compat
  level (`docs/STANDARD_SUPPORT.md`), omitting P2786's removed
  `__cpp_trivial_relocatability`, and in `-std=c++26` defining kiln's
  C++26-ahead macros (`__cpp_consteval >= 202606L`,
  `__cpp_constexpr_exceptions >= 202411L`, `__cpp_contracts >= 202502L`,
  `__cpp_expansion_statements >= 202506L`, `__cpp_impl_reflection >= 202603L`,
  `__cpp_template_parameters >= 202502L` (`-fclang-compat=22` only),
  `__cpp_trivial_union >= 202603L`);
- `__KILN__` / `__KILN_MAJOR__` / `__KILN_MINOR__` / `__KILN_PATCH__`;
- `__VERSION__`, plus host point-release or package-revision differences in
  `__clang_version__`, `__clang_minor__`, and `__clang_patchlevel__` against
  kiln's pinned values (`19.1.7 (3+b1)` for `-fclang-compat=19`,
  `22.1.8 (1~deb13u4)` for `-fclang-compat=22`).

Pinned by `predefines_match_clang_except_intended_classes` in
`crates/kiln_driver/tests/driver.rs` against `clang++-19` and `clang++-22`,
in 32 configurations (`predefine_configs`): C++17, C++20, C++23 and C++26,
each as `-std=c++NN` and as `-std=gnu++NN`, with and without `-fPIC`, on
`x86_64-unknown-linux-gnu` and `aarch64-unknown-linux-gnu` (WP-5911). The
intended classes do not depend on the dialect. The same test requires
`linux` and `unix` in the GNU dialect alone, `__STRICT_ANSI__` in the strict
one alone, and `__PIE__` only without `-fPIC`.

**Values of the extended floating-point macros (WP-5911).** libstdc++'s
`<limits>`, `<cmath>`, `<charconv>` and `<format>` choose their `_FloatN`
parts by these macros, so they have the values that g++ 13.3 gives them (g++
14.2 gives the same). Pinned by `extended_float_predefines_have_gcc_13_values`
in `crates/kiln_driver/tests/driver.rs`: all 102, from the output of
`g++-13 -std=gnu++23 -dM -E` on x86-64
(`tests/fixtures/extended_float_predefines_gcc13_x86_64.txt`), at
`-fclang-compat=19` and `22`, for `c++` and `gnu++` 17, 20 and 23, on both
targets; and that the alias macros are absent below C++23. On AArch64
`_Float64x` has another format, so the test leaves out the 16 `__FLT64X_*`
macros there; `conformance/basic.extended.fp/float-nx-aarch64.cpp` covers
that type.

The layout follows clang:

```
# 1 "<built-in>" 3
#define ... (sorted)
# 1 "<command line>" 1
-D / -U in command-line order
#define __GCC_HAVE_DWARF2_CFI_ASM 1
# 1 "<built-in>" 2
```

## `#if` and feature queries (WP-015)

- Each `-E` job installs `IfEval::for_triple(<triple>)` for the target's
  character types.
- It also installs `ClangFeatures::from_args(<triple>, <std>, argv)`,
  clang 19's tables for `__has_feature`, `__has_extension`,
  `__has_builtin`, `__has_attribute`, `__has_cpp_attribute`,
  `__has_declspec_attribute`, `__is_identifier` and the target queries.
  - `from_args` reads the `-f` options that change answers (exceptions,
    RTTI, char8_t, sanitizers, ...) from the command line.
  - The driver appends the effective dialect (`-std=gnu++` or `-std=c++`)
    so that clang's default GNU mode applies when no `-std=` is given.
  - A target the tables do not cover is a driver error, never a silent
    fallback to `NoFeatures`. This cannot happen today: `Target` has only
    covered triples.

## Syntax checking (`-fsyntax-only`)

Each input is preprocessed and parsed in one pass. The driver builds the
preprocessor exactly as `-E` does: `Job::pp_inputs` (search list, `-v`
block, main file, predefines with `-D`/`-U`/`-include`) and then
`Job::build_preprocessor` (header search, `#if` evaluation, feature
queries, callbacks, entering the main file). `-E` and `-fsyntax-only`
share both functions, so macros, `#include` and `#if` behave identically
in the two modes. The parser then reads the preprocessor's tokens through
`kiln_parse::parse_preprocessed` (spec/parse.md §2) at the `-std=`
standard (default `gnu++17`, as clang; `cargo xtask test` always passes
`-std=`). The target is `kiln_sema::target::Target::from_triple`. The
output and status follow the `-E` rules:

- diagnostics, then the error summary, go to standard error;
- `-fdump-ast` writes the dump to the output. It covers the main file's
  declarations; `-fdump-ast=all-files` adds those of included files;
- `-fdump-record-layouts` and `-fdump-record-layouts-complete` (clang
  spells the second `-Xclang -fdump-record-layouts-complete`; kiln
  accepts it directly) are the same flag. They write
  `kiln_abi::dump_all_record_layouts` for the `-target` triple to the
  output, before any `-fdump-ast` dump: every complete, valid,
  non-template class of the translation unit, in clang's `-complete`
  order. Unnamed classes print their `at F:L:C` location. The dump is
  written even when there are errors;
- `-fdump-vtable-layouts` (clang: `-Xclang -fdump-vtable-layouts`)
  writes `kiln_abi::vtable::dump_all_vtable_layouts` for the `-target`
  triple to the output, after the record layouts and before any
  `-fdump-ast` dump: the vtable group (`dump_vtable_group`: the vtable,
  its construction vtables, thunks, vbase offset offsets and method
  indices) of every complete, valid, non-template dynamic class, in the
  record-layout dump's order (`kiln_abi::record_definitions`). Classes kiln cannot lay out are skipped. Written even
  when there are errors;
- the parser's Sema evaluates constants under the `-fconstexpr-*`
  limits; after the parse `-fconstexpr-report=` writes the Oven's report
  (`constexpr_opts`);
- the exit status is 1 on any error.

An unknown `-fdump-ast` option gives `invalid value '<opt>' in
'-fdump-ast=<opts>'`.

A codegen job (`-c`, `-S`, `-emit-llvm`, a link) writes the
record-layout, vtable-layout and CFG dumps to standard output after the
parse, in the order above, before its IR or object (WP-1745).

### Compiler identity of a compile command (WP-4485)

`Args::parse_as` retains the original compiler spelling as `argv0`.
`Args::compiler_identity(command_directory, selected)` identifies that
executable using the compile command's launch directory and `Args::env`.
Clients that only have a program name can call
`compiler_identity::identify_compiler` with an environment of their own.
The query uses filesystem operations and does not execute a compiler,
wrapper, or discovery tool.

A name containing a slash resolves directly against the launch directory.
For a bare name the query reads `PATH` from the command's environment and
chooses the first executable regular file. Relative and empty PATH components
resolve against the launch directory. An unset PATH gives `PathUnset`.
`driver_real` follows every symbolic link.

With canonical prefixes, Clang 19 and newer take `installed_dir` from the
resolved executable. Clang 18 and older use the invocation directory made
absolute, preserving symlinks. The query requires a proven Clang major to
choose this rule. Through LLVM 18 the driver looks up a bare invocation
name again for `SetInstallDir`, skipping empty PATH components. If this
lookup finds no executable, the launch directory is used. LLVM 19 removed
that call and leaves the directory to the `Driver` constructor. The last
prefix flag wins. A final `-no-canonical-prefixes` gives
`NonCanonicalPrefixes`. An explicit `-ccc-install-dir` or an unexpanded
response file gives its own reason. The prefix state still governs mode
inference when an installed-directory override is present.

For Clang, the last explicit `--driver-mode=` in the original arguments
wins. Clang scans those tokens before parsing options, including operands
and tokens after `--`. Without an explicit option, Clang tries its ordered
driver suffixes against the invocation basename, then retries after
removing `.exe`, a trailing numeric version, and a final dash-delimited
component in that order. A suffix that supplies no mode flag falls back to
the executable's basename, using the resolved path with canonical prefixes.
The query represents `g++` and `gcc` modes. Other explicit values and suffix
modes give `UnsupportedDriverMode`. An unexpanded response file leaves
driver mode unknown. Callers with expanded arguments can use
`Args::parse_expanded_as`. The driver, library and dependency scanner
preserve surviving `@word` arguments as literals after expansion.
A set `CCC_OVERRIDE_OPTIONS`, including an empty
value, leaves both `driver_mode` and `installed_dir` unknown with reason
`ClangOverrideOptions`. For GCC, the resolved basename establishes the mode
independently of the invocation symlink. GCC preprocessor names give
`UnsupportedDriverMode`.

The query reads Linux ELF64 executables. A defined Clang driver entry point
establishes the family for an ordinary executable. A resolved `llvm` or
`llvm-driver` multicall executable also requires an invocation name with a recognized
Clang driver suffix. The Clang or LLVM shared-library dependencies in the
executable establish their respective major versions when present. For a
proven static Clang driver the query trusts a single resource installation
in `<prefix>/lib/clang/N` beside it, verified by its `include/stddef.h`.
Conflicting evidence leaves the major unknown. A stripped static driver
without an entry-point symbol the query recognizes leaves its family
unknown. GCC is identified by its driver data. Its version requires both
the version adjacent to the banner format and a matching major suffix on
the resolved GCC executable. Scripts, wrappers, missing programs and other
unrecognized executables give an unknown family. Each field is a
`Fact::Known` with its evidence or a `Fact::Unknown` with its reason.

The ELF section table is limited to 65,535 entries of 64 bytes, and each
section read to 64 MiB. The lookup tries the dynamic symbol table first and
can inspect the full symbol table, the dynamic section, their linked string
tables, and the read-only data section. A symbol table over the cap cannot
prove the driver family. On a Linux AArch64 development build, 21 warm
calls took a median of 46 ms on a 29 MiB unrecognized `lto-dump` ELF and
1.03 s on a synthetic ELF with a 64 MiB read-only data section.

When the caller supplies an already selected `LlvmInstall`, the query
compares the Clang executable with that installation's resolved
`bin/clang++`. The query performs no LLVM discovery. The
`compat_for_command()` accessor returns a proven Clang major. It leaves
the parsed command's `-fclang-compat` setting and default intact.

### Clang configuration files (WP-4488)

Kiln checks the directory containing the resolved Clang executable for
default configuration files. This matches Clang's `Driver::Dir`, the
parent of `ClangExecutable` that its config search uses, including in
Clang 16–18. The command's launch directory and environment identify the
executable, following symbolic links as in WP-4485. The check applies to
Clang 16 or later and to a proven Clang executable whose version is
unknown. It uses filesystem metadata and leaves config contents unread.
If the check finds a candidate,
`drv_clang_default_config` names it and the driver refuses the command
before preparing a job. If the check fails, `drv_clang_config_search`
names the path and error. The executable, library front end and
dependency scanner share the check.

The check uses Clang's default candidate order for an explicit supported
Linux target. It tries `<triple>-<mode>.cfg` using the effective mode
and then the invoked executable's suffix. It then tries `<mode>.cfg`
using the same mode and suffix order, followed by `<triple>.cfg`. If
the effective target is unavailable from the command, the check can
refuse on a possible target-specific candidate in the driver directory.
The Clang executable's compiled-in target and registered
targets are unavailable from the filesystem identity.

`--no-default-config` or a nonempty `CLANG_NO_DEFAULT_CONFIG` disables
the default search. Kiln forwards `--no-default-config` to delegated
Clang assembler, linker and probe commands. `--config=<file>`, `--config <file>`,
`--config-user-dir=`, `--config-system-dir=`, a final
`-no-canonical-prefixes` and `-ccc-install-dir` are refused with
`drv_clang_config_option`, including with defaults disabled. A later
`-canonical-prefixes` restores the canonical search. `drv_clang_config_environment`
refuses a proven Clang command with `CCC_OVERRIDE_OPTIONS` set, including
an empty value, or with nonempty `CL` or `_CL_` in `clang-cl` mode. These
variables can inject configuration flags.

The executable, library front end and dependency scanner treat surviving
`@word` operands as literals after successful response-file expansion.
The library front end with `response_files` off and the evaluation
session parse raw arguments without reading response files. With raw
`Args::parse_as` input that has an unexpanded response file, the
effective configuration search of a proven Clang 16 or newer or
version-unknown Clang is uncertain. Kiln conservatively refuses if any
`*.cfg` entry exists in the resolved driver's directory. A command
whose response file was left unread because it selects Windows quoting
or CL mode takes this path before the unsupported-command diagnostic.

`Args::clang_config_assessment(identity)` reports the result for
an already identified compiler. `DriverDirectoryOnly` records the
directory searched and the optional candidate. Clang's build-time
system and user configuration directories are outside the check.
`NotApplicable` identifies a known compiler outside the check.
`Unknown` records why the executable or search is unproven, including
wrapped or missing executables and unexpanded response files when no
candidate was found. The executable, library front end and dependency
scanner proceed with their normal checks on this result.

### Front-end library entry (WP-2120 for tooling clients)

`kiln_driver::front_end::run_front_end(argv0, command_line, options, f)`
runs one `-fsyntax-only` job as a call and calls `f` with the parsed unit
(`FrontEnd`: the source manager, interner, job engine, AST, Oven,
preprocessor, target, standard, parser options, main file, token count,
token table, consulted paths, lookup log) once the AST is final and before anything
is dropped, whenever a parse happened (errors or not, a fatal error
included). `FrontEnd`, `FrontEndError`, `JobConfig` are
`#[non_exhaustive]`.

`kiln_driver::used_but_undefined(ast)` takes a finished translation unit's
AST after any end-of-unit instantiations and yields the first
declarations of functions and variables, including member functions and
static data members, that have `DeclFlags::USED` and have no definition
available in that unit (WP-4517). Each entity appears once, in
declaration-arena order. Compiler builtins and declarations recognized
as library builtins are excluded.

A function body, defaulted or deleted definition, or GNU alias or ifunc
definition counts. Variable definitions follow spec/ast.md §29.1,
including C tentative definitions. Definitions from textual includes
and restored PCHs count. A loaded header unit can supply definitions,
including inline functions, instantiated templates and implicit members.
A loaded named module can supply usable inline and implicitly
instantiated definitions. An explicit instantiation declaration can
leave the definition needed from elsewhere, and a named module's
non-inline definitions belong to its own object file.
Declarations without a usable definition remain in the inventory.
The query reads the final AST without running code generation.
For a module interface, the list is provisional. An importing
translation unit can instantiate additional definitions and record
additional uses. Query the finished importer for its final list.

The flag `-fkiln-dump-used-but-undefined` prints the same rows as
`used-but-undefined <DeclKind> "<declaration key>"`, followed by
` at "<file>":<line>:<column>` when the first declaration has a physical
source location. The declaration key follows spec/types.md §12.1 and
includes the canonical arguments of variable template specializations.
The flag changes neither PCH identity nor the
cache key of an implicit module build.

`kiln_driver::designator_lookup(frontend, text, options)` queries a C++
qualified declarator-id in a finished `FrontEnd` and returns canonical
declaration IDs (spec/ast.md §4.3.1, "Designator lookup on the finished
unit"). `with_designator_session(frontend, f)` copies the finished
semantic state once and gives `f` a reusable `DesignatorSession`.

`kiln_driver::UsingDirectiveOpeningIndex::new(ast, sm, pp)` indexes the
lexical namespace openings of one parsed translation unit (WP-4680).
Enable written references, declaration extents and the preprocessing
record for that parse. Query with the `WrittenRefId` of the directive's
terminal `UsingDirective` reference (spec/ast.md §18). The result gives
the directive's `DeclId`, any leading `::`, the written qualifier
components in source order, and the nominated namespace. Each name
has its written declaration, which may be a namespace alias, and its
canonical namespace. Each opening has its own declaration and extent
(spec/ast.md §19.4). This includes each component introduced by a
nested namespace definition. `DeclId`, `Loc`, and `Span` are local to
the translation unit. `NamespaceOpening::source_key` gives a key for
the same source across parses, using the loaded file identity and the
component name's byte offsets. It uses the canonical file identity
from `kiln_ast::exact_map::file_identity_in_sm`. On Unix, ordinary
files use device and inode, so replacing a file by atomic save can
change the key. The same header included twice without a guard can
give distinct namespace openings or alias declarations with the
same source key. Use the declaration ID to distinguish instances
within one translation unit.

The query accepts namespace- and block-scope directives. Every
qualified name must be declared in the preceding namespace, or in
global scope when the name follows a leading `::`. The initial
unqualified name must be declared in an enclosing semantic scope.
For an alias, the query checks where the alias was declared and
continues lookup in the namespace it denotes. Each path component's
`alias_declarations` lists every declaration of the alias in that scope
reachable before that component. These declarations are alternatives.
The alias name survives if any one declaration survives with its own
target path intact. `UsingDirectiveOpenings::aliases` gives each alias
declaration's ID, extent, source key, containing lexical namespace
opening when present, and written target path with the openings and
alias declarations established at its own declaration site. A lookup
that needs an unwritten using-directive or inline namespace gives
`UnwrittenLookupPath` (full path evidence is WP-4683). When a needed
alias declaration or target has insufficient provenance, the query
gives a named refusal.

The site and each opening must have enough source or artifact
provenance to establish reachability at that point. Textual inclusions
are ordered in their entered instances, and a native PCH identifies
its restored source prefix. An exported named-module opening carried
by a native BMI requires a proven import site in that same source
stream. The result excludes openings strictly after the site, including
reopenings of a namespace the directive could already name. A named
error reports incomplete evidence, including an unproved module
import, a macro-spelled structural namespace token, or an unresolved
or ambiguous binding. A single-component header can have a
macro-spelled attribute when the namespace tokens and extent are
file-spelled. A result describes the original translation unit at
this site.

The module case with proven reachability is an exported namespace
from a directly imported primary interface carried by a native BMI.
Known refusals include partitions, re-exported imports, header units,
namespace openings with exports inside the body, and a textual
opening followed by an import when image provenance is unavailable
(WP-4684).

One code path with the executable. The command line goes through the
same argument parser and the same stages as `kiln -fsyntax-only`, the
functions `run_as` / `run_jobs` call (`lib.rs`): `command_line_checks`,
the toolchain and `toolchain_checks`, the `-v` block, `input_checks`
plus the driver warnings (`input_stage`), the PCH probe and consumer
plus the host-call artifact check (`jobs_stage`), the job's standard
(`job_std`) and a header unit's arguments (`header_unit_args`), then
the job (`SyntaxJob::run_hooked`, which shares `SyntaxJob::parse` and
`after_parse` with the executable's job). `front_end::prepare` is that
sequence; the evaluation session (spec/eval-session.md §2) uses it too.

- Refused before anything runs: an action other than `-fsyntax-only`,
  or `--help`, `-###`, a `-print-*` / `-dump*` probe, `-M` / `-MM`, a
  `-fmodule-header` input not built (`NotSyntaxOnly`); other than one
  input, `-` or an assembler input (`NotOneInput`).
- Refused with the driver error `drv_front_end_unsupported` (`'<flag>'
  is not supported by the front-end library entry`): `-verify` and
  `-include-pch` (written, or made by the PCH probe of `-include`). The
  PCH snapshot phase does not run (a snapshot PCH is never consumed).
  With `drv_front_end_overlay_input`: an `overlay` that replaces or
  removes an input of a module file of the command line; with
  `drv_front_end_overlay_creates`: an `overlay` that creates any file,
  with a module file on the command line (below).
- Suppressed, not refused: nothing is written but diagnostics. No
  `-o`, no dependency file (`-MD` is still lexed to the end, as for
  `-fsyntax-only`), no module file, no `-fconstexpr-report=` /
  `-fconstexpr-profile` output, no dumps, no `-MJ`, no time trace
  (`-ftime-trace[=]` is accepted and checked, the trace is not written),
  no statistics log (`KILN_STATS_LOG` is not read); `--version` prints
  nothing (`-v`'s block goes to `options.stderr`). The flags stay
  accepted so that a compile command line runs unchanged.
- The module-file cache of `import std;` (spec/modules.md §11.12) is
  read only: a valid entry is used; a miss builds the module in process
  and stores nothing; no use is noted, nothing is pruned, no stale lock
  is removed. `-v` says which (`using '<pcm>' for 'std'`, `no entry in '<dir>' for
  'std'; building it from its source`).
- Every engine's sink renders to `options.stderr` (text or JSON, as
  `make_engine`) when set, records every emitted diagnostic (errors,
  warnings, and remarks, each with its attached and macro-expansion notes)
  as a `kiln_diag::DiagRecord` in `FrontEndReport::diagnostics` in
  emission order, and keeps the first error or fatal error in
  `FrontEndReport::first_error`; the report's totals are the engines'
  own, every diagnostic of every engine counted (the in-process module
  build's included), `driver_errors` the part reported before the job.
  `FirstError::at` (presumed `Position`) and rendered text output remain
  byte-identical; `FirstError::physical` and every `DiagRecord::physical`
  (including attached notes and macro-expansion notes) carry the typed
  `Physical` location (`PhysicalLoc`, `MacroChain`, `Physical::Known`,
  `Physical::Builtin`, `Physical::NoLocation`, `Physical::Ambiguous`;
  re-exported from `kiln_driver::front_end`, spec/diag.md §10.5,
  WP-5218). Tests: `crates/kiln_driver/tests/physical_diag_locs.rs`.
- Each `DiagRecord` also says what it is about (spec/diag.md §10.6,
  WP-5447):
  - `caret`: the full token site;
  - `range`: the primary range;
  - `subject`: the written subject, which joins the written-reference
    rows;
  - `instantiation` and `instantiation_chain`: every instantiation
    frame;
  - `eval_frames`;
  - `note_kind`, on each note;
  - `counts_as_error`.

  The types are re-exported from `kiln_driver::front_end`: `TokenSite`,
  `SiteLoc`, `Spelling`, `PrimaryRange`, `Subject`, `SubjectSite`,
  `SubjectRole`, `InstantiationFrame`, `InstPhase`, `FrameChain`,
  `EvalFrames` and `NoteKind`.

  `options.drain_inst_chains` is `false` by default. It records the
  chain that requested each instantiation queued for the end of the
  unit, so an error in the end-of-unit drain carries its frames out to
  the outermost use. Without it, such a record reads
  `instantiation_chain: Partial`. It changes no output.

  Tests: `crates/kiln_driver/tests/diag_subjects.rs`.
- `consulted`: every `#embed` read (even when the preprocessor also
  entered the file, WP-3692) and every `__has_include` / `__has_embed`
  hit of a file the preprocessor did not enter (header search's events),
  in the order met. Reads of the same path with identical content merge
  into one entry (keeping first-met order and upgrading a probe to an
  embed); a read whose content differs from an earlier entry for the
  path gets its own entry in order. A `__has_include` / `__has_embed`
  probe of a file the preprocessor entered stays dropped, since the
  entered file covers it. `content` is the bytes' size and FNV-1a 128
  digest (`Content`, `content_digest`): a `__has_include` hit's file as
  the source manager holds it, a `#embed` / `__has_embed` resource's
  whole file (not its `limit` / `offset` window); `None` for a
  `__has_include` hit whose buffer was not loaded. When
  `FrontEndOptions::consulted_bytes` is set (default off), each entry's
  `bytes` holds `Option<Arc<[u8]>>` sharing the buffer the front end
  read (no second read; for `#embed`, the resolver's shared `all`
  buffer; for a loaded `__has_include` hit, `SourceManager::shared_original_bytes`,
  which shares the overlay's `Arc<[u8]>` directly for overlaid files);
  the bytes are byte-identical to the bytes read (no BOM stripping, no
  newline normalisation, invalid UTF-8 replacements restored from the
  load report), and `bytes` is `None` when kiln holds no read bytes
  (such as a `__has_include` hit whose buffer was not loaded). When
  `consulted_bytes` is off, `bytes` is `None` with no extra allocation
  or copy. Tests:
  `front_end.rs` `has_include_and_embed_are_consulted`,
  `consulted_include_and_embed_same_file`,
  `consulted_rewritten_file_reports_each_read`,
  `consulted_identical_reads_merge`,
  `consulted_bytes_switch_shares_buffers_and_defaults_to_none`.
- A panic of the front end or of `f` is `FrontEndError::Panicked` (the
  payload's text) with `own_thread` (a scoped thread of
  `-fkiln-stack-size=`, stack guard installed) or without (caught on
  the caller's thread); the panic hook is not touched.
- `FrontEndReport::thread_cpu` (WP-4267) is the CPU nanoseconds charged
  to the `kiln-front-end` worker since creation. On Linux the worker
  reads the first field of `/proc/thread-self/schedstat` after `run_here`
  returns and drops its compiler state, before returning the report to
  the joining thread. The sample includes the callback, if called, and
  compiler teardown, even on a reported refusal before parsing. It
  excludes other threads, time spent waiting, caller-side setup and the
  Rust and OS thread-exit work after the sample. A `run_front_end` call
  with `own_thread` off or a `std_config` call reports zero. A missing,
  unreadable or invalid counter, or a non-Linux build, also reports
  zero. An `Err` still has no report. Report equality compares the
  compile outcome and excludes timing. An exact-path edited re-run
  passes through the measurement from its `run_front_end` call.
  [Linux scheduler statistics](https://docs.kernel.org/scheduler/sched-stats.html#proc-pid-schedstat)
- The language options are the command line's, the driver's defaults
  included. `kiln_parse::parse_tu` is not this entry: it preprocesses
  with no predefined macros (`__SIZE_TYPE__` undefined) and parses with
  `ParseOptions::default()`, which differs from `kiln -std=c++26` in
  `reflection`, `contracts` and `gnu_lib_builtins`, for a target the
  caller passes. A test that wants the command line's parse builds its
  preprocessor with the predefines (`kiln_pp::build_predefines` over
  `resource/predefines/<triple>.<std>.txt`) and calls `parse_preprocessed`
  (`kiln_parse/tests/written_refs_accounting.rs`; WP-2173).

Options (`FrontEndOptions`, `#[non_exhaustive]`, `Default`): `stderr`,
`record_lookups`, `own_thread` (default on), `pch_probe` (default on;
off, `-include h` is the header even with `h.pch` or `h.gch` beside
it: the driver's PCH probe, spec/driver.md "Precompiled headers", does
not run), `response_files` (default on, as the executable: each
`@file` word is replaced by the words read from the file, "Response
files" above; off (WP-2411), the words are taken as given and an `@x`
word is an ordinary word, an input named `@x`, so a client that checked
each word knows every option that reaches the driver; test
`front_end.rs` `response_files_can_be_turned_off`; evaluation sessions
never expand, spec/eval-session.md §2), `environment` (an
`env::Environment`, default the process's), `pp_record` (default off; on, the
preprocessor keeps its preprocessing record, spec/pp.md "Preprocessing
record", which the closure reads as `fe.pp.record()`; WP-2110),
`pp_record_scope` (`kiln_pp::PpRecordScope`, default `Full`; set to
`Structure` for inclusions and conditionals only; WP-3729), and
`written_refs` (default off; WP-2320; on, the command line's
`-fkiln-written-refs`: the parser records the written-reference table,
spec/ast.md §18, and nothing is printed), and `written_ref_keys`
(default off; WP-3540; on, the command line's `-fkiln-written-ref-keys`:
the table records its substitution keys too, spec/ast.md §18.14, and
`written_refs` is implied), and `written_ref_marks` (default off;
WP-3918; on, the command line's `-fkiln-written-ref-marks`: the table
records its lookup-time marks and directive index too, spec/ast.md
§18.17, and `written_refs` is implied), and `discard_marks` (`Option<bool>`,
default `None`; WP-5473; controls whether substitution keys record
discarded-only marks, spec/ast.md §18.14.14, as
`-fkiln-discard-marks=on|off` does: `None` follows the command line,
`Some(false)` turns marks off even when the command line omits the flag
or passes `=on`, and `Some(true)` turns marks on even when the command
line passes `=off`; an explicit `Some(_)` replaces whatever the command
line selected, the two hidden two-pass switches included; no effect when
substitution keys are not recorded). The closure reads the table
on the finished tree as `fe.ast.written_refs`; its content is that of
`-fkiln-dump-written-refs` for the same input:
`fe.ast.written_refs.dump(fe.ast, fe.sm, fe.main_file)` equals that
dump, line for line (`front_end.rs` test `written_refs_equal_the_dump`).
Like the flag it is part of no PCH identity (the entry refuses
`-include-pch`), and a module the run builds in process from the
module cache's source is built with the table (the cache's key holds
it, spec/ast.md §18.10.2). `builtin_literals` (default off; WP-2821; on,
the command line's `-fkiln-builtin-literals`) keeps the builtin-macro
literal table, spec/ast.md §22: the closure reads it as
`fe.ast.literal_builtin(e)`. `token_table` (default off; WP-2825; no
command-line flag) sets `ParseOptions::token_table`: the closure reads
the token table, every token the preprocessor delivered to the parser
with a split `>>` as its two `>`s and the per-file query
`starts_token(file, offset)`, as `fe.token_table` (`None` when off;
spec/parse.md §2.6; `front_end.rs` test `token_table_of_two_files`).
`static_init_facts` (default off; WP-3650; on, the command line's
`-fkiln-static-init-facts`) records each static or thread variable's
static-initialization fact at the end of the unit, read as
`fe.ast.static_init_fact(d)` (spec/ast.md §25;
`static_init_facts.rs` tests; without the option, "Start-up facts of the
parsed unit" below). `consulted_bytes` (default off; WP-3692;
no command-line flag) attaches the shared `Arc<[u8]>` read buffer to
each `Consulted::bytes` — byte-identical to the bytes read (no BOM
stripping, no newline normalisation, replacements restored from the load
report), and `None` when kiln holds no read bytes (or when off, with no
extra allocation or copy). `decl_extents` (default off; WP-3694; on,
the command line's `-fkiln-decl-extents`, either enabling it) records
the declaration-extent table and prints nothing, read as
`fe.ast.decl_extents` (spec/ast.md §19; `front_end.rs` test
`decl_extents_option_matches_the_flag`).
Under a fixed environment the driver reads
every variable it consults from it and never from the process:
`KILN_RESOURCE_DIR`, `KILN_LLVM_DIR` and the LLVM search's variables,
`KILN_BACKEND` / `KILN_HOD`, `PATH` (the GCC driver's and hod's search),
`SOURCE_DATE_EPOCH` (`__DATE__` / `__TIME__`), `HOME` /
`XDG_CACHE_HOME` and `KILN_MODULE_CACHE_*` (the module cache); the GCC
driver run to locate libstdc++ gets exactly that environment.
The other variables kiln's crates read (WP-2122; `grep -rn 'env::var'
crates/` is the inventory, each hit below), routed through the
driver's environment (`Args::env`: the process's for the executable,
`options.environment` for the entry) or process-wide:

| variable | read by | verdict |
|---|---|---|
| `KILN_WREF_RAW` | the written-reference dump (`WrittenRefs::set_raw_dump`, set by the job before the closure runs) | routed: changes the dump a closure renders (`#<raw location> ` before each line); `front_end.rs` test `developer_switches_follow_the_environment` |
| `KILN_VERIFY_LEXICAL_LISTS` | the lexical list check (`env::verify_lexical_lists`, read where the parser's options are made) | routed: `1` makes every declaration that is in two lexical lists, or in none without a reason spec/ast.md §6.1 lists, and every class or enumeration that is not listed at its point of declaration, an error at the end of the unit (spec/ast.md §6.1); `cargo xtask test` sets it |
| `KILN_FAULT_LEXICAL_LISTS` | a test switch (`env::fault_lexical_lists`, read with the above) | routed: a class of this name that an elaborated-type-specifier first declares is left out of the overlay of the lexical lists, a fault the check of `KILN_VERIFY_LEXICAL_LISTS` reports; without the check nothing is reported (spec/ast.md §6.1) |
| `KILN_VERIFY_ODR_USES` | the odr-use check (`env::verify_odr_uses`, read through `Args::verify_odr_uses`) | routed: `1` turns the odr-use records on (as `-fkiln-odr-uses`, also for a PCH producer) and checks them at the end of the unit against its definitions (V1) and, in a compile to code, against the module (V2); each fault is the error `drv_verify_odr_uses` (spec/ast.md §29.6.10, WP-5141). A module built in process for an importer is not checked |
| `KILN_VERIFY_HELD_VARS` | the held-variable check (`env::verify_held_vars`, read where the parser's options are made) | routed: `1` checks at the end of a unit without errors that every initialized block-scope variable is declared by a statement and that nothing names one that sema made and none declares; each fault is the error `drv_verify_held_vars` at the variable (spec/ast.md §5.1, WP-5619) |
| `KILN_VERIFY_WRITTEN_REFS` | the written-reference range check (`env::verify_written_refs`, read where the parser's options are made) | routed: `1` turns the table on and makes every entry whose range breaks the range contract an error at the end of the unit (spec/ast.md §18.2.1, WP-3866); it turns the table on for a PCH producer too, so `tests/conformance/written_refs/pch-off.cpp`, whose premise is a producer without the table, fails under it (expected: no other test changes) |
| `KILN_FN_NAMES_VERIFY` | the function-name span table's self-check (`env::fn_names_verify`, read where the parser's options are made) | routed: `1` turns the table on and makes a failed self-check an error (spec/ast.md §24.7) |
| `KILN_STATIC_INIT_FACTS` | the static-initialization facts' self-check (`env::static_init_facts`, read where code generation's parser options are made) | routed: `1` turns `-fkiln-static-init-facts` on for a compile to code; the IR must not change, and the start order must be the one derived from the tree, else an error (spec/ast.md §25.6) |
| `KILN_STATS_LOG` | the statistics log (`stats::log_path`) | routed; the entry writes no log either way |
| `KILN_HOD_STRICT` | hod's failure handling (`hod::strict`) | routed; code generation only |
| `KILN_PCH_SNAPSHOT_PASSES` | the PCH snapshot producer (`single_pass_blocker`) | routed; the producer never runs in the entry |
| `TMPDIR` | the crash reproducer's directory (`crash::reproducer_dir`) | routed; the entry writes no reproducer |
| `KILN_BACKTRACE`, `RUST_BACKTRACE` | the panic hook (`crash.rs`) | process-wide: the hook is the process's, installed by the executable's `main`; the entry never touches it |
| `KILN_PP_PROFILE` | the `pp-profile` build's counters (`kiln_pp` `profile.rs`) | process-wide: process-global counters printed to the process's standard error; no result changes |
| `KILN_SNAP_TIMING` | the PCH snapshot producer's and consumer's timing lines (`pch_snapshot::timing`) | process-wide: lines on the process's standard error; neither runs in the entry |
| `KILN_CHECK_OPT_PREDICATE` | the checked mode of the in-process back end's `opt` predicate (`codegen_cmd.rs`) | process-wide: a check that changes no output; code generation only |
| `TMPDIR` (through `std::env::temp_dir`) | code generation's temporary directory (`codegen_cmd.rs` `TempDir`) | process-wide; code generation only |
| `PATH` | `kiln-scan-deps` (`scan_deps.rs`) | process-wide: a process of its own |
| `KILN_SNAP_REPORT`, `KILN_SNAP_OUT`, `KILN_SNAP_DECODE`, `KILN_GCC`, `KILN_REQUIRE_GCC`, `KILN_UCD_NORMALIZATION_TEST` | unit tests (`snap_tests.rs`, `kiln_oven` `meta`, `kiln_lex` `unicode.rs`) | test-only |
| `OUT_DIR`, `CARGO_MANIFEST_DIR`, `KILN_GIT_SHA` | build scripts (`kiln_diag`, `kiln_driver` `build.rs`) | build time |

`working_directory` (WP-2121, WP-3693, an
`Option<PathBuf>`, default `None`) is the run's working directory
("Working directory" below): `None` is the process's current directory,
read once when the run starts; a relative one is relative to the
process's. When set to a directory that cannot be resolved or is not an
existing directory, `run_front_end` returns
`FrontEndError::WorkingDirectory { path, source }` rather than falling
back to the process's current directory (`front_end.rs` test
`nonexistent_working_directory_is_an_error`). The entry never calls
`set_current_dir`, so two runs in two directories run at the same time,
and a `-working-directory` of the command line wins (a relative one
relative to `working_directory`). `@file`s are read from
`working_directory`.

`overlay` (WP-2390, WP-2391, an `Option<Arc<kiln_source::Overlay>>`,
default `None`, shown by `Debug`) gives the run the files that differ
from the disk: replaced, created and removed (spec/source.md
"Overlay"). The job's source manager gets it before any load
(`SourceManager::set_overlay`), and its header search, search list and
`-fmodule-header` lookups run over `kiln_pp::OverlayFs` (a run without
one keeps `RealFs`); an input exists if it exists in the tree the
overlay describes (`existing_inputs`: a created main input does, a
removed one is `no such file or directory`). The run sees exactly what
the same command sees over a copy of the tree with the edit applied
(replaced files holding the overlay's bytes, created files written with
their directories, removed files unlinked): the same diagnostics,
tokens, AST, files read, consulted paths and lookup log, through every
route (the main input, `#include` by any spelling or symbolic link and
with `..` out of a created directory, `#include_next`, `-include`,
`#embed`, `__has_include`, `__has_embed`, `#pragma once` and include
guards, a `-I` directory only the overlay makes exist); buffers of
replaced and created files are `FileOrigin::Overlay`. An empty overlay
is none (byte-identical results). The overlay belongs to the run: a
later run in the same process without it reads the disk, and
concurrent runs with different overlays each see their own. Refused
before the job, for a module file of the command line
(`-fmodule-file=`, named or not, or a module-file input): with the
driver error `drv_front_end_overlay_input` (`the overlay replaces or
removes '<f>', an input of the module file '<m>'`), one per such input,
when its file table names a replaced or removed file; with
`drv_front_end_overlay_creates` (`the overlay creates '<f>', which the
module file '<m>' cannot be checked against`, naming the first created
path), one per module file, when the overlay creates any file. A module
file found later (`-fprebuilt-module-path=`, the module cache) is
refused at its import (`pp_module_file_overlaid`,
`pp_module_file_overlay_creates`). A PCH never meets an overlay, since
`-include-pch` is refused. `FrontEndReport::overlay_failures` lists the
entries whose lazy loader failed when the run read them (with the error
text, in the order read): such a file is not found in the run, so a run
with any is void. There is no command-line flag for an overlay.

`error_limit` (WP-5444, an `Option<u32>`, default `None`) is the
unit's error limit (spec/diag.md §7.3): `None` keeps the command line's
`-ferror-limit=` (the driver's default 19 without one), `Some(0)` is no
limit, `Some(n)` is `-ferror-limit=n`. When set it wins over a
`-ferror-limit=` of the command line: the entry appends
`-ferror-limit=<n>` after the command line's diagnostic options, and the
last one wins, for the driver's engine and the job's alike. A caller
that sets nothing, and the `kiln` executable, are unchanged. Tests:
`front_end_cut_short.rs` `default_limit_cuts_at_the_twentieth_error`,
`unlimited_is_complete_with_every_row`,
`option_wins_over_the_command_line_limit`.

`FrontEndReport::unit_end` (WP-5444, a `UnitEnd`, `#[non_exhaustive]`)
says how far the run processed its unit, so that a caller never reads
"no row and no error" at a site the unit never reached as a verdict:

- `Complete`: the parser read the whole input, the end-of-unit
  instantiations ran to completion, no fatal error was emitted and no
  overlay loader failed.
- `NotParsed`: no parse started, whatever the reason (the driver refused
  the command line, or the job stopped before parsing: an input that
  cannot be read, an unsupported target); `value` is `None`. Such a
  report may carry a fatal record of the job's engine, from the job's
  routes that stop before the parse (`front_end_withheld.rs`
  `not_parsed_*`, each through the withhold rule):

  | Route | Fatal record | `overlay_failures` |
  |---|---|---|
  | source text given as a module file (`m.pcm` holding `int a;`) | `pp_not_module_file` | empty |
  | the main file is a directory | `drv_cannot_read_input` | empty |
  | a header unit not found (`-fmodule-header=user -xc++-header nope.h`) | `drv_module_header_not_found` | empty |
  | the main file's overlay loader fails | `drv_cannot_read_input` | 1 entry |

  and a main file that does not exist is reported by the driver's engine,
  with no fatal record (`value_exactly_when_complete`). A main file whose
  overlay loader fails stays `NotParsed`: the parse never started, so
  `OverlayLoad` (a cause of a parsed unit cut short) does not apply.
  `std_config`'s report says `NotParsed` too, and is the one exception to
  A1 below: it parses no unit, and its value is the configuration
  (`Some(config)`); `into_value` on it returns `Err(Withheld::NotParsed)`,
  so a caller reads `value` there.
- `CutShort(CutShort { cause, at, instantiation_cut })`
  (`#[non_exhaustive]`): the unit was not processed to its end.
  - `cause` (`CutCause`): `ErrorLimit { error }` (the limit was reached:
    `error` is the id of the error that `diag_too_many_errors` replaced);
    `Fatal(id)` (any other fatal diagnostic, by id); `OverlayLoad` (an
    overlay entry's loader failed, `overlay_failures` non-empty: the run
    did not read the caller's tree, so it is void whatever else happened;
    among the causes of a unit cut short this one wins over the others.
    It is a rule among `CutShort` causes only: a main file whose loader
    failed leaves the unit `NotParsed`).
  - `at` (`CutPoint`): `At(PhysicalLoc)`, the physical file and byte
    offset (unaffected by `#line`) at which the unit stopped: where the
    fatal diagnostic was reported, or, for the error limit, where the
    error that reached it was (the fatal itself has no location); inside
    a macro expansion, the outermost expansion's site. The parser reads
    nothing after it. It is informational: no site is ordered against
    it (no order relates positions in different files). `EndOfUnit`: the whole input was parsed and the fatal error
    came in the end-of-unit work (the pending instantiations, their
    checks). `Unlocated`: no position can be given (the fatal diagnostic
    has no physical location, such as a `-include` that is not found,
    which stops the unit before its first token; a buffer the compiler
    built; ambiguous candidates), and always with `OverlayLoad`.
  - `instantiation_cut`: the fatal error came before the end-of-unit
    instantiations ([temp.point]/7) finished: on every cut in the parse
    (`At` and `Unlocated`) and on a cut in the drain. Only a fatal error
    after the drain (a self-check) leaves it `false` (`kiln_parse::UnitStop`,
    spec/parse.md §2.8).

The withhold rule (WP-5444). A unit that was not processed to its end is
not handed out: nothing per site of it is a verdict, so the entry gives
the caller none.

- **A1**: `report.value` is `Some` if and only if `unit_end` is
  `Complete` (a `debug_assert` checks it once `unit_end` is final).
- **A2**: on a unit that is not `Complete` the closure is not called; no
  `FrontEnd` exists for it. `unit_end` is computed before the closure
  would run, overlay loader failures included, and is final after it: a
  loader that fails while the closure reads a file (after the parse)
  turns the unit into `CutShort(OverlayLoad)` and its value is dropped.
- **A3**: such a report carries only `unit_end`, `diagnostics`,
  `first_error`, the counts (`errors`, `warnings`, `fatal`,
  `driver_errors`) and `overlay_failures`.
- **A4**: the records before the fatal record are exactly those the same
  unit without the fatal reports before that moment, in sink order, and
  the fatal record is the job engine's last record (a fatal diagnostic is
  never held, and everything after it is dropped: spec/diag.md §7.2). Its
  limits: nothing is said about source positions (a record before the
  fatal may be located after it, a header read twice, and a site before
  it may have its diagnostic only later, from the end of its enclosing
  construct); diagnostics held at that moment (speculative typo
  correction, spec/diag.md "Held diagnostics") are not reported; and the
  records of the driver's own engine come before the job's.
- **A5**: (i) `Complete` implies that no fatal record of the job's engine
  is in `report.diagnostics` and that `overlay_failures` is empty: no unit
  stops early and reads `Complete`. (ii) For a unit that was parsed
  (`unit_end` is not `NotParsed`), `CutShort` if and only if a fatal
  record of the job's engine is in `report.diagnostics` or
  `overlay_failures` is non-empty. `NotParsed` if and only if no parse
  started; a `NotParsed` report may carry a job fatal (the four routes
  listed under `NotParsed` above), so "a fatal record, hence cut short"
  holds only once the unit was parsed. One exception to (i) and (ii): the
  fatal record that `ParsedUnit::static_init_facts` itself can give
  (below) comes after the parse, whose unit stays `Complete`.

`FrontEndReport::into_value(self) -> Result<R, Withheld>` gives the value
of a `Complete` unit, else `Withheld::CutShort(CutShort)` or
`Withheld::NotParsed` (`#[non_exhaustive]`).

`FrontEndOptions::call_on_cut_short` (default `false`) calls the closure
on a unit cut short too; `FrontEnd::unit_end` then says so, and the value
is kept (`into_value` still gives `Withheld::CutShort`). Nothing is
promised about such a unit's tables beyond the preprocessing record's
stopped-early answers (WP-5422) and the queries that refuse a unit cut
short by their own rule (`first_stay_declaration` answers `Unknown`): the
parse goes on after a fatal error with every diagnostic dropped (the
constructs open at it finish, a class open at it is completed and its
late-parsed parts replayed, the tokens read ahead are parsed), so its
tables, its AST and every query over them mix rows recorded before the
fatal error with rows recorded after it. `run_exact_path` forces the
option off for its second run, whatever the caller set: that run is
judged only when complete. A `Complete` unit is unchanged by the option,
every table byte for byte.

The `kiln` executable's dumps (`-fkiln-dump-*`) are not gated: they print
a unit cut short as before (`front_end_cut_rows.rs`
`command_line_dumps_of_a_cut_unit_are_unchanged`).

Tests: `front_end_withheld.rs` (A1 for every cause and `NotParsed`,
`into_value`, `std_config`'s exception, the four job routes that stop
before the parse, a loader failing under `__has_include` only, units
stopped inside an open declaration, the round-3 repro sources of a fatal
error inside an open declaration on the default-limit, `-Wfatal-errors`
and preprocessor routes, the option, `run_exact_path`'s second run, A4 on
each route, and the cut-everywhere property: a missing `#include` at the
insertion points of small units, a unit's header included, against the
twin with the header present and empty, the error limit at every count,
the template depth from 1 to 8); `front_end_cut_short.rs` (the cause and the point of each
path, each withheld with its fatal record last).

Every path that stops a unit early goes through the job engine's first
fatal diagnostic (spec/diag.md §7.2), which `DiagEngine::fatal_stop`
records with its location (`kiln_diag::FatalStop`), or through the
overlay:

| path | cause | `at` | test (`front_end_cut_short.rs`; `front_end_withheld.rs`) |
|---|---|---|---|
| the error limit (spec/diag.md §7.3) | `ErrorLimit` | the error that reached it | `default_limit_cuts_at_the_twentieth_error`, `option_wins_over_the_command_line_limit`, `cut_inside_a_macro_is_at_the_expansion`; `a4_error_limit` |
| a fatal preprocessor error mid-file: a missing `#include` (`pp_file_not_found`), a module file that cannot be used (`pp_module_*`), `pp_include_unsupported`, `pp_header_unit_conflicting_inputs` | `Fatal` | the directive, in the file that holds it | `missing_include_mid_file_is_a_fatal_at_the_directive`, `fatal_inside_a_header_is_located_in_the_header`; `a4_missing_include` |
| a fatal before the first token (a `-include` not found) | `Fatal` | `Unlocated` | `locationless_fatal_is_unlocated` |
| the parser's stack guard (`sema_stack_exhausted`; the parser reads only `Eof` from then on) | `Fatal` | the construct that exhausted it | `parser_stack_guard_is_a_fatal_there` |
| instantiation during the parse: the depth limit (`sema_template_recursion_depth`), the instantiation stack guard (`sema_stack_exhausted`), `sema_too_many_reflections` outside a SFINAE context | `Fatal` | the point of instantiation | `depth_limit_in_the_parse_is_a_fatal_there`; `a4_depth_in_the_parse` |
| the same in the end-of-unit instantiations | `Fatal` | `EndOfUnit` | `depth_limit_in_the_drain_is_end_of_unit`; `a4_depth_in_the_drain` |
| an error made fatal (`-Wfatal-errors`, `#pragma clang diagnostic fatal`), also one after the drain (`instantiation_cut` false) | `Fatal(<the error's id>)` | the error | `fatal_errors_flag_is_a_fatal_of_the_error`, `fatal_after_the_drain_does_not_cut_instantiation`; `a4_fatal_errors` |
| an overlay loader failure (a fatal `pp_file_not_found` through `#include`, no diagnostic through `__has_include` / `__has_embed`), during the parse or while the closure reads | `OverlayLoad` | `Unlocated` | `overlay_loader_failure_voids_the_unit`; `loader_failing_under_has_include_calls_nothing` |

The depth limit stops instantiation whatever becomes of its diagnostic,
so its fatal error is emitted on the engine directly, past every hold of
sema (a capture whose diagnostics are never emitted, a suppressed next
error); the instantiation stack guard emits on the engine too. At the end
of the unit, an instantiation stop with no fatal error on the engine is a
bug: a `debug_assert` fires, and a release build emits the fatal
diagnostic then, without a location, so the unit is still cut short.
`sema_too_many_reflections` inside a SFINAE context is a substitution
failure, not a stop: it sets no stop flag and cuts nothing.

With the limit unlimited nothing else stops a unit early: error recovery
skips tokens within a construct and goes on parsing (the unit has errors,
which the written-reference table's own rule covers), an inclusion nested
too deeply (`pp_include_nested_too_deeply`) and `#error` are errors that
stop nothing, a constant evaluation over its limits fails that evaluation
only, and a panic is `FrontEndError::Panicked` (no report). Every fatal
diagnostic stops the unit (diagnostics are dropped from then on, the
parser stops reading tokens, instantiation stops), so every fatal one is
in the table above.

The preprocessing record's `PpRecord::stopped_early()` (WP-5422,
spec/pp.md "Preprocessing record") is the record's view of the same stop:
it is set when the parser stops reading tokens at a fatal error, the
parser's stack guard included (WP-5444), so the record does not show the
rest of the input. A unit whose record stopped early is always cut short
(`At` or `Unlocated`); the converse does not hold: `EndOfUnit` (the
parser had read every token), a fatal error after the last token was
read, and `OverlayLoad` leave the record whole.

`front_end::std_config(std, options)` returns
`Result<FrontEndReport<JobConfig>, FrontEndError>`: the configuration the
driver builds for `kiln++ -fsyntax-only -std=<std>` with no other flag
(`JobConfig`): the standard, target, parser options, preprocessor
options (predefines included; `modules` is `None`), the `#if` evaluator,
the staged feature queries (`pp_cmd::StagedFeatures`) and the header
search list, for a caller that runs an in-memory front end exactly as
configured. When `options.working_directory` cannot be resolved or is not
an existing directory, it returns `Err(FrontEndError::WorkingDirectory { .. })`
as `run_front_end` does (WP-3699; `std_config_bad_working_directory_is_an_error`).
`Args::complex_promoted()` is `-fcomplex-arithmetic=promoted`
as the parser options take it.

#### Start-up facts of the parsed unit (WP-5687)

`front_end::run_front_end_unit(argv0, command_line, options, f)` is
`run_front_end` with a closure that takes the unit itself:
`f: FnOnce(ParsedUnit<'_, '_>) -> R + Send`. The same job, options,
report and errors; `run_front_end` calls it with
`|unit| f(&unit.front_end())`.

- `ParsedUnit::front_end(&self)` is the view `run_front_end` gives.
- `ParsedUnit::static_init_facts(&mut self)` decides how every variable of
  static or thread storage duration is initialized and destroyed and in
  which order those that need code start, or says why the unit has no such
  answer (spec/ast.md §25.7: the answer, its limits, the refusals). It
  needs no option set before the parse; with `static_init_facts` on it
  evaluates nothing again. Without the option the call's `late` is a
  superset of the option's; equal on every other field (spec/ast.md
  §25.7).

**The unit after the call.** The call can be repeated, with the same answer
or refusal; the second one evaluates nothing. The unit stays readable
through a new view, with its evaluator, its diagnostics and query sessions
(`designator_lookup`); a view kept across the call does not compile. The
first call without the option adds to the unit:

- constants in the table of values (`Ast::consts`);
- the static-initialization facts and evaluated values of variables, which
  a dump of the tree then shows;
- implicit special members nothing had asked for, a destructor for
  example, with what their definition needs.

So a closure that digests the whole tree does it on one side of the call
only.

The call adds at most one diagnostic, the fatal `sema_stack_exhausted` (too
little native stack), through the job's engine: it stands after the last
record of the parse, in the closure's view (`FrontEnd::diags`) and in
`FrontEndReport::diagnostics`. The answer is then `Err(Errors)`, `fatal` is
true, no query session can be opened, and `unit_end`, which is about the
parse, stays `Complete`. The memory report of `-fkiln-memory-report`
includes what the call allocated.

#### Preprocessing library entry (WP-5469)

`kiln_driver::front_end::run_preprocess(argv0, command_line, options, f)`
runs one `-E` preprocessing job in process without parsing, drains the
preprocessor to end of file, and calls `f` with a `&PreprocessUnit` while
everything it borrows is still alive. It uses `FrontEndOptions`, returns
`Result<FrontEndReport<R>, FrontEndError>`, and shares the driver preparation
(`front_end::prepare`), worker thread (`own_thread`, stack guard, panic
catching to `FrontEndError::Panicked`, `thread_cpu`), response-file
expansion, fixed environment (`SOURCE_DATE_EPOCH`), working directory,
overlay, and crate-internal fixed-clock injection
(`run_preprocess_with_fixed_clock`) with `run_front_end`.

The job runs through `Job::run_preprocess_hooked`, sharing `Job::pp_inputs`,
`Job::build_preprocessor_with` (with `staged = false`, matching `-E`), and
the EOF token drain with `Job::preprocess`: predefines (including
`__ASSEMBLER__ 1` before `<command line>`), `$` in identifiers for assembly,
`-std=` handling for `.S`, the header search list, `-include` / `-imacros`,
and preprocessing-record options (`-fkiln-pp-record`, its scope,
`-fkiln-pp-record-resolve-skipped`, `FrontEndOptions::pp_record`,
`pp_record_scope`, `pp_record_resolve_skipped`, `pp_shadow`) match
`kiln++ -E ... -fkiln-dump-pp-record` (spec/pp.md "Preprocessing record").
Output options (`-o`, `-MD`, `-MMD`, `-MF`, `-MT`, `-MQ`, `-MP`, `-MJ`,
`-ftime-trace`) are ignored: no file is written and no `-E` text is printed
to standard output or standard error. `FrontEndOptions::discard_marks`
(like the other semantic-recording switches) has no effect in
`run_preprocess` because preprocessing performs no semantic analysis.

`PreprocessUnit<'r, 'sm>` (`#[non_exhaustive]`) exposes:

- `sm: &'sm SourceManager`, `interner: &'r Arc<Interner>`,
  `diags: &'r DiagEngine<'sm>`, `pp: &'r Preprocessor<'sm, 'r>` (whose
  `pp.record()` yields the finished `PpRecord` when recording was enabled),
- `target: &'r Target`, `lang: &'r LangStd`, `asm: bool`,
  `main_file: Option<FileId>`, `tokens: u64`,
- `macro_tokens: &'r [(Loc, String)]` (macro-expanded output tokens
  collected while draining when a `Full`-scope preprocessing record is
  enabled, empty otherwise; passing it to `PpRecord::dump_with` matches
  `kiln++ -E ... -fkiln-dump-pp-record` byte for byte),
- `consulted: &'r [Consulted]` and `lookups: Option<&'r LookupLog>` (the
  same `Consulted` / `ConsultedKind` / `LookupLog` types and rules as
  `FrontEnd`),
- `unit_end: &'r UnitEnd`.

Refusals before anything runs (the closure is not called and no output file
is created):

| Condition | Result |
|---|---|
| Action other than `-E` (`-fsyntax-only`, `-c`, `-S`, link, `--precompile`, `-E -fdump-ast`), or `-M` / `-MM`, `--help`, `-###`, `--version`, `-print-*` / `-dump*` probes | `Err(FrontEndError::NotPreprocess)` |
| Zero inputs, two or more inputs, `-` (standard input), or plain assembly (`.s`, `-x assembler`) | `Err(FrontEndError::NotOneInput)` |
| Invalid `options.working_directory` or unreadable `@file` | `Err(FrontEndError::WorkingDirectory { .. })` / `Err(FrontEndError::ResponseFile(..))` |
| `-verify`, `-include-pch` (written or from PCH probe), or driver/input errors (such as a missing input file) | `Ok(report)` with `UnitEnd::NotParsed` (`into_value()` returns `Err(Withheld::NotParsed)`) |
| Module-file input (`.pcm`) | `Ok(report)` with `UnitEnd::NotParsed` and `drv_preprocessed_input_unused` warning only (0 errors; `into_value()` returns `Err(Withheld::NotParsed)`) |

Eligible single inputs are C, C++ (including headers, `.h` / `.hpp` /
`-x c-header` / `-x c++-header`), and assembler-with-cpp (`.S`, `.sx`,
`-x assembler-with-cpp`).

Completeness (`FrontEndReport::unit_end` and `into_value`): a
`run_preprocess` run is `UnitEnd::Complete` (and `into_value()` yields the
closure's value) if and only if:

1. the preprocessor reached the end of the main file (and no overlay loader
   failed),
2. no error or fatal diagnostic was emitted (including missing `#include`,
   `#error`, unterminated `#if`, error limit exceeded, or `-Wfatal-errors`),
   and
3. when a preprocessing record is enabled, it has none of its disqualifying
   coverage-gap flags (`RecordGap`: `RecordFlags::TRUNCATED`,
   `RecordFlags::LOC_SPACE_EXHAUSTED`, or `RecordFlags::RESTORED` with
   `RestoredWhy`, such as a restored PCH prefix without a carried record).

Any other started run is `UnitEnd::CutShort(CutShort)` (the closure is not
called unless `options.call_on_cut_short` is set, and `into_value()` returns
`Err(Withheld::CutShort(..))`), distinguishing `CutCause::OverlayLoad`,
`CutCause::ErrorLimit { error }`, `CutCause::Fatal(DiagId)`,
`CutCause::Error(Option<DiagId>)` (with the first error's physical
position), and `CutCause::RecordGap(RecordGap)` (with `truncated`,
`loc_space_exhausted`, `restored`, and `restored_why` by name).

Shadow preprocessing on assembler-with-cpp sets
`RecordFlags::SHADOW_INCOMPLETE` on the record's shadow tables as in
spec/pp.md "Shadow preprocessing"; that flag alone does not disqualify the
run from `UnitEnd::Complete` (the plain record is complete).

Tests: `crates/kiln_driver/tests/run_preprocess.rs` and
`front_end::preprocess_tests`.

#### Exact-path edited re-run (WP-3994)

`kiln_driver::exact_path::run_exact_path(p_ast, p_sm, p_config, argv0, command_line, options, edit, f)`
supports tooling clients that fall back from an incremental view query by
applying the edit for real and running Kiln's unified namespace-qualified
lookup on the edited program `P'`:

- **Overlay application, strict edit/move validation, and optional paste floor:**
  `ExactPathEdit` carries per-file byte-range replacements
  (`FileEdit` / `TextReplacement`), explicitly moved declarations (`MovedDecl`:
  `P` `DeclId` plus destination file and pasted §19 byte range in `P'`), and an
  optional `paste_floor: Option<DeclId>` (WP-4032 condition (d)). Every
  replacement is validated for bounds and non-overlap (duplicate file edits,
  out-of-bounds ranges, overlapping ranges, and duplicate empty insertions at
  one offset return structured `ExactPathError` variants without panicking),
  applied to each file's decoded bytes (preferring `P`'s loaded `SourceManager`
  text, then any base `options.overlay`, then disk), and mounted into a fresh
  `kiln_source::Overlay` passed to `run_front_end`. Every `MovedDecl` is
  strictly validated (`ExactPathError::InvalidMove` on failure, never silently
  `NoCounterpart`): the declaration id must be in range and unique, its
  original §19 range in `P` must be removed/covered by `file_edits`, the
  target file must exist and be loaded in `P'`, and `[target_start,
  target_end)` must be non-empty, within the target file's length, contained
  within an inserted replacement span of that file's edit, and aligned on
  valid UTF-8, non-whitespace, non-mid-identifier boundaries. **D6 (preprocessor-
  observed directives and `_Pragma`):** when front-end hook lookup recording is
  on (`FrontEndOptions::record_lookups`; not enabled for PCH-producer prefix
  recording), `kiln_pp` records every `#` directive actually lexed by the
  preprocessor (both active directives and directives inside skipped
  `#if`/`#ifdef`/`#elif`/`#else` groups; embedded directives rejected by
  `pp_embedded_directive` are recorded with `active = false`) AND every
  `_Pragma(...)` operator (both direct and macro-expanded) in execution order
  with physical `FileIdentity`, file-local byte span, kind, active/taken state,
  and 128-bit payload digest (`Preprocessor::observed_directives`; pragmas whose
  operands are macro-expanded by Kiln—`#pragma clang attribute`, `#pragma omp`,
  and loop-hint pragmas—digest their macro-expanded token stream so `__LINE__`
  or `__COUNTER__` changes are detected). `run_exact_path` refuses with
  `ExactPathError::InvalidMove` if any directive or `_Pragma` in `P` overlaps a
  replacement's removed span, edit split boundary, or moved declaration's
  original extent, or if any directive or `_Pragma` in `P'` overlaps a
  replacement's inserted span or moved target extent, or if `P`'s shifted
  directive+`_Pragma` sequence differs from `P'`'s in any edited file (catching
  line-spliced, block-comment-swallowed, or macro-argument-embedded directives,
  flipped conditions, expanded-pragma token drift, or moved `_Pragma`); any
  unedited-file divergence refuses with `ExactPathError::InputDrift`.
  **Position-state verification (`T` / `N` / `A` / `C` / `K`, spec/ast.md §4.3.3):**
  `ExactPathError::InvalidMove` carries a closed `reason: InvalidMoveReason`
  enum (no free-text parsing required):
  - `InvalidMoveReason::AmbientStateMismatch { field: AmbientField }`: active
    ambient state sampled at any entry (including late-parsed class member
    parts) of a `MovedDecl`—covering `#pragma pack` / `#pragma options align`,
    `#pragma ms_struct`, file-scope FP pragmas (`STDC FENV_ROUND`/`FP_CONTRACT`/
    `FENV_ACCESS`/`CX_LIMITED_RANGE`/`clang fp`/`float_control`),
    `#pragma GCC visibility`, `#pragma clang attribute` (macro-expanded token
    digest), `#pragma clang section`, `#pragma clang optimize`, pending
    `#pragma weak` / `#pragma redefine_extname`, reverted trait keywords,
    `glibc_float128_alias`, C++20 module phase/visible imports, or
    `SourceManager::is_in_system_header`—differs between `P` and `P'` (Rule
    A-equal).
  - `InvalidMoveReason::MovedDeclChangesAmbientState { field: AmbientField }`:
    a moved declaration or edited span itself mutates ambient state in `P` or
    `P'` (Rule A-inert).
  - `InvalidMoveReason::LexicalContextMismatch { component: LexicalContextComponent }`:
    a `MovedDecl`'s enclosing lexical block chain (with plain named namespaces
    erased) or TU `ModuleRegion` differs between source in `P` and destination
    in `P'` (`ModuleRegion`, `Export`, `LinkageSpec`, `NamespaceAttributes`,
    `InlineNamespace`, `UnnamedNamespace`, `EnclosingScope`; Rule A-chain).
  - `InvalidMoveReason::DiagnosticStateMismatch`: active `#pragma clang
    diagnostic` / `#pragma GCC diagnostic` severity mapping differs between a
    `MovedDecl`'s source in `P` and destination in `P'` (Rule S-state;
    identical mappings stay `Ok`).
  - `InvalidMoveReason::OrderedPragmaConflict { pragma, targets }`: an
    `ORDERED` pragma (`#pragma weak`, `#pragma redefine_extname`, or `#pragma
    unused` whenever any target does not resolve to a parameter or
    non-`extern` function-local declaration—including all namespace-scope
    pragmas and in-function / inline-member-body / lambda-initializer pragmas
    referencing namespace-scope, block-scope `extern`, or undeclared names)
    lies between a `MovedDecl`'s source and destination in TU order, lies
    inside the moved declaration itself, or names an identifier declared by the
    moved declaration or its subtree. In-function `#pragma unused(...)` whose
    targets all resolve to parameters or non-`extern` function-local
    declarations are not recorded so they do not refuse unrelated
    namespace-scope moves.
  - `InvalidMoveReason::MacroBindingMismatch(Box<MacroBindingMismatch>)`: any
    identifier written in a `MovedDecl` (lexed with `kiln_lex`, including
    function-like macro names without `(`) or mentioned/expanded directly or
    transitively from its source or target span has a different active
    `MacroBindingState` at source in `P` vs target in `P'` (Rule T).
  - `InvalidMoveReason::BuiltinValueChanged { builtin: PositionBuiltin }`: a
    coordinate builtin whose changed value is refused rather than noted
    (`PositionBuiltin::IncludeLevel` for `__INCLUDE_LEVEL__`) evaluated
    differently between `P` and `P'` (same-depth moves stay `Ok`; Rule C-pp).
  - `InvalidMoveReason::CounterConflict { use_file, use_offset, kind }`:
    `__COUNTER__` appears directly in or expands transitively inside a moved
    declaration (`CounterConflictKind::InMovedSpan`), a kept `__COUNTER__`
    expansion lies strictly between source and target in TU order, or an
    in-place edit changes the count or order of `__COUNTER__` expansions
    (`CounterConflictKind::CrossedKeptUse`).
  - **Coordinate notes, kept shifts, and audit count (Rule C):** preprocessor
    coordinate builtins (`__LINE__`, `__FILE__`, `__FILE_NAME__`,
    `__BASE_FILE__`) and semantic coordinate reads (`__builtin_LINE()`,
    `__builtin_COLUMN()`, `__builtin_FILE()`, `__builtin_FILE_NAME()`,
    `std::source_location::current()`, contract sites,
    `std::meta::source_location_of`, `[[clang::annotate]]`) do **not** refuse;
    only reads whose evaluated value actually changed between `P` and `P'` are
    reported—as closed, counted
    `MovedLineFileNote { decl, kind: LineFileMacroKind::{Line, Column, File, BaseFile}, count }`
    entries on moved declarations (`line_file_notes`) and per-file
    `KeptLineShift { file, uses, declarations, sample_locations }` aggregates
    (up to 5 sample locations) on kept declarations (`kept_line_shifts`).
    `ExactPathUnit::coordinate_read_count` and
    `ExactPathReport::coordinate_read_count` expose the plain audit count of
    all coordinate reads observed in `P`. Plain function-name values
    (`__func__`, `__FUNCTION__`, `__builtin_FUNCTION()`) emit no coordinate
    note; `__PRETTY_FUNCTION__` and `source_location::function_name()` record
    and report coordinate reads whenever they embed an unnamed tag or lambda
    location (`(unnamed ... at F:L:C)` / `(lambda at F:L:C)`).
  - **In-place-edit property:** an in-place rename of a namespace opening
    containing `__COUNTER__`, `__LINE__`, `__INCLUDE_LEVEL__`, or
    `#pragma clang diagnostic` is `Ok` with zero refusals; a respelled
    qualifier changing only columns on its line yields at most a `Column` note
    (or `KeptLineShift` for kept column reads).
  - `InvalidMoveReason::DiagnosticErrorMismatch`: `P'`'s error diagnostic count
    or `(Option<DiagId>, String)` multiset differs from `P`'s in either
    direction.
  When `paste_floor: Some(floor)` is supplied,
  `run_exact_path` enforces WP-4032 condition (d) both pre-parse (via
  `validate_paste_floor_in_p`) and post-parse on the real `P'` (via
  `validate_paste_floor_in_p_prime`), refusing invalid, modified/touched
  (`FloorViolation::FloorModified`, including any edit touching `floor`'s
  extent or inserting at its first byte), or unlocated floors
  (`FloorViolation::FloorUnlocated`, failing closed with no raw-offset fallback)
  or any non-comment pasted token, moved declaration target, or genuinely new
  namespace opening at or before `floor`'s first token in TU translation order
  with `ExactPathError::FloorViolation(FloorViolation)`. Inside
  `DeclMap::build_with_answers`, purely structural proposers feed a single
  monotone fixed-point certifier enforcing **both** halves of `MAPPED(d)`
  (A1: identity AND value; spec/ast.md §4.3.3)—full Invariant I (`I-anchor`,
  `I-owner`, `I-sig`, stratified `I-entity`), result equality `R-equal` across
  recorded `R-value` (`Sema::with_oven<R: EvalAnswer>`, sealed via private
  `sealed::Sealed` supertrait; `()` and stub answers `PreparedStub`/`FrameObject`
  record only that a call happened, while `Scalar::Reflection` values project
  under `R`, a base-specifier or unattached `Annotation` and a
  `DataMemberSpec` without a description (none after a finished parse)
  failing closed as `ReferentUnmapped`),
  `R-layout` (sealed `SealedLayoutCache` + type traits + `offsetof`, enforced
  with zero bypasses by `xtask/src/layout_lint.rs`), and `R-sat` (sealed
  `SealedSatCache`), stored-value equality (`Var` constant init, `EnumConstant`
  value, complete `Enum` `int_type`), and structural class layout stability
  `R-record` (including layout-affecting attributes carried along typedef/alias
  sugar chains and on `Enum` definitions)—on EVERY kept, moved, interior, and
  implicit declaration. Rebound,
  swapped, or split/merged declarations yield `UnmappedReason::SignatureChanged`
  / `UnmappedReason::Ambiguous`; declarations whose signatures, semantic
  answers, stored values, or complete-class layouts differ or depend on an
  unmapped referent yield `UnmappedReason::ReferentUnmapped { referent:
  UnmappedReferent, read: ReferentReadKind }` (where `ReferentReadKind` is
  `{Signature, ConstantValue, Layout, AccessOrSatisfaction}`—`OverloadOutcome`
  is removed (Item 5) because changed runtime overload selection is reported by
  written-reference projection comparing `P`'s `Ast::written_refs`
  (`WrittenRef::entity`) against `DeclMap::pre_image(pp_wr.entity)` on `P'`'s
  `Ast::written_refs`, yielding the tooling client's Stage-H `Changed`
  projection verdict—and `UnmappedReferent::{Decl(DeclId), Unattributed}` is a
  closed enum in which **`Unattributed` always means NOT mapped** (A2),
  counted by `unattributed_referent_count`). A pointer or reference to an
  unmapped class is `ReferentUnmapped(Signature)` unless a mapped redeclaration
  of the class exists (§7). Declarations whose owner failed to map yield
  `UnmappedReason::OwnerUnmapped`. **Named non-promise (A3 / §6 item 7):**
  results never computed by `Sema` under `-fsyntax-only`—such as codegen-only
  object/stack layouts in non-`constexpr` function bodies (`int f() { S s;
  return 0; }`)—and the values of non-`constexpr` namespace-scope variable
  initializers (`int g = fn();`), which no constant expression reads, are
  explicitly outside `DeclMap`'s value-equality promise (pinned by
  `crates/kiln_driver/tests/exact_path_matrix.rs::stage2_r7_a3_never_computed_boundary_cell`).
- **Mandatory configuration equivalence, D1–D6 input-drift detection, and PCH refusal:**
  `P'` runs through `run_front_end` with the exact `argv0`, expanded
  `command_line`, `options.environment`, `options.working_directory`, and
  `options.pch_probe` of the TU, forcing `FrontEndOptions::decl_extents = true`
  and `FrontEndOptions::record_lookups = true` on `P'` without altering C++
  language semantics. `P` must have been parsed with both `decl_extents = true`
  (`ExactPathError::DeclExtentsDisabled` otherwise) and `record_lookups = true`
  (`ExactPathError::LookupLogDisabled` otherwise; never a silent pass), and the
  caller must supply `p_config: &ExactPathConfig` captured from `P`'s
  `FrontEnd` via `ExactPathConfig::from_front_end` (there is no unchecked
  variant). Before building `DeclMap` or invoking `f`, `run_exact_path`
  unconditionally checks:
  1. **Configuration equivalence:** compares `P` and `P'` across every
     configuration dimension (full expanded `argv`, driver mode, effective
     working directory, realized header-search list and `--embed-dir=`,
     sysroot / `-isysroot` / `-resource-dir` / GCC toolchain / `-stdlib=`,
     `-fmodule-file=` / `-fprebuilt-module-path=` / module-cache
     configuration, relevant environment variables, `<built-in>` predefines
     buffer, `<command line>` buffer, `LangStd`, `Target`, complete semantic
     `ParseOptions`, and preprocessor/constexpr options), refusing any
     difference with `ExactPathError::ConfigMismatch`.
  2. **Input drift (`ExactPathError::InputDrift`, D1–D5):** verifies that
     `P' = P + edit` with zero silent drift across all observed inputs:
     - **D1 (lookups):** `LookupLog(P) == LookupLog(P')` as normalized sets of
       `(key, result)` entries (`LookupLog::first_difference`), including misses,
       `#include`/`#include_next`/`#import`/`__has_include[_next]`/`#embed`/
       `__has_embed`/absolute/module probes, search list, `--embed-dir`, and
       dropped directories.
     - **D2 (loaded files, symmetric, `FileIdentity`-keyed):** the sets of loaded
       non-synthetic source files in `P` and `P'` are keyed strictly by load-time
       physical/overlay `FileIdentity` from `SourceManager` (NEVER by lexically
       collapsed `..` paths, so symlinked paths like `"h.h"` and `"inc/../h.h"`
       to distinct files never collide); the `FileIdentity` sets must match
       symmetrically, no raw loaded path may switch `FileIdentity` between `P`
       and `P'`, unedited files must have identical content digest and bytes (and
       a base `options.overlay` removing any unedited file loaded in `P` is
       refused pre-flight), and edited files must match `P + edit` byte-for-byte
       (and base `options.overlay` may not alter an edited file differently from
       `P`).
     - **D3 (consulted resources, symmetric, `FileIdentity`-keyed):** the sets of
       consulted resources (`#embed`, `__has_embed`, non-entered `__has_include`
       probes) are keyed strictly by physical/overlay `FileIdentity` (resolved
       without lexically collapsing `..` across symlinks) and must match
       symmetrically in `FileIdentity` set, raw-path identity stability, kind,
       and full-resource `Content` (size + 128-bit FNV-1a digest, covering
       `limit`/`offset` and empty vs non-empty resources).
     - **D4 (module files, load-time digests, `FileIdentity`-keyed):** the sets
       of loaded `.pcm` module files (keyed by physical `FileIdentity` with
       raw-path identity stability) and their `(size, 128-bit FNV-1a)` digests—
       computed directly from the bytes actually streamed by `kiln_pp::bmi` at
       load time in `ModState::loaded_bmis` with zero second disk read—must match
       symmetrically between `P` and `P'`.
     - **D5 (clock):** `P'` receives `P`'s captured `(__DATE__, __TIME__)`
       instant from `ExactPathConfig` so wall-clock ticks never cause drift;
       `__TIMESTAMP__` expansions are keyed by physical `FileIdentity`, and if
       either `P` or `P'` expanded `__TIMESTAMP__` in an edited file (or an
       unedited file's `__TIMESTAMP__` expansion drifted), `run_exact_path`
       refuses with `ExactPathError::InputDrift`.
     Any drift returns `ExactPathError::InputDrift` with the first difference in
     `detail`.
  3. **PCH refusal:** any PCH flag (`-include-pch`, `-Xclang -include-pch`,
     `-emit-pch`, or a probed `<h>.pch`/`.gch` detected via structured
     `DiagId::drv_front_end_unsupported` + arg `"-include-pch"` when
     `options.pch_probe` is true) is refused with `ExactPathError::PchRefused`.
- **Total declaration map, module visibility, and lookup helper:** inside
  `f(&ExactPathUnit)`, the caller sees `unit.front_end` (`&FrontEnd` for `P'`)
  and `unit.decl_map` (`&DeclMap`, spec/ast.md §4.3.3), with
  `unit.lookup_ns_qualified`, `unit.lookup_ns_qualified_name`,
  `unit.lookup_ns_qualified_from_p`, and `unit.lookup_ns_path` calling the
  unified `kiln_ast` lookup core (spec/ast.md §4.3.2, respecting C++20 module
  visibility so non-exported imported module declarations are hidden) and
  returning `MappedNsLookupResult` (`P'` `DeclId`s annotated with `P`
  pre-images). `run_exact_path` returns
  `ExactPathReport<R> { report: FrontEndReport<R>, decl_map: Option<DeclMap>, line_file_notes: Vec<MovedLineFileNote>, kept_line_shifts: Vec<KeptLineShift>, coordinate_read_count: u64, unattributed_referent_count: u32 }`.
- **Parallel safety, bounded memory, and determinism:** zero global mutable
  state; many worker threads may call `run_exact_path` concurrently sharing
  `&p_ast`, `&p_sm`, and `&ExactPathConfig` read-only. Every `P'` AST, source
  manager, preprocessor, and Oven is dropped when `run_exact_path` returns,
  and `DeclMap` is reclaimed when `ExactPathReport` drops. Identical inputs
  produce byte-identical `DeclMap` and lookup answers sequentially and across
  threads. Tests: `crates/kiln_driver/tests/exact_path_lookup.rs`,
  `crates/kiln_driver/tests/exact_path_attack.rs`,
  `crates/kiln_driver/tests/exact_path_oracle.rs`,
  `crates/kiln_driver/tests/exact_path_wrap_diff.rs`,
  `crates/kiln_driver/tests/exact_path_matrix.rs`.

### Spelling query

A tooling client can ask which namespace prefixes would let a written name
find a declaration in the parsed unit. The query runs in the callback of
`run_front_end`. Its types are exported from `kiln_driver::spelling` and
from `kiln_driver`.

`SpellingSession::new(fe)` needs a complete C++ unit with `written_refs`,
`written_ref_marks`, `ns_layout`, `decl_extents` and `pp_record` enabled.
A missing table, a declined layout, a cut-short unit or module imports
give `UnitNotUsable`. Ordinary errors are allowed. In that case every
list carries `unit_has_errors`. Recovery can leave gaps in the tables.

`denotable(name)` lists the entries for a `DeclName` in namespace and
class lookup tables, ordered by declaration id. Each `Denoted` gives
the first declaration through any using-shadow (`entity`), the actual
entry (`found`), its `context`, and the flags `in_class` and `adl_only`.
The index includes namespace aliases, internal linkage and unnamed
namespaces. It does not require an identity key.

`spellings_at(&Site { range, role }, wanted)` takes the terminal token
range of a written-reference row and an optional role to distinguish
rows. The wanted declaration belongs to this parse. Redeclarations and
using-shadows can name the same entity. In `a::I::size`, with `I` a
class, ask at `I`. A query at `size` gives `NotLeader` with the range of
`I`. A namespace can be terminal in a using-directive or namespace alias.

The result is a nonempty `SpellingList` or a `SpellingRefusal` with a
stable `word()`. The site facts identify the row, role, plain name or
call, original rootedness and component count, calibration and macro
argument status. The candidate's `text` replaces all `replaced` namespace
components and any leading `::` with the indicated `rooted` flag and
`components`, leaving the terminal untouched.

1. Generate the bare name, suffixes of the enclosing namespace path and
   the full path rooted with `::`. Omit unnamed namespaces. Try paths
   with inline namespaces omitted and with them written. Order by length
   counting the root as one, preferring omission on ties. Remove duplicates.
   If the written spelling is absent, try it first. This retains a written
   alias without introducing one. Mark the original with `as_written`.
   For an injected name of a class template or its specialization,
   keep only the original. In `template<class T> struct Box { Box *p; };`
   qualifying the second `Box` would lose the current specialization.
2. Replay lookup at the written position in the unmodified unit.
   Expressions, types, templates and concepts use ordinary lookup, bases
   use type lookup, qualifier leaders use nested lookup, and namespace
   nominations use namespace lookup. An elaborated tag use is an exception.
   The parser's tag mark or the class-key or `enum` before the prefix
   selects tag lookup, including during calibration. Check a hit with
   elaborated lookup too. In `struct S {}; int S; struct S s;` the variable
   does not hide the tag. In `namespace n { using S=int; struct ::S s; }`
   the typedef blocks the shorter spelling. Unscoped enumerators can be found
   where their enum is declared. A function or function template needs
   membership in the set, including the primary for a specialization.
   Other names need the one entity of the appropriate kind. At a template
   name that supplies a type, a variable or function template gives
   `NoCandidate` with `WrongKind` disproofs.
3. Calibrate against the row's own entity, independently of the wanted
   declaration. Agreement gives `Agrees`. A mismatch gives
   `Undecided/ReplayDisagrees`. An unanswerable replay gives `Blocked`.
   A row flagged unresolved gets `Skipped(Unresolved)` even if lookup
   finds a nonempty set. A row selected by argument-dependent lookup alone
   gets `Skipped(FoundByAdl)`. Neither skip nor a block discards candidates.
4. Keep each `Binds` result and each `Undecided(LocalScope | View)` in
   order. Drop misses, other entities and ambiguities. The query records
   direct lookup, a using-declaration or a using-directive in `via`.
   An undecided entry uses `Direct` as a placeholder. Functions and calls
   give `LookupSetOnly`, leaving overload selection to a confirming parse.
   Other names give `Entity`. A call changing from bare to qualified gets
   `adl: Ends`, the converse gets `Starts`, and all others get `Same`.
   This flag describes syntax. `several_scopes` is `NotComputed`.
5. When rootedness changes, check the preceding token. A leading `::`
   after a type identifier can join it into the qualifier. Such a candidate
   remains listed with `glues: Yes`. Missing boundary evidence gives
   `NotChecked`. A macro argument uses its expansion position, sets
   `in_macro_argument` and always reports `NotChecked`. Only this landing
   is queried. A replacement-list name gives `MacroBody`.

Before replaying a changed spelling without a leading `::`, check the
first component, or the terminal for a bare name. The query indexes
every named declaration with a position. It searches the full declaration
around the site, including the template head, up to the site. It takes
the innermost namespace or class member as written in the source.
A linkage specification is not a member. At any depth the search passes
through it to the declarations inside. The search looks out through
local classes to the enclosing function, including when a friend belongs
to a namespace. A matching declaration in that range gives
`Undecided(LocalScope)` regardless of its recorded owner. The same
answer applies when there is no such extent, when a macro declaration
in it cannot be ordered after the site, or when the site is a macro
argument. A replacement list can open a scope around the argument.
Rooted spellings and the written spelling still use the usual replay.

For example, in `long v; using F = void(int v, decltype(::v));` the
first parameter blocks a proof for bare `v`. An earlier enumerator in
`enum class E { v = 1, w = ::v };` does too. This check can also block
a name in a sibling scope. A confirming parse can settle such a spelling.

In the following declaration, the friend is written inside the default
argument of `g`. Its bare `v` would name the parameter of `g`, so the
query reports `Undecided(LocalScope)` for that spelling.

```cpp
long v;
void g(char v, int w = [] {
  void f(int (&)[1]);
  struct L { friend void f(int (&)[sizeof(::v) > 0]); };
  return 0;
}());
```

In `extern "C" { int v; int get(void) { return ::v; } }` the declaration
of `v` lies outside the definition of `get`. Bare `v` gives `Binds` and
still names the same variable when written back.

A qualifier after `.` or `->`, including after an intervening `template`,
gives `MemberAccess` at its leader. Block-scope declarations such as a
local class, typedef, enumerator or function give `Unnameable/Local`
at their own use. The enumeration determines the refusal even when a
block-scope `using enum` or `using m::E::a;` leaves no entry in the
namespace or class lookup table. An enumerator of a namespace-scope
scoped enumeration gives `Later/ScopedEnumerator`. An enumerator of a
class member enumeration gives `Later/ClassMember`.

Member access, special names such as constructors, operator expressions
without a written function name and dependent lookups have specific
refusals. `Later` names a deferred case such as a class member, a
using-declaration, a declarator, a friend, a base initializer or a closed
qualified dependent call. None of the supported sites defers selection
to instantiation. If lookup disproves every spelling, the query reports
a specific cause where known, such as `DeclaredLater`, `HiddenInOwnScope`
or `Ambiguous`. Otherwise `NoCandidate` carries the disproofs.
`crates/kiln_driver/tests/spelling_query.rs` pins the report words and
checks spellings by writing them back and parsing the result.

#### Measured limits of spelling replay

In `long v; struct S { friend int f() { return ::v; } };` both `::v`
and `v` bind the global variable. An enclosing class can change that
result. In each of the following programs the query lists the spelling
without the leading `::` as `Binds`, with `Agrees` calibration and
`glues: No`. The comments identify what a fresh parse finds after the
edit. Each program is a separate translation unit.

```cpp
long v;
struct S { static char v; struct In; };
struct S::In { friend void f(int (&)[sizeof(::v) > 0]); }; // v binds S::v
```

```cpp
long v;
struct S { static char v; void f(); };
void S::f() {
  void g(int (&)[1]);
  struct L { friend void g(int (&)[sizeof(::v) > 0]); }; // v binds S::v
}
```

```cpp
struct I {};
struct S { using I = int; struct In; };
struct S::In { friend void f(::I*); }; // I binds S::I
```

```cpp
namespace a { long v; }
struct S { struct a { static char v; }; struct In; };
struct S::In { friend void f(int (&)[sizeof(::a::v)]); }; // a::v binds S::a::v
```

Here replay starts in the friend's namespace and the written member
extent omits the declaration in `S`. The shorter spelling should be
`Undecided(LocalScope)`. A client confirms the binding by parsing the
edited source and checking the declaration it names.

Inside `export { ... }` in a module interface unit, a sibling declaration
of the same name can leave the bare spelling `Undecided(LocalScope)`.

### Outcome entry (WP-6895)

`kiln_driver::outcome` (`crates/kiln_driver/src/outcome.rs`) gives the
outcome digest of a front-end run: per entity of the unit, a digest of what
the front end decided about it, under a name map. A client that moves a
declaration or renames a namespace compares the unit before the edit with
the unit after it.

```rust
pub fn unit_outcome(fe: &FrontEnd<'_, '_>, map: OutcomeMap<'_>) -> UnitOutcome;
pub fn compare(before: &UnitOutcome, after: &UnitOutcome) -> Comparison;
pub fn order_sequence(fe: &FrontEnd<'_, '_>, map: OutcomeMap<'_>)
    -> Result<OrderSequence, UnknownReason>;
pub fn first_order_difference(before: &OrderSequence, after: &OrderSequence)
    -> Option<OrderDifference>;
pub fn row_stream(fe: &FrontEnd<'_, '_>, map: OutcomeMap<'_>, key: u128)
    -> Result<RowStream, NoRowStream>;
pub fn first_difference(before: &RowStream, after: &RowStream)
    -> Option<StreamDifference>;
```

The unit before the edit takes the edit's map (`OutcomeMap::Namespace` for a
renamed namespace, `OutcomeMap::Move` for some declarations of one), the
unit after it `OutcomeMap::Identity`. The module re-exports the types of
`kiln_sema::outcome`.

`OutcomeMap::Namespace` is for a destination that the unit before the edit
does not have. When an entity of a row, or one that a row refers to, is
already in the destination namespace or below it, the key encoder cannot
keep it apart from what the rename brings there, and the unit is unknown
with `MapRejected(RenameCollision)`. A populated destination needs the
`move` form: `OutcomeMap::Move` with a `DeclIdentityMove` that names the
namespace, or the moved declarations. It checks the destination for competing
entities and accepts it when there are none.

**What is read.** The entry is called inside the closure of
`run_front_end`. It reads `ast`, `sm`, `target`, `lang`, `parse_options`,
`ordered_pragmas`, `unit_end`, the errors of the run and its parsed command
line. It writes nothing and instantiates nothing. No option of
`FrontEndOptions` has to be set: the default options are enough.

**`config`.** Two outcomes are comparable only when their `config` is the
same; otherwise the unit verdict is unknown. It is one digest of

- the kiln build (`version::build_id`) and the walker's scheme;
- every option of the command line that is not in the list below, by its
  parsed value;
- what those become with the toolchain and the machine: the language and its
  year, the target description, the target features, the evaluator's limits,
  the back end, and the options of code generation, as the compiler driver
  sets them for the same command line (one function, `unit_codegen_options`,
  serves both);
- whether the run recorded the literal table (`builtin_literals`) and the
  ordered pragmas (`decl_extents`), since each changes what a digest holds.

A unit without rows has the same `config` as one with rows.

`config` fails closed. The LLVM passes, their flags and the command lines of
`opt` and `llc` are made from the parsed command line (`Args`) and the
toolchain alone, and `config` takes `Args` apart field by field: a field is
read, or it is named in the function `command_line` as not read. A new option
does not compile until it is one of the two. So
`-fsanitize-address-use-after-return=`, `-fsanitize-memory-track-origins` or
`-fprofile-update=atomic`, which only the passes see, make two outcomes not
comparable. Not read are:

- the words of the command line as given (each option is also a field of its
  own), and the name and directories of the process;
- the inputs, search directories, macros, `-include` files, and precompiled
  header and module files: what they change in the program is in the rows;
- the output's name and kind, and dependency files;
- diagnostics, reports and dumps, `-fno-access-control`, and limits whose
  excess is an error;
- recorded tables, and checks of kiln itself;
- debug information, which an outcome says nothing about.

An option that is read and changes nothing for a unit still makes its
outcomes not comparable: the verdict is then unknown, never wrong.

**`unit`.** One digest of the items that no row describes, each kind in the
order of the unit: the strings of file-scope `asm` declarations; the symbols
that an `alias` or `ifunc` attribute, or `#pragma weak alias = target`, makes
of a function declaration, with its key, which of the two it is, the target
and all that the row of a defined function holds before the body (the type,
linkage, visibility, weak, the `asm` label, the section and the other
attributes, wherever a declaration or a pragma gives them); the
declarations that `#pragma weak` or `#pragma redefine_extname` changed, with
the key and the new name; the libraries of `#pragma comment(lib, ...)`; and,
when the run recorded them, the ordered pragmas with their kinds and names.
For a recorded `#pragma weak`, the driver applies
`OutcomeMap::check_symbol_text` (spec/sema.md "Strings that name symbols")
to each operand even if the pragma changed no declaration. A match makes
the unit item unknown with `SymbolNameString`.
No position is in it. A variable that an `alias` makes a symbol of has facts
that nothing writes yet: it makes `unit` unknown (`NotCovered(variable)`).

A pragma that names a symbol can change no declaration: `#pragma weak f`
where nothing declares `f`, `#pragma redefine_extname` of a function already
defined, or a `#pragma unused` of a name that is not local. When the run did
not record the pragmas, such a pragma makes `unit` unknown
(`NotCovered(pragma that changed no declaration)`); the rows stay. So a
pragma added to a unit never reads equal, and no option is needed for that.

**Verdicts.** `RowVerdict::Unknown` and `UnitVerdict::Unknown` hold with the
reason the side it is of, `EditSide::Before` or `EditSide::After`. A `DeclId`
in the reason (`RefersToUnkeyable`) is a declaration of that side's parse, to
be looked up with `UnitOutcome::entity` of that side's outcome.

**Unknown units.** The outcome has no row, and `unknown` holds the reason:

| reason | when |
|---|---|
| `UnitHasErrors` | the run reported an error |
| `UnitCutShort` | `unit_end` is not `Complete`, seen only with `call_on_cut_short` |
| `UnitImportsModule` | the unit imports a module or a header unit |
| `CMode` | the unit is C |
| `ReservedNamespace` | the map's source or target is `std` or inside it |
| `MapRejected` | the key encoder refuses the map |

The first that holds, in this order, is the reason: a fatal error that cuts
a unit short gives `UnitHasErrors`. The tree of a unit with an error, or of
one cut short, is not walked.

**Plain data.** `UnitOutcome` owns its data and leaves the closure as the
run's value. The ids in it (`Row::decl`) mean something only in their own
parse. `UnitOutcome::entity` gives for each the printed qualified name with
template arguments and parameters (the key printer, spec/ast.md §20.5, in
the names of its own parse) and the file and byte offset of the name of the
first declaration; for an instantiation, of the name in its pattern; in a
macro expansion, of the invocation. A `RowPair` holds the row key. The name
is for people and is no identity: it has at most `EntityInfo::MAX_NAME`
(1024) bytes, and a longer one is cut and ends in `...`. Its cost follows
what is printed, not the number of paths through a type that names another
many times.

**Bytes.** `UnitOutcome::to_bytes` and `UnitOutcome::from_bytes` carry an
outcome between two processes of one kiln build, so the two sides of a
comparison can be parsed in different jobs. Equal outcomes have equal bytes,
and two runs on unchanged source write the same bytes. Bytes that are cut
off or changed (a 128-bit digest ends them), that another scheme wrote, or
whose types another build laid out differently are an `OutcomeBytesError`,
never an outcome. An outcome of another build whose types are the same is
read, and its `config` makes it not comparable.

**First difference in order.** For `order of declarations changed`,
call `order_sequence` on each parse with the same map as for its outcome.
Only this call keeps the events. They are owned data and do not enter
the byte form. An unknown unit or sequence gives its reason instead.
`first_order_difference` compares the events in sequence order, ignoring
positions and row links. It returns `None` for equal sequences. Otherwise
it gives the zero-based `index` and an `OrderStep` on each side (`before`,
`after`), absent where the shorter sequence ended.

Each step has an `event`, an optional `row` and an optional physical
`position` (file, one-based line and byte column, at the macro expansion).
The `row` is the key of the entity's row in the outcome under the same
map, when it has one. Use it with `row_stream`. The event's `key` is the
mapped declaration key when available. Only `Completeness` uses a row key
there. The event's `kind` determines its other fields.

- `Declaration` and `Definition` carry the declaration kind, even without
  a key. An explicit instantiation definition also carries the count
  before the open block.
- `Directive`, `AtReference` and `Late` carry the declaration count in
  `before`. For `Name` it gives the number of numbering steps before the
  open block. It gives `u64::MAX` if no member reaches the block or
  the name was finished at the end of the unit, even if the walk then
  visits a trailing member (spec/sema.md, “The order of emission”). The position
  is the explicit directive when recorded, otherwise the point of
  instantiation or the declaration.
- `AtEnd` gives the `embedded` bit. The key may be that of the holder of
  an embedded definition.
- `Completeness` gives the user's row key and the incomplete class's
  row key in `class`. Its position is the user's declaration.

The code generation record from `ParsedUnit::touched_set` counts early
reservations that took at least one new number in `numbered_early`.
Its `unplaced_numbers` lists the members of the parse that took a number
without a corresponding numbering step.

**First difference.** `row_stream` walks one row again, by its key, and
keeps the bytes that its digest is the hash of with the node that wrote each
part. `first_difference` returns the first offset at which two such streams
differ and, on each side, the nodes that hold the byte there, from the
innermost outward to the row's own entity: each with its kind, its place and
its id. For a child that only one side has (a `for` without a condition, an
`if` without an `else`) the innermost node on the other side is the
statement that lacks it. A `RowStream` is owned data too. Kinds and places
can be read after both parses are gone. The ids can be followed only while
their parses are alive: a client that needs the nodes of both sides starts
the second run inside the closure of the first, and takes the first side's
stream before it, because a `FrontEnd` cannot be shared with another run's
closure.

Tests: `crates/kiln_driver/tests/outcome_entry.rs`, and the pairs of
`tests/outcome/`, which `crates/kiln_driver/tests/outcome_pairs.rs` runs
through the entry.

### Declaration identities for partial namespace moves (WP-5220)

The driver reexports `DeclIdentityMove`, `DeclIdentityMoveError`,
`DestinationCollisionKind` and `MergedEntity` for clients that compare two parses across a partial namespace move
(spec/ast.md §18.12.9). Prepare the move against the original parse using
its declaration IDs. To move a namespace with exceptions, pass those
entities to `DeclIdentityMove::with_stays` (WP-6903). A stay can be a
single overload, such as `f(char)`. Read its definition-time candidates with
`definition_candidates_after_move`, or encode an individual target or
introducer with the plan. Compare the opaque keys to keys from the
revised parse using the same compiler, language and target configuration.
A namespace can merge into one that exists (WP-6917). Both can contain
the same using-declaration.
A preparation error reports a conflicting or ambiguous destination or
missing placement evidence. An accepted plan promises equal keys only for
an edited unit that parses, and does not say that it does. To inspect every selected specialization
whose placement owner stays behind without failing on the first one,
call `DeclIdentityMove::specializations_without_template` (WP-5390).

### Working directory (WP-2121)

`-working-directory <dir>` and `-working-directory=<dir>` (clang's; the
last one wins) name the directory relative paths open against, without
changing the process's current directory: kiln passes a `WorkDir` value
(`kiln_source::WorkDir`, `Args::work_dir`) along, as clang's
`FileSystemOptions::WorkingDir`. A relative `<dir>` is made absolute
(not canonicalized) against the process's current directory, once
(clang 19 and 22 join it a second time, so a relative one finds nothing
there: a deviation). The library entry's `FrontEndOptions::working_directory`
is the base the option resolves against ("Front-end library entry";
the command line wins). Without either, nothing is joined and the
executable behaves exactly as before: the operating system resolves
every relative path against the process's directory (byte-identical
output, diagnostics, dependency files, `-E` line markers, PCH records).

Opened against it (a relative path joined, the path as written kept for
every name): the main input and its existence check, a module-file
input's magic; `-I`, `-iquote`, `-isystem`, `-idirafter`, `-I=` under a
sysroot, `--embed-dir=` and every header-search query (`RealFs::in_dir`);
`-include` and `-imacros` (header search from `<built-in>`); `#include
"..."` relative to the includer; `#embed` and `__has_embed`;
`-fmodule-file=` (named and nameless), `-fprebuilt-module-path=`, a
header unit's key, the module cache path (`-fmodules-cache-path=`, made
absolute against it); `-include-pch` and the PCH probe of `-include`
(`<h>.pch`, `<h>.gch`); `-fsanitize-ignorelist=` and the coverage lists;
`-verify`'s `@file:line`; `@file` response files (library entry); the
source manager's loads (`SourceManager::set_work_dir`). Written in it:
`-o`, `-MF`, `-MJ`, `-ftime-trace=`, `-fconstexpr-report=`,
`-fconstexpr-profile=`, `--precompile` and the PCH's output,
`-fcrash-diagnostics-dir=`. `--sysroot`, `-isysroot` (header search
only), `-resource-dir`, `--llvm-dir=`, `--gcc-toolchain=` and
`--gcc-install-dir=` are joined before the toolchain is located, so the
toolchain's directories (and the system header names under them) are
absolute under the option. The external tools (assembler, `opt`, `llc`,
hod, the linker) run in it (`Command::dir`), so their relative arguments
resolve there too.

Kept as written: a buffer's name, `__FILE__`, `__builtin_FILE()`,
`std::source_location`, `#line` names, diagnostics' paths, `-E` line
markers, dependency-file entries (`#embed` resources as clang names
them), `-v`'s search list. The directory itself, wherever kiln records
the current directory: a PCH record's `cwd` and the snapshot identity's
`working directory` (spec/pch.md), the `-MJ` entry's `directory`,
`DW_AT_comp_dir` and the gcov files' directory, a prebuilt module's
dependency-file path, the include suggestion's base. Not joined: paths
taken from environment variables (`KILN_STATS_LOG`, `KILN_HOD`), and the
crash reproducer's script, which runs the command line (its
`-working-directory` included) from the process's directory.

`kiln-scan-deps` still changes the process's directory per database
entry (it is a process of its own).

## `-verify`

`-verify` is clang's `-cc1 -verify` (WP-143). The consumer, its
directive grammar, the matching rules and the report are spec/diag.md
§11. This section covers the options and the driver's part.

- **Options.** These follow clang's `ParseDiagnosticArgs`.
  - `-verify` adds the prefix `expected`.
  - `-verify=<p>[,<p>...]` adds each listed prefix. The option may be
    repeated, and the prefixes accumulate.
  - All prefixes are then validated, sorted and deduplicated. An
    invalid one gives `invalid value '<p>' in '-verify='` plus the note
    `-verify prefixes must start with a letter and contain only
    alphanumeric characters, hyphens, and underscores`, and turns
    verify off.
  - `-verify-ignore-unexpected` ignores unexpected diagnostics of every
    level. `=<levels>` (comma-separated `note`, `remark`, `warning`,
    `error`) ignores only those. Any other value gives
    `invalid value '<v>' in '-verify-ignore-unexpected='`. These errors
    come after the prefix errors.
  - `-Xclang <arg>` forwards `<arg>` to the same parser. A trailing
    `-Xclang` is `argument to '-Xclang' is missing`.
- **Run.**
  - Each input is parsed as for `-fsyntax-only`, with diagnostics going
    to a buffer instead of stderr.
  - The preprocessor's comment handler feeds every lexed comment to the
    verifier.
  - `@<file>:N` resolves `<file>` like a quoted include: an absolute
    path as is; otherwise relative to the directive's file, then the
    search directories in order, then relative to the working directory.
  - After the parse the verifier reports marker errors and checks the
    buffer.
  - Its report goes to stderr in the selected diagnostic format. In the
    text format it is followed by `N error[s] generated.`.
- **Jobs** (WP-1745). Every job verifies, as clang's `-cc1 -verify`.
  `-E` and `-M` check the preprocessor's diagnostics (Sema's never
  arise); the output is written when the report is clean. A codegen job
  (`-c`, `-S`, `-emit-llvm`, a link) checks the frontend's
  diagnostics, codegen's included, and writes its IR or object only when
  the unit had no error: expected errors leave no output and are still a
  success (exit 0), and a link then fails, as clang's linker finds no
  object. A codegen job replays an `-include-pch` header rather than
  restore its snapshot.
- **Exit status.** 1 if the report has any problem, else 0, whatever
  the matched diagnostics were. The error limit (`-ferror-limit`)
  still applies to the buffered diagnostics, as it does in clang;
  libc++ passes `-ferror-limit=0`.

## Code generation

`codegen_cmd::compile` runs when the action is `-c`, `-S`, `-emit-llvm`
or linking (no action option). The phase is:

| options | phase | output (default name) |
|---|---|---|
| `-S -emit-llvm` | textual IR, written by kiln | `<stem>.ll` |
| `-c -emit-llvm` | bitcode, through `llvm-as` | `<stem>.bc` |
| `-S` | assembly, through `llc` | `<stem>.s` |
| `-c` | object, through `llc -filetype=obj` | `<stem>.o` |
| none | objects in a temporary directory, then `clang++` links | `a.out` |

`-S` wins over `-c`, as in clang, and `-E` and `-fsyntax-only` win over
all three wherever they are written (clang's `getFinalPhase`; WP-1801),
the unclaimed `-c`/`-S` then `argument unused during compilation` (each
of them from clang 22; at `-fclang-compat=19`, each `-S` given with
`-c`). `<stem>` is the input's file stem in
the current directory (standard input is `-`). `-o -` is standard output.

- **Inputs.** A source (`.c .i .cc .cp .cpp .CPP .cxx .c++ .C .ii .cppm
  .ixx .h .hh .hpp .hxx .H .inc`, any input after `-x`, and `-`) is
  compiled; anything else is a linker input. A C source compiles in
  its language mode ("Language mode"): unmangled names, C keywords.
- **Frontend.** The preprocessor is built as for `-E`
  (`Job::build_preprocessor`), then `parse_preprocessed`, then
  `kiln_codegen::emit_with_diags` (spec/codegen.md) with the target's
  data layout, `source_filename` = the input path, and `!llvm.ident` =
  `kiln version <v>`. The warnings codegen returns (`-Watomic-alignment`)
  are emitted first, in order, under the usual policy (`-Werror` makes
  them errors, failing the job); then a `CodegenError` is reported at its
  location as an error (`cg_error`). The `-fconstexpr-report` is written for every job.
  With an error, nothing is written to the output and no further step of
  that input runs; other inputs still compile; the link does not run.
- **Tools.** Each tool is `<llvm>/bin/<tool>` (`opt`, `llc`, `llvm-as`,
  `clang++`), `<llvm>` being the installation "LLVM discovery" selects. A
  tool missing from it is `unable to execute command: Executable "<tool>"
  doesn't exist!`; with no installation found, the not-found error. The
  IR is piped to the tool's standard input (`-o <out> -`).
- **`llc`** gets `-O0` (default), `-O1` (`-O`, `-O1`, `-Og`), `-O2`
  (`-O2`, `-Os`, `-Oz`) or `-O3` (`-O3`, `-O4`, `-Ofast`), then
  `-relocation-model=static` with `-fno-pic`/`-fno-pie`, else
  `-relocation-model=pic` (clang's default PIE), then `-filetype=obj`
  unless `-S`, then `-function-sections` / `-data-sections`
  (`-ffunction-sections` / `-fdata-sections`) and `-mcpu=native`
  (`-march=native`, "Codegen flags").
- **IR optimization (WP-351, WP-370).** `llc` runs no IR pass that
  splits coroutines, and kiln emits unoptimized IR, so before the IR is
  written (`-S -emit-llvm`, `-c -emit-llvm`) or piped to `llc` it goes
  through `opt` (found like the other tools, `opt-19`):
  - at `-O1` and above, `-passes=default<O1|O2|O3|Os|Oz>` (`-O`/`-Og`
    give O1; `-O4`/`-Ofast` O3): clang's default pipeline, which runs
    CoroEarly, CoroSplit, CoroElide and CoroCleanup in their standard
    positions, so a coroutine whose frame does not escape its caller is
    allocated on the caller's stack (`coro_elide_at_o2` in
    `crates/kiln_driver/tests/codegen.rs`: no `operator new` call and no
    `llvm.coro.*` call left, as clang 19 `-O2`). Codegen drops the
    `noinline optnone` pair at these levels (spec/codegen.md §7p);
  - at `-O0`, only when the IR declares an `llvm.coro.*` intrinsic (a
    coroutine's `presplitcoroutine` body or a lone
    `__builtin_coro_noop`; clang's `CoroConditionalWrapper` test
    `coro::declaresAnyIntrinsic`),
    `-passes=coro-early,cgscc(coro-split),coro-cleanup,globaldce` (the
    coroutine part of clang 19's O0 pipeline); any other `-O0` module
    takes the unchanged `llc`-only path;
    this scan and the `always_inline` one below read only the IR before
    its first top-level `!` line (`code_part`, WP-817): the metadata
    section, half or more of a `-g` module, holds no attribute group or
    function. Since WP-1559 the driver reads these facts from the module
    before printing it (`IrFacts::of_module`, `kiln_llvm` `query.rs`),
    answering exactly as the text scan does ("In-process back end", the
    `opt` predicate);
  - at `-O0`, when the IR defines an `always_inline` function (an
    `attributes #N` line holds `alwaysinline`; `needs_always_inline`;
    WP-389), `-passes=default<O0>`: clang 19's whole O0 module pipeline
    (`buildO0DefaultPipeline`), i.e. `AlwaysInlinerPass` without
    lifetime markers (`-passes=always-inline` alone would insert them)
    followed by the coroutine lowering above when needed. clang runs it
    before `-emit-llvm` writes the module, so `-S -emit-llvm` gets every
    call to such a function inlined and a discardable one deleted
    (spec/codegen.md §6 "Always-inliner").

  The pass run writes bitcode, which a second `opt -discard-value-names
  -S` reads back so the local value names the passes made are dropped,
  as in clang's release pipeline (`opt` refuses `-discard-value-names`
  for textual input). For an object (`-c`, or the objects of a link)
  the second run is skipped and `llc` reads the bitcode directly
  (WP-397): value names do not reach an object, it saves a process and
  a text round trip (about half the `-O0` always-inliner's cost,
  spec/codegen.md §6 "Always-inliner"), and the bitcode's preserved
  use-list order makes `llc`'s output match clang's in-process codegen.
  `-S -emit-llvm`, `-c -emit-llvm` and `-S` keep both runs. `-disable-llvm-passes` (a cc1 option, usually
  spelled `-Xclang -disable-llvm-passes`) skips both runs, so
  `-emit-llvm` writes the frontend's IR (pre-split coroutines). `-v`
  prints the `opt` commands before the `llc` one. `-###` prints them
  after the frontend step at `-O1` and above (WP-783:
  `-passes=default<ON>`, then the `-discard-value-names -S` run unless
  the output is an object), exactly as `-v` shows them; at `-O0` the
  runs depend on what the generated IR declares and are not shown. An
  `opt` failure is a driver error like `llc`'s. Cost (WP-351, aarch64, LLVM 19, `-O0`): on
  libc++'s `end.to.end/generator.pass.cpp` (4.8k lines of IR) `opt`
  takes 0.02 s and 62 MB RSS, against 2.9 s for the whole debug-build
  `kiln++ -c`; `go.pass.cpp` 0.01 s.

  Lifetime markers (WP-462): LLVM 22 dropped the size operand of
  `llvm.lifetime.start`/`.end` (LLVM 21's verifier still requires it).
  At `-fclang-compat=22` with an LLVM 22+ backend codegen emits the new
  `(ptr captures(none))` form itself; with an older backend it emits the
  sized form (LLVM 19's `(i64 immarg, ptr nocapture)`, LLVM 21's
  `(i64 immarg, ptr captures(none))`), which that backend's `opt` and
  `llc` verify. **The IR kiln writes is the IR of its backend** (WP-783):
  `-S -emit-llvm` writes the same module the `-c` path hands to `llc`,
  in the spelling the selected LLVM's ("LLVM discovery") `opt`, `llc`
  and `llvm-as` read, whatever the `-fclang-compat`. (Before WP-783 the
  `-S -emit-llvm` text at `-fclang-compat=22` was rewritten to LLVM 22's
  sizeless markers even for an LLVM 19 or 21 backend, which those tools
  then rejected: `expected ')' at end of argument list`.) So the text
  equals clang 22's only with an LLVM 22 backend, the pairing the test
  harness uses (spec/harness.md "Oracle toolchain").
- **Link.** `clang++` with `--target=<triple>` (only if given),
  `--sysroot=`, `--gcc-toolchain=`, `--gcc-install-dir=` (as given, else
  the installation of the command's program or of `KILN_DEFAULT_GCC`, see
  "GCC installation"), the `-O` flag, `-pthread`, `-stdlib=`,
  `-fexperimental-library` (if given), then the objects,
  linker inputs and link options in command-line order, then
  `-o <out>` (default `a.out`). The temporary objects are removed
  afterwards (by their directory's explicit path).
- **`-###`** prints, to standard error, the `--version` block, then one
  line per step. With `-E` or `-M` each input's step is
  ` (in-process) preprocessor "<input>" -> "<out>"` (`<out>`: the `-MF`
  file for `-M`, else `-o`, else `-`); with `-fsyntax-only` it is
  ` (in-process) frontend "<input>" -fsyntax-only` (WP-1745). For a codegen
  action, one line per step (at `-O1` and above the `opt` runs follow the frontend
  step, "IR optimization"). An external step is clang's format: a leading space, then
  every argument quoted (`"`, `\` and `$` escaped). The frontend step is
  ` (in-process) frontend "<input>" -> "<out>"`, where `<out>` is `|` when
  the IR is piped to the next step. Nothing runs; the exit status is 0.
- **`-v`** prints the `--version` block and each external command before
  running it, quoted only where needed (`llvm::sys::printArg`). When
  linking, `clang++` also gets `-v` (first), so its own `-v` output —
  its banner and the linker's command line — follows: build systems read
  the implicit link directories and libraries from it (CMake's compiler
  ABI probe; WP-667).
- **Unused inputs.** In a compile-only phase, linker inputs and link
  options are unused, warned in command-line order with clang's wording
  (`-Wunused-command-line-argument`): `<x>: 'linker' input unused` for
  linker inputs, `-l`, `-Wl,`, `-Xlinker <arg>`, `-rpath <dir>`, `-z <arg>` and `-r`; `argument unused during compilation:
  '<o>'` for `-L`, `-fuse-ld=`, `-shared`, `-rdynamic`, `-pie`, `-no-pie`,
  `-u <sym>`, `-T <script>`, `-nostartfiles`, `-nolibc`, `-static-pie`,
  `-static-libgcc`, `-static-libstdc++`, `-shared-libgcc`.
  `-static`, `-nostdlib`, `-nodefaultlibs` and `-nostdlib++` are silent, as in clang
  (WP-1453). Under `-E` and `-fsyntax-only` kiln warns about none of the
  link options, unlike clang (which warns as for `-c`). `-Qunused-arguments`
  (anywhere on the command line) silences all of them, as in clang
  (doctest's CMake build passes it; WP-683); `--start-no-unused-arguments`
  ... `--end-no-unused-arguments` silences the ones between them (CMake
  passes it around its link flags when the compiler is clang; WP-1633).
- **Errors.** `-o` with several sources in a compile-only phase is an
  error, as is `-emit-llvm` when linking. A tool that is missing, cannot
  start, fails or is killed is a driver error (below); the exit status is
  then 1.

Debug information (`-g` and its levels, `-gdwarf-N`) is
implemented; see "Debug information flags" (WP-814).

## Modules

C++20 modules are enabled for `-fsyntax-only` and code generation from
`-std=c++20` on; `-E` and `-M*` print module and import directives as text
(spec/modules.md §2). An imported module comes either from its interface
source, built in-process (part A), or from a kiln module file written by
an earlier compile (spec/modules.md §11; WP-917). A module (or partition
`M:P`) is looked up in this order:

1. `-fmodule-file=<name>=<path>` (repeatable; the first one naming the
   module wins). The path is used as given (relative to the working
   directory) and may name a module file or a module source; which one is
   decided by the file's first bytes, not its extension.
2. `-fprebuilt-module-path=<dir>` (repeatable, in order): `<dir>/<name>.pcm`,
   then the sources `<dir>/<name>.cppm`, `.ixx`, `.cpp`; a partition `M:P`
   as `<dir>/M-P.*`.
3. A module that an imported module file itself imported, at the path that
   file recorded.
4. `std` and `std.compat` only: `<dir>/std.cppm` / `std.compat.cppm`
   when that file exists (`ModuleOptions::std_dir`), where `<dir>` is
   `Toolchain::libcxx_module_dir` (`crates/kiln_driver/src/toolchain.rs:486`):
   the share directory beside the libc++ headers. Its base is the first of
   `<llvm>/bin/../include`, `<sysroot>/usr/local/include` and
   `<sysroot>/usr/include` that holds `c++/v1` (the libc++ header base of
   `-stdlib=libc++`, "Toolchain"); `<base>/c++/v1` is canonicalized
   (symlinks resolved), and three levels above it is `<prefix>`. When
   `<prefix>/share/libc++/v1` is a directory it is `<dir>`; otherwise (no
   libc++ headers, or no share directory there) `<dir>` is
   `<llvm>/share/libc++/v1`, `<llvm>` the toolchain's LLVM directory ("LLVM
   discovery"), or `/usr/share/libc++/v1` without one. The lookup is the
   same whatever `-stdlib=` says (clang 19's and 22's libc++ have the
   same layout). The module file comes from the module cache ("Module
   cache"), which builds it from that source on a miss.

A module not found is `fatal error: module 'M' not found` at the module
name. Header units (`import "h";`, `import <h>;`) are found like
`#include` and need no flag.

Module files are clang's driver interface with kiln's own file format
(spec/modules.md §11.3; kiln never reads or writes clang's, and says so):

- `--precompile <unit> [-o <out>]` writes the module file of a module
  interface or partition unit (default `<stem>.pcm` in the working
  directory) and nothing else. `-x c++-module` or a `.cppm`/`.ixx`
  extension marks an input as C++ (the unit's `export module` line, not
  the extension, makes it a module unit); any other unit is `error: --precompile requires a module interface or
  partition unit`.
- `-fmodule-output[=<path>]` with `-c` (or a link) also writes the module
  file of each module interface input: at `<path>`, else next to the
  object (`-o x/m.o` -> `x/m.pcm`), else `<stem>.pcm`. On an input that is
  not an interface unit it is unused (`warning: argument unused during
  compilation: '-fmodule-output'`). The module file is the one
  `--precompile` writes, byte for byte.
- A module file is a compile input: `-c m.pcm` compiles the interface unit
  it holds, so `--precompile` then `-c` gives the object one `-c` gives.
- `-fmodule-file=<path>` (no name) is clang's deprecated form: the module
  file's own module name is read from it, with clang's warning
  `the form '-fmodule-file=<BMI-path>' is deprecated ...
  [-Weager-load-cxx-named-modules]`. A source there is an error.
- A module file records the configuration it was built with (standard,
  target, language and codegen options that change meaning; spec/modules.md
  §11.4). Importing it into a compile that differs is one `error: module
  file 'm.pcm' was built with '-std=c++20' but the current compilation uses
  '-std=c++23'` per differing option, then `fatal error: module file
  'm.pcm' cannot be loaded due to a configuration mismatch with the
  current compilation`. A missing, foreign (clang), wrong-module, or
  damaged module file is a fatal error naming it; never a crash.

To link a program, every module unit whose non-inline definitions are used
is also compiled as an input (or separately with `-c`, from its source or
its module file): `kiln++ -std=c++20 -fmodule-file=m=m.cppm m.cppm
main.cpp`, or in two steps `kiln++ -std=c++20 -c m.cppm -fmodule-output -o
m.o && kiln++ -std=c++20 -fmodule-file=m=m.pcm main.cpp m.o`. An importer
emits only declarations for the non-inline functions and variables of the
units it imports. `-fmodule-header[=user|system]` and `-x
c++-user-header`, `-x c++-system-header` and `-x c++-header-unit-header`
write a header unit's module file (`-o`, else `<stem>.pcm`), which
`-fmodule-file=<path>` imports (spec/modules.md §11.6, also for the
other inputs of `-fmodule-header`: a source is preprocessed); without one, an
imported header unit is built from its source. `-E` and `-M` print a
header-unit import as `import "<path as found>";` and list its files,
and skip a module file input with `<file>: previously preprocessed input`
(spec/modules.md §2). `-fmodules-reduced-bmi` is accepted and ignored
("Codegen flags").

### Module cache (WP-984)

`std` and `std.compat` found by step 4 above are imported from module
files in a per-user cache, built there on first use (spec/modules.md
§11.12 has the design):

- **Location.** `-fmodules-cache-path=<dir>` (made absolute), else
  `$XDG_CACHE_HOME/kiln/modules` when `XDG_CACHE_HOME` is an absolute
  path (the XDG rule: a relative one is ignored), else `$HOME/.cache/kiln/modules`. An entry is
  `<root>/<key>/<name>.pcm` plus `<name>.stamp`, where `<key>` is 32 hex
  digits (spec/modules.md §11.12 "Key").
- **Turning it off.** `-fno-kiln-module-cache` (`-fkiln-module-cache`
  turns it back on; the last one wins) or an empty
  `-fmodules-cache-path=`. Without a home directory there is no cache.
  The cache is also off for `kiln-scan-deps`, which imports nothing. A
  kiln-specific flag, not clang's `-fno-implicit-module-maps` family,
  because clang has no equivalent: clang never builds `std` implicitly.
  `-fmodules-cache-path=` is clang's spelling for the Clang-modules
  cache, which kiln reuses for the one cache it has.
- **Precedence.** Only step 4 consults the cache: `-fmodule-file=std=`
  or a `std.pcm` / `std.cppm` in a `-fprebuilt-module-path` wins, as
  without it.
- **Failure is never an error.** A cache directory that cannot be
  created, a module that fails to build there, or a stamp that cannot be
  written falls back to building the module from its source in-process
  (part A), which reports the module's own errors as before. Under `-v`
  each case prints one line on standard error
  (`kiln++: module cache: cannot create '<dir>': <reason>; building 'std'
  from its source`), as do a miss (`building 'std' into '<pcm>'`) and a
  hit (`using '<pcm>' for 'std'`, said once the module file was read). An
  entry that is found and cannot be read prints the reason and `building
  'std' from its source`, never `using`, and is built again
  (spec/modules.md §11.12).
- **Concurrency.** A hit takes no lock. Racing compiles on a miss take
  the entry's `<name>.lock` (an advisory lock the kernel releases when
  its holder dies); one builds and publishes, the others wait and use
  its module file. Every one of them succeeds, the entry ends as one
  `<name>.pcm` and one `<name>.stamp` (no temporary or lock file), and a
  killed compile leaves nothing the next one does not clear. A waiter
  gives up after 120 s (`KILN_MODULE_CACHE_WAIT_MS`) and builds the
  module from its source; `-v` says `waiting for another compile building
  'std'` and, then, `gave up waiting for '<lock>'; building 'std' from
  its source`, or `cannot lock '<lock>': <reason>; ...` (spec/modules.md
  §11.12 "Concurrency", WP-1074).
- **Dependency output.** An importer's `-MD`/`-MMD` rule lists the
  entry's module file (absolute), the same on a hit and a miss, and
  under `-MD` the entry's stamped input spellings ("Dependency output",
  WP-1051).
- **Pruning** (WP-1050), as clang prunes its module cache. Every
  configuration, and every rebuilt kiln, has its own entry of about
  9 MiB. A compile using the cache checks `<root>/modules.timestamp`
  after its first lookup: created when missing, else, once older than
  the interval, updated, and every other entry unused for longer than
  prune-after is removed (spec/modules.md §11.12 "Pruning" has the
  rules, and how they differ from clang's).

  | flag | default | meaning |
  |---|---|---|
  | `-fmodules-prune-interval=<seconds>` | 604800 (7 days) | at most how often the cache is pruned; 0 never |
  | `-fmodules-prune-after=<seconds>` | 2678400 (31 days) | an entry unused this long is removed; 0 never |

  The values are clang's `unsigned` (decimal, `0x` hex, `0` octal, at
  most 4294967295); anything else is clang's `invalid integral value
  '<v>' in '<arg>'`. An entry's last use is the newest modification time
  of its files; a hit sets its stamp's to now when it is a day old or
  older (never the module file's, which dependency files list), where
  clang reads access times. An entry whose lock another compile holds is
  kept, as is anything in the root that is not an entry directory (32 hex
  digits), and links are not followed. Removal failures are silent;
  under `-v` the cache says `pruning '<root>'`, `removed unused
  '<entry>'` and `cannot remove '<path>': <reason>`. Removing the cache
  by hand (`rm -r ~/.cache/kiln/modules`) is always safe when no compile
  runs.
- `-print-file-name=libc++.modules.json` prints libc++'s module
  manifest for the libc++ that `-stdlib=libc++` selects
  (`<prefix>/lib/<triple>/` then `<prefix>/lib/`, where
  `<prefix>/include/c++/v1` holds the headers), so CMake's
  `CXX_MODULE_STD` finds `std.cppm` through its relative `source-path`
  (spec/modules.md §11.12 "CMake").

## Dependency scanning

`kiln-scan-deps` (WP-982; design, output and deviations in
spec/modules.md §11.9) is clang-scan-deps for CMake and other build
tools: `kiln-scan-deps [options] -- <compiler> <compile flags>` runs
kiln's preprocessor on the one compile after `--` and prints its module
dependencies; `kiln-scan-deps [options] -compilation-database <cdb.json>`
scans every entry of a compilation database (WP-1148). It is the `kiln`
binary under another name ("Driver modes"); `clang-scan-deps-22`,
`clang-scan-deps-19` (clang 19's wording and full-format shape) and
`clang-scan-deps` are the same links,
installed beside `kiln++` so CMake finds it without configuration;
`-DCMAKE_CXX_COMPILER_CLANG_SCAN_DEPS=<prefix>/bin/kiln-scan-deps`
names it explicitly. Each command's compiler name sets its driver mode and
any versioned clang `-fclang-compat` (WP-4725); under a versioned scanner
alias `[<triple>-]clang-scan-deps-NN` with a supported `NN` (WP-4729),
entries with unversioned compilers and no explicit `-fclang-compat=` use
compat `NN`, while versioned clang compilers and explicit
`-fclang-compat=` flags keep their own level (unsupported scanner majors
keep `22`). Its flags are kiln's.

| option | effect |
|---|---|
| `-format=p1689` (`--format`, `-format p1689`) | P1689r5 JSON, as clang-scan-deps 22 |
| `-format=make` (the default) | the make rule `<obj>: <src> <headers>` |
| `-o <file>` | write the output to `<file>` instead of stdout |
| `-MT`/`-MD`/`-MF`/`-MMD`/`-MQ` in the command | the dependency file of the scanned files, after a clean scan ("Dependency output") |
| `-j <n>`, `-mode <m>`, `-resource-dir-recipe <r>`, `-optimize-args[=...]`, `-eager-load-pcm`, `-reuse-filemanager`, `-skip-excluded-pp-ranges`, `-brief-result`, `-round-trip-args` | accepted and ignored (clang-scan-deps tuning; one input is one scan) |
| `-compilation-database <f>` (`--compilation-database`, `-compilation-database=<f>`) | scan each entry of the JSON compilation database `<f>` (`directory`, `file`, `command` or `arguments`, `output`), in `directory`, as clang does; exclusive with `--` (WP-1148) |
| `-format=experimental-full` | clang's build-system JSON (`modules`, `translation-units` with `commands`), in the 22 or (as `clang-scan-deps-19`) the 19 shape (WP-1148) |
| `-help`, `--help` | the option summary, exit 0 |
| anything else | `<prog>: Unknown command line argument '<a>'.  Try: '<prog> --help'`, exit 1 |

Exit status 0 after a clean scan, 1 otherwise (diagnostics under
`Diagnostics while scanning dependencies for '<src>':`, the empty
document on stdout). Warnings are not printed.

## Precompiled headers (WP-1023)

kiln accepts clang's precompiled-header (PCH) driver interface, so build
systems that precompile headers work unchanged. The main one is CMake's
`target_precompile_headers`, which uses `Compiler/Clang.cmake`'s flags.
This section is the command-line surface and the record's validation
diagnostics. What a PCH holds (the record, the section block and the
snapshot), what a producer writes and what a consumer restores or
replays are in spec/pch.md.

### Flags

- **Producing a PCH.** These are the producers:
  - `-x c++-header <h>`, `-x c-header <h>`, or a header by extension
    (`.h` in C++ mode, `.hh`, `.hpp`, `.hxx`, `.H`), with `-c`, `-S` or no
    action;
  - any input with `-emit-pch`. This is a cc1 option, also accepted as
    `-Xclang -emit-pch`; CMake spells it that way, with input
    `cmake_pch.hxx.cxx` and `-x c++-header`.

  The header is checked exactly as `-fsyntax-only` checks it. Any error
  means no PCH is written and the exit status is 1. Where the PCH goes:
  - with `-o`, at that path, unless a link follows (non-header inputs on
    the same line);
  - otherwise `<input>.pch` for a header (clang's name);
  - otherwise, for `-emit-pch` on a non-header, the object's default name.

  `-o` with more than one output is clang's `cannot specify -o when
  generating multiple output files`. `-fsyntax-only`, `-E` and `-M`/`-MM`
  treat a header as an ordinary input, and produce nothing. A header is
  its own main file, so `#pragma once` in it gets no warning. A C header
  (`-x c-header`, or `.h` under `kiln`) is built like a C++ one, and a C
  consumer (`-x c`) takes it by `-include-pch` or by the `-include`
  probe. Its PCH carries a snapshot like a C++ one (spec/pch.md).
- **`-include-pch <file>`.** This is separate-only, as in clang:
  `-include-pchX` is `-include` with the value `-pchX`. It is also
  accepted as `-Xclang -include-pch -Xclang <file>`. The last driver
  one wins, but an `-Xclang` one wins over every driver one, before or
  after it, since clang appends the `-Xclang` options to its frontend's
  command line (WP-1153; the last `-Xclang` one among several). The
  record is validated (see Diagnostics); its snapshot is then restored,
  or its header processed as if `-include`d ([Replay](#replay);
  spec/pch.md "Consumer").
- **`--include <h>`, `--include<h>` and `--include=<h>`** are clang's
  spellings of `-include <h>` (clang 19 and 22; WP-1153). `--include` is
  joined or separate, so `--include-pch p.pch` is `--include` with the
  value `-pch` and `p.pch` an input, as in clang; `--include=` is
  `=`-joined, so `--include=` alone includes the empty name. They are
  probed for a PCH (below), and its warning spells them as clang renders
  them: `'--include foo.h'` (for both the separate and the joined form)
  or `'--include=foo.h'`. clang's longer options `--include-directory`,
  `--include-directory-after`, `--include-prefix`,
  `--include-with-prefix[-after|-before]` (each also `=`-joined) and
  `--include-barrier` are not `--include`; kiln does not accept them
  yet (unknown argument).
- **`-Xclang -include -Xclang <h>`** is `-include <h>`, which CMake uses.
  It is not probed for a PCH (below): clang passes it to its frontend as
  is.
- **`-include <h>` finds a PCH (WP-1037).** This is clang's driver
  (Clang.cpp `AddPreprocessingOptions`; clang 19 and 22 agree). Each of
  the driver's own `-include`s (joined or separate; not `-Xclang`, not
  `-Wp,`) is probed in every job that preprocesses: one per source or
  header input, not for `.i`/`.ii`, objects or module files. `<h>` is
  taken as spelled, relative to the working directory; the include path
  is not searched (`-I inc -include q.h` does not see `inc/q.h.pch`).
  1. `<h>.pch`, if that path exists. Nothing else is checked here: a
     file that is not a PCH is the consumer's error (`fatal error: file
     'foo.h.pch' is not a valid ...`), a directory is searched as below.
  2. Otherwise `<h>.gch`, GCC's name, if it is a PCH: a file that starts
     with kiln's or clang's PCH magic, or a directory with such a file in
     it. A `.gch` that is neither is ignored with `warning: precompiled
     header 'foo.h.gch' was ignored because it is not a clang PCH file
     [-Wignored-gch]` (`precompiled header directory 'foo.h.gch' was
     ignored because it contains no clang PCH files` for a directory).

  Only the first such `-include` (the first on the command line, whether
  or not it found one) becomes `-include-pch <h>.pch` (or `.gch`), in
  its place. A later one that finds a PCH stays an `-include`, with
  `warning: precompiled header 'bar.h.pch' was ignored because '-include
  bar.h' is not first '-include'` (no group: only `-w` silences it).
  Every warning repeats once per job, as clang's do; `-Werror` makes
  them errors and the compile stops. The rewritten `-include` is gone in
  any case, and the last `-include-pch` wins: an explicit one after it,
  or any `-Xclang -include-pch` (clang's frontend sees those after the
  driver's options), replaces it; an explicit one before it is replaced.
  The probe's warnings come either way (`-Xclang -include-pch x.pch
  -include bar.h -include foo.h` still warns about `foo.h.pch`).
- **`-include-pch <dir>`** uses the first file in `<dir>` that is a kiln
  PCH whose language options, target and macros match the compile (the
  checks of Diagnostics steps 1-4, silently; with `-fno-validate-pch` the
  first readable record), and one of another build of kiln only when no
  PCH of this build does. clang takes the directory's order; kiln takes
  file names in sorted order, so the choice is reproducible. With none:
  `error: no suitable precompiled header file found in directory
  '<dir>'`.
- **`-fno-validate-pch`** (cc1; `-Xclang`) skips validation.
- **`-Winvalid-pch`** is accepted and is a known warning group. In clang
  it is an empty group: no diagnostic belongs to it. Every PCH problem
  is an error whatever `-W` options are given, as in clang.
- **`-fkiln-pch-image[=write|check|load]`, `-fno-kiln-pch-image`** are
  accepted and ignored (WP-1397): they selected kiln 1.1's
  declaration-image PCH, which the snapshot replaced. The first warns
  once per invocation, `warning: '-fkiln-pch-image' is ignored: the
  precompiled header snapshot replaced it [-Woption-ignored]`; the second
  is silent; the last one wins, and any other value is still `invalid
  value '<v>' in '-fkiln-pch-image=<v>'` (spec/pch.md "Options").
- **`-f[no-]kiln-pch-snapshot[=write|load|check]`** and
  **`-fkiln-pch-validate=mtime|content`** select whether a PCH carries a
  snapshot, whether a consumer restores it, and how its files are
  checked (spec/pch.md "Options").
- **Accepted, no effect:**
  - `-f[no-]pch-instantiate-templates`: instantiation happens on replay
    in any case.
  - `-f[no-]pch-codegen` and `-f[no-]pch-debuginfo`: there is no PCH
    object to share code or debug info from.
  - `-f[no-]pch-validate-input-files-content`: kiln always compares
    content, never mtime.
- **The longest option wins.** When an argument could be read as more
  than one option, the longest spelling is taken, as in clang's option
  table. So `-include-pch` is not `-include` with `-pch`, `-isystem` is not
  `-I` with `system`, `-cxx-isystem` is not `-c…`, `-target-feature` is
  not `-target` with `-feature`, and `-MT`/`-MQ` are not `-M`. `args.rs`
  `longest_option_wins` tests each such collision.

### Format

The record (`KILNPCH 2`) and its section block are specified in
spec/pch.md "File layout". The diagnostics below are those of the
record's own checks.

### Diagnostics

The consumer validates in clang's order and with clang's wording, at the
`-fclang-compat` level's version (19 says "PCH file" and "AST file"; 22
says "precompiled file"):

1. **Unreadable record.**
   - A missing file: `fatal error: PCH file 'p.pch' not found: module file
     not found`.
   - Not a PCH: `fatal error: file 'p.pch' is not a valid precompiled PCH
     file: file doesn't start with AST file magic`.
   - A clang PCH (`CPCH`): `fatal error: file 'p.pch' is a precompiled
     header built by clang; kiln reads only its own precompiled headers`.
   - A corrupt record: `fatal error: malformed or corrupted AST file:
     '<why> in kiln PCH record 'p.pch''`.
2. **Clang level, then language options.** A PCH built at another
   `-fclang-compat` level is `error: PCH file built from a different
   branch (<theirs>) than the compiler (<ours>)`. Another build of kiln is
   no error: the header is processed again, with a warning (spec/pch.md
   "Consumer"). For the first option that differs: `error: C++20
   was enabled in PCH file but is currently disabled` (a bool), or
   `error: OptimizationLevel differs in precompiled file 'p.pch' vs.
   current file` (a value). In clang 19, `-O` shows up as
   `__OPTIMIZE__ predefined macro`.
3. **Target.** `error: PCH file was compiled for the target '<a>' but the
   current translation unit is being compiled for target '<b>'`.
4. **Macros.** The consumer's `-D`/`-U` are checked against the
   producer's with clang's `checkPreprocessorOptions`, and the first
   mismatch is reported:
   - `error: definition of macro 'X' differs between the precompiled
     header ('1') and the command line ('2')`;
   - `error: macro 'X' was defined in the precompiled header but undef'd
     on the command line`.

   A macro that one side defines and the other never mentions is
   accepted, as in clang.
5. **Files.** Any error in steps 2–4 stops the compile before this step.
   Every non-system file is then compared with its recorded size and
   hash, and the first one that changed is fatal:
   - `fatal error: file '/abs/h.hpp' has been modified since the
     precompiled header 'p.pch' was built: size changed (was 41, now 47)`,
     or `content changed`;
   - with `note: please rebuild precompiled header 'p.pch'`.

   A deleted file is `fatal error: malformed or corrupted AST file:
   'could not find file '/abs/h.hpp' referenced by AST file 'p.pch''`.

   System files are not checked, as in clang. This includes CMake's
   prefix header, because `cmake_pch.hxx` says `#pragma clang
   system_header`.

### Replay

A valid PCH whose snapshot is not restored (spec/pch.md "Consumer")
makes the compile behave like:

```
<consumer args> -include <producer's -include>... -include <producer's
main> -include <consumer's -include>...
```

A consumer `-include` that the producer already had is dropped. Without
this, CMake's `-include-pch p.pch -include cmake_pch.hxx` would enter its
unguarded `cmake_pch.hxx` twice. A relative path is resolved against the
producer's working directory when the consumer's is different. `-E` and
`-M*` replay the producer's main and the consumer's includes without
validating.

**`-E` and `-M*` with a PCH that cannot be read** (WP-1153) go on
without it, as clang's `-E` does: it reads only the header's name from
the PCH (`ASTReader::getOriginalSourceFile`). Each preprocessing job
reports `error: unable to read PCH file p.pch: 'No such file or
directory'` (a missing or unreadable file) or `error: input is not a PCH
file: 'p.pch'` (no PCH magic), with neither of the compile's fatal
errors, then writes its text (or `-M` rule) without the header; the
exit status is 1, and `-o` is not written, as for any error. The other
read errors (a newer or older record, a corrupt one, a clang PCH) are
reported as the compile reports them, with the same result; a fatal one
drops the job's later diagnostics. A directory with no acceptable PCH
stops before preprocessing, as in clang. Test:
`crates/kiln_driver/tests/pch.rs` (`include_probes_for_pch`, compared
with clang++-19, and `preprocess_unreadable_pch`).

**Dependency files.** As in clang, the producer's depfile lists the
producer input and every file it read. The consumer's depfile lists the
PCH's inputs first and then its own files. `-MMD` drops the system files
from both.

### Snapshot, producer and consumer

spec/pch.md: the snapshot section and its versioning, the identity, the
lookup-tolerant search path, the producer's passes and refusals, the
consumer's probe order, restore and fallbacks, the header's diagnostics,
and the deviations from clang's PCH.

## Dependency output

This is clang's `DependencyCollector` and `DependencyFileGenerator`.

- `-M`/`-MM` print the rule instead of the text and imply `-w`. Their
  output goes to `-MF`, else `-o`, else standard output.
- `-MD`/`-MMD` run the action normally (`-E`, `-fsyntax-only`, `-S`,
  `-c`, or compiling for a link) and write the rule of each source input
  as a side effect to `-MF` (`-` is standard output), else to `-o` with
  the extension replaced by `.d` (`-o x/y.o` -> `x/y.d`), else to
  `<input stem>.d` in the working directory. Linking several sources
  writes one rule per input: `<stem>.d` each without `-o`; with `-o`
  every input's rule goes to `<output>.d` and the last one stays
  (clang's naming, `getDependencyFileName`).
- `-MM`/`-MMD` leave out system headers.
- Files are listed in first-seen order:
  - the main file;
  - every entered header;
  - every header an `#include` found but skipped (`#pragma once`,
    `#import`, the guard optimization; clang's `FileSkipped`);
  - every header found by `__has_include`;
  - every `#embed` resource.
  A header is listed by the path the lookup found it by
  (`ResolvedInclude::path`, spec/pp.md "Header search"), once per
  distinct path: a file reached as `real/x.h`, `lnk/x.h` (a symlinked
  directory) and `sub/../real/x.h` is listed three times, even though it
  is entered once and `__FILE__` names it `real/x.h` (WP-820).
  `<built-in>`, `<command line>` and `<stdin>` are left out. Leading
  dot-slash prefixes (including repeated slashes after the dot) are
  stripped. Interior components and separators are kept (WP-4125).
- Module files (WP-1051), as clang 22 lists them:
  - Nothing an import reads is listed from inside its module file: no
    header of its global module fragment, no file of a capsule replay
    (§11.8), whatever kind of module file it is (spec/modules.md).
    The TU's own `#include`s are listed as usual.
  - With `-fmodule-file-deps` (clang `IncludeModuleFiles`) every module
    file an import reads, the named module's and transitively the ones
    it imports, is listed after the files seen so far, in import order.
    An `-fmodule-file=<name>=<path>` file is listed as spelled (`./`
    kept), a `-fprebuilt-module-path` one joined onto the working
    directory (absolute, `./` kept), as clang's
    `getPrebuiltModuleFileName`. `-MM`/`-MMD` keep them; `-MP` gives them
    phony rules. It is on by default for `--precompile` (the clang
    driver passes `-module-file-deps` then); `-fno-module-file-deps`
    turns it off.
  - A nameless `-fmodule-file=<path>` is listed first, as spelled,
    whether or not it is imported and whatever the switches (clang's
    `ExtraDeps`); then an `-include-pch` file's inputs, then the main
    file.
  - `import std;` / `import std.compat;` from the module cache ("Module
    cache") list the entry's module file (absolute) unless
    `-fno-module-file-deps`, so a rebuilt entry recompiles the importer.
    Under `-M`/`-MD` the entry's stamped inputs (`std.cppm`, then every
    libc++ header the build read) follow as system files, so a libc++
    edited in place does too. Both come from the stamp, so the rule is
    byte-identical on a hit and a miss, and with either kind of module
    file. clang has no cache: with `-fmodule-file=std=std.pcm` it lists
    `hello.o: hello.cpp` (or `hello.cpp std.pcm` with
    `-fmodule-file-deps`).
  - Without the cache (off, or fallen back to part A) `std` is built from
    its source in-process and its files are listed as for any header.
  - Shapes checked against clang 19 and 22 (kiln_driver tests
    `depfiles` `module_imports_list_module_files_as_clang_does`,
    `module_cache` `depfile_same_on_miss_and_hit`):
    `-MMD -fmodule-file=m=m.pcm`: `u.o: u.cpp user.h`; with
    `-fmodule-file-deps -MP`: `u.o: u.cpp user.h m.pcm`, `user.h:`,
    `m.pcm:`; `--precompile m2.cppm -o m2.pcm -fmodule-file=b=b.pcm
    -MMD`: `m2.pcm: m2.cppm mhdr.h b.pcm`; `-fmodule-file=m.pcm`:
    `u.o: m.pcm u.cpp user.h`.
  - Deviations: clang lists a module file's imports before it (`b.pcm
    m.pcm`), kiln in the order it reads them (`m.pcm b.pcm`). clang 19
    lists module files under `-c m.cppm` by default; kiln follows
    clang 22, which does not.
- The target is `-MT` (verbatim) or `-MQ` (Make-quoted), in order. Without
  either it is the `-o` value (for `-MD`/`-MMD`, whatever the action) or
  `<input stem>.o`, Make-quoted.
- Lines wrap at 75 columns with ` \`. `-MP` adds a phony target for every
  dependency except the main file.
- With `-E`, dependency files are written only when there were no
  errors. With the other actions the rule is written once the
  preprocessor reached the end of the input, whatever errors Sema or
  code generation report (clang and GCC keep the file); after a fatal
  error the preprocessor lexes on to the end, its diagnostics dropped,
  so the list is complete. An `#include` whose file is not found writes
  no file (clang's `SeenMissingHeader`).
- `-MG` (WP-596, WP-920): under `-M`/`-MM`, an `#include` whose file is
  not found is no error; the header is listed as spelled (a generated
  file the build will make) and preprocessing goes on without it, as
  clang's. Without `-M` or `-MM` it is the driver error `option '-MG'
  requires '-M' or '-MM'` (`drv_mg_requires_m_or_mm`).

### `-MJ`

`-MJ <file>` writes clang's JSON compilation-database fragment
(`Clang::DumpCompilationDatabase`, `crates/kiln_driver/src/cdb.rs`): one
line per frontend job (`-E`, `-M`, `-fsyntax-only`, each source of `-S`,
`-c` or a link),

```
{ "directory": "<cwd>", "file": "<input>", "output": "<out>", "arguments": ["<exe>", "-x<type>", "<input>", "-o", "<out>", "--driver-mode=g++", <the command line>, "--target=<triple>"]},
```

which build systems concatenate into `compile_commands.json`. `output` is
left out under `-fsyntax-only`; a link names each source's temporary
object; `--driver-mode=g++` only under `kiln++`; `-fclang-compat=<major>`
is emitted after it when inferred from a versioned clang program name
(WP-4725), and `--gcc-install-dir=<installation>` when the command's own
program chose it ("GCC installation"). The command line is
clang's rendering: without the inputs, `-o`, `-x`, `-MJ` and the other
dependency options, a joined or separately valued option as two
strings (`-D`, `X=1`; `-I=inc` as `-I`, `=inc`), an `=`-joined one
(`--sysroot=/s`, `-std=c++20`) as written, an alias as the option it
stands for (`--imacros=f` as `-imacros`, `f`), `-target X` as
`--target=X`. The file is truncated once per run
and written whatever the jobs' outcome; `-###` writes none (clang's). A
file that cannot be written is the driver error `compilation database
'<file>' could not be opened: <reason>` (`drv_compilation_database`),
exit 1, and no job for a source or an assembler file and no link runs
(clang's when a C++ source or a `.S` is among the inputs; with only `.s`
files and objects clang does not look at `-MJ`). An exception is a header
that is precompiled (`-c`, `-S` or a link, with `h.h`, `-x c++-header h.h`
or `-x c++-user-header h.h`, without `--precompile` and `-fmodule-header`):
its job runs before the file is opened, so its output is made, and a run
without another job ignores `-MJ` (WP-6478). Under `-E`, `-M` and
`-fsyntax-only` the file is written for a header too, and one that cannot be
written stops the run. Two things differ from a clang fragment: the
executable path is kiln's own, and a `.s` input has an entry too.

## Time trace

`-ftime-trace[=<path>]` (WP-1115) writes, for each input the run compiles,
a Chrome trace in the format of clang's (LLVM `TimeProfiler`), loadable in
Perfetto (ui.perfetto.dev) and chrome://tracing. The recorder is
`kiln_source::trace`: thread-confined (kiln compiles a TU on one thread;
the recorder is thread-local, so in-process parallel compiles never mix),
monotonic (`Instant`), dependency-free, safe Rust.

**Which runs.** A run with a compiler job: `-c`, `-S`, linking, `-E`,
`-M`/`-MM`, `--precompile`, a header precompile (WP-1128).
`-fsyntax-only` writes nothing and warns (the options table). One trace per input; nothing is written for an
input whose compile, `opt` or `llc` step failed (clang's failing `cc1`
writes none).

**Where** (clang `handleTimeTrace`; `time_trace::path`):

| Command line | Trace |
|---|---|
| `-ftime-trace=<dir>` (an existing directory) | `<dir>/<output file name>` with the extension replaced by `.json` |
| `-ftime-trace=<file>` | `<file>` (every input writes it; the last wins, as clang) |
| `-ftime-trace=<dir>`, linking | `<dir>/<input stem>-<6 hex digits>.json`, named after the input's temporary object as clang's (`x-2d3b26.json`; the digits differ per input and per run, WP-1128) |
| `-ftime-trace`, linking | `<-o or a>-<input file name>`, extension `.json` (clang's implicit `-dumpdir`): `-o out/app x.cpp` gives `out/app-x.json`; a header precompile is a link's final phase too (`-o h.pch h.h` gives `h.pch-h.json`) |
| `-ftime-trace`, otherwise | the job's output with the extension `.json`: `x.o` gives `x.json`, `-o out/o1.o` gives `out/o1.json`, `-E` to standard output gives `-.json`, `--precompile -o m.pcm` gives `m.json` |

An extension is replaced as LLVM's `sys::path::replace_extension` does (a
dot in a directory is not one; a name with none gets `.json`). A trace
that cannot be written is `unable to open output file '<path>': '<os
error>'`, as clang's (an error line), and the exit status is unchanged:
0 when the compile succeeded, the output written (clang 19 and 22;
WP-1128). A trace that is an input of the run is not written, and the exit
status is 1 ("Output, diagnostics, exit status").

**Format.** `{"traceEvents":[...],"beginningOfTime":N}` (N: the start, µs
since the Unix epoch). Events, in clang's order: the complete events
(`"ph":"X"`, `pid`, `tid` = the process id, `ts` and `dur` in µs from the
start, `name`, `args.detail` when non-empty plus the verbose args) in the
order they end; the `Source` events as async pairs (`"ph":"b"`/`"e"`,
`"cat":"Source"`, `id`, the detail on `b`); one `Total <name>` per name
(`"ph":"X"`, `ts` 0, `dur` the total, `args.count`, `args."avg ms"` the
integral average) on `tid` main + 1, + 2, ... in decreasing total; then
the `process_name` (`kiln`, as clang's `clang`) and `thread_name` (the
program name, `kiln++`) metadata (`"ph":"M"`). A total counts only the
outermost of nested same-name events.

**Granularity.** `-ftime-trace-granularity=<n>` (µs, default 500): a
shorter event is dropped but still counted in its total; `0` keeps every
event. The `opt` and `llc` children run with `--time-trace
--time-trace-granularity=<n> --time-trace-file=<temp>` and their events
(shifted to kiln's time base, metadata dropped) and totals are merged in.

**`-ftime-trace-verbose`.** As clang: `InstantiateClass` /
`InstantiateFunction` get `file` and `line` (the template's presumed
location). kiln adds `kind` and `steps` to the Oven's evaluations and
records the per-call `ConstevalCall` / `ConstexprCall` events (gated:
one clock read per VM call is measurable on call-heavy evaluations).
clang 19 accepts the flag too; it behaves the same under
`-fclang-compat=19`.

**Events** (clang name: where kiln records it; detail):

| Event | kiln | Detail |
|---|---|---|
| `ExecuteCompiler` | driver, the whole input (`time_trace::InputTrace`) | — |
| `Frontend` | driver, the in-process frontend: pp, parse, sema, Oven, IR emission (clang has two nested `Frontend`s; kiln one) | — |
| `Source` | `kiln_pp` `push_file` .. `end_of_file`, each `#include`d file (not the main file; not under `-E`/`-M`, as clang) | the presumed file name (`./h.h`) |
| `ParseDeclarationOrFunctionDefinition` | `kiln_parse` `parse_external_declaration_inner`: simple declarations and linkage specifications (not `template`, `namespace`, `using`, `static_assert`, `export`, as clang) | `file:line:col` |
| `ParseFunctionDefinition` | the namespace-scope function definitions (`decl.rs`; not the late-parsed member bodies, as clang) | the name |
| `ParseClass` | `parse_record_body`, the late-parsed member bodies included | the name |
| `InstantiateClass`, `InstantiateFunction` | `kiln_sema` `push_inst_frame` .. `pop_inst_frame` (class / member class; function / member function specialization) | the specialization (`Box<int>::get`) |
| `PerformPendingInstantiations` | `end_of_tu_instantiations` | — |
| `EvaluateAsConstantExpr`, `EvaluateAsInitializer`, `EvaluateAsRValue` | the Oven's top-level evaluations (spec/oven.md "Trace hook"): a variable's initializer, a `static_assert` condition, any other | the variable's qualified name, or the expression's range (`<t.cpp:3:19, col:25>`) |
| `EvaluateForOverflow` | `kiln_sema` `check_for_int_overflow`, one per operator root of the walk (as clang's `CheckForIntOverflow` worklist; the walk's own folds record nothing). kiln walks only a full-expression that can overflow, and only with `-Winteger-overflow` enabled, so a comparison of constants or a `-w` run records none where clang records one | the operator's range |
| `EvaluateAsRValue`, `EvaluateAsInt` | `kiln_sema` `fold_rvalue` / `fold_rvalue_int` (`oven_bridge.rs`): the semantic checks' folds (a switch condition, a shift's count, a builtin's argument, ...) | the expression's range |
| `EvaluateAsBooleanCondition` | a CFG branch's condition fold (`cfg/truth.rs` `known_truth`), holding its `EvaluateAsRValue`, as clang's `tryEvaluateBool` | the condition's range |
| `CheckConstraintSatisfaction` | `kiln_sema` `check_constraints` / `check_concept`, cache hits included, as clang 22 (clang 19 has no such event; kiln records it under `-fclang-compat=19` too). A concept-id met while an enclosing check substitutes its atoms records none (clang 22 normalizes it into that check): `f(3L)` with `template <C T> int f(T)` is one event holding the atom's `EvaluateAsConstantExpr` | the template-id's location (`<t.cpp:4:11>`) |
| `BuildCFG` | `kiln_sema` `cfg_ensure`: a body's graph, built only when an analysis asks for one (the fall-off-end check, `-Wunreachable-code`, `-Wuninitialized`, ...); clang builds one per analyzed function, kiln fewer | — |
| `EmitIR` | kiln only: the driver, around `kiln_codegen::emit_with_debug` inside `Frontend`: the module's construction (the `CodeGen Function`, `DebugType` and `DebugGlobalVariable` events nest in it; WP-1366) | — |
| `CodeGen Function` | `kiln_codegen` `emit_fn_def` | the qualified name |
| `DebugType` | `-g`: `kiln_codegen` `di_type`, cache hits included (clang's `getOrCreateType`) | the type as written (sugared) |
| `DebugGlobalVariable` | `-g`: `di_global_var`, a namespace-scope or static variable's descriptor | the qualified name |
| `PrintIR` | kiln only: the driver, `Module::to_text` once the codegen job has returned the module (its AST, Oven, preprocessor and source manager already dropped): a sibling after `EmitIR`, inside `Frontend`. With `EmitIR` it splits the time between the end of sema and the IR text into building and printing (WP-1366); clang has no printed module before its back end | — |
| `WriteAST` | driver: writing a module file (`--precompile`, `-fmodule-output`; inside `Frontend`, as clang's for a module interface) or a PCH (after `Frontend`, as clang's). kiln's PCH is a replay record ("Precompiled headers"), not a serialized AST | the output path |
| `Backend` | driver, from after the frontend to the end of `llc` | — |
| `Optimizer` | driver, the `opt` child (its `OptModule`, `OptFunction`, `RunPass`, ... merged) | — |
| `CodeGenPasses` | driver, the `llc` child (its passes merged); hod's run (detail `hod`) or an in-process back end's call (detail `in-process`, WP-1559) in its place | — |
| `OvenCompile`, `ConstevalCall`, `ConstexprCall`, `OvenMetaOp` | kiln only: spec/oven.md "Trace hook" | |

Not recorded (no kiln counterpart, or a follow-up): `ParseTemplate` (clang
records it only for `-fdelayed-template-parsing`); the folds of
`kiln_codegen`'s prepass (clang's `EvaluateAsInt` / `EvaluateAsRValue`
inside `CodeGen Function`; kiln folds once before emission) and of
`try_fold`'s other callers; `EvaluateKnownConstInt` (kiln's case labels
are Oven evaluations, `EvaluateAsConstantExpr`); `DebugFunction` (clang
records it only for `EmitFunctionDecl`'s declarations); the module
import events `Module Load` / `ReadAST` / `Read Loaded AST` (a
follow-up: their hook points are the module loader's).

**Deviations.** An event's `ts`/`dur` are kiln's, so the trace differs
from clang's in its numbers, not its shape, and in the events above
that kiln records fewer of because it does less work (a CFG only for a
body that needs one, the overflow walk only where an overflow is
possible). An `EvaluateAs*` range ends at
the start of the last token, as clang's. An immediate invocation inside a
`constexpr` variable's initializer is its own `EvaluateAsConstantExpr`
inside the initializer's `EvaluateAsInitializer` (clang folds it into
the one evaluation). kiln memoizes constant calls, so a verbose trace
has one `ConstevalCall` / `ConstexprCall` per evaluated call, not per
call in the source's recursion.

## Back-end selection (WP-1371)

`-fkiln-backend=llvm|hod` (kiln only; the last one wins) selects the back
end that makes objects; without it the variable `KILN_BACKEND` (set and
not empty) does, and the default is `llvm`: `opt` when the IR needs it,
then `llc` ("Code generation"). Any other value of either is a usage
error, `invalid value '<v>' in '-fkiln-backend=<v>'` (`'KILN_BACKEND=<v>'`
for the variable). The variable is checked on every run, the flag
wherever it appears.

**hod** (github.com/christopherfretz/hod) is a safe-Rust `-O0` back end
that stands in for `llc`, an external executable like `llc` (kiln has no
dependency on it). `-fkiln-backend=hod` is a request for the cases hod
can take, not an error elsewhere: every other case takes the LLVM route
untouched. The contract kiln codes against is hod's `spec/cli.md`
("Options", "Strict mode", "Exit status"): hod accepts every option kiln
passes to `llc`, and in strict mode answers status 0 (the object is
written, nothing printed), 2 (declined: one line `hod: error: unsupported
construct '<reason>' (strict mode: no fallback)`, the `-o` file not
touched) or 1 (an error in hod); death by a signal is a hod bug. kiln
never sets `HOD_FALLBACK_LLC`/`--fallback`.

- **The executable**: `--hod=<path>` (joined only), else `KILN_HOD`, else
  `hod` in the directory of the `llc` kiln would use (`<llvm>/bin`), else
  `hod` on `PATH`. A path named by the flag or the variable is used as
  is (no further search). It is looked for only when the route below is
  planned for the run (an object output at `-O0` ...); when none is
  found that is an error naming what was searched, `-fkiln-backend=hod:
  no hod executable found (searched '<llvm>/bin/hod' (next to llc),
  PATH)` (or `'<path>' (from --hod=)` / `(from KILN_HOD)`), exit status
  1, nothing compiled: never a silent LLVM compile.
- **The route** (`codegen_cmd::hod_planned`, `hod_takes`): for an object
  output (`-c`, or each source of a link), at `-O0`, without `-flto`, a
  sanitizer (any `-fsanitize=`), coverage (`--coverage`,
  `-fprofile-instr-generate`), `-finstrument-functions[-after-inlining]`,
  `-finstrument-function-entry-bare` (WP-1411: decided before the module,
  so hod is not searched for), `-fxray-instrument` or
  `-fpatchable-function-entry=`, and when the
  module's `opt` triggers ("Compile statistics log": read from the same
  printed text that becomes hod's standard input, no second print) are a
  subset of {`alwaysinline`, `coro`} (WP-1398: hod's "pre-opt modules",
  its `spec/cli.md`: hod compiles an `alwaysinline` call out of line and
  a switch-resumed coroutine body once, with its frame in the heap, in
  place of the always-inliner and the coroutine passes), the driver runs
  `hod --strict <the llc arguments, unchanged> -o <obj> -` with the module
  text before `opt` on its standard input. An instrumented module
  (the `instrument-entry` trigger: the attributes on an attribute group;
  after the static check above no module kiln writes reaches it), `-S`,
  `-emit-llvm`, any `-O` level above 0 and `-flto` take the LLVM route
  (the statistics log's `hod_skip` names which). `-disable-llvm-passes`
  keeps its meaning: `opt` never runs, and the module `llc` would get is
  the one hod gets.
- **The answers:**

| hod | what the driver does |
|---|---|
| status 0 | done: no `opt` and no `llc` for this input; `-gz`'s `llvm-objcopy` still runs |
| status 2 (declined) | today's steps, `opt` if the IR needs it then `llc`, byte-identical to `-fkiln-backend=llvm` (a module with a coroutine body: the whole `-O0` pipeline, as its `await_suspend` wrappers are `alwaysinline`; one with only handle operations: the coroutine lowering alone; then `llc`); no diagnostic (`-v`: one line ` (hod declined '<reason>'; falling back to llc)`, then the `opt` and `llc` commands) |
| status 1, any other status, a signal, or hod cannot be started | warning `hod failed (<exit code N \| signal N \| not started>): <its first stderr line, or "no message">; falling back to llc`, then today's steps; with `KILN_HOD_STRICT=1` an error instead (`hod failed (...): ... (KILN_HOD_STRICT=1: no fallback)`), the input fails, with or without `-Werror`. The warning is `-Whod-fallback`, of clang's `DefaultWarnNoWerror` class (WP-1477): the fallback is meant to make the build succeed, so a blanket `-Werror` leaves it a warning and the llc result is the output; `-Werror=hod-fallback` makes it an error (`[-Werror,-Whod-fallback]`) and the input fails as in strict mode, with no object; `-Wno-error=hod-fallback` undoes that; `-Wno-hod-fallback` and `-w` silence it and keep the fallback |

  The fallback leaves the `-o` path as hod left it, and `llc` writes
  over it as it does without hod: a device stays a device, a FIFO a FIFO,
  a symbolic link is written through (WP-6019; before, the path was
  removed). An input that fails after hod failed (an error here, or `opt`
  or `llc` failing in the fallback) leaves no stale or partial object: a
  regular file is removed (its other names, hard links, keep what hod or
  `llc` wrote); the regular file a symbolic link names is emptied, as is
  a file that cannot be removed; anything else is not touched, nor is a file that cannot be opened for writing, which neither
  hod nor `llc` can have cut. kiln itself never removes the link; `llc`
  does when it fails after it opened the output (a bad `asm`), as without
  hod, so the link is resolved before hod runs. The default route keeps
  the earlier object when `opt` or `llc` fails before the output is
  opened; here hod may already have cut or half written it. A decline (hod touches no file) ends as the
  default route does. What hod wrote to a device or a FIFO before it
  failed has been read and cannot be taken back.
  hod's own bugs, `internal-error` and `internal-panic` (a panic hod
  contained), are status 1 in hod's contract ("Reasons", "Exit
  status"), never a decline: a warning and the fallback, or the error
  under `KILN_HOD_STRICT=1`.
- **`-v`** prints the hod command before running it; the `opt` and `llc`
  commands appear only when the fallback runs them, after the decline
  line or the warning. **`-###`** prints, after the frontend step, the
  hod command, then the line ` (fallback if hod declines or fails: opt as
  the module needs, then llc)`, then the `llc` command as usual.
- **`-ftime-trace`**: hod's run is a `CodeGenPasses` span with detail
  `hod`, as `llc`'s is; hod is passed no `--time-trace` options (it
  accepts and ignores them) and no trace file is read from it.
- **`KILN_STATS_LOG`**: the line's `backend` is `hod`, `hod-declined` or
  `hod-failed`, `hod_reason` the reason or the failure status,
  `children_ms` holds `hod`'s time beside `opt`'s and `llc`'s, and
  `hod_skip` says why a job was not offered to hod.
- **Environment variables**: `KILN_BACKEND` (`llvm` / `hod`), `KILN_HOD`
  (the executable), `KILN_HOD_STRICT=1` (a hod failure is an error).

Implementation: `crates/kiln_driver/src/hod.rs` (selection, search,
hod's answer), `codegen_cmd::run_hod` (the route); tests:
`crates/kiln_driver/tests/hod_backend.rs` (a fake hod script: every
answer, the predicate's exclusions, the search order, precedence, `-###`,
`-ftime-trace`, the statistics fields).

### In-process back end (WP-1559)

`kiln_driver` has a dependency-free registration point for a back end
that runs in the driver's process (`crates/kiln_driver/src/backend_hook.rs`,
the in-process seam's package K4, hod's design 0004). A program that links
`kiln_driver` as a library and a back end beside it (an out-of-tree
wrapper binary) calls `backend_hook::register` once before it runs the
driver; **nothing in kiln's own build registers one**, so the stock
`kiln++` behaves exactly as described above. The hook, as hod's
maintainers code against it:

```rust
pub enum Answer { Done, Declined(String), Failed(String) }
pub trait InProcessBackend: Send + Sync {
    fn compile(&self, module: &kiln_llvm::Module, llc_args: &[String], object: &mut Vec<u8>)
        -> Answer;
}
pub fn register(backend: Box<dyn InProcessBackend>) -> Result<(), Box<dyn InProcessBackend>>;
pub fn registered() -> Option<&'static dyn InProcessBackend>;
```

`llc_args` is exactly the argument list `llc` would get for the job
(ending `-o <object> -`), for the back end to parse; it never opens a
file, the driver writes `object` where `llc -o` would have.

**Selection, both routes.** A job is offered to hod when all hold:

1. the back end is `hod` (`-fkiln-backend=hod`, else `KILN_BACKEND=hod`);
2. it makes an object (`-c`, or each source of a link);
3. `-O0`; no `-flto`, sanitizer, coverage, `-finstrument-functions*`,
   `-finstrument-function-entry-bare`, `-fxray-instrument`,
   `-fpatchable-function-entry=` (`hod_static_skip`; decided before the
   module);
4. the module's `opt` triggers (statistics log `triggers`, from the
   module's facts below) are a subset of {`alwaysinline`, `coro`}, the
   same set on both routes (WP-1562; until then the in-process back end
   took none, design 0004 §10's conservative first version): hod's
   "pre-opt modules", whose `-O0` pipeline hod replaces itself (an
   `alwaysinline` call compiled out of line, a switch-resumed coroutine
   lowered by hod). Both routes therefore agree on every module, and
   `codegen_cmd::hod_takes` / `hod_skip` take no route argument.

With a back end registered, the in-process route replaces the external
one: the `hod` executable is never searched for or run, and a job that
fails rule 4 takes the LLVM route directly. **A declined pre-`opt`
module** (hod's `available_externally` `alwaysinline` body it does not
copy, a coroutine shape it does not lower, the wrapper's
`KILN_HOD_PREOPT=0`) is printed and takes the LLVM route WITH `opt` as
the module needs (`ir_passes`: the always-inliner, the coroutine
passes), then `llc`, exactly as the external route's fallback; the
object is byte-identical to `-fkiln-backend=llvm`'s
(`tests/backend_hook.rs` `a_declined_pre_opt_module_runs_opt`). The
stock binary registers no back end, so rule 4 there is the external
route's, unchanged.

**The route** (`codegen_cmd::run_in_process`). Inside the frontend the
driver reads the module's facts; when the rules hold, the module is kept
unprinted and, after the frontend, handed to the back end inside a
contained-panic scope:

| answer | what the driver does |
|---|---|
| `Done` | the bytes are written where `llc -o` would have written them (standard output for `-o -`); no `opt`, no `llc`, the module never printed; `-gz`'s `llvm-objcopy` still runs. A write error is `unable to open output file`, the input fails |
| `Declined(reason)` | the module is printed now and takes the LLVM route unchanged (`opt` if needed, `llc`), byte-identical to `-fkiln-backend=llvm`; no diagnostic; `-v`: ` (hod declined '<reason>'; falling back to llc)`. The external executable is not tried |
| `Failed(message)` | warning `hod failed (in process): <message>; falling back to llc` (`-Whod-fallback`, as above), then the LLVM route; an error under `KILN_HOD_STRICT=1` or `-Werror=hod-fallback`, the input failed |
| a panic (on the calling thread or a thread the back end started) | as `Failed`, the message `internal-panic: <the first panic's first line>`; the statistics reason `internal-panic` |

After any answer but `Done` the `-o` path is kept for the fallback, and
an input that fails after `Failed` or a panic leaves no object there, as
on the external route.
**`-###`** prints
` (in-process) hod "<llc arguments>"` in place of the hod command (then
the fallback line and `llc`); **`-v`** prints the same line unquoted
before calling the back end. **`-ftime-trace`**: the call is a
`CodeGenPasses` event with detail `in-process`, inside `Backend`; a
module never printed has no `PrintIR` event (a declined one has it, in
`Backend`). **`KILN_STATS_LOG`**: `backend` and `hod_reason` as for the
external route (`hod_reason` of a failure: the reason its message names
as hod's display does, else `internal-error`; a panic `internal-panic`),
`"in_process":true`, the call's time as `children_ms`'
`in-process-backend`, and the five counts `null` when the module was
never printed (`triggers` still listed).

**The contained-panic scope** (`crash::contained`, design 0004 §4 and §10
answer 5). `kiln_driver` owns the `catch_unwind`. While a scope is open,
the crash hook records no panic as the process's first and prints
nothing for: a panic on the scope's own thread (the innermost scope that
thread opened takes it), and a panic on **any other thread** (the most
recently opened scope takes it). The scope returns `Err` with the first
panic's message when the unwind reaches it; a panic recorded before the
scope stays the recorded one, and a panic after it is recorded as its own
crash, with its own reproducer. Scopes nest. What it cannot distinguish:
a thread the back end started from an unrelated thread that panics while
the scope is open. In `kiln++` none runs then (the compile thread is in
the scope, `main` waits on it, no child process's helper threads are
alive); in a library user compiling on several threads, another
compile's panic during the window is taken by the scope. Such a foreign
panic is kept aside when the scope ends normally, and is the report's
record only if the process later crashes with no panic recorded at all
(otherwise the report would say `unknown panic`). A thread started inside
the scope that panics after the scope closed is recorded as usual. A
second panic while unwinding still aborts. Without the hook installed
(library users that never call `crash::install_hook`), the scope still
catches and returns the panic; the default hook prints it.

**The `opt` predicate from the module.** `ir_passes`, `opt_triggers` and
the route's rule 4 read `IrFacts` (an `alwaysinline` function attribute
group on a printed function or a placed call site; a group holding an
entry or exit instrumentation string attribute; a declared,
unquoted-name `llvm.coro.*`) from the module before printing
(`IrFacts::of_module`; `kiln_llvm` `Module::has_fn_attr_group`,
`has_fn_attr_key`, `declares_prefixed`, `query.rs`). Cost: the
interned attribute table first, answering `false` without visiting a
function when no set holds the attribute; then each function's attribute
set and call records (one per call built, not the instructions), walking
one function's block layout only to confirm a matching call is placed;
the declaration test reads function headers. **Checked mode**: wherever
the module is printed, `print_checked` also scans the text
(`IrFacts::of_text`, the pre-WP-1559 scan) and panics (an internal
compiler error) on a difference. It is on in builds with debug
assertions (the build `cargo xtask test` and `ci` run the corpus with,
so every corpus compile that prints a module is checked on every CI run)
and with `KILN_CHECK_OPT_PREDICATE=1` in any build (the release and
harness profiles, a libc++ run). Tests: `crates/kiln_driver/tests/backend_hook.rs`
(fake back ends in a re-executed wrapper: every answer, both panics, a
later crash reported as its own, the rule's exclusions, `-###`, `-v`,
the trace and the statistics, pre-`opt` modules taken and declined
with `opt` in the fallback), `codegen_cmd` unit test
`hod_predicate_is_the_external_routes` (every fact combination), `tests/contained_panic.rs` (the scope),
`kiln_llvm` `query.rs` unit tests.

#### The `kiln_hod` workspace (WP-1703)

The wrapper that registers hod lives in this repository as a separate
cargo workspace, `kiln_hod/` (excluded from the root workspace, its own
`Cargo.lock`; hod by git revision, pinned in `kiln_hod/Cargo.toml`, so
the root workspace and its lock never name hod). Crates: `kiln_hod` (the
library: `Hod`, the `InProcessBackend`) and `kiln-hod-driver` (the binary
`kiln`; kiln_driver's build script adds `kiln++` beside it). Root-side
support, used only by it: `kiln_driver::entry::main` (the stock `main`'s
whole body, so the wrapper runs exactly the stock driver after
registering) and `version::set_built_in_backend` (one extra `--version`
line, `In-process back end: hod <tag> (<12-digit revision>)`). The
library asserts at compile time that hod's `EMBED_API` is the one it was
written against (1).

**`Hod::compile`** takes one of two paths per module (below). On the
text path it prints the module (`Module::to_text`; the dialect is the
module's, so the text is what `llc` would have read) and calls hod's
`compile_object` on it, with options from `Options::from_llc_args(llc_args)`
and settings read once per process from the environment
(`Environment::from_process`: hod's jobserver client, `HOD_*`; the
compression of debug sections for `-gz`). Answers: `Ok` is `Done`;
hod's `Unsupported` is `Declined(<hod's reason>)`; an `llc` argument
hod does not know is `Declined(unknown-option)`; every other error
(malformed input, invalid options, hod's own contained panic
`internal-panic`, an internal error, an unwritable output) is
`Failed(<hod's display>)`. hod contains its own panics; `Hod` adds no
`catch_unwind` (the driver's contained-panic scope covers the call).
With `HOD_COVERAGE_LOG` set, the record the external executable would
append (outcome, reason, input kind `text` and size, target, output) is
appended in process; a log that cannot be written fails the job, as it
fails the executable. `.mason.meta`: hod appends its own unit (producer
2) after kiln's, whose bytes are unchanged (hod's spec/codegen.md
§9.7.5); `kiln_hod/crates/kiln-hod-driver/tests/mason_meta.rs` checks
that against the LLVM route (WP-1561).

**The two paths (WP-1704, hod's design 0004 seams K3a and K3b).** A
module takes the *bridge*: `kiln_hod::bridge` copies the
`kiln_llvm::Module` into `hod_ir` (types, constants, symbols, COMDATs,
attribute sets, module flags, every global's description, then each
body) and feeds a `hod::Session` in order (`with_module`, `end_module`,
`body` / `unsupported_body` per function, `finish`); nothing is printed.
Debug information (WP-1707, seam K3b) is bridged too: `!llvm.dbg.cu`,
every DI node kind, `!dbg` on instructions, functions and variables,
debug records (`#dbg_declare`, `#dbg_value`, `#dbg_label`) and the debug
module flags. Each node and location gets the id hod's debug reader
gives it (its numbering follows kiln's printer: the nodes in printed
order, each field left to right, a tuple named as a node defined after
the node that names it, then `!llvm.dbg.cu`, then equal nodes merged),
memoized per `MetadataId`; what the reader refuses is recorded with the
reader's own `debug:*` reason, what it drops is dropped. A module with
debug information takes the text path only under
`KILN_HOD_BRIDGE_DEBUG=0` (reason `debug`), or when its debug
information has a shape the bridge does not read (a fallback
`debug:<what>`, decided before the session starts like any other).
Every other module takes the *text path*. The choice is made per module
before the session starts: what the bridge does not map (an opaque named
struct, a `splat` constant, a constant expression `hod_ir` does not fold,
a funclet instruction, a target's own sync scope, a shape the reader
would reject) sends the whole module to the text path, never half of it,
and is counted (`KILN_HOD_BRIDGE_LOG`). The bridge records what hod
cannot represent with the text reader's own construct names
(`Module::record_unsupported`), so answers and reasons are the text
path's. The record's input kind is `module` on the bridge.

*The equivalence* that specifies the bridge: for every module M it
takes, `hod_ir`'s print of what it builds equals the print of what hod's
text reader (`hod_ll`) builds from `M.to_text()`, bodies included, and
the recorded unsupported constructs are equal, in order, against the
same symbols. Not transmitted, as the reader drops them too: local value
and block names, and `source_filename`. The one difference the design
names is an unlabelled `blockaddress`, which the bridge can represent
and the text cannot name; kiln labels every block it prints, so it does
not arise. Two tests hold it: `cargo xtask kiln-hod bridge-eq <dir>...`
(each module compared, each file with and without `-g` unless
`--no-g`, `KILN_HOD_BRIDGE_EQ=1`: equal, refused equally by
reason, not bridged by reason, different; a difference fails unless
listed with its reason in `kiln_hod/bridge-eq-expected.txt`, which is
empty) and `cargo xtask kiln-hod sweep --dual <dir>...` (the objects of
the external route, the bridge and, in process, the text path are the
same bytes).

Switches, read once per process: `KILN_HOD_BRIDGE=0` sends every module
to the text path; `KILN_HOD_BRIDGE_DEBUG=0` sends every module with
debug information to it; `KILN_HOD_DUAL=1` also compiles each bridged module on
the text path and compares the objects (a difference is
`Failed(the bridge and the text path disagree: section '<name>')`, an
error under `KILN_HOD_STRICT=1`); `KILN_HOD_BRIDGE_EQ=1` runs the
equality check per module; `KILN_HOD_BRIDGE_LOG=<path>` appends one JSON
line per module (`output`, `route` `bridge` or `text`, `reason`
`disabled`, `debug` or `fallback:<why>`, `eq`, `dual`, `bridge_us` and
`session_us` = hod's `Report.bridge` and `Report.session` on the bridge,
`phases_us` = when each of hod's phases ended from the route's start,
`total_us`). `KILN_HOD_PREOPT=0` (WP-1562, for bisecting) declines,
before anything else, every module with an `alwaysinline` attribute set
or a declared `llvm.coro.*` function (the driver's facts, read again
from the module) as `preopt:off`, so the driver runs `opt` and `llc` on
it as before WP-1562 (the statistics line then says `hod-declined`
where it said `hod_skip` `alwaysinline` or `coro`).

`KILN_HOD_IN_PROCESS=0` leaves the back end unregistered: the wrapper is
then the stock driver (external route included), for comparisons and
timings from one build. `cargo xtask kiln-hod build|test|sweep` builds
the workspace (`--locked`, into `<target>/kiln_hod`), runs its tests, and
sweeps test files: each compiled with the stock `kiln++` driving hod's
executable (built from the same revision) and with the wrapper in
process, for each LLVM dialect, with and without `-g`; the two routes
must give the same answer and the same object bytes (jobs with `opt`
triggers, which only the external route takes, are counted apart). Not
part of `cargo xtask ci`: CI runs it in the `kiln-hod` job of `ci.yml`,
outside the required set.

How the sweep reports a compile that did not pass (WP-6510):

- A `DIFF` row ends with how each of its compiles ended: the exit status or
  signal, the time and, for a failed one, the last three lines of stderr.
- A compile that has run for 60 s gets a `SLOW` line, once. It names what the
  compile's processes are doing (processor time, major page faults, and the
  state, kernel function and system call of up to 8 threads of each process)
  and the machine's load, free memory and pressure. All of it is read from `/proc`; what the system
  does not offer is left out.
- The time limit is 600 s per compile. At the limit the same facts are read
  before the kill, and the processor time decides:
  - **half of the time or more:** the compile ran away. That is a result: it
    fails the sweep and is not started again.
  - **less, or not known:** the compile was held up. It is started once more,
    and a `LIMIT` line says how both ended, whatever the second one did. The
    second one is judged like any other. If it is held up too, the sweep
    fails. A wrapper compile whose bridge log already names a difference is
    not started again: the difference is its result.
- In a GitHub job (`GITHUB_ACTIONS` is set) each `LIMIT` line is also a
  `::warning` annotation, so a job that passes shows it.
- Nothing else is started twice: not a crash, an exit status, the memory cap
  or a difference in answers or bytes.
- A stock compile fails the sweep when it runs away or is held up twice,
  since it compared nothing. One whose last start ends with an error or at
  the memory cap is counted as `compile failed (stock)`, as before.

`bridge-eq` prints the same `SLOW` and `LIMIT` lines and starts a held-up
compile once more; what it counts as a failure is unchanged.

`kiln_hod/README.md` has the layout and the pin update.

## Compile statistics log

`KILN_STATS_LOG=<path>` (WP-1370; kiln only, read once per run, unset or
empty: off) makes the driver append one JSON line per job to `<path>`:
one per source input of a compile or link run (`-c`, `-S`, `-emit-llvm`,
linking), one per input of `-fsyntax-only` / `--precompile`, and one for
the link itself; none for `-E`/`-M`, an assembler input or a header
precompile. A job's line is written when the job ends, success or
failure. The file is opened in append mode and the line written with a
single `write` of at most 4096 bytes, so the lines of concurrent kiln
processes (a parallel build sharing one log) never interleave; a line
whose input path would exceed the bound has the path cut and
`"truncated":true`. A log that cannot be opened or written, or that is an
input of the run, is ignored:
the variable never changes an output, the tools run or the exit status.
Off, it costs one environment lookup per run: no phase sums, no walk of
the IR.

**Fields** (the contract; in this order, more may be added at the end):

| Field | Value |
|---|---|
| `input` | the input path as given; `null` on the link's line |
| `output_kind` | `obj` (`-c`), `asm` (`-S`), `llvm-ir` (`-S -emit-llvm`), `bitcode` (`-c -emit-llvm`), `link` (an input of a linking run, and the link), `syntax-only`, `precompile` |
| `opt_level` | the `-O` level as written after `-O` (`"0"` when none, `"1"` for `-O`; `"2"`, `"s"`, `"fast"`, ...) |
| `debug` | whether a `-g` debug-information kind is in effect |
| `lto` | `"none"`, `"full"`, `"thin"` |
| `triggers` | the conditions that made the driver schedule `opt` for this input's IR ("Code generation", IR optimization), each that holds, in this order: `opt-level` (`-O1` and above), `lto`, `sanitizer`, `coverage`, `alwaysinline` (an `alwaysinline` attribute group: a definition or a call site), `instrument-entry` (the `"instrument-function-entry"`, `-entry-inlined`, `-exit` or `-exit-inlined` attribute), `coro` (a declared `llvm.coro.*` intrinsic). WP-1411: the attribute triggers read the top-level `attributes #N = { ... }` lines item by item, a quoted string (a string attribute's key and value) or a keyword with its parenthesized arguments being one item, so the names in a string constant (an `@` line) or in another attribute's value never count; `coro` reads the unquoted name a `declare` line declares. Any one alone schedules `opt`; `[]` when it does not run (also under `-disable-llvm-passes`, and for a job with no module) |
| `alwaysinline_defs` | `define`s whose function attribute group holds `alwaysinline` |
| `alwaysinline_callsites` | `call` / `invoke` / `callbr` instructions whose attribute group holds `alwaysinline` |
| `available_externally_defs` | `define available_externally` functions |
| `ir_bytes` | the length of the frontend's IR text |
| `functions_defined` | `define`s |
| `frontend_ms` | the `Frontend` phase less `EmitIR` and `PrintIR`: preprocessing, parsing, sema, the Oven |
| `emit_ir_ms`, `print_ir_ms` | the `EmitIR` and `PrintIR` phases ("Time trace") |
| `children_ms` | an object: per tool run for the job (`opt`, `llc`, `llvm-as`, `llvm-objcopy`, `hod`; `clang++` on the link's line), its summed wall time; `in-process-backend` for a registered in-process back end's call (WP-1559) |
| `total_ms` | the job, from its start to its end |
| `exit` | `0`, or `1` when a step of the job failed |
| `backend` | the back end that made the job's code ("Back-end selection", WP-1371): `llvm` (`llc` ran), `hod`, `hod-declined`, `hod-failed`; `null` when neither ran (`-emit-llvm`, an error before code generation, the link) |
| `hod_reason` | hod's reason when it declined; when it failed, the reason its message names (WP-1411, hod's `CompileError` display: `internal error: hod panicked: ...` is `internal-panic`, `internal error: ...` `internal-error`, `malformed input: ...` `malformed-input`, `invalid options: ...` `invalid-options`), else its status (`exit code 1`, `signal 9`, `not started`); `null` otherwise; at most 128 bytes |
| `hod_skip` | `null` unless hod is the selected back end ("Back-end selection") and the job was not offered to it; then the first of, in this order: `output-kind` (no object: `-S`, `-emit-llvm`, `-fsyntax-only`, `--precompile`), `opt-level` (an `-O` level above 0), `lto`, `sanitizer`, `coverage`, `instrument` (`-finstrument-functions[-after-inlining]`, `-finstrument-function-entry-bare` (WP-1411), `-fxray-instrument`, `-fpatchable-function-entry=`), else the first `opt` trigger outside {`alwaysinline`, `coro`} by its `triggers` name (only `instrument-entry` could, and after the static reasons no module kiln writes has it); `null` on the link's line (WP-1398) |
| `in_process` | present (`true`) only when the module was handed to a registered in-process back end ("In-process back end", WP-1559) |
| `mason_defs` | present only when `-fmason-metadata` computed `.mason.meta` kind 2 rows (a C++ unit; WP-1627): an object `{"rows":N,"user_rows":N,"user_rows_naming_system":N}`, the unit's kind 2 rows, those without `SYSTEM`, and of those the ones whose hash stream named an entity or type declared in a system header (spec/codegen.md 5.5 "Definitions naming system entities"); statistics only |
| `truncated` | present (`true`) only when the input path was cut |

The five counts are of the module the frontend produced, before `opt`,
taken from its IR text in one pass over the part before the metadata
section (exact for kiln's printer: a quoted name holding `#N` is not a
group reference); they are `null` for a job with no module (an error, or
`-fsyntax-only` / `--precompile`) and for a module never printed (an
in-process back end took it, WP-1559). Times are milliseconds with three
decimals, wall clock, from the same clock readings `-ftime-trace` takes
for the events of the same names (`kiln_source::trace::Phase`,
`InputTrace::run_child`); the log starts no trace and writes no trace
file. Implementation: `crates/kiln_driver/src/stats.rs`; tests:
`crates/kiln_driver/tests/stats_log.rs`. `scripts/stats-summary.py <log>...`
prints the per-trigger-set tables of a log (jobs, `opt`, `llc` and total
time, the `{alwaysinline}`-only distributions, the `-g` split).

## Constexpr profile

`-fconstexpr-stats` and `-fconstexpr-profile[=<format>|<file>]`
(WP-1116, kiln extensions) report where the Oven spent its time and
memory in one translation unit. Both run in `-fsyntax-only` and every
codegen job, after the `-fconstexpr-report` and the instantiation report;
the profile is written first, then the summary. A module interface built
in-process for an importer (a module cache miss, "Module cache") prints
neither: the importer reports only its own evaluations. A module source
named directly by `-fmodule-file=<name>=<source>` is compiled in the
importer's own Oven, so its evaluations are the importer's: the
profile, the summary and the `-fconstexpr-report` rows list them at the
module source's locations (WP-1147). A prebuilt module file
(`-fmodule-file=<name>=<path>.pcm`) and a module cache build contribute
none: their evaluations ran in their own build, and a cache miss's
in-process build also writes no `-fconstexpr-report`. Without
either flag nothing is printed and no counter is kept (spec/oven.md
"Profile counters").

**`-fconstexpr-stats`** prints eight lines on stderr, always in this
order, each `constexpr: <group> key=value ...` with keys in a fixed
order (spec/oven.md "Profile counters" defines each):

```text
constexpr: evaluations count=3 failed=0 immediate=1 wall-us=1858
constexpr: steps count=476
constexpr: calls count=179 memo-hits=8 memo-misses=13 memo-hit-rate=38.1%
constexpr: memory allocs=1 bytes=40 peak-live=40 reclaimed=40 peak-arena=40
constexpr: interned frozen-bytes=48 refl-bytes=0 static-bytes=16
constexpr: meta-ops count=0 splice-fast=0
constexpr: trials count=0 failed=0 steps=0 wall-us=0
constexpr: compile functions=3 wall-us=196
```

**`-fconstexpr-profile-split`** (WP-1864) implies `-fconstexpr-stats`
and adds a ninth line after them, the evaluator's sampled cost split
(spec/oven.md "Cost split"). The split is measured only by a kiln built
with the `kiln_oven/split` feature (`cargo build --release -p kiln_driver
--features kiln_oven/split`); any other build prints `constexpr: split
unavailable (kiln was built without the kiln_oven/split feature)` as the
ninth line, so a stock build pays nothing for it:

```text
constexpr: split samples=365 vm-ms=365.2 dispatch=20.5% checks=5.2% memory=60.0% memo=0.0% bridge=0.0% frames=14.0% compile=0.3%
```

`samples` counts the sampler's ticks (about one per millisecond) that found the
VM running, `vm-ms` is the time they span, and each share is that phase's
fraction of them (they sum to 100% up to rounding; `samples=0` with every
share `-` for a translation unit that evaluates nothing long enough to
be sampled; ` (no sampler thread)` is appended when the thread could not
be started). The split is a statistical profile: shares under about 1%,
or from a few hundred samples, are noise. It costs one byte store per VM
instruction while armed. It combines with
`-fconstexpr-profile`, whose tables it leaves unchanged.

**`-fconstexpr-profile`** selects the output as
`-fkiln-instantiation-report` does:

| Spelling | Output |
|---|---|
| `-fconstexpr-profile`, `=text` | text on stderr |
| `=json` | NDJSON on stderr |
| `=<file>` ending in `.json` | NDJSON to `<file>` |
| `=<file>`, otherwise | text to `<file>` |

The last spelling wins. A file that cannot be written is `unable to open
output file` (`drv_cannot_open_output`, an error). `-fconstexpr-profile-limit=N`
(default 20; 0 is unlimited) caps the rows of each table; the rows left
out are counted on a `... K more rows` line (text only; NDJSON stops
silently, its `total` row still counts every function and site).

The report has two tables, each ranked by inclusive steps (descending),
then count (descending), then location (file, line, column), then name,
so it is the same on every run but for its times:

- **functions**: each constexpr or consteval function the Oven ran,
  with its qualified name and declaration location (`[consteval]` marks
  an immediate function), its calls (memo hits included, and also
  counted on their own), inclusive and exclusive steps, time and the
  peak constexpr heap live during a call. The rows include the trial
  evaluations' calls (folds, constant-initialization checks), which have
  no site row.
- **evaluation sites**: each recorded top-level evaluation
  ([expr.const]/22 manifestly constant-evaluated contexts:
  `static_assert`, an immediate invocation, a `constexpr` variable's
  initializer `init <variable>`, a template argument, ...), its count,
  failures, steps, time and peak.

The text form:

```text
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

The NDJSON form has one object per row, then a totals object:

```text
{"function":"fib","consteval":true,"loc":"fib.cpp:1:15","calls":19,"memo_hits":8,"incl_steps":354,"self_steps":354,"incl_us":53,"self_us":53,"peak_bytes":0}
{"site":"consteval","loc":"fib.cpp:5:9","evaluations":1,"failed":0,"incl_steps":354,"self_steps":0,"incl_us":2019,"self_us":1955,"peak_bytes":0}
{"total":true,"file":"fib.cpp","functions":3,"sites":3,"evaluations":3,"steps":476,"wall_us":2293,"trials":0,"trial_steps":0,"calls":21}
```

A text row's location is the file's base name; a JSON `loc` is the
presumed file name as spelled. Times are wall-clock, so only the
counts are reproducible. Step and call counts are exact: every step is
counted, nothing is sampled. A site's exclusive time includes compiling
its functions to bytecode.

## Output, diagnostics, exit status

- Driver diagnostics (bad arguments, missing inputs) are prefixed with the
  program's basename (`kiln++: `, `kiln: `) as clang prefixes `clang++: `. They are reported before any input is
  processed, and any one of them stops the run with status 1.
- Each input gets its own `SourceManager` and diagnostic engine. In text
  format a job prints clang's `N warning(s) and M error(s) generated.`
  summary after its diagnostics.
- With several inputs the outputs are concatenated, as clang does with
  `-E`.
- Exit status is 0 on success and 1 if any error was reported (clang's
  convention; `-Werror` promotions count).
- The compile thread's stack is reserved before anything else runs. An
  explicit `-fkiln-stack-size=` overrides the default. On Linux, the default
  with a finite soft address-space limit is one quarter of that limit,
  clamped to 4 MiB–1 GiB. The default is 1 GiB when the limit is unlimited
  or unavailable. When the thread cannot be created
  (typically a `ulimit -v` cap below the reservation) the driver prints
  `<prog>: error: cannot create the compile thread with a <n>-byte stack:
  <os reason> (lower it with -fkiln-stack-size=)` and exits with status 70
  (WP-682); it never exits silently. A panic (an internal compiler
  error) exits with 1, or 70 under `-fno-crash-diagnostics`; see
  "Internal compiler errors".
- With errors, `-o <file>` is not written and neither are dependency
  files. Standard output still receives the text, as clang does.
- An output that cannot be opened reports
  `unable to open output file '<f>': '<reason>'`.
- An output that is one of the run's input files, by its name, through
  symbolic links or as a hard link, is an error (WP-6019, WP-6287): `unable
  to open output file '<f>': 'it is the input file <input>'`, with exit
  status 1, and the input is never written. Each output is checked when the
  job is about to open it, under the path it opens, and before a tool that
  writes it is started (hod, `opt`, `llc`, the assembler, the linker). So an
  output that no job writes is never an error, whatever its name (a `-MF`
  without `-MD`, the module file of a unit that is no interface, an object
  under `-###`). Precompiled headers, header units and module files, with
  their dependency files and traces, are written under `-###` too today
  (WP-6378), and so they are checked there.
  After such an error the outputs that were written before, by an earlier job
  of the command or by the same one, are there and complete, and a link is
  not run. What the same job would have written later may or may not be
  there. After a refused report, log or module file its object never is, but
  a dependency file or a `-fconstexpr-profile=` file can be: after a refused
  `m.pcm` of `-fmodule-output -MD` the job still writes `m.d`. The error
  itself holds for every output a job writes, named
  (`-o`, `-MF`, `-MJ`, `-fmodule-output=`, `-ftime-trace=`,
  `-fconstexpr-report=`, `-fconstexpr-profile=`) or by default (`x.o`,
  `x.pcm`, `x.d`, `x.json`, `x.dwo`, `x.gcno`, `a.out`, ...). A trace that
  is an input is an error too, unlike one that cannot be opened. Only
  regular files count: `-x c++ /dev/null -o /dev/null` works. The inputs are
  the command line's input files, with a `-fmodule-header=user|system`
  header as it is found; included headers, `-include` files, imported module
  files, response files, standard input and what only the linker reads (`-l`,
  `-T`, `-Wl,`) are not compared. Nor are outputs that kiln does not name:
  those of options passed through to a tool (`-Wl,-Map=<f>`, `-Wa,-MD,<f>`,
  and `-Xlinker -o -Xlinker <f>`, with which the linker writes `<f>`).
  `kiln-scan-deps` compares its `-o` and each scanned command's `-MF` file
  with the inputs of all the commands it scans, whichever comes first, and
  with the compilation database. clang overwrites the input; g++ has
  the error for `-o` (`tests/output_paths.rs`).
- `-fsyntax-only` leaves the `-o` path alone, as clang: nothing is opened,
  created or cut (WP-6019; before, the file was made empty). Two cases
  have text for `-o` and write there, with the error above when it is an
  input: a dump option (`-fdump-ast`, `-fkiln-dump-cfg`, ...) and a `.S`
  input, whose preprocessed text clang writes there too.

Driver diagnostics, in clang's wording:

- `unknown argument: '<a>'`
- `argument to '<o>' is missing (expected 1 value)`
- `language not recognized: '<x>'`
- `invalid library name in argument '<a>'`
- `invalid value '<s>' in '-std=<s>'`
- `invalid argument '-std=<s>' not allowed with 'C++'` (or `'C'`)
- `no such file or directory: '<f>'`
- `no input files`
- `unsupported target '<t>'` (kiln only)
- `unsupported argument '<v>' to option '--driver-mode='`
- `<action> is not implemented yet` (kiln only; reserved, no driver path reports it today)
- `cannot specify -o when generating multiple output files`
- `-emit-llvm cannot be used when linking`
- `unable to execute command: Executable "<tool>" doesn't exist!`
- `unable to execute command: <program>: <reason>`
- `<backend|linker> command failed with exit code <n> (use -v to see invocation)`
- `<backend|linker> command failed due to signal (use -v to see invocation)`
- warning `<x>: 'linker' input unused [-Wunused-command-line-argument]`
- warning `argument unused during compilation: '<o>' [-Wunused-command-line-argument]`
- warning `'<arch>' does not support '<flag>'; flag ignored [-Woption-ignored]`
- warning `treating '<c type>' input as '<c++ type>' when in C++ mode, this behavior is deprecated [-Wdeprecated]`

## Internal compiler errors

A panic anywhere in the compiler is an internal compiler error (ICE): a
kiln bug, never the program's fault. The `kiln` binary installs a panic
hook before it does anything else (`crates/kiln_driver/src/crash.rs`,
WP-911), so an ICE is reported the way clang reports a crash and not as
Rust's `thread '...' panicked at` text. In-process users of the driver
library (the tests) install no hook and see Rust's default behaviour.

### The report

On standard error, each line prefixed with the program's basename like
other driver diagnostics:

```
kiln++: error: internal compiler error: <panic message, first line>
  <further lines of the message, indented>
kiln++: note: while compiling '<input>' (phase: <phase>, at <file>:<line>:<col>)
kiln++: note: in compiler source <crate file>:<line>:<col> (thread '<name>')
kiln <version> (<git sha>)
kiln++: note: please submit a bug report to https://github.com/christopherfretz/kiln/issues and include the crash reproducer
kiln++: note: set KILN_BACKTRACE=1 to include the compiler backtrace
kiln++: note: preprocessed source and associated run script are located at:
kiln++: note: diagnostic msg: <dir>/<stem>-<random>.ii
kiln++: note: diagnostic msg: <dir>/<stem>-<random>.sh
```

- `<input>` is the input being compiled, `<stdin>` for `-`. A panic
  outside any input (argument handling, linking) says `while running the
  driver`.
- `<phase>` and the location come from the current-activity breadcrumb
  (`kiln_source::activity`), a thread-local cell holding a phase and a
  `Loc`. The pipeline updates it at a few coarse points, and an update is
  one thread-local store:
  - `preprocess`: when an `-E` job starts;
  - `parse`: at each top-level declaration, with its location (so the
    location is the start of the declaration being parsed);
  - `oven`: around each constant evaluation, with the expression's
    location, restoring the previous activity afterwards;
  - `sema`: end-of-translation-unit analysis (pending instantiations,
    final checks);
  - `codegen`: LLVM IR generation;
  - `driver`: everything else.

  `, at <loc>` is left out when no location is known. The location is
  resolved, as a presumed location, only after the panic, in the
  input's own source manager.
- The `in compiler source` line gives the panic's location in kiln's
  source and the thread's name (the compile thread is `kiln`).
- The version line is `kiln <version> (<sha>)`: the version and the
  commit of "Version" (`kiln_driver::version::GIT_SHA`), with `unknown`
  when the build recorded no commit.
- The backtrace: with `KILN_BACKTRACE` or `RUST_BACKTRACE` set to
  anything other than empty or `0`, the backtrace note is replaced by
  `note: compiler backtrace:` followed by the Rust backtrace of the
  panicking thread. Otherwise none is captured.
- The last three lines are the reproducer (below). Under
  `-fno-crash-diagnostics` they are left out.

### Exit status

kiln matches clang 19's driver:

- **1** after the reproducer is written, or after an attempt to write
  it that failed. clang's driver exits 1 once it has printed its
  `diagnostic msg:` lines.
- **70** (`EX_SOFTWARE`) under `-fno-crash-diagnostics`. clang's driver
  then passes on the status of the crashed `-cc1`, and its driver treats
  70 as a `-cc1` crash. Before WP-911 every kiln panic exited 70.

A failure to create the compile thread still exits 70 (see "Output,
diagnostics, exit status").

### The reproducer

Unless `-fno-crash-diagnostics` (or `-fcrash-diagnostics=off`) is given,
kiln writes two files:

- `<dir>/<stem>-<random>.ii`: the crashing input, preprocessed as `-E`
  would do it with the same flags (same macros, include paths and
  `-std=`; dependency output, `-o` and `-v` are dropped), with
  linemarkers. It is `.i` for a C input.
- `<dir>/<stem>-<random>.sh`: a POSIX shell script with three comment
  lines (the compiler identity, the original command line after
  response-file expansion, and the working directory), then `cd` to that
  directory, then the same command with the input replaced by the
  `.ii`. Each word is quoted for the shell. A relative program path is
  made absolute, and the program keeps its name so the driver mode is
  the same.

The parts of the names:

- `<dir>` is `-fcrash-diagnostics-dir=<dir>`, else `$TMPDIR` (when set
  and not empty), else `/tmp`. It is created if missing, as clang does.
- `<stem>` is the input's file stem (`stdin` for `-`).
- `<random>` is six hexadecimal digits. The `.sh` is created exclusively,
  and a name that already exists is retried with new digits.

Edge cases:

- The `.ii` is produced on a separate thread whose panics are caught. If
  preprocessing the input also panics, only the `.sh` is written (it
  runs the original command on the original input), and the report says
  `note: diagnostic msg: preprocessing the input also crashed; only the
  run script was written`.
- For a panic outside any input, only the `.sh` is written, with a
  similar `diagnostic msg:`.
- A directory that cannot be created or a file that cannot be written
  is reported as a `diagnostic msg:` line naming the reason.
- A file on a `diagnostic msg:` line is `<dir>` joined with its name, so
  it is absolute when `<dir>` is. The other `diagnostic msg:` lines are
  prose (the harness tells them apart this way).

`-fcrash-diagnostics` and `-fcrash-diagnostics=compiler|all` turn the
reproducer back on. The last of these flags, `-fno-crash-diagnostics`
and `-fcrash-diagnostics=off` wins.

### Threads

The hook records only the first panic of the process and prints nothing
itself. The panic unwinds to `main`, which prints the report once:

- A panic on a helper thread that the compile thread re-raises (as
  `std::thread::scope` does) is the same crash, so the second record is
  dropped. The link step's scoped threads are the only helper threads
  today; codegen is single-threaded.
- A second panic on the panicking thread before `main` has reported
  (a panic in a destructor during unwinding) makes the Rust runtime
  abort. The hook therefore prints the banner at once, followed by
  `note: a second panic while unwinding aborts the compiler: <message>`,
  with no reproducer. The process then aborts with `SIGABRT`.

### Constraints

- Every Cargo profile keeps `panic = "unwind"`. With `abort` the report
  could still print from the hook, but the reproducer (written after
  unwinding to `main`) and the exit code would be lost.
- Stack exhaustion is not a panic. The stack guard reports it as a fatal
  diagnostic (§1 P4), and an overflow it misses is a `SIGSEGV` that no
  hook sees.
- On the non-crashing path the cost is the breadcrumb stores plus one
  `catch_unwind` frame and a recorded input path per input.

### The test hook

The hidden `-fkiln-crash-for-testing=<phase>` makes kiln panic on purpose
with `crash requested by -fkiln-crash-for-testing=<phase>`. The phases
are `driver`, `preprocess` (also `lex` or `pp`), `parse`, `sema`, `oven`
and `codegen`.

- The panic happens when that phase is entered. For `parse` it happens
  at the first top-level declaration, for `oven` at the first constant
  evaluation, and for `driver` right after argument parsing.
- The request is per thread. A `preprocess` request also crashes the
  reproducer's own preprocessing, which is how the `.sh`-only path is
  tested.
- An unknown phase is `invalid value`. The flag is not listed in
  `--help`.

### Omitted completion places

The hidden `-fkiln-omit-completion-places-for-testing` (WP-5819) gives the
tests of keys with a bare missing place (spec/ast.md §18.14.12) a program
that has one. While it is on, a check that completes a class at a token
without a type (`++p`, `p[1]`, pointer arms of `?:`) does not collect the
choices made there, so a choice no enclosing construct holds is `unplaced`.

- It can only take a place away: a key can lose its certificate and its
  `unaccounted` count can rise; no key gains a certificate and no count
  falls. A program without such a completion has the same dump.
- It has no value and no effect without `-fkiln-written-ref-keys`. It is
  not listed in `--help`.
- It never reaches a compile without it. A PCH snapshot made with it has the
  identity component "written-reference completion places" (spec/pch.md), and
  a module file has the fingerprint field `completion-places`
  (spec/modules.md §11.4), so a compile that differs in the option replays
  the header, also with `-fno-validate-pch`, and refuses the module file. The
  module cache keeps such a build apart.

## `-v`, `--version`, `--help`

- `--version` prints to standard output:

  ```
  kiln version <v> (C++26 frontend, LLVM IR backend)
  Target: <triple>
  Thread model: posix
  InstalledDir: <dir of the executable>
  LLVM backend: <major> (<llvm dir>)
  Build: <12 digits> (<commit>)
  ```

  The `Build:` line is always the last (WP-5749): the first 12 digits of the
  build identity ("Build identity") and `GIT_SHA`, or `(unknown)` when the
  build found no commit (WP-6076); without an identity `Build: none`. `-v`
  has the identity in full. The `LLVM backend:` line (WP-1016) names the
  installation "LLVM discovery" selected; with none, `LLVM backend: none
  (kiln supports LLVM 19 and 22)`. It never says `clang version` (the
  identity rule, "Identity").

- `-v` prints the same to standard error, plus the selected clang
  compatibility level and its source (`Clang compat: <major> (flag|program
  name|default)`, WP-4725) and the selected GCC installation, with the
  reason when a GCC driver's own one was not used ("GCC installation"),
  and a line for each option of GCC's that was ignored ("Options of a GCC
  driver's command").
  For each input
  it then prints clang's search-list block:
  the `ignoring nonexistent directory` and `ignoring duplicate directory`
  notes, the `#include "..." search starts here:` and
  `#include <...> search starts here:` sections, and
  `End of search list.`. That block is byte-identical to clang's (tested).
  The other `-v` lines are not.
- `-v` or `--version` with no inputs exits 0.
- `-print-resource-dir` / `--print-resource-dir` prints the resource
  directory (`-resource-dir`, else the default, "Toolchain") and a
  newline to standard output and exits 0, whatever else is given, as
  clang does (WP-667). It is one of the toolchain probes below.
- `--help` prints the option summary (`kiln_driver::help::HELP`, WP-1027)
  in clang's `--help` layout: `OVERVIEW: kiln, ...`, the usage lines of
  both names (`kiln++` and `kiln`), the two names' language rule, then
  the options by group (actions, language, preprocessor, dependency
  output, target and toolchain, code generation, debug information,
  sanitizers and coverage, modules, linking, diagnostics, compile-time
  evaluation, kiln development, information). `[kiln]` opens the
  description of an option clang does not have. It is a summary: this
  section's "Options" is the complete list, and hidden options
  (`--driver-mode=`, `-fkiln-crash-for-testing=`,
  `-fkiln-omit-completion-places-for-testing`) are not in it.
- Every option `--help` names is accepted: a unit test expands each
  listed form (`[...]` with and without, `<...>` with a sample value),
  parses it with an input, and requires no argument error and no
  diagnostic-option error. The reverse (every accepted option is listed)
  is not required. The text never calls kiln clang ("Identity") and fits
  80 columns.

## Version

kiln's version is the workspace's `[workspace.package] version`
(`Cargo.toml`), semantic versioning with the compatibility scope of
docs/STABILITY.md; it is changed there and nowhere else (WP-927).
`kiln_driver::version` is the only reader:

- `VERSION` (`CARGO_PKG_VERSION`) is what `--version`, `-v`,
  `__VERSION__` (`kiln <v>`), `!llvm.ident` (`kiln version <v>`) and the release archive names
  (`kiln-<v>-<triple>.tar.xz`) show;
- `MAJOR`, `MINOR`, `PATCH` are `__KILN_MAJOR__`, `__KILN_MINOR__`,
  `__KILN_PATCH__` ("Predefines") and `MAJOR` names the installed
  resource directory `lib/kiln/<major>` ("Installation layout");
- `GIT_SHA` is the 12-digit commit the binary was built from, recorded by
  `crates/kiln_driver/build.rs`: `$KILN_GIT_SHA` at build time when it is
  7-40 hex digits, else `git rev-parse --short=12 HEAD` when the workspace
  is the root of a git work tree (a source archive unpacked inside another
  repository does not take that repository's commit), else none, which
  `--version` and a crash report call `unknown`; a build without git or
  `.git` succeeds. `$KILN_GIT_SHA` wins in each case. The commit is right
  after each commit, checkout, reset, merge, rebase or other update of
  `HEAD`, except the limits in "When the commit is read" below (WP-6076).
  A build without such an update runs no script and compiles nothing,
  except the runs named there. `long_version()` is
  `<v> (<sha>)` or `<v> (unknown)`. The identity text is "Identity"
  (WP-920); `-dumpversion` prints the compatibility version, not `<v>`.

### When the commit is read

`git_commit` (`crates/kiln_driver/src/git_commit.rs`, WP-6076) finds the
commit for the build script, and the files whose change makes cargo run
the script again. Only paths that exist are named: cargo runs a script
on every build while a named path is missing. `git rev-parse --git-path`
gives the paths. A submodule has all of them for itself. A linked work
tree has only its own `HEAD` (with `reftable`, one `tables.list`); the
branch's file, `packed-refs` and the reflog are the repository's, shared
by its work trees.

| Case | Watched |
|---|---|
| always, except with `reftable` | `HEAD`: a checkout, a commit on a detached `HEAD` |
| the branch has a file (`refs/heads/<branch>`) | the file; `git pack-refs` and `git gc` remove it, which runs the script once more |
| the branch is only in `packed-refs` | `packed-refs`, and the branch's reflog (`logs/refs/heads/<branch>`), to which git appends each update from any work tree |
| only in `packed-refs`, without a reflog, or no commit yet | `packed-refs` if there is one, and the nearest directory above the branch's file |
| the `reftable` format | only `reftable/tables.list` of the work tree and of the repository; its `HEAD` file never changes |

The reflog is the branch's and not `HEAD`'s, which does not record an
update of the branch from another work tree. A directory is also shared: a
new or changed branch in it runs the script although `HEAD` is the same,
until the branch's next commit gives it a file. With `reftable` that is so
for each update of any branch in any work tree. `git reflog expire`
rewrites the reflog and costs one run. A commit made while kiln is being
built is in the next build.

`git` is asked about the repository the sources are in: `GIT_DIR`,
`GIT_WORK_TREE` and `GIT_COMMON_DIR` do not count, which a hook of another
repository has set. So a checkout of kiln whose git directory only these
variables name has no commit of its own: such a build sets `KILN_GIT_SHA`.
Not seen until something else runs the script: a source tree that
becomes a git repository (or in which git starts to work) after the
build, a linked work tree or a submodule whose `.git` file is taken away
after the build, and a symbolic ref between `HEAD` and the branch that
is pointed at another branch.

Two more limits; WP-6177 is to remove them, and until then such a build
sets `KILN_GIT_SHA`:

- Names that are not UTF-8. While `HEAD` names a branch whose name is
  not, only `HEAD` is watched (without `reftable`): no commit on the
  branch is seen, also not after `git pack-refs`, and the old commit
  stays. The script before WP-6076 watched `packed-refs` too and named
  the right commit again after `git pack-refs`. A work tree has no
  commit (`unknown`) when its own path is not UTF-8, as before, or, for
  a linked one, when the path of its main repository is not; there the
  script before WP-6076 found the commit.
- `HEAD` kept as a symbolic link (git's `core.preferSymlinkRefs`): a
  checkout of another branch is not seen, because the file the link
  points to is what is looked at. A later commit on that branch is seen
  only if the branch of the last build had a file then, and was not only
  in `packed-refs`. It was so before WP-6076.

### Build identity

Every file kiln stores and reads back holds results of the build that
wrote it, and what a constant evaluates to or which function a call
chooses can change with any change of kiln, without a change of a file's
layout or of the version. So each carries the identity of its build, and
a kiln reads only the files of its own identity (WP-5749). Equal
identities mean the same sources, but for a binary built while they were
being changed (the limit below).

- `kiln_driver::version::build_id()` is the one source of the identity: a
  digest of kiln's own sources, which `crates/kiln_driver/build.rs` makes
  (`src/source_digest.rs`) and records in the binary. It covers the
  manifest, build script and `src` tree of every `kiln_*` crate, the
  workspace's manifest, lock file and toolchain file, all of `resource/`
  (the predefined macros' data and the builtin headers, which kiln reads
  when it runs), and the pointer width and byte order of the machine
  kiln is built for. So it needs no git, tells uncommitted changes apart,
  and is the same for a copy of the sources in another directory, for a
  debug and a release build, and for another program that links the same
  kiln. Tests, hidden files, the time, the host and the build directory are
  not in it. Any change of a covered byte is another identity, one of a
  comment or of line endings too: that costs a rebuild, never a wrong
  answer. A distribution that patches kiln's sources has its own identity.
- A limit: the digest is of the files as they are when the build script
  runs, not of the bytes the compiler reads. A binary built while a source
  file changed can hold the new code and the digest from before the change,
  and then reads the files of the build before it, until the next `cargo
  build`, which sees the change and makes both again. Only a tree that
  nobody edits during the build gives an identity that names the binary's
  code.
- `None` when a `kiln_*` crate another one depends on is not beside the
  driver's (one crate vendored alone), or `resource/` is not beside
  `crates/` (a packaged source tree without it): the build warns, and
  `--version` says `Build: none`.
- **The data beside the binary** (`resource/`, "Toolchain") is found when
  kiln runs, and `KILN_RESOURCE_DIR`, `-resource-dir` or an edit can put
  other data there than the build's digest is of. So the identity alone
  does not cover it:
  - *Predefined macros* (`predefines/<triple>.<std>.txt`): compared. A
    module file, with or without a declaration image, records the digest of
    the text its writer read (the fingerprint field `predefines`,
    spec/modules.md §11.4), and a kiln that read another text refuses the
    file as another build's. A precompiled header's snapshot holds the
    macros themselves and is not used when they differ (spec/pch.md); a
    replay of it reads the consumer's. The cache of `std` has them in its
    key. What the command line changes (`-D`, `-U`, `-O2`, `-march=`,
    `-ffast-math`) is not data: a module file is accepted across such
    options, as before, and keeps its writer's macros.
  - *Builtin headers* (`include/`, `include-clang22/`): not compared for a
    module file, a limit (WP-5998). It needs `KILN_RESOURCE_DIR` or
    `-resource-dir` pointed at other headers, or headers edited in place;
    a kiln built from another `resource/` is refused by its digest. A
    module file holds the text its writer read, so with `CHAR_BIT` 16 in
    the writer's `limits.h` and 8 in the importer's,

    ```cpp
    module;
    #include <limits.h>
    export module m;
    export struct Bits { unsigned char b[64 / CHAR_BIT]; };
    export constexpr int bits = CHAR_BIT;
    ```

    an importer gets `bits == 16` and `sizeof(Bits) == 4` where its own
    `limits.h` gives 8 and 8: another value and another layout, without a
    message. clang 22 does the same with `-resource-dir`. A type that both
    define differently is a redefinition error. A precompiled header's
    snapshot does compare the headers: the paths its lookups give, and for
    each file, a system header too, the size, then the time, then the
    contents. So it is not used, with a warning, and the header is read
    again. The cache of `std` compares each header's size and modification
    time.
  - `share/*_ignorelist.txt` is read for `-fsanitize=` when code is
    generated, which no stored file holds a result of.
    `include-paths/` is reference data that kiln does not read.
- A cargo feature that changes what a program means is named after the
  digest: `+odr-verify-mutation` (`kiln_sema::ODR_VERIFY_MUTATION`), which
  drops records on purpose, and `+held-verify-mutation`
  (`kiln_sema::HELD_VERIFY_MUTATION`), which leaves initializers in the tree
  on purpose; with both, in the order `+held-verify-mutation+odr-verify-mutation`.
  The others are not named: `op-stats`, `split`,
  `inst-work-counter` and `pp-profile` only count or time,
  `leaf-check` compares two answers and stops on a difference,
  `std-intern` keeps the same types in another table, and `dist` leaves
  out the source tree's path. `tests/build_identity.rs` fails for a
  feature that is in neither list, for a file outside the `src` trees
  that is compiled in and not in the digest, and for a file of
  `resource/` that is not.
- A limit: when kiln is a git dependency of another workspace, that
  workspace's lock file chooses the version of `hashbrown`, the one crate
  from outside that the driver links, and a build script cannot see the
  choice. It reads and writes no byte of a stored file: the tables it
  keeps are rebuilt from the rows when a file is read.
- The default GCC and LLVM directories a packager compiles in
  (`KILN_DEFAULT_GCC`, `KILN_DEFAULT_LLVM_DIR`) are not in the identity.
  They act through the search list, which a precompiled header and the
  cache of `std` compare. For a module file the search list is not
  compared: it holds the headers it was built with.
- `kiln_pp::bmi::same_build(writer, reader)` is the one comparison: the
  module file, the cache's stamp, the precompiled header's record and its
  snapshot each call it on the two identities, after the kiln versions. No
  identity equals nothing, another missing one included: such a build
  refuses every stored file, its own too, and does not use the cache of
  `std`.
- `kiln_pp` and the crates above it do not have the identity compiled in;
  the driver hands it down in `ModuleOptions::build`. A program that uses
  `kiln_pp` or `kiln_parse` without the driver sets the field itself; left
  empty, every module file is refused, with an error that names the field.
  A program that links the driver and calls `front_end::run_front_end` has
  the driver's identity: it reads the module files of the `kiln++` built
  from the same sources, and no others.

| the file | where the identity is | another build's file |
|---|---|---|
| a module file, with its constants and declaration image | its header; the predefined macros' data in its fingerprint | a fatal error (spec/modules.md §11.4) |
| an entry of the `std` cache | its stamp, and the module file's own | a miss: built again and written over, without a message but for `-v` (spec/modules.md §11.12) |
| a precompiled header's record | its `kiln` line (`unknown` for none) | the header is processed again, with `-Wpch-snapshot-unused` naming both builds, or the missing identity of the reader (spec/pch.md) |
| a precompiled header's snapshot | its `kiln build` component | the header is processed again, with `-Wpch-snapshot-unused` (spec/pch.md) |

The kiln version and the format versions are compared first, so a file of
another version or layout keeps its own message.

## Identity (operator decision Q3, WP-920)

kiln keeps clang's macros, so headers and build systems that test them
take their clang paths: `__clang__`, `__clang_major__`/`__clang_minor__`/
`__clang_patchlevel__` (the compatibility level, `-fclang-compat=`),
`__clang_version__`, `__llvm__`, and GCC's `__GNUC__ 4.2.1`. It does not
call itself clang in text: `--version`, `-v` and `-###` print `kiln
version <v> ...` ("`-v`, `--version`, `--help`"), and `__VERSION__` is
`"kiln <v>"`. No output of kiln's own says `clang version`; the one
exception is a link run with `-v`, which relays the backing clang++'s own
banner to standard error (the link is that program's work). `<v>` is
`kiln_driver::version::VERSION` ("Version"), which every identity string
reads.

`-dumpversion` prints the **compatibility version**, the one the clang
macros spell (`22.1.8`, `19.1.7` under `-fclang-compat=19`), not kiln's
own `<v>`: configure scripts compare it with clang release thresholds
(a CMake or autotools check for "clang >= 15" would fail on `0.0.1`), and
it agrees with `__clang_major__.__clang_minor__.__clang_patchlevel__`.
clang prints the same triple; GCC prints its major version only.

What the build systems key on (WP-920; docs/COMPATIBILITY.md "Build
systems" has the detail): CMake identifies the compiler from the macros
(`Clang`, the compatibility version); autotools from `__GNUC__` (GNU)
and libtool from `-print-prog-name=ld` and `-v` link lines; Meson from
`--version` text, where it requires the word `clang` and so does not
recognise kiln without the harness's shim (`scripts/oss/kiln-cxx`,
`KILN_OSS_VERSION_SHIM`).

## Toolchain probes (WP-920)

Each prints one answer to standard output and exits 0 without compiling,
whatever inputs are given; with several, the first in clang's order
(`Driver::HandleImmediateArgs`) wins: `-dumpmachine`, `-dumpversion`,
`-print-search-dirs`, `-print-resource-dir`, `-print-file-name=`,
`-print-prog-name=`, `-print-libgcc-file-name`, `-print-multiarch`,
`-print-target-triple`, `-print-sysroot`. Unknown arguments are still
reported next to the answer (clang stays silent).

| probe | answer |
|---|---|
| `-dumpversion` | the compatibility version ("Identity") |
| `-dumpmachine`, `-print-target-triple` | the normalized target triple (`x86_64-unknown-linux-gnu`) |
| `-print-multiarch` | the Debian multiarch name (`x86_64-linux-gnu`, `aarch64-linux-gnu`); GCC's probe, which clang 19 rejects |
| `-print-sysroot` | `--sysroot`, else an empty line; GCC's probe |
| `-print-resource-dir` | the resource directory |
| `-print-file-name=<f>` | `<resource dir>/<f>` if it exists; for `libc++.modules.json`, libc++'s module manifest ("Module cache"); else the backing clang++'s answer (which searches the GCC installation and library paths and echoes `<f>` when nothing matches) |
| `-print-prog-name=<p>`, `-print-libgcc-file-name`, `-print-search-dirs` | the backing clang++'s answer, run with the toolchain arguments kiln links with (`--target=`, `--sysroot=`, `--gcc-toolchain=`, `--gcc-install-dir=`; `toolchain_link_args`): links go through that program, so its tools, runtime library and search directories are the honest ones |

## Reproducible time

`__DATE__`, `__TIME__` and `__TIMESTAMP__` come from a fixed epoch (UTC)
when one is given:

1. `-fkiln-reproducible-time` uses epoch 0.
2. Else `$KILN_REPRODUCIBLE_TIME`, where a non-number means 0.
3. Else `$SOURCE_DATE_EPOCH`, as clang does.

All three are spelled from that one epoch (`time::spellings`), so
`__TIMESTAMP__` is the epoch's `Www Mmm dd hh:mm:ss yyyy` (epoch 0:
`Thu Jan  1 00:00:00 1970`) in every file of the unit, whatever the
file's modification time (WP-2323; clang 19 and 22 also take
`__TIMESTAMP__` from `SOURCE_DATE_EPOCH`). `--help` says so on the
flag's line. Tests: `crates/kiln_driver/tests/driver.rs`
`reproducible_timestamp` (two files with different modification times,
under the flag and under `SOURCE_DATE_EPOCH`),
`tests/conformance/cpp.predefined/reproducible-timestamp.cpp`.

Otherwise `__DATE__` and `__TIME__` come from the clock, and
`__TIMESTAMP__` is the current file's modification time in local time,
as clang's (WP-2331, spec/pp.md "Builtin macros"): the driver passes
its environment's `TZ` to the preprocessor (`PpOptions::tz`). The test
harness does not pin the compiler's time: a corpus test that needs it
passes `-fkiln-reproducible-time` (and skips clang). Tests:
`crates/kiln_driver/tests/driver.rs` `file_timestamps`,
`tests/conformance/cpp.predefined/timestamp-file-time.cpp`.

## Deviations from clang 19

Each deviation is covered by a test or a test note.

1. **(none remains)** C is lexed with C's rules (spec/lex.md "C mode",
   WP-1275); it still maps to the closest C++ lexer standard (c89/c99 as
   C++98, c11/c17 as C++11, c23 as C++17) for everything C and C++ share.
2. **Driver modes and names.** `--driver-mode=` takes only `g++` and
   `gcc` (clang also takes `cpp`, `cl`, `flang`, `dxc`). `kiln++` is a
   symlink made by the build script, not a second binary target. Standard input is compiled in the mode's
   language with any action, where clang asks for `-E` or `-x` unless
   preprocessing. An input with an unknown extension is C++ for `-E` and
   `-fsyntax-only` (clang takes it as a linker input). Pass `-x c++` to
   compile a C header as C++ without the deprecation warning.
3. **(none remains)** `-dD`, `-dI` and `-MG`, once listed here, are
   implemented (the `-dD` / `-dI` rows above and "Dependency output").
4. **`-F` is ignored** with the warning `ignoring framework directory
   '<dir>' (kiln does not search frameworks)`, which `-Qunused-arguments`
   does not silence. kiln does not search frameworks.
5. **No `note: use '...' for '...' standard`** list after an invalid
   `-std=`.
6. **`-v` output differs** except the search-list block. kiln prints no
   `cc1` command line.
7. **No `# N "<built-in>" 3` line** before the main file. clang prints the
   move to the include location of its `<command line>` marker; kiln's
   predefines differ in line count because of the `__KILN__` macros. This
   is text-only: token-wise output is identical.
8. **Only aarch64 and x86_64 Linux targets.**
9. **(none remains)** C feature queries are clang's C answers
   (spec/pp.md "Feature queries in C", WP-1275).
10. **No `cc1` frontend command in `-###`/`-v`.** The frontend runs in
    process and prints as ` (in-process) frontend "<in>" -> "<out>"`;
    the backend is a separate `llc` (clang runs it inside `cc1`), and
    the assembler is `llc -filetype=obj`, not `cc1as` (an assembly
    input's is a separate `clang++ -c -x assembler`, "Assembler
    inputs", which prints its own diagnostics and then the driver's
    `assembler command failed`).
11. **The IR is optimized by a separate `opt` run** of LLVM's default
    pipeline ("IR optimization" above), not inside the frontend, and
    kiln's unoptimized IR differs from clang's in places (no lifetime
    markers outside coroutines, spec/codegen.md §7p), so `-O2` output
    matches clang's in shape, not bit for bit. The IR-diff corpus runs
    at `-O0`.
12. **`.ll` and `.bc` inputs are linker inputs**, not compiled (clang
    would run its backend on them).
13. **`-E -MD` writes no dependency file after an error** (clang writes
    it unless a header was missing); the other actions match clang.
14. **Debug information gaps:** `-g` emits clang 19's DWARF for what
    kiln lowers, with the gaps listed in docs/status/debuginfo.md (each
    either a hard error or a documented follow-up); the debug flags kiln
    does not implement are errors ("Debug information flags").
15. **`-fdump-record-layouts` dumps every complete class**, as
    `-fdump-record-layouts-complete` does. clang dumps only the classes
    it lays out, in the order it lays them out (spec/abi.md A5).
16. **`-fdump-vtable-layouts` works under `-fsyntax-only`** and dumps
    every dynamic class once, in the record-layout dump's order. clang dumps a vtable
    only when code generation emits it (so never under `-fsyntax-only`),
    in emission order, sometimes repeating a construction vtable, and
    prints its `Original map` debugging sections, which kiln omits.
17. **`-Xclang` is the driver's parser.** `-Xclang` forwards to the driver parser, not to a `cc1`,
    so only options the driver knows are accepted after it.
18. **Target features** ("Target features" above): the CPU names other
    than `generic` and `native`, `-march=armv8-r`, and the extensions kiln does
    not model (`sme*`, `fp8*`, clang 19's `b16b16`/`sve-b16b16`, ...) are
    errors where clang accepts them; on x86-64 `-target-feature` is
    ignored (clang passes it on), and the flags listed under "x86-64
    target features", "Not modelled", differ; on AArch64 a `-target-feature`
    value without `+`/`-` is an error (clang warns).
19. **Codegen flags** ("Codegen flags" above, WP-605): `-fno-plt` puts
    `nonlazybind` only on functions with no definition in the TU, where
    clang also marks a function used before its later definition and
    template instantiations; x86-64 `-march=<cpu>` is not expanded
    for `wildcatlake` / `novalake` (spec/landed/driver/WP-630.md), and
    `-march=native` has `/proc/cpuinfo`'s features but not clang's host
    CPU name or tuning (WP-1000);
    `-march=native` emits no `"target-cpu"` and `-mtune=native` no
    `"tune-cpu"` (clang resolves the host); `-fwrapv-pointer` is accepted at `-fclang-compat=19`
    (clang 19 has no such flag); the
    profile-guided optimization flags ("Coverage flags")
    and the sanitizers "Sanitizers" does not
    list are errors; and the Oven ignores `-fwrapv` and `-ftrapv`.
20. **`-fmacro-prefix-map=` keeps `.` components and repeated `/`.** Once
    any `-fmacro-prefix-map=`/`-ffile-prefix-map=` is given, clang also
    applies `llvm::sys::path::remove_dots` (no `..` folding) to every
    `__FILE__` and source-location file name, mapped or not (cc1's
    `UseTargetPathSeparator`; `-fno-file-reproducible` turns it off);
    kiln replaces the prefix only, so `-I /p//inc/./` with a map that does
    not swallow the `//` and `/./` keeps them where clang drops them.
21. **No MS extensions mode, no PAuth-LR from `-march=`** (WP-846).
    `-fms-extensions` (and `-fms-compatibility`) is `unknown argument`:
    clang's mode adds MS keywords, `__declspec` attributes and language
    builtins such as `__dmb`/`__dsb`/`__isb`/`__yield` on AArch64, and
    accepting the flag without them would hide the gaps (spec/pp.md
    "Feature queries"). `-mbranch-protection=standard` never adds
    PAuth-LR (`pc`), because kiln models no `-march=` extension that
    enables it; `pac-ret+pc` does. Tests: `conformance/target.acle/ms-barrier-builtins-*.cpp`,
    `ir-branch-protection-*.cpp`.

## Tests

- `crates/kiln_driver/tests/driver.rs`: argv to exit status, standard
  output, standard error and files, run in-process through
  `kiln_driver::run` with fake streams. Covers:
  - every option;
  - the error summaries and exit codes;
  - `-M*` rules;
  - `-v` against clang's search block;
  - reproducible time;
  - the driver modes (`driver_modes`): the name, `--driver-mode=`, `-x`
    precedence, the C++-mode warning under `-W` options, `kiln` taking
    `.c`/`.h`/`.i`/stdin as C;
  - WP-920: the toolchain probes (`dumpversion_is_the_clang_compat_version`,
    `target_probes`, `delegated_probes`), `__VERSION__`
    (`version_macro_names_kiln`), the reflection default
    (`reflection_default_follows_the_standard`), `-dD`/`-dI`
    (`dump_defines_and_includes`), `-MG` (`missing_headers_as_generated`),
    `-MJ` (`compilation_database_fragment`, plus `cdb.rs` unit tests) and
    linker-only inputs (`linker_inputs_alone_are_inputs`).
- `crates/kiln_driver/tests/time_trace.rs` (WP-1115): "Time trace": the
  path of every command-line shape, compared with `clang++-19`'s; the
  JSON's structure (members, phases, nesting, metadata, totals); the
  event names and details of a TU with a header, a class template and a
  `consteval` call, plain and verbose; the granularity; no flag, no file.
  `driver.rs` `time_trace_syntax_only`: the unused warnings and the
  invalid granularity.
- `crates/kiln_driver/tests/constexpr_profile.rs` (WP-1116): "Constexpr
  profile": exact steps and calls of a recursion, a loop and a memoized
  consteval recursion (also in a variable's initializer, with its trial);
  heap peak and reclaimed bytes of `new`/`delete`; a failed evaluation
  and a failed trial; NDJSON well-formedness; ranking tie-breaks and
  run-to-run determinism; the text layout, the limit, the file outputs
  and an unwritable file; the summary's lines; codegen jobs; nothing
  printed without the flags and an unchanged `-fconstexpr-report` with
  them; an importer of a BMI. `module_cache.rs`
  `constexpr_profile_is_the_importers_only`: an in-process module build
  prints nothing. `constexpr_opts.rs` unit tests: the spellings and
  their errors.
- `crates/kiln_driver/tests/verify.rs`: `-verify` end to end under both
  names (`kiln` and `kiln++`): the report pinned against clang 19, and
  compared live with `clang++-19 -Xclang -verify` when it is installed.
  `args.rs` unit tests cover the option semantics.
- `crates/kiln_driver/tests/pch.rs` (WP-1023): CMake's producer and
  consumer command lines, with their depfiles byte-compared with clang 19
  when it is installed; object and link; output naming; include order and
  the producer's working directory; each option, target and macro mismatch
  under both compat levels; stale, deleted, missing and foreign PCH files;
  `-MMD`; `include_probes_for_pch` (WP-1037), the `-include` probe's
  cases (`.pch`, `.gch` file and directory, first-only, `-include-pch`
  order, `-Werror`, the per-job warnings), each compared with clang++-19
  using its own PCHs when it is installed. `args.rs`
  `longest_option_wins`, `pch_flags` and `probed_includes`, `pch.rs`
  `record_round_trip`. The harness's `pch:` tests are
  `tests/conformance/cpp.include/pch-*.cpp`, and
  `scripts/oss/selftest.sh` builds a CMake `target_precompile_headers`
  project.
- `crates/kiln_driver/tests/codegen.rs`: the codegen path end to end
  (`.ll`, `.s`, `.o`, linking and running, output naming, `-###`, `-v`,
  unused-input warnings, missing tools; `kiln_and_kilnpp`: both names as
  real executables, `--version`, `.c` under each). It runs `kiln++`
  (the build script's symlink beside `CARGO_BIN_EXE_kiln`). Steps needing `llc-19`/`clang++-19`
  are skipped without them. `codegen_flags_classes` compiles `int
  main(){}` with each class-1 and class-2 flag of "Codegen flags" (exit 0,
  no output on stderr) and checks the class-3 error and the bad-value
  errors; `codegen_flags_backend` checks the `llc` arguments under `-###`,
  `-Wp,-MD,<f>` and a `-ffunction-sections` object. The IR effects are
  `tests/codegen/{stack_protector*,unwind_tables_*,no_plt*,wrapv,no_strict_overflow,no_delete_null_pointer_checks}.cpp`;
  `-Wp,-D` is `tests/conformance/cpp.predefined/wp-preprocessor-args.cpp`.
- `crates/kiln_driver/tests/crash.rs` (WP-911): internal compiler
  errors through the real `kiln++` with `-fkiln-crash-for-testing=`. It
  checks:
  - the banner line by line and exit 1;
  - the `.ii` (linemarkers, the source) and the `.sh` (quoting, the input
    replaced), and that replaying the `.sh` crashes again;
  - `$TMPDIR` as the default directory;
  - `-fno-crash-diagnostics` (exit 70, nothing written);
  - backtraces only on request;
  - a preprocessing crash (`.sh` only);
  - a crash outside any input (`.sh` only);
  - standard input.

  The `crash.rs` unit tests cover quoting, the run script, the
  suffixes and the thread funnel. The `kiln_source::activity` unit tests
  cover the breadcrumb, and `tests/conformance/driver.crash/` the
  harness's `expect: ice` tests (spec/harness.md).
- `crates/kiln_driver/tests/record_layouts.rs`: the `tests/layout/`
  corpus (at least 40 programs). Each is dumped by
  `kiln++ -fdump-record-layouts` and by `clang -Xclang
  -fdump-record-layouts-complete` on both triples, and the dumps are
  compared byte for byte (clang's builtin records are dropped). The test
  also covers both spellings and the dump of an `-S -emit-llvm` job
  (WP-1745).
- `crates/kiln_driver/tests/vtable_layouts.rs`: small programs (every
  dynamic class with an out-of-line key function, no constructors) are
  dumped by `kiln++ -fsyntax-only -fdump-vtable-layouts` and by
  `clang -S -emit-llvm -Xclang -fdump-vtable-layouts` on both triples;
  the dumps are compared as sets of blocks without clang's `Original
  map` sections. Also the dump of an `-S -emit-llvm` job (WP-1745).
  The exhaustive differential is `kiln_abi`'s `vtable_vs_clang`
  (spec/abi.md §7).
- `crates/kiln_codegen/tests/ir_vs_clang.rs`: the IR-diff corpus through
  `kiln_driver::run` (spec/codegen.md §6).
- `crates/kiln_driver/tests/scan_deps.rs` (WP-982): the dependency
  scanner against clang-scan-deps 22's output (spec/modules.md Tests);
  `scripts/oss/selftest.sh` `cmake_modules`: a CMake `FILE_SET
  CXX_MODULES` build with Ninja, run and rebuilt incrementally, with a
  `CXX_MODULE_STD` target (WP-984).
- `crates/kiln_driver/tests/module_cache.rs` (WP-984): the `std` module
  cache against a miniature libc++ sysroot (miss then hit, both modules,
  invalidation, racing misses, an unwritable root, location and
  switches, `-print-file-name=libc++.modules.json`).
- `run` conformance tests compile and link through the driver.
- Unit tests sit in each module.
- Parity: `cargo xtask test tests/differential/pp tests/conformance/cpp.*
  tests/conformance/lex* --report-parity docs/status/pp-parity.md`. This
  runs `kiln++ -E` against `clang++ -E` on the corpus, including every libc++
  19 header, the sysroot headers, and the torture tests.
