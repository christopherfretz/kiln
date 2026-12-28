//! The command line: a clang-compatible parser for the options kiln
//! implements (`spec/driver.md` "Options"). Anything else is an
//! `unknown argument` error, never silently ignored.

use kiln_codegen::{AutoVarInit, ComplexRange, Visibility};
use kiln_pp::{ClangCompat, CmdMacro, DirGroup, OptLevel, PicModel};
use kiln_sema::LaxVectorConversions;
use kiln_source::SourcePathStyle;

use crate::gcc_options::GccOption;
use crate::toolchain::StdLib;

/// The language of an input (`-x`, else the file extension and the driver
/// mode; spec/driver.md "Input languages").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lang {
    /// C (`-x c`, `-x c-header`, `.c`, `.h` and `.i` under `kiln`).
    C,
    /// C++ (`-x c++`, `-x c++-header`, everything else).
    Cxx,
}

/// A C input type that C++ mode compiles as C++, as clang's
/// `lookupCXXTypeForCType`: clang's names of the type before and after
/// (`treating '<c>' input as '<c++>' when in C++ mode`).
pub type Promotion = (&'static str, &'static str);

impl Lang {
    /// The language of a `-x` value.
    pub fn from_x(v: &str) -> Option<Lang> {
        match v {
            "c" | "c-header" | "cpp-output" => Some(Lang::C),
            "c++"
            | "c++-header"
            | "c++-cpp-output"
            | "c++-module"
            | "c++-user-header"
            | "c++-system-header"
            | "c++-header-unit-header" => Some(Lang::Cxx),
            _ => None,
        }
    }

    /// clang's C input type of a file by its extension (`.c`, `.h`, `.i`;
    /// case-sensitive, as clang's table: `.C` and `.H` are C++), as the
    /// [`Promotion`] C++ mode applies to it; `None` for anything else.
    pub fn c_type_of(p: &str) -> Option<Promotion> {
        match std::path::Path::new(p).extension().and_then(|e| e.to_str()) {
            Some("c") => Some(("c", "c++")),
            Some("h") => Some(("c-header", "c++-header")),
            Some("i") => Some(("cpp-output", "c++-cpp-output")),
            _ => None,
        }
    }

    /// The language of an input without `-x` in `mode`. Under `kiln`
    /// (`Gcc`) `.c`, `.h` and `.i` are C and standard input (`-`) is C;
    /// everything else is C++. Under `kiln++` (`Gxx`) everything is C++,
    /// and a C extension also returns its [`Promotion`] (the
    /// `-Wdeprecated` warning).
    pub fn of_input(p: &str, mode: DriverMode) -> (Lang, Option<Promotion>) {
        match mode {
            DriverMode::Gxx if p == "-" => (Lang::Cxx, None),
            DriverMode::Gxx => (Lang::Cxx, Lang::c_type_of(p)),
            DriverMode::Gcc if p == "-" => (Lang::C, None),
            DriverMode::Gcc if Lang::c_type_of(p).is_some() => (Lang::C, None),
            DriverMode::Gcc => (Lang::Cxx, None),
        }
    }
}

/// An assembly input (spec/driver.md "Assembler inputs", WP-1331).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AsmKind {
    /// `.s`, `-x assembler`: assembled as is.
    Plain,
    /// `.S`, `.sx`, `-x assembler-with-cpp`: preprocessed (kiln's
    /// preprocessor in assembler-with-cpp mode), then assembled.
    Cpp,
}

impl AsmKind {
    /// The assembly type of a file by its extension, as clang's
    /// `lookupTypeForExtension` (case-sensitive: `.s` is plain, `.S` and
    /// `.sx` are preprocessed).
    pub fn of_path(p: &str) -> Option<AsmKind> {
        match std::path::Path::new(p).extension().and_then(|e| e.to_str()) {
            Some("s") => Some(AsmKind::Plain),
            Some("S" | "sx") => Some(AsmKind::Cpp),
            _ => None,
        }
    }

    /// clang's name of the type, as in `'<type>' input unused`.
    pub fn type_name(self) -> &'static str {
        match self {
            AsmKind::Plain => "assembler",
            AsmKind::Cpp => "assembler-with-cpp",
        }
    }
}

/// The input type a `-x` sets: a language (whether it is a `-header`
/// type, and the header-unit types' lookup), or assembly.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum XType {
    Lang(Lang, bool, Option<HeaderUnitLookup>, Option<SourceType>),
    Asm(AsmKind),
}

/// A `-x` source type that `-fmodule-header` treats apart (WP-1801):
/// clang's `c++-module` and `[c++-]cpp-output`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceType {
    /// `-x c++-module`.
    Module,
    /// `-x cpp-output` / `-x c++-cpp-output`.
    Preprocessed,
}

/// What a `-fmodule-header` run does with an input (spec/modules.md
/// §11.6; WP-1801): clang's final phase is then the precompile phase, so
/// an input is built (a header unit, a precompiled header, and a module
/// unit where clang precompiles one), preprocessed (a source, whose
/// phases end before it), or unused (clang's `'<kind>' input unused`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModuleHeaderJob {
    /// Built (or, under `-fsyntax-only`, checked) as the action says.
    Build,
    /// Preprocessed, to `-o` or standard output.
    Preprocess,
    /// Unused: `compiler`, `assembler` or `linker`.
    Unused(&'static str),
}

/// How a header-unit input names its header (spec/modules.md §11.6
/// "Header-unit module files"): `-fmodule-header` /
/// `-x c++-header-unit-header` take the path as given,
/// `-fmodule-header=user` / `-x c++-user-header` look it up as
/// `#include "..."` does from the working directory, and
/// `-fmodule-header=system` / `-x c++-system-header` as `#include <...>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderUnitLookup {
    /// The path as given.
    Path,
    /// A quoted lookup.
    User,
    /// An angled lookup.
    System,
}

/// The driver mode, as clang's (`--driver-mode=`, else the program name;
/// spec/driver.md "Driver modes"): what an input without `-x` is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DriverMode {
    /// `kiln` (`--driver-mode=gcc`): C by extension, else C++.
    #[default]
    Gcc,
    /// `kiln++` (`--driver-mode=g++`): every input is C++.
    Gxx,
}

impl DriverMode {
    /// The mode of a program name (`argv[0]`), as clang's driver name
    /// parsing: the basename without `.exe`, then, if that does not decide
    /// it, without a trailing version (`kiln++-0.1`, `clang++-19`). A name
    /// ending in `++` (`kiln++`, `c++`) is C++ mode; anything else is `Gcc`
    /// (clang's preprocessor-only `*-cpp` names too: there is no such mode).
    pub fn from_program_name(argv0: &str) -> DriverMode {
        let base = program_basename(argv0);
        let base = base.strip_suffix(".exe").unwrap_or(base);
        let cxx = |n: &str| n.ends_with("++");
        let unversioned = base.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
        let unversioned = unversioned.strip_suffix('-').unwrap_or(unversioned);
        if cxx(base) || cxx(unversioned) { DriverMode::Gxx } else { DriverMode::Gcc }
    }

    /// The mode a `--driver-mode=` value selects (`g++`, `gcc`); `None`
    /// for anything else (clang's `cpp`, `cl`, ... are not implemented).
    pub fn from_flag(v: &str) -> Option<DriverMode> {
        match v {
            "g++" => Some(DriverMode::Gxx),
            "gcc" => Some(DriverMode::Gcc),
            _ => None,
        }
    }
}

/// The basename of `argv0` (the name driver diagnostics carry, as clang's
/// `clang++-19: error:`); `kiln` when it is empty.
pub fn program_basename(argv0: &str) -> &str {
    match argv0.rsplit('/').next() {
        Some(b) if !b.is_empty() => b,
        _ => "kiln",
    }
}

/// Whether `name`, a file name, is a compiler launcher's: a program that
/// runs the compiler its first argument names.
pub(crate) fn is_compiler_launcher(name: &str) -> bool {
    matches!(name, "ccache" | "sccache" | "distcc" | "icecc")
}

/// The compiler and its arguments when the command is
/// `<launcher> <compiler> <arguments>`, as compilation databases contain
/// it (spec/driver.md "Compiler launchers", WP-5681). The settings of
/// `ccache KEY=VALUE... <compiler>` are skipped. `None` for any other
/// program, and for a launcher followed by an option, a response file or
/// an input file, which names no compiler.
pub(crate) fn split_launcher<'a>(
    argv0: &str,
    argv: &'a [String],
) -> Option<(&'a str, &'a [String])> {
    let launcher = program_basename(argv0);
    let is_setting = |word: &String| {
        word.split_once('=').is_some_and(|(key, _)| {
            !key.is_empty() && key.bytes().all(|b| b.is_ascii_lowercase() || b == b'_')
        })
    };
    let settings = argv.iter().take_while(|w| launcher == "ccache" && is_setting(w)).count();
    let (next, rest) = argv[settings..].split_first()?;
    let input = || {
        AsmKind::of_path(next).is_some()
            || crate::codegen_cmd::is_source_path(next)
            || std::path::Path::new(next)
                .extension()
                .is_some_and(|e| e == "o" || e == "a" || e == "so")
    };
    (is_compiler_launcher(launcher)
        && !next.is_empty()
        && !next.starts_with(['-', '@'])
        && !input())
    .then_some((next, rest))
}

/// An input file (`-` is standard input).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Input {
    /// The path as given.
    pub path: String,
    /// The language set by the last `-x` before it, if any.
    pub lang: Option<Lang>,
    /// That `-x` was `c-header` or `c++-header` (WP-1023: the input is
    /// precompiled; see [`Args::is_header_input`]).
    pub header: bool,
    /// An assembly input: `-x assembler[-with-cpp]`, or without `-x` a
    /// `.s` / `.S` / `.sx` file (WP-1331). `lang` is `None` then.
    pub asm: Option<AsmKind>,
    /// `-x c++-user-header`, `-x c++-system-header` or
    /// `-x c++-header-unit-header`: the input is built as a header unit
    /// (see [`Args::header_unit_of`]).
    pub header_unit: Option<HeaderUnitLookup>,
    /// `-x c++-module` or `-x [c++-]cpp-output` (WP-1801).
    pub source_type: Option<SourceType>,
}

/// The `-ftime-trace` family (spec/driver.md "Time trace").
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TimeTraceArgs {
    /// `-ftime-trace` or `-ftime-trace=<path>` was given.
    pub on: bool,
    /// The last `-ftime-trace=<path>`'s path (`None` after a bare
    /// `-ftime-trace`, or an empty path).
    pub path: Option<String>,
    /// `-ftime-trace-granularity=<n>`, as written (checked when used).
    pub granularity: Option<String>,
    /// `-ftime-trace-verbose`.
    pub verbose: bool,
    /// Every flag of the family as written, in order (for clang's
    /// "argument unused" warnings when no trace is written).
    pub written: Vec<String>,
}

impl TimeTraceArgs {
    fn flag(&mut self, arg: &str, path: Option<&str>) {
        self.on = true;
        self.path = path.filter(|p| !p.is_empty()).map(str::to_owned);
        self.written.push(arg.to_owned());
    }
}

/// `-M` / `-MM` / `-MD` / `-MMD`: which headers the dependency output lists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DepHeaders {
    /// `-M` / `-MD`: every header.
    All,
    /// `-MM` / `-MMD`: no system headers.
    User,
}

/// Dependency-output options.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DepArgs {
    /// `-M` / `-MM`: the dependencies are the output (implies `-E`, `-w`).
    pub only: Option<DepHeaders>,
    /// `-MD` / `-MMD`: dependencies to a `.d` file as a side effect.
    pub side: Option<DepHeaders>,
    /// `-MF <file>`.
    pub file: Option<String>,
    /// `-MT <t>` (false) / `-MQ <t>` (true: make-quoted), in order.
    pub targets: Vec<(String, bool)>,
    /// `-MP`: a phony target per header.
    pub phony: bool,
    /// `-MG`: a header that is not found is listed as a dependency by its
    /// spelled name (a generated header) instead of being an error
    /// (WP-596, WP-920; valid only with `-M` / `-MM`).
    pub missing_generated: bool,
    /// `-MJ <file>`: write clang's JSON compilation-database fragment
    /// for each compile job (WP-920).
    pub cdb_fragment: Option<String>,
    /// `-fmodule-file-deps` (true) / `-fno-module-file-deps` (false), the
    /// last one: list the module files an import read (WP-1051). Unset,
    /// `--precompile` lists them (clang's driver passes
    /// `-module-file-deps` there) and so does an import of the toolchain's
    /// `std` module cache; nothing else does.
    pub module_files: Option<bool>,
}

impl DepArgs {
    /// Which headers to list, if dependencies were requested at all.
    pub fn headers(&self) -> Option<DepHeaders> {
        self.only.or(self.side)
    }
}

/// The toolchain probes: options that print one fact about the toolchain
/// and stop, whatever else is given (clang `HandleImmediateArgs`;
/// spec/driver.md "Toolchain probes", WP-920).
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProbeArgs {
    /// `-dumpversion`: the clang compatibility version (`22.1.8`).
    pub dumpversion: bool,
    /// `-dumpmachine`: the target triple.
    pub dumpmachine: bool,
    /// `-print-search-dirs` (the linking clang++'s answer).
    pub search_dirs: bool,
    /// `-print-libgcc-file-name` (the linking clang++'s answer).
    pub libgcc_file_name: bool,
    /// The last `-print-file-name=<name>`.
    pub file_name: Option<String>,
    /// The last `-print-prog-name=<name>` (the linking clang++'s answer).
    pub prog_name: Option<String>,
    /// `-print-target-triple`.
    pub target_triple: bool,
    /// `-print-multiarch`: Debian's multiarch name of the target.
    pub multiarch: bool,
    /// `-print-sysroot`: `--sysroot`, else an empty line.
    pub sysroot: bool,
}

impl ProbeArgs {
    /// Whether any probe was given.
    pub fn any(&self) -> bool {
        *self != ProbeArgs::default()
    }
}

/// `-E` printing options.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PrintArgs {
    /// `-P`: no line markers.
    pub no_line_markers: bool,
    /// `-C`: keep comments.
    pub comments: bool,
    /// `-CC`: keep comments, also in macros.
    pub macro_comments: bool,
    /// `-dM`: print only the macro definitions.
    pub macros_only: bool,
    /// `-dD`: print macro definitions too.
    pub defines_too: bool,
    /// `-dI`: print `#include` directives too.
    pub includes_too: bool,
}

/// The `-fclang-compat` level without the flag: clang 22 (WP-394; the
/// oracle switch, spec/driver.md); the library default
/// (`ClangCompat::default()`, WP-413) is the same.
pub const DEFAULT_CLANG_COMPAT: ClangCompat = ClangCompat::Clang22;

/// Where [`PredefArgs::clang_compat`] came from (WP-4725).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClangCompatSource {
    /// Neither `-fclang-compat=` nor a versioned clang program name selected a
    /// level; [`DEFAULT_CLANG_COMPAT`] applies.
    #[default]
    Default,
    /// Inferred from a versioned clang driver or scanner name
    /// (`[<triple>-](clang|clang++|clang-cpp|clang-c++|clang-g++)-NN` or
    /// `[<triple>-]clang-scan-deps-NN`).
    ProgramName,
    /// Set explicitly by `-fclang-compat=<major>`.
    Flag,
}

impl ClangCompatSource {
    /// Short label for `-v` output.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::ProgramName => "program name",
            Self::Flag => "flag",
        }
    }
}

/// Clang driver stems eligible for version-suffix compat inference
/// (WP-4725, WP-4729).
const CLANG_COMPAT_DRIVERS: &[&str] = &["clang++", "clang-cpp", "clang-c++", "clang-g++", "clang"];

/// Whether `prefix` is empty or a valid `<triple>-` prefix before a clang
/// driver or scanner name (WP-4729).
///
/// Accepts target triples containing letters, digits, dashes, underscores, and
/// dots (such as `x86_64-linux-gnu-`, `aarch64-unknown-linux-gnu-`,
/// `x86_64--linux-gnu-`, `armv7a-linux-gnueabihf-`, `aarch64-apple-darwin24-`)
/// while rejecting a bare `-`, trailing `--`, or non-triple characters.
pub(crate) fn valid_optional_triple_prefix(prefix: &str) -> bool {
    if prefix.is_empty() {
        return true;
    }
    let Some(triple) = prefix.strip_suffix('-') else {
        return false;
    };
    !triple.is_empty()
        && !triple.starts_with('-')
        && !triple.ends_with('-')
        && triple.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

/// Parses `[<triple>-](clang|clang++|clang-cpp|clang-c++|clang-g++)-NN`
/// (after taking the basename and stripping `.exe`), returning `NN` as a
/// `u32` whether or not `NN` is a supported [`ClangCompat`] major.
fn versioned_clang_major(argv0: &str) -> Option<u32> {
    let base = program_basename(argv0);
    let base = base.strip_suffix(".exe").unwrap_or(base);
    let (stem, suffix) = base.rsplit_once('-')?;
    if suffix.is_empty() || !suffix.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let is_clang = CLANG_COMPAT_DRIVERS
        .iter()
        .any(|drv| stem.strip_suffix(drv).is_some_and(valid_optional_triple_prefix));
    if !is_clang {
        return None;
    }
    suffix.parse().ok()
}

/// The clang compatibility level inferred from a versioned clang driver name
/// (`argv[0]`, WP-4725, WP-4729): take the basename, strip `.exe`, match
/// `[<triple>-](clang|clang++|clang-cpp|clang-c++|clang-g++)-NN` where `NN` is
/// all ASCII digits, and parse via [`ClangCompat::from_major`]. Unversioned
/// names, non-clang names (`kiln++-0.1`, `kiln++-19`, `c++-14`,
/// `x86_64-linux-gnu-g++-19`, `x86_64-linux-gnu-gcc-19`, `foo-19`), and
/// unsupported majors return `None`.
pub fn clang_compat_from_program_name(argv0: &str) -> Option<ClangCompat> {
    versioned_clang_major(argv0).and_then(ClangCompat::from_major)
}

/// Flags that change predefined macros; `None` keeps clang's default.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PredefArgs {
    /// `-O<n>`.
    pub opt: OptLevel,
    /// `-Ofast` was the last `-O`.
    pub ofast: bool,
    /// `-f[no-]exceptions`.
    pub exceptions: Option<bool>,
    /// `-f[no-]rtti`.
    pub rtti: Option<bool>,
    /// `-f[no-]access-control`.
    pub access_control: Option<bool>,
    /// `-f[no-]char8_t`.
    pub char8_t: Option<bool>,
    /// `-fsigned-char` / `-funsigned-char` (and their `-fno-` inverses,
    /// last wins): the signedness of plain `char` (\[basic.fundamental]/7);
    /// `None` keeps the target's (signed on x86-64, unsigned on `AArch64`).
    pub char_signed: Option<bool>,
    /// `-f[no-]pic`, `-f[no-]PIC`, `-f[no-]pie`, `-f[no-]PIE` (last wins).
    pub pic: Option<PicModel>,
    /// `-ffreestanding` / `-fhosted`.
    pub freestanding: Option<bool>,
    /// `-f[no-]builtin` (the last wins); `-ffreestanding` implies it
    /// either way (see [`Args::no_builtin`]).
    pub no_builtin: Option<bool>,
    /// `-pthread`.
    pub pthread: bool,
    /// `-f[no-]threadsafe-statics`.
    pub threadsafe_statics: Option<bool>,
    /// `-f[no-]sized-deallocation`.
    pub sized_deallocation: Option<bool>,
    /// The last of `-f[no-]aligned-allocation`, `-f[no-]aligned-new` and
    /// `-faligned-new=N` (WP-1487): whether a new-expression of an
    /// over-aligned type calls the `std::align_val_t` allocation
    /// functions ([expr.new]/19). `None`: on from C++17
    /// ([`PredefArgs::aligned_allocation_for`]).
    pub aligned_allocation: Option<bool>,
    /// The last `-fnew-alignment=N` or `-faligned-new=N` with `N > 1`
    /// (clang `NewAlignOverride`): the alignment `::operator new(size_t)`
    /// guarantees, `__STDCPP_DEFAULT_NEW_ALIGNMENT__`, in place of the
    /// target's. `None` keeps the target's.
    pub new_alignment: Option<u64>,
    /// `-f[no-]short-enums` (last wins): an enumeration without a fixed
    /// underlying type takes the smallest integer type that holds its
    /// values, as with `__attribute__((packed))` (WP-1461).
    pub short_enums: bool,
    /// `-f[no-]coro-aligned-allocation`: aligned coroutine frame
    /// allocation (default off, as clang).
    pub coro_aligned_allocation: bool,
    /// `-fno-inline` (last of it and `-finline`): `__NO_INLINE__` at every
    /// `-O` level, and every definition but an `always_inline` one is
    /// `noinline` (clang `CodeGenOptions::OnlyAlwaysInlining`).
    pub no_inline: bool,
    /// `-fgnu89-inline` (C only; a later `-fno-gnu89-inline` resets it):
    /// GNU89 `inline` semantics and `__GNUC_GNU_INLINE__`; `None` is the
    /// standard's default (GNU89 before C99, as clang's
    /// `LangOptions::GNUInline`).
    pub gnu89_inline: Option<bool>,
    /// The last of `-f[no-]reflection` (P2996; WP-267, WP-920): the
    /// `^^`/`[: :]` tokens and the kiln reflection intrinsics. `None`: on
    /// at C++26 and off below it ([`PredefArgs::reflection_for`]).
    pub reflection: Option<bool>,
    /// The last of `-f[no-]contracts` (GCC 16.1; spec/contracts.md §1):
    /// contract syntax and `__cpp_contracts`. `None`: on exactly at C++26
    /// ([`PredefArgs::contracts_for`]).
    pub contracts: Option<bool>,
    /// `-fcontracts` or `-fno-contracts` was given: GCC 16.1's `g++`
    /// then links `libstdc++exp` (spec/driver.md "Link options").
    pub contracts_flag: bool,
    /// `-fclang-compat=<major>`: whose predefined macros and feature-query
    /// answers kiln reproduces (spec/pp.md "clang compatibility level").
    pub clang_compat: ClangCompat,
    /// Where [`Self::clang_compat`] came from (WP-4725).
    pub clang_compat_source: ClangCompatSource,
}

impl PredefArgs {
    /// Whether reflection is on for an input in `std` (operator decision
    /// Q7, WP-920): the last `-f[no-]reflection`, else on exactly at
    /// C++26 (`-std=c++26` / `gnu++26` / `c++2c`). Below C++26 an explicit
    /// `-freflection` is accepted but the lexer still makes no reflection
    /// tokens and `__cpp_impl_reflection` stays undefined, as before
    /// (spec/reflection.md §1.4).
    pub fn reflection_for(&self, std: &crate::toolchain::LangStd) -> bool {
        self.reflection.unwrap_or(std.cplusplus && std.lex >= kiln_lex::Std::Cxx26)
    }

    /// Sized deallocation ([expr.delete]/10, P0722): `-f[no-]sized-deallocation`,
    /// else on from C++14 (clang `LangOptions::SizedDeallocation`, whose
    /// default is C++14; before it a global `operator delete(void*,
    /// std::size_t)` is a placement deallocation function, never called by
    /// a delete-expression; WP-1460).
    pub fn sized_deallocation_for(&self, std: &crate::toolchain::LangStd) -> bool {
        self.sized_deallocation.unwrap_or(std.lex >= kiln_lex::Std::Cxx14)
    }

    /// Aligned allocation ([expr.new]/19, P0035): the last
    /// `-f[no-]aligned-allocation` / `-f[no-]aligned-new` /
    /// `-faligned-new=N`, else on from C++17 (clang
    /// `LangOptions::AlignedAllocation`; GCC's `-faligned-new` default).
    pub fn aligned_allocation_for(&self, std: &crate::toolchain::LangStd) -> bool {
        self.aligned_allocation.unwrap_or(std.lex >= kiln_lex::Std::Cxx17)
    }

    /// Whether contracts are on for an input in `std` (GCC 16.1's
    /// `-fcontracts`): the last `-f[no-]contracts`, else on exactly at
    /// C++26. C++ only: `pre`, `post` and `__cpp_contracts` follow it,
    /// `contract_assert` stays a C++26 keyword (spec/contracts.md §1).
    pub fn contracts_for(&self, std: &crate::toolchain::LangStd) -> bool {
        std.cplusplus && self.contracts.unwrap_or(std.lex >= kiln_lex::Std::Cxx26)
    }

    /// GNU89 inline semantics: C only, `-fgnu89-inline` or a standard
    /// before C99 (clang `LangOptions::GNUInline`; spec/driver.md).
    pub fn gnu89_inline_for(&self, std: &crate::toolchain::LangStd) -> bool {
        std.c.is_some_and(|c| self.gnu89_inline.unwrap_or(c < kiln_lex::CStd::C99))
    }
}

/// What to do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Action {
    /// No action flag: compile and link (`codegen_cmd`).
    #[default]
    Link,
    /// `-E` (or `-M` / `-MM`).
    Preprocess,
    /// `-fsyntax-only` (not implemented yet; WP-048).
    SyntaxOnly,
    /// `-c` / `-S` / `-emit-llvm` (`codegen_cmd`; [`CompileArgs`] says
    /// which).
    Compile,
    /// `--precompile`: a module interface or partition to its module file
    /// only (spec/modules.md §11.6). It wins over `-c`, `-S` and
    /// `-emit-llvm`, as in clang.
    Precompile,
}

/// Which of `-c`, `-S` and `-emit-llvm` were given (`spec/driver.md`
/// "Code generation"). `-S` wins over `-c`, as in clang.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CompileArgs {
    /// `-c`: stop after the object file.
    pub object: bool,
    /// `-S`: stop after the assembly (or `.ll` with `-emit-llvm`).
    pub assembly: bool,
    /// `-emit-llvm`: LLVM IR instead of assembly (`-S`) or an object (`-c`).
    pub emit_llvm: bool,
}

/// A linker option, passed through to the link step in command-line order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkOpt {
    /// How many inputs precede it on the command line.
    pub pos: usize,
    /// The option as passed on (`-lm`, `-L/dir`, `-Wl,...`, `-fuse-ld=...`,
    /// `-static`, ...; a separate `-l m` becomes `-lm`).
    pub arg: String,
    /// What a compile-only run (`-c`, `-S`) says about it.
    pub kind: LinkOptKind,
}

/// The arguments between `--start-no-unused-arguments` and
/// `--end-no-unused-arguments` (clang claims them, so none is reported
/// unused; an unmatched marker is accepted and ends nothing). WP-1633.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoUnused {
    /// The arguments as written, the inputs' paths and the assembler
    /// options' texts.
    pub texts: Vec<String>,
    /// Indices into [`Args::link`].
    pub link: Vec<usize>,
}

impl NoUnused {
    /// Whether the unused-argument warning for `text` is suppressed.
    pub fn quiet(&self, text: &str) -> bool {
        self.texts.iter().any(|t| t == text)
    }
}

/// How a compile-only run reports an unused [`LinkOpt`], as clang does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkOptKind {
    /// `<opt>: 'linker' input unused` (`-l`, `-Wl,`, `-r`).
    Input,
    /// `argument unused during compilation: '<opt>'` (`-L`, `-fuse-ld=`,
    /// `-shared`, `-rdynamic`, `-pie`, `-no-pie`, `-nostartfiles`,
    /// `-nolibc`, `-static-pie`, `-static-libgcc`, `-static-libstdc++`,
    /// `-shared-libgcc`; WP-1453).
    Option,
    /// Nothing (`-static`, `-nostdlib`, `-nodefaultlibs`, `-nostdlib++`).
    Silent,
    /// The value of `-Xlinker <arg>` (`arg` is the value): passed as
    /// `-Xlinker <arg>`, unused as `-Xlinker <arg>: 'linker' input unused`.
    Xlinker,
    /// The directory of `-rpath <dir>` (`arg` is the directory): passed as
    /// `-rpath <dir>`, unused as `-rpath <dir>: 'linker' input unused`
    /// (WP-1288).
    Rpath,
    /// The value of `-z <arg>` (separate only, as clang's): passed as
    /// `-z <arg>`, unused as `-z <arg>: 'linker' input unused` (WP-1453).
    Z,
    /// The symbol of `-u <sym>` / `-u<sym>`: passed as `-u <sym>`, unused
    /// as `argument unused during compilation: '-u <sym>'` (WP-1453).
    Undefined,
    /// The script of `-T <file>` / `-T<file>`: passed as `-T <file>`,
    /// unused as `argument unused during compilation: '-T <file>'`
    /// (WP-1453).
    Script,
}

impl LinkOptKind {
    /// The option spelled before `arg` on the link line and in the unused
    /// warning: `-Xlinker`, `-rpath`, `-z`, `-u`, `-T`, or none.
    pub fn separate(self) -> Option<&'static str> {
        match self {
            Self::Xlinker => Some("-Xlinker"),
            Self::Rpath => Some("-rpath"),
            Self::Z => Some("-z"),
            Self::Undefined => Some("-u"),
            Self::Script => Some("-T"),
            Self::Input | Self::Option | Self::Silent => None,
        }
    }

    /// Whether clang counts it as a linker input: warned `'linker' input
    /// unused` when compiling, and enough on its own to run the link
    /// step (`clang++ -Wl,--version`).
    pub fn is_input(self) -> bool {
        matches!(self, Self::Input | Self::Xlinker | Self::Rpath | Self::Z)
    }
}

/// An assembler option: `-Wa,<a>,<b>` or `-Xassembler <a>` (WP-1288).
/// A C or C++ source has no assembler step (`llc` writes the object), so
/// the values are checked against the integrated assembler options clang
/// accepts and otherwise have no effect, except `--compress-debug-sections`,
/// which acts as `-gz` (spec/driver.md "Assembler options"); an assembly
/// input's assembler receives them as written (WP-1331).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AsmOpt {
    /// The option as written: `-Wa,--noexecstack` or `-Xassembler`.
    pub arg: String,
    /// The option named in "unsupported argument": `-Wa,` or `-Xassembler`.
    pub opt: &'static str,
    /// The values, in order (`-Wa,` split at commas).
    pub values: Vec<String>,
}

/// A command-line error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArgError {
    /// An option kiln does not know.
    Unknown(String),
    /// An option kiln does not know, with clang's suggestion: `(option,
    /// the nearest known spelling)` (`-fno-trapv`, WP-1044).
    UnknownSuggest(String, String),
    /// An option whose value is missing.
    MissingValue(String),
    /// An option with a bad value: `(option as written, value)`.
    InvalidValue(String, String),
    /// A `-verify=` prefix that is not a letter followed by letters,
    /// digits, `-` and `_`.
    InvalidVerifyPrefix(String),
    /// `-stdlib=` with an unknown library.
    InvalidStdlib(String),
    /// An option with a bad integer value: `(argument, value)`.
    InvalidInt(String, String),
    /// An alignment option whose value is not a power of two:
    /// `(argument, value)` (clang `err_fe_invalid_alignment`).
    InvalidAlignment(String, String),
    /// A flag with a value outside its set: `(argument, value)`
    /// ("invalid value '{v}' in '{arg}'").
    InvalidFlagValue(String, String),
    /// An option whose value kiln does not support: `(option, value)`
    /// ("unsupported argument '{v}' to option '{opt}'"; `--driver-mode=`).
    UnsupportedValue(String, String),
    /// The Clang MSVC-compatible driver mode was selected.
    ClangClMode {
        /// The command line selected the mode explicitly.
        explicit: bool,
    },
    /// The command may read a response file with Windows quoting.
    WindowsResponseFiles,
    /// An option that changes Clang's configuration files or search path.
    ClangConfigOption(String),
    /// An option the target does not support: `(option, triple)`
    /// ("unsupported option '{opt}' for target '{triple}'").
    UnsupportedForTarget(String, String),
    /// A value the target does not support: `(option, value, triple)`
    /// ("unsupported argument '{v}' to option '{opt}' for target
    /// '{triple}'"; `-mtls-dialect=`, WP-1411).
    UnsupportedValueForTarget(String, String, String),
    /// A GCC/clang flag kiln recognises but deliberately does not
    /// implement (`-ffat-lto-objects`, profile-guided optimization,
    /// spec/driver.md "Codegen flags"): "'{arg}' is not supported by kiln".
    UnsupportedByKiln(String),
    /// "invalid argument '{0}' only allowed with '{1}'"
    /// (`-fcoverage-mapping` without `-fprofile-instr-generate`).
    OnlyAllowedWith(String, String),
    /// "invalid argument '{0}' to -{1}" (`-fpatchable-function-entry=`).
    InvalidArgumentToOption(String, String),
    /// `-fpatchable-function-entry=N,M` with `M > N`.
    PatchableEntryOffset,
    /// "invalid argument '{0}' not allowed with '{1}'" (incompatible
    /// sanitizers).
    NotAllowedWith(String, String),
    /// "no such file or directory: '{0}'" (`-fsanitize-ignorelist=`).
    NoSuchFile(String),
    /// "malformed sanitizer ignorelist: '{0}'": LLVM `SpecialCaseList`'s
    /// message (WP-1032).
    MalformedIgnorelist(String),
    /// "malformed sanitizer coverage allowlist / ignorelist: '{1}'"
    /// (`true`: the allowlist; WP-1863).
    MalformedCoverageList(bool, String),
    /// The warning "argument '{0}' is deprecated, use '{1}' instead"
    /// (`-Wdeprecated`; the legacy `-fsanitize-coverage=` values,
    /// WP-1863).
    DeprecatedArg(String, String),
    /// `-fsanitize=memtag-stack` on `AArch64` without the `mte` feature
    /// (WP-1138; clang's "requires hardware support (+memtag)").
    MemtagStackRequiresMte,
    /// `-ffp-eval-method=` with a value-changing option: 0
    /// `-fapprox-func`, 1 reassociation, 2 `-freciprocal-math` (WP-1798).
    IncompatibleFpEvalMethod(u8),
}

/// `p` as an absolute path, `.` and `..` resolved lexically against
/// `cwd` (`-fkiln-pp-shadow-volatile=`).
fn lexical_abs(cwd: &str, p: &str) -> String {
    let mut parts: Vec<&str> =
        if p.starts_with('/') { Vec::new() } else { cwd.split('/').collect() };
    for c in p.split('/') {
        match c {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            c => parts.push(c),
        }
    }
    parts.retain(|c| !c.is_empty());
    format!("/{}", parts.join("/"))
}

/// `name` (resolved against `cwd`) lies under one of `prefixes` (each
/// from [`lexical_abs`]) at a path-component boundary
/// (`-fkiln-pp-shadow-volatile=`).
fn under_prefix(prefixes: &[String], cwd: &str, name: &str) -> bool {
    let n = lexical_abs(cwd, name);
    prefixes.iter().any(|p| {
        p == "/" || n.strip_prefix(p.as_str()).is_some_and(|r| r.is_empty() || r.starts_with('/'))
    })
}

/// Secondary identity for a regular file with another hard link.
fn hard_link_at(p: &std::path::Path) -> Option<(u64, u64)> {
    kiln_source::hard_link_identity(&std::fs::metadata(p).ok()?)
}

/// The `-fkiln-pp-shadow-volatile=` prefixes, resolved against the
/// working directory: a name is volatile when, resolved lexically or with
/// its symbolic links resolved, it lies under a prefix (resolved the same
/// two ways). A file prefix also matches one of its hard links. Prefixes
/// are resolved once when the classifier is built. A missing prefix
/// matches lexically.
struct VolatileRoots {
    cwd: String,
    prefixes: Vec<String>,
    canonical_prefixes: Vec<std::path::PathBuf>,
    hard_links: Vec<(u64, u64)>,
}

impl VolatileRoots {
    fn new(cwd: String, roots: &[String]) -> VolatileRoots {
        let mut prefixes = Vec::new();
        let mut canonical_prefixes = Vec::new();
        let mut hard_links = Vec::new();
        for p in roots {
            prefixes.push(lexical_abs(&cwd, p));
            let path = std::path::Path::new(&cwd).join(p);
            if let Ok(canonical) = std::fs::canonicalize(&path) {
                if let Some(spelling) = canonical.to_str() {
                    prefixes.push(spelling.to_owned());
                }
                canonical_prefixes.push(canonical);
            }
            if let Some(id) = hard_link_at(&path) {
                hard_links.push(id);
            }
        }
        VolatileRoots { cwd, prefixes, canonical_prefixes, hard_links }
    }

    /// Whether the file found as `name` is volatile.
    fn contains(&self, name: &str) -> bool {
        if under_prefix(&self.prefixes, &self.cwd, name) {
            return true;
        }
        let Ok(c) = std::fs::canonicalize(std::path::Path::new(&self.cwd).join(name)) else {
            return false;
        };
        if c.to_str().is_some_and(|c| under_prefix(&self.prefixes, &self.cwd, c)) {
            return true;
        }
        self.canonical_prefixes.iter().any(|prefix| {
            c.ancestors().any(|ancestor| kiln_source::canonical_paths_equal(prefix, ancestor))
        }) || (!self.hard_links.is_empty()
            && hard_link_at(&c).is_some_and(|id| self.hard_links.contains(&id)))
    }
}

/// The parsed command line.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Args {
    /// The command line as given (for `ClangFeatures::from_args`), after
    /// the compiler's name and without [`Self::gcc_ignored_options`].
    pub argv: Vec<String>,
    /// The compiler program spelling as supplied, including directories.
    /// After a [`Self::launcher`], the launcher's first argument.
    pub argv0: String,
    /// The compiler launcher in front of the compiler (`ccache g++ ...`),
    /// as written. It is skipped (WP-5681).
    pub launcher: Option<String>,
    /// The options that kiln does not know and ignored because the program
    /// is a GCC driver: as written, in the command's order, `--param` with
    /// its value (`--param inline-unit-growth=40`). They are not in
    /// [`Self::argv`] (spec/driver.md "Options of a GCC driver's command",
    /// WP-6144).
    pub gcc_ignored_options: Vec<String>,
    /// Where those options are in the words that were parsed (a launcher's
    /// included), in ascending order. A word that is spelled like one can be
    /// the value of another option.
    pub gcc_ignored_words: Vec<usize>,
    /// Whether Clang's installed directory needs facts outside the
    /// canonical executable and invocation paths.
    pub clang_install_dir_option: Option<crate::compiler_identity::ClangInstallDirOption>,
    /// Clang's last original `-canonical-prefixes` / `-no-canonical-prefixes` option.
    pub clang_no_canonical_prefixes: bool,
    /// Clang's driver mode option from the original, unspliced command.
    pub clang_driver_mode_option: Option<crate::compiler_identity::ClangDriverModeOption>,
    /// The directory the command was launched in, before `-working-directory`.
    pub command_directory: kiln_source::WorkDir,
    /// Driver options that select Clang's configuration files.
    pub clang_config: crate::clang_config::ConfigOptions,
    /// The program name driver diagnostics carry (`kiln`, `kiln++`).
    pub program: String,
    /// The driver mode: the program name's, else the last
    /// `--driver-mode=`.
    pub mode: DriverMode,
    /// Input files, in order.
    pub inputs: Vec<Input>,
    /// `-fdump-ast[=<opts>]`: the options, `""` for none. It makes the
    /// job `-fsyntax-only` (WP-1745).
    pub dump_ast: Option<String>,
    /// `-fdump-ast-filter=<substr>`.
    pub dump_ast_filter: Option<String>,
    /// `-fdump-record-layouts` or `-fdump-record-layouts-complete`
    /// (`-fsyntax-only` and codegen jobs; clang's `-Xclang` options of
    /// those names): the layout of every complete class, spec/driver.md.
    pub dump_record_layouts: bool,
    /// `-verify[=<prefixes>]` (clang's `-Xclang` option; every job):
    /// check the diagnostics against `expected-*` comments, spec/driver.md
    /// "-verify". `None` without `-verify`, or with an invalid prefix.
    pub verify: Option<kiln_diag::verify::VerifyOptions>,
    /// `-fdump-vtable-layouts` (`-fsyntax-only` and codegen; clang's `-Xclang` option
    /// of that name): the vtable group of every complete dynamic class,
    /// spec/driver.md.
    pub dump_vtable_layouts: bool,
    /// `-fkiln-dump-cfg` (`-fsyntax-only` and codegen): the control-flow graph of
    /// every analysed function body, in clang's `debug.DumpCFG` layout
    /// (spec/sema.md §7.5.1).
    pub dump_cfg: bool,
    /// `-fkiln-dump-used-but-undefined`: report used entities without
    /// definitions in this translation unit (spec/driver.md, WP-4517).
    pub dump_used_but_undefined: bool,
    /// `-fkiln-dump-written-refs` (`-fsyntax-only` and codegen): record the
    /// written-reference table and print it (spec/ast.md §18.6).
    pub dump_written_refs: bool,
    /// `-fkiln-dump-written-ref-census` (hidden, WP-4245 §7.2): record the
    /// written-reference table and substitution keys and print one
    /// machine-readable completeness-census line per committed key.
    pub dump_written_ref_census: bool,
    /// `-fkiln-dump-selection-coverage` (`-fsyntax-only` and codegen):
    /// record the written-reference table with substitution keys and print
    /// the selection coverage of every pattern site and its census
    /// (spec/ast.md §18.19, WP-5165).
    pub dump_selection_coverage: bool,
    /// `-fkiln-dump-written-ref-spellings`: `-fkiln-dump-written-refs`
    /// with substitution keys, and each key's spelling lines (spec/ast.md
    /// §18.14.13, WP-5118).
    pub dump_written_ref_spellings: bool,
    /// `-fkiln-dump-key-entities`: `-fkiln-dump-written-refs` with
    /// substitution keys, and the files and namespaces of each key with
    /// skipped places (spec/ast.md §18.14.15, WP-5745).
    pub dump_key_entities: bool,
    /// `-fkiln-dump-deduction-inputs`: record written references and
    /// substitution keys and dump each live function-template deduction-input
    /// provenance record (spec/ast.md §18.14.12, WP-5232).
    pub dump_deduction_inputs: bool,
    /// `-fkiln-written-refs`: record the written-reference table
    /// (spec/ast.md §18) without printing it, for a PCH or module-file
    /// producer whose consumers record (§18.10); `-fkiln-dump-written-refs`
    /// sets it too. Not part of either identity.
    pub written_refs: bool,
    /// `-fkiln-written-ref-keys`: record the written-reference table's
    /// substitution keys (spec/ast.md §18.14) too; sets `written_refs`.
    /// Outside a precompiled header's identity, part of an implicit
    /// module's cache key.
    pub written_ref_keys: bool,
    /// `-fkiln-written-ref-marks`: record the written-reference table's
    /// lookup-time marks and directive index (spec/ast.md §18.17) too;
    /// sets `written_refs`. Outside a precompiled header's identity and an
    /// implicit module's cache key (a module image carries no marks).
    pub written_ref_marks: bool,
    /// Discarded-only marks on substitution keys (spec/ast.md §18.14.14):
    /// `-fkiln-discard-marks=on|off` (default `on` when keys are recorded,
    /// `off` skips the use graph and marks; no effect without
    /// `-fkiln-written-ref-keys`), and the hidden two-pass check switches
    /// `-fkiln-discard-trials-log=<path>` and
    /// `-fkiln-discard-trials-skip=<path>`. Outside a precompiled header's
    /// identity and an implicit module's cache key.
    pub discard_check: kiln_sema::DiscardCheck,
    /// `-fkiln-static-init-facts`: record each static variable's
    /// static-initialization fact (spec/ast.md §25) for a tooling client;
    /// codegen then reads it. Outside a precompiled header's identity (a
    /// prefix records none).
    pub static_init_facts: bool,
    /// `-fkiln-decl-extents`: record the declaration-extent table
    /// (spec/ast.md §19) for a tooling client; `-fkiln-dump-decl-extents`
    /// sets it too. Part of a precompiled header's identity (a snapshot
    /// carries the table its producer recorded).
    pub decl_extents: bool,
    /// `-fkiln-clause-extents`: record the clause-extent table
    /// (spec/ast.md §27, WP-3703) for a tooling client. Part of a
    /// precompiled header's and module cache's identity (carried by
    /// snapshots and module images).
    pub clause_extents: bool,
    /// `-fkiln-fn-names`: record the function-name span table
    /// (spec/ast.md §24) without printing it, for a tooling client;
    /// `-fkiln-dump-fn-names` sets it too. Not part of either identity
    /// (stage A carries nothing).
    pub fn_names: bool,
    /// `-fkiln-dump-fn-names` (`-fsyntax-only` and codegen): record the
    /// function-name span table and print it (spec/ast.md §24.6).
    pub dump_fn_names: bool,
    /// `-fkiln-odr-uses`: record the per-entity odr-use records
    /// (spec/ast.md §29.6) for a tooling client; `-fkiln-dump-odr-uses`
    /// sets it too. Not part of either identity: a snapshot and a module
    /// image carry no records, so a consumer that records answers
    /// `Unknown(not-recorded)` for what it cannot see.
    pub odr_uses: bool,
    /// Record the requesting chain of each end-of-unit instantiation
    /// (`FrontEndOptions::drain_inst_chains`, spec/diag.md §10.6). Not a
    /// command-line option.
    pub drain_inst_chains: bool,
    /// `-fkiln-dump-odr-uses` (`-fsyntax-only` and codegen): record the
    /// odr-use records and print the answer for every function and
    /// variable of the main file (spec/ast.md §29.6.8).
    pub dump_odr_uses: bool,
    /// A module built in process for an importer: it records no odr-use
    /// records and checks none, whatever the environment says
    /// (spec/ast.md §29.6.6). Not a command-line option.
    pub odr_uses_off: bool,
    /// `-fkiln-dump-decl-extents` (`-fsyntax-only` and codegen): print the
    /// declaration-extent table (spec/ast.md §19.6).
    pub dump_decl_extents: bool,
    /// `-fkiln-dump-expr-extents` (`-fsyntax-only`): print the written
    /// extent of every expression of the written bodies (spec/ast.md
    /// §21.4).
    pub dump_expr_extents: bool,
    /// `-fkiln-dump-stmt-extents` (`-fsyntax-only`): print the written
    /// extent of every statement of the written bodies (spec/ast.md
    /// §26.5).
    pub dump_stmt_extents: bool,
    /// `-fkiln-dump-friend-forms` (`-fsyntax-only`): print every friend's
    /// written form (spec/ast.md §23.6).
    pub dump_friend_forms: bool,
    /// `-fkiln-dump-friend-bindings` (`-fsyntax-only`): print friend lookup decisions.
    pub dump_friend_bindings: bool,
    /// `-fkiln-pp-record[=full|structure]`: keep the preprocessing record
    /// (spec/pp.md "Preprocessing record") and print nothing (to measure it).
    pub pp_record: bool,
    /// Scope of the preprocessing record (`-fkiln-pp-record=full` or
    /// `-fkiln-pp-record=structure`, default `Full`; WP-3729).
    pub pp_record_scope: kiln_pp::PpRecordScope,
    /// `-fkiln-pp-record-resolve-skipped`: opt-in sub-option of
    /// `-fkiln-pp-record` that resolves header-name operands of skipped-group
    /// inclusion directives without perturbing state (WP-3865).
    pub pp_record_resolve_skipped: bool,
    /// `-fkiln-dump-pp-record`: keep the preprocessing record and print it
    /// (with `-E` in place of the preprocessed text, after the origins of
    /// the output's macro-expanded tokens).
    pub dump_pp_record: bool,
    /// `-fkiln-dump-pp-record=source-order`: the dump, with each
    /// condition's reads in source order ([`kiln_pp::DumpOptions`]).
    pub dump_pp_record_source_order: bool,
    /// `-fkiln-dump-pp-record=fates`: with `-E`, the dump followed by the
    /// fates of each written argument and replacement-list token and the
    /// closed-world check of the tokens received
    /// ([`kiln_pp::PpRecord::dump_fates`]).
    pub dump_pp_record_fates: bool,
    /// `-fkiln-pp-shadow-volatile=<prefix>` (repeatable): shadow
    /// preprocessing (`PpOptions::shadow`, spec/pp.md "Shadow
    /// preprocessing"), a file being volatile when its name, without a
    /// leading `./`, starts with one of these at a path-component
    /// boundary.
    pub pp_shadow_volatile: Vec<String>,
    /// `-fkiln-pp-shadow-havoc=f1|all` (`None`: not given, `f1`).
    pub pp_shadow_havoc: Option<kiln_pp::Havoc>,
    /// `-fkiln-pp-shadow-params` (reserved: `Shadow::params`).
    pub pp_shadow_params: bool,
    /// `-fkiln-builtin-literals`: keep the builtin-macro literal table
    /// (`PpOptions::builtin_literals`, spec/ast.md §22): which builtin
    /// macro each literal came from, shown by `-fdump-ast`.
    pub builtin_literals: bool,
    /// `-fkiln-cfg-stats` (`-fsyntax-only` and codegen): one line per analysed
    /// function body with its graph's size and build time
    /// (spec/sema.md §7.5.1).
    pub cfg_stats: bool,
    /// `-fkiln-memory-report` (`-fsyntax-only` and codegen jobs): after
    /// the diagnostics, one `memory:` line per accounting row of the
    /// translation unit ([`kiln_parse::ParsedTu::memory`]) and a total,
    /// on stderr (spec/driver.md).
    pub memory_report: bool,
    /// `-fno-crash-diagnostics` (or `-fcrash-diagnostics=off`; the last
    /// of these and `-fcrash-diagnostics[=compiler|all]` wins): no crash
    /// reproducer after an internal compiler error (spec/driver.md
    /// "Internal compiler errors").
    pub no_crash_diagnostics: bool,
    /// `-fcrash-diagnostics-dir=<dir>`: where the crash reproducer goes
    /// (default `$TMPDIR`, else `/tmp`).
    pub crash_diagnostics_dir: Option<String>,
    /// The hidden `-fkiln-crash-for-testing=<phase>`: panic on purpose in
    /// that phase ([`kiln_source::activity`]), to test the internal
    /// compiler error report.
    pub crash_for_testing: Option<kiln_source::activity::Phase>,
    /// The hidden `-fkiln-omit-completion-places-for-testing`: the choice
    /// made by a completion that no type names keeps no place of its own
    /// ([`kiln_parse::ParseOptions::omit_completion_places`]), so a program
    /// has a key with a bare missing place. It only takes a place away.
    pub omit_completion_places: bool,
    /// The hidden `-fkiln-host-call-test-handler`: register kiln's test
    /// host-call handler (`host_test.rs`; spec/host-calls.md §7). For
    /// kiln's own tests only.
    pub host_call_test_handler: bool,
    /// `__builtin_kiln_host_call` is visible without the test handler:
    /// an evaluation session's translation unit (`session.rs`,
    /// spec/eval-session.md §2). Not a command-line option.
    pub host_calls_visible: bool,
    /// Where the driver reads its environment variables: the process's
    /// (the default), or a library entry's own set (spec/driver.md
    /// "Front-end library entry"). Not a command-line option.
    pub env: crate::env::Environment,
    /// `-working-directory <dir>` / `-working-directory=<dir>` (the last
    /// one), as written: the directory relative paths open against
    /// (spec/driver.md "Working directory").
    pub working_directory: Option<String>,
    /// The working directory in effect: `-working-directory` resolved
    /// against the process's current directory (the executable) or the
    /// library entry's own ([`Args::resolve_work_dir`]); without either,
    /// the process's, nothing joined. Not a command-line option.
    pub work_dir: kiln_source::WorkDir,
    /// The run's input files, which no output may be ([`Args::check_output`];
    /// WP-6287). Set by the driver before its jobs; empty in a library
    /// entry's job and in the build of a cached module, which write no
    /// output of this command line. Not a command-line option.
    pub input_files: crate::output_input::InputFiles,
    /// A library entry's job (spec/driver.md "Front-end library entry",
    /// spec/eval-session.md §2): nothing is written outside the call, and
    /// the `std` module cache is only read (a valid entry is used, no
    /// use noted, nothing built or pruned). Not a command-line option.
    pub no_side_outputs: bool,
    /// The parse declines the namespace layout (`ParseOptions::ns_layout`
    /// off, from `FrontEndOptions::ns_layout`, WP-5457). Not a
    /// command-line option; outside a precompiled header's identity and
    /// an implicit module's cache key (neither carries the layout).
    pub no_ns_layout: bool,
    /// GCC's `-fpermissive`: the C++26 enumeration arithmetic error
    /// (P2864) is the C++20 deprecation warning instead
    /// ([`kiln_sema::Sema::permissive`]; spec/driver.md).
    pub permissive: bool,
    /// GCC's `-f[no-]range-for-ext-temps` (the last one): P2718R0's
    /// lifetime extension of the for-range-initializer's temporaries in
    /// any standard, or not even from C++23
    /// ([`kiln_parse::ParseOptions::range_for_ext_temps`]).
    pub range_for_ext_temps: Option<bool>,
    /// `-fcontract-evaluation-semantic=ignore|observe|enforce|quick_enforce`
    /// (GCC's spelling; P2900 evaluation semantics, spec/contracts.md §6).
    /// `None` is the default, enforce.
    pub contract_semantic: Option<kiln_ast::stmt::ContractSemantic>,
    /// `-fcontracts-client-check=none|pre|all` and
    /// `-fcontracts-definition-check=on|off` (GCC 16.1's; where function
    /// contract assertions are checked, spec/contracts.md §6.1, WP-1485).
    pub contract_checks: kiln_ast::stmt::ContractChecks,
    /// `-fkiln-cfg-max-elems=N`: the element cap of one body's graph
    /// (spec/sema.md §7.5).
    pub cfg_max_elems: Option<usize>,
    /// `-fkiln-outline-expansions=N`: the size from which an expansion
    /// statement's elements are emitted into helpers
    /// (spec/landed/codegen/WP-793.md; `0` never; the last one wins).
    pub outline_expansions: Option<usize>,
    /// `-o <file>`.
    pub output: Option<String>,
    /// The action.
    pub action: Action,
    /// `-std=` as written.
    pub std: Option<String>,
    /// `-ansi` / `--ansi` came after the last `-std=` (WP-1331): the
    /// input's language picks `-std=c89` or `-std=c++98`.
    pub ansi: bool,
    /// `--version`.
    pub version: bool,
    /// `-v`.
    pub verbose: bool,
    /// `--help`.
    pub help: bool,
    /// `-print-resource-dir` / `--print-resource-dir`.
    pub print_resource_dir: bool,
    /// The toolchain probes (`-dumpversion`, `-print-*`; WP-920).
    pub probe: ProbeArgs,
    /// `-E` printing options.
    pub print: PrintArgs,
    /// `-D` / `-U`, in order.
    pub macros: Vec<CmdMacro>,
    /// User include directories, in order (`-I`, `-iquote`, `-isystem`,
    /// `-idirafter`, `-cxx-isystem`).
    pub dirs: Vec<(DirGroup, String)>,
    /// `-F` directories (ignored with a warning).
    pub frameworks: Vec<String>,
    /// `-ftime-trace[=<path>]`, `-ftime-trace-granularity=<n>` and
    /// `-ftime-trace-verbose` (spec/driver.md "Time trace").
    pub time_trace: TimeTraceArgs,
    /// `--embed-dir=<dir>`.
    pub embed_dirs: Vec<String>,
    /// `-include <file>`, in order: `#include "<file>"` at the end of the
    /// predefines' `<command line>` section (clang `AddImplicitInclude`).
    pub includes: Vec<String>,
    /// `-imacros <file>` (`--imacros`, `--imacros=`), in order: processed
    /// before every `-include`, keeping only its macros (clang
    /// `AddImplicitIncludeMacros`; spec/driver.md "Options").
    pub imacros: Vec<String>,
    /// The prefix the next `-iwithprefix` / `-iwithprefixbefore` joins on:
    /// the last `-iprefix` so far (clang's default is empty).
    pub iprefix: String,
    /// `-iwithprefix <dir>` (an [`DirGroup::After`] directory, before every
    /// `-idirafter`) and `-iwithprefixbefore <dir>` (a [`DirGroup::Angled`]
    /// one, after every `-I`), in order, each with the [`Args::iprefix`] in
    /// force joined on (clang `ParseHeaderSearchArgs`).
    pub prefixed_dirs: Vec<(DirGroup, String)>,
    /// The PCH options (WP-1023, spec/driver.md "Precompiled headers").
    pub pch: PchArgs,
    /// `-ffile-prefix-map=<old>=<new>` and `-fmacro-prefix-map=<old>=<new>`,
    /// in order: the path prefixes `__FILE__` and source locations replace
    /// (`SourceManager::remap_macro_path`).
    pub macro_prefix_map: Vec<(String, String)>,
    /// `-fmodule-file=<name>=<path>`: module files or module interface
    /// sources (spec/modules.md §2, §11.6).
    pub module_files: Vec<(String, String)>,
    /// `-fmodule-file=<path>` without a name: module files whose header
    /// names the module (spec/modules.md §11.6), in order.
    pub nameless_module_files: Vec<String>,
    /// `--precompile` (see [`Action::Precompile`]).
    pub precompile: bool,
    /// `-c`, `-S`, `-fsyntax-only` and `-fmodule-output[=<path>]` as
    /// written, in order: the ones a job that ends before the backend
    /// leaves unused (clang's `argument unused during compilation`;
    /// WP-1801).
    pub phase_args: Vec<String>,
    /// `-fmodule-header` / `-fmodule-header=user|system` (the last one):
    /// header inputs are built as header units, and the action is
    /// [`Action::Precompile`] (spec/modules.md §11.6).
    pub module_header: Option<HeaderUnitLookup>,
    /// The header unit this job's main input is, with its lookup (set by
    /// the driver on a header-unit job's copy of the arguments).
    pub header_unit_main: Option<HeaderUnitLookup>,
    /// `-fmodule-output` / `-fmodule-output=<path>` (the last one): the
    /// option as written and its path (spec/modules.md §11.6).
    pub module_output: Option<(String, Option<String>)>,
    /// `-fprebuilt-module-path=<dir>`, in order.
    pub prebuilt_module_paths: Vec<String>,
    /// `-fmodules-cache-path=<dir>` (the last one): the toolchain's
    /// module-file cache for `std` and `std.compat` (spec/modules.md
    /// §11.12, spec/driver.md "Module cache"); an empty value disables it.
    pub modules_cache_path: Option<String>,
    /// `-fno-kiln-module-cache` (false) / `-fkiln-module-cache` (true), the
    /// last one: whether `import std;` uses the module-file cache.
    pub module_cache: Option<bool>,
    /// `-fno-kiln-new-bound-check` (false) / `-fkiln-new-bound-check`
    /// (true), the last one: whether an invalid run-time array bound of a
    /// new-expression throws `std::bad_array_new_length` without calling
    /// the allocation function ([expr.new]/8; on by default from C++11).
    /// Off, the allocation function is passed `SIZE_MAX`, as clang does.
    pub new_bound_check: Option<bool>,
    /// `-fno-kiln-rtti-local-marker` (false) / `-fkiln-rtti-local-marker`
    /// (true), the last one: whether the `type_info` name of a type local
    /// to the unit starts with GCC's `*` (spec/abi.md "RTTI names of
    /// unit-local types"; WP-1651). Unset, it follows `-stdlib=`: on with
    /// libstdc++, off with libc++.
    pub rtti_local_marker: Option<bool>,
    /// The last of `-fcheck-new` / `-fno-check-new` (GCC, clang; WP-1487):
    /// every allocation function may return null, so a new-expression
    /// checks the result before initializing the object and yields null
    /// then ([expr.new]/15 for all allocation functions; clang
    /// `LangOptions::CheckNew`). Code generation only.
    pub check_new: bool,
    /// `-fno-elide-constructors` (false) / `-felide-constructors` (true),
    /// the last one: optional copy elision (NRVO, elidable copies of a
    /// temporary). Off is rejected before C++17, where it would also
    /// require the copies of every temporary (spec/driver.md).
    pub elide_constructors: Option<bool>,
    /// `-fmodules-prune-interval=<seconds>` (the last one): how often the
    /// module cache is checked for unused entries (clang's default, 7
    /// days, when absent; 0 disables pruning; spec/driver.md "Module
    /// cache", WP-1050).
    pub modules_prune_interval: Option<u32>,
    /// `-fmodules-prune-after=<seconds>` (the last one): how long an
    /// entry may go unused before pruning removes it (clang's default, 31
    /// days, when absent; 0 disables pruning).
    pub modules_prune_after: Option<u32>,
    /// Set by `kiln-scan-deps` (not an option): the preprocessor records
    /// module directives instead of importing (spec/modules.md §11.9).
    pub scan_deps: bool,
    /// `-nostdinc`.
    pub nostdinc: bool,
    /// `-nostdinc++`.
    pub nostdincxx: bool,
    /// `-nostdlibinc`.
    pub nostdlibinc: bool,
    /// `-nobuiltininc`.
    pub nobuiltininc: bool,
    /// `--sysroot`.
    pub sysroot: Option<String>,
    /// `-isysroot`.
    pub isysroot: Option<String>,
    /// `-resource-dir`.
    pub resource_dir: Option<String>,
    /// `--gcc-toolchain=<dir>`: the only prefix the GCC installation
    /// search looks under (spec/driver.md "Toolchain").
    pub gcc_toolchain: Option<String>,
    /// `--gcc-install-dir=<dir>`: the GCC installation itself
    /// (`<prefix>/lib/gcc/<triple>/<version>`).
    pub gcc_install_dir: Option<String>,
    /// `--llvm-dir=<dir>`: the LLVM installation (spec/driver.md "LLVM
    /// discovery").
    pub llvm_dir: Option<String>,
    /// `-stdlib=`.
    pub stdlib: Option<StdLib>,
    /// `-f[no-]experimental-library`: `__has_feature(experimental_library)`
    /// (`kiln_pp`, from the raw command line) and the link step's
    /// `-lc++experimental` (passed through to the clang++ link driver).
    pub experimental_library: bool,
    /// `--target=` / `-target`.
    pub target: Option<String>,
    /// Diagnostic options, for `kiln_diag::DiagOptions::parse_arg`.
    pub diag_args: Vec<String>,
    /// Dependency output.
    pub deps: DepArgs,
    /// Predefine-affecting flags.
    pub predef: PredefArgs,
    /// `-trigraphs` / `-f[no-]trigraphs`.
    pub trigraphs: Option<bool>,
    /// `-f[no-]dollars-in-identifiers`.
    pub dollars: Option<bool>,
    /// `-fkiln-reproducible-time`.
    pub reproducible_time: bool,
    /// `-fkiln-source-path-style=<clang|gcc>`: the file spelling of the
    /// source-location builtins and `std::meta::source_location_of`
    /// (`SourceManager::presumed_file_name`; the last one wins).
    pub source_path_style: SourcePathStyle,
    /// `-fkiln-reflection-mangling=<gcc|kiln>`: how `std::meta::info`
    /// template arguments mangle (spec/reflection.md §8.3; `gcc` by
    /// default, WP-909; the hidden `kiln-hashed` is a prototype; the
    /// last one wins).
    pub reflection_mangling: kiln_abi::ReflectionMangling,
    /// `-fkiln-backend=llvm|hod` (the last one wins; `None`: the
    /// `KILN_BACKEND` variable, else LLVM; spec/driver.md "Back-end
    /// selection", WP-1371).
    pub backend: Option<crate::hod::Backend>,
    /// `--hod=<path>` (joined only): the hod executable.
    pub hod: Option<String>,
    /// The hidden `-fkiln-bmi-kind=1|2`: the module file kind written
    /// (spec/modules.md §11.11; `None` is kind 2 when it applies).
    pub bmi_kind: Option<u8>,
    /// The hidden `-fkiln-bmi-image`: write (and use) the kind-2
    /// declaration image section (spec/modules.md §11.11 "Part 2a").
    pub bmi_image: bool,
    /// The hidden `-fkiln-bmi-image-census`: count why the declaration
    /// image cannot carry each top-level declaration of the main module
    /// unit (spec/modules.md §11.11 "Fallback census").
    pub bmi_image_census: bool,
    /// `-fkiln-bmi-image-census=all` (WP-1320): the census also lists
    /// every refused top-level declaration with its reason.
    pub bmi_image_census_all: bool,
    /// The hidden `-fkiln-verify-subst-failed` (WP-3281): at the end of
    /// the unit, check the silent-failure marks (spec/ast.md §4.1: no
    /// unmarked invalid declaration in a unit without errors) and report
    /// each violation as an error.
    pub verify_subst_failed: bool,
    /// Errors, in order.
    pub errors: Vec<ArgError>,
    /// The `-fconstexpr-*` options.
    pub constexpr: crate::constexpr_opts::ConstexprOpts,
    /// The `-ftemplate-*` / `-fkiln-instantiation-report` options.
    pub templ: crate::templ_opts::TemplOpts,
    /// The GCC/clang code generation flags (`-fstack-protector*`, unwind
    /// tables, `-fwrapv`, …; spec/driver.md "Codegen flags").
    pub codegen: crate::codegen_flags::CodegenFlags,
    /// The floating-point flags, in order (spec/driver.md "Floating-point
    /// flags"; resolved with [`Args::fp_model`]).
    pub fp: crate::fp_flags::FpFlags,
    /// The sanitizer options (spec/driver.md "Sanitizers").
    pub sanitize: crate::sanitize::SanitizeFlags,
    /// The coverage options (spec/driver.md "Coverage flags", WP-941).
    pub coverage: crate::coverage_flags::CoverageFlags,
    /// The debug information flags (`-g*`, `-gdwarf-N`, the prefix maps,
    /// `-gsplit-dwarf`, `-gz`; spec/driver.md "Debug information flags").
    pub debug: crate::debug_flags::DebugFlags,
    /// `-c`, `-S`, `-emit-llvm`.
    pub compile: CompileArgs,
    /// Linker options, in order.
    pub link: Vec<LinkOpt>,
    /// `-Wa,` and `-Xassembler` options, in order (WP-1288).
    pub asm: Vec<AsmOpt>,
    /// The last `-O<level>` as written (`-O2`, `-Os`, ...).
    pub opt_flag: Option<String>,
    /// `-disable-llvm-passes` (a cc1 option, usually behind `-Xclang`):
    /// no `opt` pass runs on the IR, which is written as the frontend
    /// emits it (pre-split coroutines; spec/driver.md "IR optimization").
    pub disable_llvm_passes: bool,
    /// `-###`: print the commands instead of running them.
    pub print_commands: bool,
    /// `-Qunused-arguments`: no `-Wunused-command-line-argument` warning
    /// for an unused linker input or link option (clang's driver option).
    pub quiet_unused_arguments: bool,
    /// What `--start-no-unused-arguments` ... `--end-no-unused-arguments`
    /// encloses: no unused-argument warning for any of it (WP-1633).
    pub no_unused: NoUnused,
    /// The `-f[no-]sanitize-merge[=<list>]` flags as written: clang 19
    /// has none of them, so at `-fclang-compat=19` each is an unknown
    /// argument (WP-1044).
    pub sanitize_merge_written: Vec<String>,
    /// `-m[no-]outline-atomics` (the last wins): `AArch64`'s
    /// `+outline-atomics` target feature; ignored on x86-64, with clang's
    /// `-Woption-ignored` warning naming the last spelling. `None` is the
    /// target's default (on, as clang 19 on an `AArch64` Linux host).
    pub outline_atomics: Option<bool>,
    /// `-march=<arch>[+ext...]` as written (the last wins); resolved with
    /// [`crate::features::resolve`] once the target is known.
    pub march: Option<String>,
    /// `-mcpu=<cpu>[+ext...]` as written (the last wins).
    pub mcpu: Option<String>,
    /// `-ffixed-x18`: `AArch64` reserves x18 (`+reserve-x18`; WP-1151).
    pub fixed_x18: bool,
    /// `-mgeneral-regs-only` (WP-1804): `AArch64` turns `fp-armv8` off
    /// (and every feature that needs it); on x86 it stays in
    /// [`Args::x86_feature_flags`], where it is `-x87,-mmx,-sse`.
    pub general_regs_only: bool,
    /// `-msve-vector-bits=<bits|scalable>` as written (the last wins).
    pub sve_vector_bits: Option<String>,
    /// `-target-feature <+name|-name>` (clang's `-Xclang` option), in order.
    pub target_features: Vec<String>,
    /// The x86 `-m<feature>` / `-mno-<feature>` flags as written, in order
    /// (WP-1000; resolved by [`crate::features::resolve`] once the target
    /// and `-fclang-compat=` are known: spec/driver.md "x86-64 target
    /// features").
    pub x86_feature_flags: Vec<String>,
    /// `-f[no-]omit-frame-pointer` (the last wins; `Some(true)` omits);
    /// `None` is the target's default (spec/codegen.md "Frame pointer").
    pub omit_frame_pointer: Option<bool>,
    /// `-m[no-]omit-leaf-frame-pointer` (the last wins; `Some(true)`
    /// omits it in leaf functions); `None` is the target's default.
    pub omit_leaf_frame_pointer: Option<bool>,
    /// `-f[no-]strict-aliasing` (the last wins); `None` is the default
    /// (strict: TBAA metadata above `-O0`, spec/codegen.md "TBAA").
    pub strict_aliasing: Option<bool>,
    /// `-flax-vector-conversions[=none|integer|all]` and
    /// `-fno-lax-vector-conversions` (the last wins; clang's default
    /// `all`, a bare flag `integer`).
    pub lax_vector_conversions: LaxVectorConversions,
    /// `-ftrivial-auto-var-init=` (the last wins); `None` is the
    /// standard's default (spec/codegen.md §7r).
    pub auto_var_init: Option<AutoVarInit>,
    /// `-ftrivial-auto-var-init-max-size=` (the last wins).
    pub auto_var_init_max_size: Option<u64>,
    /// The last of `-fvisibility=` and `-fvisibility-ms-compat` (clang's
    /// `OPT_fvisibility_EQ`/`OPT_fvisibility_ms_compat` group): the
    /// default visibility of values (`internal` is hidden); `None` is
    /// default visibility (spec/codegen.md "Symbol visibility").
    pub visibility: Option<Visibility>,
    /// The last of those was `-fvisibility-ms-compat`: values hidden,
    /// types (vtables, RTTI) default (clang `-ftype-visibility=default`).
    pub visibility_ms_compat: bool,
    /// The last of `-fvisibility=` and `-fvisibility-ms-compat` was
    /// `-fvisibility=` with an unknown value: the argument, reported per
    /// input as clang's `-cc1` "invalid value 'v' in '-fvisibility=v'".
    pub invalid_visibility: Option<String>,
    /// The last of `-f[no-]visibility-inlines-hidden`.
    pub visibility_inlines_hidden: bool,
    /// The last of `-f[no-]semantic-interposition` (`None`: neither, clang's
    /// `-fhalf-no-semantic-interposition` under `-fpic`).
    pub semantic_interposition: Option<bool>,
    /// The last of `-f[no-]direct-access-external-data`.
    pub direct_access_external_data: Option<bool>,
    /// The `-fno-builtin-<name>` names, in order (repeatable; clang
    /// `LangOptions::NoBuiltinFuncs`); see [`Args::no_builtin_fns`].
    pub no_builtin_names: Vec<String>,
}

/// The precompiled-header options (WP-1023, spec/driver.md "Precompiled
/// headers"), and the state the PCH consumer gives a compile.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent command-line switches")]
pub struct PchArgs {
    /// The last `-include-pch <file>` (clang uses the last one too).
    pub include: Option<String>,
    /// `-emit-pch` (a cc1 option, usually behind `-Xclang`): every input
    /// is precompiled, whatever its type.
    pub emit: bool,
    /// `-fno-validate-pch` (cc1): `-include-pch` skips the file and
    /// option checks.
    pub no_validate: bool,
    /// The files the `-include-pch` file depends on, as the producer
    /// listed them, with their system-header flag: listed first in the
    /// dependency output, as clang lists a PCH's input files (set by
    /// `crate::pch`, never by an option).
    pub deps: Vec<(String, bool)>,
    /// The input is a header being precompiled (clang's `IsHeaderFile`;
    /// set by `crate::pch` on its producer's copy of the arguments).
    pub header_main: bool,
    /// The indices in [`Args::includes`] of the driver's own `-include`s,
    /// the ones clang's driver probes for `<file>.pch` / `<file>.gch`
    /// (WP-1037). An `-Xclang -include` goes to clang's frontend as is.
    /// With each, how clang renders the option before its value in a
    /// warning (`-include `, `--include `, `--include=`; WP-1153).
    pub probed: Vec<(usize, &'static str)>,
    /// Whether the last `-include-pch` overrides a PCH the first probed
    /// `-include` turns into.
    pub include_order: IncludePchOrder,
    /// The last `-Xclang -include-pch <file>`: clang's frontend sees the
    /// `-Xclang` options after the driver's, so it wins over any driver
    /// `-include-pch`, before or after it (WP-1153).
    pub xclang_include: Option<String>,
    /// `-E`/`-M` with an `-include-pch` that cannot be read: the errors
    /// each preprocessing job reports before it goes on without the PCH,
    /// as clang's `-E` does (set by `crate::pch`, never by an option;
    /// WP-1153).
    pub unread: Vec<(kiln_diag::DiagId, Vec<String>)>,
    /// The last of `-f[no-]kiln-pch-image[=write|check|load]`, when it is
    /// a positive form: the retired image path's option, accepted and
    /// ignored with `drv_pch_image_ignored` (WP-1397, spec/pch.md
    /// "Options").
    pub image_ignored: Option<String>,
    /// The job precompiles its input (set by `crate::pch` on its
    /// producer's copy of the arguments).
    pub producing: bool,
    /// The last of `-f[no-]kiln-pch-snapshot[=write|load|check]`
    /// (spec/pch.md); on (`Both`) by default.
    pub snapshot: PchSnapshot,
    /// The last `-fkiln-pch-validate=content|mtime`: how a snapshot
    /// consumer checks the files the PCH read (spec/driver.md
    /// "Snapshots"); `mtime` by default.
    pub validate: PchValidate,
    /// The `-include-pch` file's whole-front-end snapshot, when a
    /// loading mode (the default) found a usable one (set by
    /// `crate::pch`). The rest of the arguments are replay's, the
    /// fallback.
    pub snapshot_use: Option<PchSnapshotUse>,
    /// The job's header search records its lookups (the producer's
    /// snapshot pass, WP-1403; set by `crate::pch_snapshot`, never by an
    /// option).
    pub record_lookups: bool,
    /// 1-based counts of leading `Args::includes` entries where each replayed
    /// PCH prefix ends (inner chained PCH boundaries followed by
    /// `rec.includes.len() + 1` for the outer PCH, WP-4099; set by
    /// `crate::pch`, empty otherwise).
    pub replay_prefix_boundaries: Vec<usize>,
}

/// `-fkiln-pch-snapshot`'s mode (spec/pch.md, spec/snap.md
/// "Whole-compiler restore order"). The default is [`Self::Both`]
/// (WP-1404): every PCH build writes a snapshot and every consumer
/// restores it, replaying the header on any refusal.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PchSnapshot {
    /// `-fno-kiln-pch-snapshot`: no snapshot is written or read.
    Off,
    /// `=write`: the producer also writes the front end's state at the
    /// end of the header as one more PCH section; a consumer replays.
    Write,
    /// `=load`: the consumer restores that state instead of replaying
    /// the header, and replays on any mismatch; a producer writes none.
    Load,
    /// `-fkiln-pch-snapshot` and the default: write when producing,
    /// load when consuming.
    #[default]
    Both,
    /// `=check`: write when producing; a consumer restores the snapshot
    /// and also replays, compares the two, and reports a difference as
    /// an error (the replay's results are the job's).
    Check,
}

impl PchSnapshot {
    /// Whether a producer writes the snapshot section.
    pub fn writes(self) -> bool {
        matches!(self, Self::Write | Self::Both | Self::Check)
    }

    /// Whether a consumer looks for the snapshot section.
    pub fn loads(self) -> bool {
        matches!(self, Self::Load | Self::Both | Self::Check)
    }
}

/// `-fkiln-pch-validate=`: how a snapshot consumer checks that the files
/// the PCH read are unchanged (spec/pch.md).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PchValidate {
    /// `mtime`: a file with the recorded size and modification time is
    /// unchanged; one with another time is hashed (clang's check).
    #[default]
    Mtime,
    /// `content`: every file is read and hashed.
    Content,
}

/// A snapshot a consumer job restores (`crate::pch_snapshot`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PchSnapshotUse {
    /// The PCH file, for `-v` notes.
    pub pch: String,
    /// Where the restored roots are read from.
    pub roots: SnapshotRoots,
    /// The consumer's `-include`s after the PCH (those the producer did
    /// not have).
    pub includes: Vec<String>,
}

/// Where a [`PchSnapshotUse`]'s roots (the section after its identity)
/// are read from: streamed from the PCH file, so no copy of the section
/// is held while the compile runs (spec/snap.md "Streaming reads"), or
/// kept in memory when the file cannot be located.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SnapshotRoots {
    /// `len` bytes at `offset` in `path`, which still has the `size` and
    /// modification time it had when the section was checked. They end
    /// the section block that starts at `block`, whose checksum (checked
    /// when the PCH was read) is `sum`: the restore checks the block again
    /// as it streams it.
    File {
        path: std::path::PathBuf,
        block: u64,
        sum: u64,
        offset: u64,
        len: u64,
        size: u64,
        modified: Option<std::time::SystemTime>,
    },
    /// The section's bytes from `start`.
    Memory { bytes: std::sync::Arc<Vec<u8>>, start: usize },
}

/// Where the last `-include-pch` sits against the probed `-include`s
/// (WP-1037; clang's frontend uses the last `-include-pch` it sees).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IncludePchOrder {
    /// None was given, or it precedes every probed `-include`: a probed
    /// PCH replaces it.
    #[default]
    BeforeProbe,
    /// It follows a probed `-include`, or it is an `-Xclang` one (clang's
    /// frontend sees those after the driver's options): it wins.
    OverridesProbe,
}

impl PchArgs {
    /// Records which `-include`s clang's driver probes for a PCH, and
    /// where the last `-include-pch` comes (WP-1037). `includes` is the
    /// number of `-include`s parsed so far, this one included.
    fn note_valued(&mut self, opt: &str, given: bool, xclang: bool, includes: usize) {
        match opt {
            "-include" if given && !xclang => self.probed.push((includes - 1, "-include ")),
            "-include-pch" if given => {
                if xclang {
                    self.xclang_include.clone_from(&self.include);
                } else if self.xclang_include.is_some() {
                    self.include.clone_from(&self.xclang_include);
                }
                self.include_order = if self.xclang_include.is_some() || !self.probed.is_empty() {
                    IncludePchOrder::OverridesProbe
                } else {
                    IncludePchOrder::BeforeProbe
                };
            }
            _ => {}
        }
    }
}

/// clang's `--include` spellings of `-include` (WP-1153): `--include
/// <h>` and `--include<h>` (`JoinedOrSeparate`, so `--include-pch p` is
/// `--include` with the value `-pch`), and `--include=<h>` (`Joined`, so
/// `--include=` is an empty value). clang's longer `--include-*` options
/// win as usual ([`LONGER_THAN_INCLUDE`]): those stay unknown arguments.
fn include_alias<'a>(arg: &'a str, next: Option<&str>) -> Option<Valued<'a>> {
    let rest = arg.strip_prefix("--include")?;
    if LONGER_THAN_INCLUDE
        .iter()
        .any(|o| arg.strip_prefix(o).is_some_and(|r| r.is_empty() || r.starts_with('=')))
    {
        return None;
    }
    Some(match rest.strip_prefix('=') {
        Some(v) => Valued::Joined(v),
        None if rest.is_empty() => {
            if next.is_some() {
                Valued::Next
            } else {
                Valued::Missing
            }
        }
        None => Valued::Joined(rest),
    })
}

/// clang's `--include-*` options, each `Separate` and `=`-joined (and
/// `--include-barrier`, a flag): `--include-directory=d` is `-Id`, not
/// `--include` with `-directory=d`. kiln accepts the prefix ones
/// ([`SEPARATE_OR_EQ_ALIASES`]); the others are unknown arguments.
const LONGER_THAN_INCLUDE: &[&str] = &[
    "--include-barrier",
    "--include-directory",
    "--include-directory-after",
    "--include-prefix",
    "--include-with-prefix",
    "--include-with-prefix-after",
    "--include-with-prefix-before",
];

/// Options taking a value, joined (`-Ifoo`) or separate (`-I foo`).
const JOINED_OR_SEPARATE: &[&str] = &[
    "-cxx-isystem",
    "-include",
    "-imacros",
    "--imacros",
    "-iprefix",
    "-iwithprefix",
    "-iwithprefixbefore",
    "-idirafter",
    "-iquote",
    "-isysroot",
    "-isystem",
    "-MF",
    "-MJ",
    "-MQ",
    "-MT",
    "-D",
    "-B",
    "-F",
    "-I",
    "-L",
    "-U",
    "-l",
    "-o",
    "-x",
];

/// Options taking a separate value only (`-target foo`), or `=`-joined
/// (`--sysroot=foo`, `-resource-dir=foo`).
pub(crate) const SEPARATE_OR_EQ: &[&str] = &[
    "--sysroot",
    "-resource-dir",
    "-target-feature",
    "-target",
    "--target",
    "-std",
    "--std",
    "-dumpdir",
    "-working-directory",
];

/// Options taking a separate value only (`-include-pch foo`; clang's
/// `Separate` kind: `-include-pchfoo` is not this option).
/// `-ftrapv-handler <name>` is the cc1 spelling (WP-1044): behind
/// `-Xclang` it sets the handler, as a driver option it is claimed by
/// nothing ([`crate::codegen_flags::CodegenFlags::trapv_handler_separate`]).
const SEPARATE: &[&str] = &["-ftrapv-handler", "-include-pch"];

/// clang's `Joined` aliases (`--imacros=<file>`, so `--imacros=` is an
/// empty value): the spelling and the option it stands for.
const JOINED_ALIASES: &[(&str, &str)] = &[("--imacros=", "-imacros")];

/// clang's GCC-style aliases taking a separate or `=`-joined value: the
/// spelling and the option it stands for. Each wins over `--include`
/// ([`LONGER_THAN_INCLUDE`]); `--include-prefixp` is `--include` with
/// `-prefixp`, as in clang.
const SEPARATE_OR_EQ_ALIASES: &[(&str, &str)] = &[
    ("--include-prefix", "-iprefix"),
    ("--include-with-prefix", "-iwithprefix"),
    ("--include-with-prefix-after", "-iwithprefix"),
    ("--include-with-prefix-before", "-iwithprefixbefore"),
];

/// The library builtins clang declares in namespace `std` (the
/// `Builtins.td` rows with the `z` attribute), which `-fno-builtin-`
/// names with a `std-` prefix ([`Args::no_builtin_fns`]).
const STD_BUILTINS: &[&str] = &[
    "__addressof",
    "addressof",
    "as_const",
    "forward",
    "forward_like",
    "move",
    "move_if_noexcept",
];

impl Input {
    /// The input `path` under the `-x` in force (its language, and
    /// whether that is a `-header` type).
    fn under_x(path: &str, x: Option<XType>) -> Input {
        let (lang, header, asm, header_unit, source_type) = match x {
            Some(XType::Lang(lang, h, unit, ty)) => (Some(lang), h, None, unit, ty),
            Some(XType::Asm(k)) => (None, false, Some(k), None, None),
            None => (None, false, AsmKind::of_path(path), None, None),
        };
        Input { path: path.to_owned(), lang, header, asm, header_unit, source_type }
    }
}

impl Args {
    /// The first shadow-preprocessing flag given (for the error when the
    /// full record is off).
    fn pp_shadow_flag(&self) -> Option<String> {
        if let Some(v) = self.pp_shadow_volatile.first() {
            Some(format!("-fkiln-pp-shadow-volatile={v}"))
        } else if let Some(h) = self.pp_shadow_havoc {
            Some(format!("-fkiln-pp-shadow-havoc={}", h.name()))
        } else {
            self.pp_shadow_params.then(|| "-fkiln-pp-shadow-params".to_owned())
        }
    }

    /// Shadow preprocessing as the `-fkiln-pp-shadow-*` flags ask
    /// (`None`: none given).
    pub(crate) fn pp_shadow(&self) -> Option<kiln_pp::Shadow> {
        self.pp_shadow_flag()?;
        let cwd =
            self.work_dir.current().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
        let roots = VolatileRoots::new(cwd, &self.pp_shadow_volatile);
        let volatile =
            kiln_pp::VolatileFn(std::sync::Arc::new(move |f: &kiln_pp::ShadowFile<'_>| {
                roots.contains(f.name)
            }));
        Some(kiln_pp::Shadow {
            volatile,
            havoc: self.pp_shadow_havoc.unwrap_or_default(),
            params: self.pp_shadow_params,
        })
    }

    /// How `-fkiln-dump-pp-record` prints.
    pub(crate) fn pp_record_dump_options(&self) -> kiln_pp::DumpOptions {
        kiln_pp::DumpOptions { reads_in_source_order: self.dump_pp_record_source_order }
    }

    /// Parses `argv` (without the program name) as `kiln++` would.
    pub fn parse(argv: &[String]) -> Args {
        Args::parse_as("kiln++", argv)
    }

    /// Records what one argument inside `--start-no-unused-arguments`
    /// added (`m`: its `argv` index and the lengths of the link options,
    /// inputs and assembler options before it; `written`: the argument
    /// with its separate value) as never reported unused.
    fn claim_no_unused(&mut self, m: (usize, usize, usize, usize), written: &[String]) {
        let (_, link, inputs, asm) = m;
        self.no_unused.link.extend(link..self.link.len());
        self.no_unused.texts.extend(written.iter().cloned());
        self.no_unused.texts.extend(self.inputs[inputs..].iter().map(|i| i.path.clone()));
        self.no_unused.texts.extend(self.asm[asm..].iter().map(|o| o.arg.clone()));
    }

    /// Parses `argv` (without the program name) for the program `argv0`,
    /// which sets [`Args::program`], the default [`Args::mode`], and any
    /// default `-fclang-compat` inferred from a versioned clang program name.
    pub fn parse_as(argv0: &str, argv: &[String]) -> Args {
        Self::parse_here(false, argv0, argv, None)
    }

    /// Like [`Self::parse_as`] for words already expanded by the caller.
    /// A surviving `@word` is a literal argument.
    pub fn parse_expanded_as(argv0: &str, argv: &[String]) -> Args {
        Self::parse_here(true, argv0, argv, None)
    }

    /// Like [`Self::parse_as`] for a command started in `directory` with
    /// the environment `env`, not the process's. It needs both to look at
    /// the command's program ([`Self::gcc_ignored_options`]).
    pub fn parse_command(
        argv0: &str,
        argv: &[String],
        response_files_expanded: bool,
        env: &crate::env::Environment,
        directory: &kiln_source::WorkDir,
    ) -> Args {
        Self::parse_as_impl(argv0, argv, response_files_expanded, None, env, directory)
    }

    /// Parses in the process's environment and directory.
    fn parse_here(
        response_files_expanded: bool,
        argv0: &str,
        argv: &[String],
        fallback_compat: Option<ClangCompat>,
    ) -> Args {
        Self::parse_as_impl(
            argv0,
            argv,
            response_files_expanded,
            fallback_compat,
            &crate::env::Environment::process(),
            &kiln_source::WorkDir::process(),
        )
    }

    /// Like [`Self::parse_as`], falling back to `fallback_compat` when neither
    /// an explicit `-fclang-compat=` flag nor a versioned clang compiler name
    /// selects a level (used by `clang-scan-deps-NN`, WP-4729).
    pub(crate) fn parse_as_with_fallback_compat(
        argv0: &str,
        argv: &[String],
        response_files_expanded: bool,
        fallback_compat: Option<ClangCompat>,
    ) -> Args {
        Self::parse_here(response_files_expanded, argv0, argv, fallback_compat)
    }

    #[allow(clippy::too_many_lines, reason = "one pass over argv, in clang's order")]
    fn parse_as_impl(
        argv0: &str,
        argv: &[String],
        response_files_expanded: bool,
        fallback_compat: Option<ClangCompat>,
        env: &crate::env::Environment,
        directory: &kiln_source::WorkDir,
    ) -> Args {
        let words = argv.len();
        let compiler = split_launcher(argv0, argv);
        let launcher = compiler.is_some().then(|| argv0.to_owned());
        let (argv0, argv) = compiler.unwrap_or((argv0, argv));
        // The words before the compiler's own ones.
        let skipped = words - argv.len();
        let unexpanded_response_file =
            !response_files_expanded && crate::rsp::has_response_file(argv);
        let clang_cl_error =
            crate::rsp::clang_cl_mode(argv0, argv).then(|| ArgError::ClangClMode {
                explicit: crate::compiler_identity::raw_driver_mode(argv) == Some("cl"),
            });
        let windows_response = unexpanded_response_file && crate::rsp::windows_quoting(argv0, argv);
        let clang_install_dir_option = crate::compiler_identity::ClangInstallDirOption::from_args(
            argv,
            unexpanded_response_file,
        );
        let clang_driver_mode_option = crate::compiler_identity::ClangDriverModeOption::from_args(
            argv,
            unexpanded_response_file,
        );
        let clang_no_canonical_prefixes = argv
            .iter()
            .rev()
            .find(|arg| matches!(arg.as_str(), "-canonical-prefixes" | "-no-canonical-prefixes"))
            .is_some_and(|arg| arg == "-no-canonical-prefixes");
        let clang_config = crate::clang_config::ConfigOptions::from_driver_argv(argv);
        let (spliced, forwarded, origins) =
            crate::codegen_flags::splice_preprocessor_args_with_origins(argv);
        let argv = spliced.as_slice();
        let mut a = Args {
            argv: argv.to_vec(),
            argv0: argv0.to_owned(),
            launcher,
            clang_install_dir_option,
            clang_no_canonical_prefixes,
            clang_driver_mode_option,
            clang_config,
            program: program_basename(argv0).to_owned(),
            mode: DriverMode::from_program_name(argv0),
            predef: PredefArgs { clang_compat: DEFAULT_CLANG_COMPAT, ..PredefArgs::default() },
            env: env.clone(),
            ..Args::default()
        };
        let gcc_options = crate::gcc_options::of_command(argv0, directory, env);
        let mut gcc_words = Vec::new();
        if let Some(error) = clang_cl_error {
            a.errors.push(error);
        } else if windows_response {
            a.errors.push(ArgError::WindowsResponseFiles);
        }
        if clang_no_canonical_prefixes {
            a.errors.push(ArgError::ClangConfigOption("-no-canonical-prefixes".to_owned()));
        }
        let mut x: Option<XType> = None;
        let mut verify = VerifyRaw::default();
        let mut i = 0;
        let mut no_unused = false;
        let mut quiet_from: Option<(usize, usize, usize, usize)> = None;
        while i < argv.len() {
            if let Some(m) = quiet_from.take() {
                a.claim_no_unused(m, &argv[m.0..i]);
            }
            let mut arg = argv[i].as_str();
            let direct = !forwarded[i];
            match arg {
                "--start-no-unused-arguments" => no_unused = true,
                "--end-no-unused-arguments" => no_unused = false,
                _ if no_unused => {
                    quiet_from = Some((i, a.link.len(), a.inputs.len(), a.asm.len()));
                }
                _ => {}
            }
            i += 1;
            if matches!(arg, "--start-no-unused-arguments" | "--end-no-unused-arguments") {
                continue;
            }
            if direct {
                match arg {
                    "--no-default-config" => {
                        a.clang_config.disabled = true;
                        continue;
                    }
                    "--config" | "-ccc-install-dir" => {
                        a.errors.push(ArgError::ClangConfigOption(arg.to_owned()));
                        i += usize::from(i < argv.len());
                        continue;
                    }
                    "-canonical-prefixes"
                    | "-no-canonical-prefixes"
                    | "--rsp-quoting=posix"
                    | "--rsp-quoting=windows" => continue,
                    _ if [
                        "--config=",
                        "--config-user-dir=",
                        "--config-system-dir=",
                        "-ccc-install-dir=",
                    ]
                    .iter()
                    .any(|prefix| arg.starts_with(prefix)) =>
                    {
                        a.errors.push(ArgError::ClangConfigOption(arg.to_owned()));
                        continue;
                    }
                    _ => {}
                }
            }
            // `-Xclang <arg>`: kiln has no separate frontend command line;
            // the argument is parsed like any other. A separate value of a
            // frontend option comes in its own `-Xclang` (`-Xclang
            // -target-feature -Xclang +sve`).
            // `-Xlinker <arg>`: passed to the link step as is, in order.
            if arg == "-Xlinker" {
                let Some(next) = argv.get(i) else {
                    a.errors.push(ArgError::MissingValue(arg.to_owned()));
                    continue;
                };
                i += 1;
                a.link.push(LinkOpt {
                    pos: a.inputs.len(),
                    arg: next.clone(),
                    kind: LinkOptKind::Xlinker,
                });
                continue;
            }
            // `-z <arg>` (separate only), `-u <sym>` and `-T <file>`
            // (joined or separate), as clang's: to the link step
            // (WP-1453).
            if let Some(kind) = separate_link_opt(arg) {
                let value = if let Some(v) = arg.get(2..).filter(|v| !v.is_empty()) {
                    v.to_owned()
                } else {
                    let Some(next) = argv.get(i) else {
                        a.errors.push(ArgError::MissingValue(arg.to_owned()));
                        continue;
                    };
                    i += 1;
                    next.clone()
                };
                a.link.push(LinkOpt { pos: a.inputs.len(), arg: value, kind });
                continue;
            }
            // `-rpath <dir>` (separate only, as clang): to the link step.
            // `-Xassembler <arg>`: one assembler option.
            if arg == "-rpath" || arg == "-Xassembler" {
                let Some(next) = argv.get(i) else {
                    a.errors.push(ArgError::MissingValue(arg.to_owned()));
                    continue;
                };
                i += 1;
                if arg == "-rpath" {
                    a.link.push(LinkOpt {
                        pos: a.inputs.len(),
                        arg: next.clone(),
                        kind: LinkOptKind::Rpath,
                    });
                } else {
                    a.asm.push(AsmOpt {
                        arg: format!("-Xassembler {next}"),
                        opt: "-Xassembler",
                        values: vec![next.clone()],
                    });
                }
                continue;
            }
            let mut xclang = false;
            if arg == "-Xclang" {
                let Some(next) = argv.get(i) else {
                    a.errors.push(ArgError::MissingValue(arg.to_owned()));
                    continue;
                };
                arg = next.as_str();
                i += 1;
                xclang = true;
            }
            if xclang
                && argv.get(i).is_some_and(|n| n == "-Xclang")
                && (matches!(
                    split_valued(arg, argv.get(i + 1).map(String::as_str)),
                    Some((_, Valued::Next))
                ) || matches!(
                    include_alias(arg, argv.get(i + 1).map(String::as_str)),
                    Some(Valued::Next)
                ))
            {
                i += 1;
            }
            if verify.parse_arg(arg) {
                continue;
            }
            if let Some(value) = include_alias(arg, argv.get(i).map(String::as_str)) {
                let given = !matches!(value, Valued::Missing);
                match value {
                    Valued::Joined(v) => a.valued("-include", v, &mut x),
                    Valued::Next => {
                        i += 1;
                        a.valued("-include", &argv[i - 1], &mut x);
                    }
                    Valued::Missing => {
                        a.errors.push(ArgError::MissingValue("--include".to_owned()));
                    }
                }
                if given && !xclang {
                    let spelling =
                        if arg.starts_with("--include=") { "--include=" } else { "--include " };
                    a.pch.probed.push((a.includes.len() - 1, spelling));
                }
                continue;
            }
            if arg == "-" || !arg.starts_with('-') {
                a.inputs.push(Input::under_x(arg, x));
                continue;
            }
            // Valued options.
            if let Some((opt, value)) = split_valued(arg, argv.get(i).map(String::as_str)) {
                let given = !matches!(value, Valued::Missing);
                if let Valued::Next = value {
                    i += 1;
                }
                if direct && !xclang && (arg == "-target" || arg.starts_with("--target=")) {
                    a.clang_config.target = match value {
                        Valued::Joined(v) => Some(v.to_owned()),
                        Valued::Next if !forwarded[i - 1] => Some(argv[i - 1].clone()),
                        _ => None,
                    };
                }
                a.split_valued_arg(opt, value, argv.get(i - 1), xclang, &mut x);
                a.pch.note_valued(opt, given, xclang, a.includes.len());
                continue;
            }
            if is_sanitize_merge(arg) {
                a.sanitize_merge_written.push(arg.to_owned());
            }
            if let Some(r) = a
                .coverage
                .parse_arg(arg)
                .or_else(|| a.fp.parse_arg(arg))
                .or_else(|| a.debug.parse_arg(arg))
            {
                a.errors.extend(r.err());
            } else if let Some(r) = a
                .sanitize
                .parse_arg(arg)
                .or_else(|| a.constexpr.parse_arg(arg))
                .or_else(|| a.templ.parse_arg(arg))
                .or_else(|| a.codegen.parse_arg(arg))
            {
                a.errors.extend(r.err());
            } else if !a.flag(arg)
                && !a.target_flag(arg)
                && !a.stdlib_flag(arg)
                && !a.complex_flag(arg)
                && !a.lax_vector_flag(arg)
                && !a.charset_flag(arg)
                && !a.auto_var_init_flag(arg)
                && !a.contract_semantic_flag(arg)
                && !a.visibility_flag(arg)
                && !a.predef_flag(arg)
            {
                let mut probe = kiln_diag::DiagOptions::default();
                if probe.parse_arg(arg) {
                    if direct
                        && !xclang
                        && let Some(warning) = probe.warnings.pop()
                    {
                        gcc_words.push((i - 1, GccWord::Warning(a.diag_args.len(), warning)));
                    }
                    a.diag_args.push(arg.to_owned());
                    continue;
                }
                // An option of clang's front end or of the preprocessor is
                // not one of the GCC driver's.
                let read = (direct && !xclang).then(|| {
                    let next = argv.get(i).filter(|_| !forwarded[i]);
                    gcc_options.read(arg, next.map(String::as_str))
                });
                match read.flatten() {
                    None => a.errors.push(ArgError::Unknown(arg.to_owned())),
                    Some(GccOption::MissingValue) => {
                        a.errors.push(ArgError::MissingValue(arg.to_owned()));
                    }
                    // It stays in the command, which it changes.
                    Some(GccOption::Honoured(option)) => option.set(&mut a.codegen),
                    Some(GccOption::Ignored(option)) => {
                        gcc_words.push((i - 1, GccWord::Ignored(option, 1)));
                    }
                    Some(GccOption::IgnoredWithNext(option)) => {
                        gcc_words.push((i - 1, GccWord::Ignored(option, 2)));
                        i += 1;
                    }
                }
            }
        }
        if let Some(m) = quiet_from.take() {
            a.claim_no_unused(m, &argv[m.0..]);
        }
        // WP-4725 / WP-4729: infer `-fclang-compat` from a versioned clang
        // driver name (or scanner fallback when the compiler name is not a
        // versioned clang driver) only when no explicit `-fclang-compat=`
        // appeared on the command line.
        if a.predef.clang_compat_source != ClangCompatSource::Flag {
            let inferred = match versioned_clang_major(argv0) {
                Some(major) => ClangCompat::from_major(major),
                None => fallback_compat,
            };
            if let Some(c) = inferred {
                a.predef.clang_compat = c;
                a.predef.clang_compat_source = ClangCompatSource::ProgramName;
            }
        }
        // A later -fclang-compat can change which warning names are known.
        a.apply_gcc_words(gcc_words, &gcc_options, &origins, skipped);
        a.verify = verify.finish(&mut a.errors);
        // WP-1745: `-fdump-ast` is the job's action, as clang's `-cc1
        // -ast-dump` replaces `-E`, `-M`, `-c`, `-S` and a link's compile
        // (nothing else is written; clang's link then finds no object);
        // the dump goes to standard output whatever the `-o`, as clang's.
        if a.dump_ast.is_some()
            && matches!(a.action, Action::Link | Action::Compile | Action::Preprocess)
        {
            a.action = Action::SyntaxOnly;
            a.deps.only = None;
            a.output = None;
        }
        // WP-1151: the shadow call stack's register.
        a.sanitize.x18_reserved = a.fixed_x18
            || a.target.as_deref().is_some_and(crate::sanitize::x18_reserved_by_default);
        // `-M`/`-MM` (an action of their own in clang) stay dependency
        // output (WP-1801).
        if (a.precompile || a.module_header.is_some())
            && matches!(a.action, Action::Link | Action::Compile)
            && a.deps.only.is_none()
        {
            a.action = Action::Precompile;
        }
        // `-C`/`-CC` shape `-E` output only; clang rejects them otherwise
        // (`-M` and `-fsyntax-only` included), and kiln would hand the kept
        // comments to the parser.
        if a.action != Action::Preprocess && (a.print.comments || a.print.macro_comments) {
            let flag = if a.print.comments { "-C" } else { "-CC" };
            a.errors.push(ArgError::OnlyAllowedWith(flag.to_owned(), "-E".to_owned()));
        }
        // Shadow preprocessing reads the full preprocessing record.
        if let Some(flag) = a.pp_shadow_flag()
            && !((a.pp_record || a.dump_pp_record) && a.pp_record_scope.is_full())
        {
            a.errors.push(ArgError::OnlyAllowedWith(flag, "-fkiln-pp-record=full".to_owned()));
        }
        a.errors.extend(a.coverage.errors().into_iter().chain(a.debug.errors()));
        let _ = a.fp.resolve(a.predef.ofast, a.clang22(), &mut a.errors);
        a.errors.extend(a.unknown_at_compat_19());
        if a.debug.compress.is_none() {
            a.debug.compress = a.asm_check().1;
        }
        a.resolve_work_dir(directory);
        a
    }

    /// Sets [`Args::work_dir`] for a run whose own working directory is
    /// `base`: `-working-directory` joined onto `base` (the option wins; a
    /// relative one is relative to `base`), else `base`.
    pub fn resolve_work_dir(&mut self, base: &kiln_source::WorkDir) {
        self.command_directory = base.clone();
        self.work_dir = match &self.working_directory {
            Some(d) => base.resolve(std::path::Path::new(d)).unwrap_or_else(|_| base.clone()),
            None => base.clone(),
        };
        self.sanitize.work_dir = self.work_dir.clone();
    }

    /// The path to open for `path`, a path of the command line: joined
    /// onto [`Args::work_dir`] when relative.
    pub fn fs_path<'p>(&self, path: &'p str) -> std::borrow::Cow<'p, std::path::Path> {
        self.work_dir.join_str(path)
    }

    /// The `-Wa,` / `-Xassembler` values clang's integrated assembler
    /// rejects (clang `CollectArgsForIntegratedAssembler`, checked only
    /// when a source is assembled into an object, WP-1288), and the
    /// `--compress-debug-sections` they ask for. kiln writes objects with
    /// `llc`, which already marks the stack non-executable
    /// (`.note.GNU-stack`), so the accepted values other than the
    /// compression have no effect.
    pub fn asm_check(&self) -> (Vec<ArgError>, Option<crate::debug_flags::DebugCompression>) {
        use crate::debug_flags::DebugCompression as Z;
        let mut errors = Vec::new();
        let mut compress = None;
        let mut take_value = false;
        for o in &self.asm {
            for v in &o.values {
                if std::mem::take(&mut take_value) {
                    continue;
                }
                let (flag, value) =
                    v.split_once('=').map_or((v.as_str(), None), |(f, x)| (f, Some(x)));
                match (flag, value) {
                    (
                        "--noexecstack"
                        | "-L"
                        | "--fatal-warnings"
                        | "--no-warn"
                        | "-W"
                        | "-force_cpusubtype_ALL"
                        | "--allow-experimental-crel"
                        | "--no-crel",
                        None,
                    )
                    | ("-march" | "-mcpu" | "-mfpu", Some(_))
                    | ("-mrelax-relocations", Some("yes" | "no")) => {}
                    ("-I", None) => take_value = true,
                    _ if v.starts_with("-I") || v.starts_with("-gdwarf-") => {}
                    ("--compress-debug-sections" | "-compress-debug-sections", None) => {
                        compress = Some(Z::Zlib);
                    }
                    ("--compress-debug-sections" | "-compress-debug-sections", Some(z)) => {
                        compress = Some(match z {
                            "none" => Z::None,
                            "zlib" => Z::Zlib,
                            "zstd" => Z::Zstd,
                            _ => {
                                errors.push(ArgError::InvalidFlagValue(v.clone(), z.to_owned()));
                                continue;
                            }
                        });
                    }
                    _ => errors.push(ArgError::UnsupportedValue(o.opt.to_owned(), v.clone())),
                }
            }
        }
        (errors, compress)
    }

    /// The resolved sanitizers (spec/driver.md "Sanitizers") and their
    /// errors, for the target (`x86` and its `triple`).
    #[must_use]
    pub fn sanitize(&self, x86: bool, triple: &str) -> (crate::sanitize::Sanitize, Vec<ArgError>) {
        let opt0 = matches!(self.opt_flag.as_deref(), None | Some("-O0"));
        self.sanitize.resolve(self.predef.rtti.unwrap_or(true), opt0, x86, triple)
    }

    /// The floating-point semantics of the command line (spec/driver.md
    /// "Floating-point flags"; the environment flags were errors at parse
    /// time).
    #[must_use]
    pub fn fp_model(&self) -> crate::fp_flags::FpModel {
        self.fp.resolve(self.predef.ofast, self.clang22(), &mut Vec::new())
    }

    /// The options clang 19 does not know, as its "unknown argument" at
    /// `-fclang-compat=19` (WP-1044: the sanitize-merge flags; WP-1863:
    /// `-fsanitize-coverage-stack-depth-callback-min=`).
    fn unknown_at_compat_19(&self) -> Vec<ArgError> {
        if self.clang22() {
            return Vec::new();
        }
        self.sanitize_merge_written
            .iter()
            .cloned()
            .chain(self.sanitize.stack_depth_callback_min.iter().map(|m| m.0.clone()))
            .map(ArgError::Unknown)
            .collect()
    }

    /// Whether clang 22's driver rules apply (`-fclang-compat=22`, the
    /// default) rather than clang 19's.
    pub(crate) fn clang22(&self) -> bool {
        self.predef.clang_compat != ClangCompat::Clang19
    }

    /// The language of `input`: its `-x`, else [`Lang::of_input`] in
    /// [`Args::mode`].
    pub fn input_lang(&self, input: &Input) -> Lang {
        if input.asm.is_some() {
            // clang preprocesses assembly as C, or as C++ under a C++
            // `-std=` (whatever the driver mode).
            let cxx = !self.ansi
                && self
                    .std
                    .as_deref()
                    .and_then(crate::toolchain::LangStd::parse)
                    .is_some_and(|s| s.cplusplus);
            return if cxx { Lang::Cxx } else { Lang::C };
        }
        input.lang.unwrap_or_else(|| Lang::of_input(&input.path, self.mode).0)
    }

    /// Whether `input` is a header the compile actions precompile instead
    /// (WP-1023): `-x c-header` / `-x c++-header`, else, without `-x`, a
    /// header extension clang types as a header (`.h`, `.hh`, `.hpp`,
    /// `.hxx`, `.H`).
    pub fn is_header_input(&self, input: &Input) -> bool {
        if input.header_unit.is_some() {
            return false;
        }
        input.header
            || input.lang.is_none()
                && input.asm.is_none()
                && matches!(
                    std::path::Path::new(&input.path).extension().and_then(|e| e.to_str()),
                    Some("h" | "hh" | "hpp" | "hxx" | "H")
                )
    }

    /// The header unit `input` is built as, with its lookup: a
    /// header-unit `-x` type, else under `-fmodule-header` a C++ header
    /// input (spec/modules.md §11.6).
    pub fn header_unit_of(&self, input: &Input) -> Option<HeaderUnitLookup> {
        input.header_unit.or_else(|| {
            self.module_header
                .filter(|_| self.is_header_input(input) && self.input_lang(input) == Lang::Cxx)
        })
    }

    /// What `-fmodule-header` does with `input` (see [`ModuleHeaderJob`]):
    /// a header unit or precompiled header is built; a module unit by its
    /// type (`.cppm`, `.ixx`, `-x c++-module`) is built under
    /// `--precompile` or at `-fclang-compat=19` and preprocessed otherwise
    /// (clang 22 left it out of the precompile phase); any other source,
    /// standard input and `.S` are preprocessed; a preprocessed source and
    /// a module file are unused `compiler` inputs, a `.s` an `assembler`
    /// one and anything else a `linker` one.
    pub fn module_header_job(&self, input: &Input) -> ModuleHeaderJob {
        use std::path::Path;
        if self.header_unit_of(input).is_some() || self.is_header_input(input) {
            return ModuleHeaderJob::Build;
        }
        match input.asm {
            Some(AsmKind::Plain) => return ModuleHeaderJob::Unused(AsmKind::Plain.type_name()),
            Some(AsmKind::Cpp) => return ModuleHeaderJob::Preprocess,
            None => {}
        }
        let ext = Path::new(&input.path).extension().and_then(|e| e.to_str());
        match Self::source_type(input) {
            Some(SourceType::Module) if self.precompile || !self.clang22() => {
                ModuleHeaderJob::Build
            }
            Some(SourceType::Module) => ModuleHeaderJob::Preprocess,
            Some(SourceType::Preprocessed) => ModuleHeaderJob::Unused("compiler"),
            None if input.lang.is_none() && ext == Some("pcm") => {
                ModuleHeaderJob::Unused("compiler")
            }
            None if crate::codegen_cmd::is_source(input) => ModuleHeaderJob::Preprocess,
            None => ModuleHeaderJob::Unused("linker"),
        }
    }

    /// A module unit (`.cppm`, `.ixx`, `-x c++-module`) or preprocessed
    /// (`.i`, `.ii`, `-x c++-cpp-output`) input.
    fn source_type(input: &Input) -> Option<SourceType> {
        let ext = std::path::Path::new(&input.path).extension().and_then(|e| e.to_str());
        input.source_type.or(match (input.lang, ext) {
            (None, Some("cppm" | "ixx")) => Some(SourceType::Module),
            (None, Some("i" | "ii")) => Some(SourceType::Preprocessed),
            _ => None,
        })
    }

    /// A header, header-unit or module unit input: the ones that claim
    /// `-fmodule-output` under `-fmodule-header` (WP-1801).
    pub fn is_module_header_or_unit(&self, input: &Input) -> bool {
        self.header_unit_of(input).is_some()
            || self.is_header_input(input)
            || Self::source_type(input) == Some(SourceType::Module)
    }

    /// The inputs C++ mode compiles as C++ although their extension is C's
    /// (no `-x`), with the [`Promotion`]: clang's deprecated
    /// `treating 'c' input as 'c++'` warning, once per input.
    pub fn promoted_inputs<'a>(&self, inputs: &[&'a Input]) -> Vec<(&'a Input, Promotion)> {
        inputs
            .iter()
            .filter(|i| i.lang.is_none() && i.asm.is_none() && self.header_unit_of(i).is_none())
            .filter_map(|&i| Lang::of_input(&i.path, self.mode).1.map(|p| (i, p)))
            .collect()
    }

    /// A valued option [`split_valued`] found: `next` is the argument
    /// after it, its value when `value` is [`Valued::Next`].
    fn split_valued_arg(
        &mut self,
        opt: &str,
        value: Valued<'_>,
        next: Option<&String>,
        xclang: bool,
        x: &mut Option<XType>,
    ) {
        match (value, next) {
            (Valued::Next, Some(v)) if opt == "-ftrapv-handler" => {
                self.codegen.trapv_handler_arg(v, xclang);
            }
            (Valued::Joined(v), _) => self.valued(opt, v, x),
            (Valued::Next, Some(v)) => self.valued(opt, v, x),
            (Valued::Next | Valued::Missing, _) => {
                self.errors.push(ArgError::MissingValue(opt.to_owned()));
            }
        }
    }

    fn valued(&mut self, opt: &str, v: &str, x: &mut Option<XType>) {
        let v_owned = v.to_owned();
        match opt {
            "-D" => self.macros.push(CmdMacro::Define(v_owned)),
            "-U" => self.macros.push(CmdMacro::Undef(v_owned)),
            "-include" => self.includes.push(v_owned),
            "-imacros" | "--imacros" => self.imacros.push(v_owned),
            "-iprefix" => self.iprefix = v_owned,
            "-iwithprefix" => {
                self.prefixed_dirs.push((DirGroup::After, format!("{}{v}", self.iprefix)));
            }
            "-iwithprefixbefore" => {
                self.prefixed_dirs.push((DirGroup::Angled, format!("{}{v}", self.iprefix)));
            }
            "-include-pch" => self.pch.include = Some(v_owned),
            "-I" => self.dirs.push((DirGroup::Angled, v_owned)),
            "-iquote" => self.dirs.push((DirGroup::Quoted, v_owned)),
            "-isystem" => self.dirs.push((DirGroup::System, v_owned)),
            "-cxx-isystem" => self.dirs.push((DirGroup::CxxSystem, v_owned)),
            "-idirafter" => self.dirs.push((DirGroup::After, v_owned)),
            "-F" => self.frameworks.push(v_owned),
            "-isysroot" => self.isysroot = Some(v_owned),
            // WP-941: the gcov files' prefix.
            "-dumpdir" => self.coverage.dumpdir = Some(v_owned),
            "--sysroot" => self.sysroot = Some(v_owned),
            "-resource-dir" => self.resource_dir = Some(v_owned),
            "-working-directory" => self.working_directory = Some(v_owned),
            "-target" | "--target" => self.target = Some(v_owned),
            "-target-feature" => self.target_features.push(v_owned),
            "-std" | "--std" => {
                self.std = Some(v_owned);
                self.ansi = false;
            }
            "-o" => self.output = Some(v_owned),
            "-l" | "-L" => self.link.push(LinkOpt {
                pos: self.inputs.len(),
                arg: format!("{opt}{v}"),
                kind: if opt == "-l" { LinkOptKind::Input } else { LinkOptKind::Option },
            }),
            // A program search directory: clang++ finds the linker there
            // (a typical clang toolchain passes `-B/opt/llvm/bin -fuse-ld=lld`).
            // Silent when compiling, as in clang.
            "-B" => self.link.push(LinkOpt {
                pos: self.inputs.len(),
                arg: format!("-B{v}"),
                kind: LinkOptKind::Silent,
            }),
            "-MF" => self.deps.file = Some(v_owned),
            "-MJ" => self.deps.cdb_fragment = Some(v_owned),
            "-MT" => self.deps.targets.push((v_owned, false)),
            "-MQ" => self.deps.targets.push((v_owned, true)),
            "-x" => match Lang::from_x(v) {
                Some(l) => {
                    let unit = match v {
                        "c++-user-header" => Some(HeaderUnitLookup::User),
                        "c++-system-header" => Some(HeaderUnitLookup::System),
                        "c++-header-unit-header" => Some(HeaderUnitLookup::Path),
                        _ => None,
                    };
                    let source_type = match v {
                        "c++-module" => Some(SourceType::Module),
                        "cpp-output" | "c++-cpp-output" => Some(SourceType::Preprocessed),
                        _ => None,
                    };
                    *x = Some(XType::Lang(l, v.ends_with("-header"), unit, source_type));
                }
                None if v == "assembler" => *x = Some(XType::Asm(AsmKind::Plain)),
                None if v == "assembler-with-cpp" => *x = Some(XType::Asm(AsmKind::Cpp)),
                None if v == "none" => *x = None,
                None => self.errors.push(ArgError::InvalidValue("-x".to_owned(), v_owned)),
            },
            _ => unreachable!("valued option {opt}"),
        }
    }

    /// `-march=` / `-mcpu=` / `-msve-vector-bits=` (the last of each wins; resolved by
    /// [`crate::features::resolve`]) and the x86 feature flags. Returns
    /// false if `arg` is none of them.
    fn target_flag(&mut self, arg: &str) -> bool {
        if arg == crate::x86_features::GENERAL_REGS_ONLY {
            self.general_regs_only = true;
            self.x86_feature_flags.push(arg.to_owned());
        } else if crate::x86_features::is_flag(arg) {
            self.x86_feature_flags.push(arg.to_owned());
        } else if let Some(v) = arg.strip_prefix("-march=") {
            self.march = Some(v.to_owned());
        } else if let Some(v) = arg.strip_prefix("-mcpu=") {
            self.mcpu = Some(v.to_owned());
        } else if let Some(v) = arg.strip_prefix("-msve-vector-bits=") {
            self.sve_vector_bits = Some(v.to_owned());
        } else if arg == "-ffixed-x18" {
            self.fixed_x18 = true;
        } else {
            return false;
        }
        true
    }

    /// `-c`, `-S` or `-emit-llvm`: a compile unless `-E` or
    /// `-fsyntax-only` ends the job earlier (clang's `getFinalPhase`).
    fn compile_phase(&mut self, flag: Option<&str>) {
        if !matches!(self.action, Action::Preprocess | Action::SyntaxOnly) {
            self.action = Action::Compile;
        }
        self.phase_args.extend(flag.map(str::to_owned));
    }

    /// Plain flags. Returns false if `arg` is not one.
    #[allow(clippy::too_many_lines, reason = "one arm per plain flag")]
    fn flag(&mut self, arg: &str) -> bool {
        match arg {
            "-E" => self.action = Action::Preprocess,
            // clang's `getFinalPhase`: `-E` beats `-fsyntax-only`, which
            // beats `-S` and `-c`, wherever they are written (WP-1801).
            "-fsyntax-only" => {
                if self.action != Action::Preprocess {
                    self.action = Action::SyntaxOnly;
                }
                self.phase_args.push(arg.to_owned());
            }
            "--precompile" => self.precompile = true,
            "-fmodule-header" => self.module_header = Some(HeaderUnitLookup::Path),
            "-fmodule-header=user" => self.module_header = Some(HeaderUnitLookup::User),
            "-fmodule-header=system" => self.module_header = Some(HeaderUnitLookup::System),
            "-fmodule-output" => {
                self.module_output = Some((arg.to_owned(), None));
                self.phase_args.push(arg.to_owned());
            }
            "-fkiln-module-cache" => self.module_cache = Some(true),
            "-fno-kiln-module-cache" => self.module_cache = Some(false),
            "-fkiln-new-bound-check" => self.new_bound_check = Some(true),
            "-fno-kiln-new-bound-check" => self.new_bound_check = Some(false),
            "-fkiln-rtti-local-marker" => self.rtti_local_marker = Some(true),
            "-fno-kiln-rtti-local-marker" => self.rtti_local_marker = Some(false),
            "-fcheck-new" => self.check_new = true,
            "-fno-check-new" => self.check_new = false,
            "-felide-constructors" => self.elide_constructors = Some(true),
            "-fno-elide-constructors" => self.elide_constructors = Some(false),
            "-c" => {
                self.compile.object = true;
                self.compile_phase(Some(arg));
            }
            "-S" => {
                self.compile.assembly = true;
                self.compile_phase(Some(arg));
            }
            "-emit-llvm" => {
                self.compile.emit_llvm = true;
                self.compile_phase(None);
            }
            // WP-1023 (spec/driver.md "Precompiled headers").
            "-emit-pch" => self.pch.emit = true,
            "-fno-validate-pch" => self.pch.no_validate = true,
            // Accepted no-ops: a textual PCH holds no instantiations, no
            // code and no debug info, and kiln always validates the
            // contents of a PCH's input files.
            "-fpch-instantiate-templates"
            | "-fno-pch-instantiate-templates"
            | "-fpch-validate-input-files-content"
            | "-fno-pch-validate-input-files-content"
            | "-fpch-codegen"
            | "-fno-pch-codegen"
            | "-fpch-debuginfo"
            | "-fno-pch-debuginfo" => {}
            "-###" => self.print_commands = true,
            "-Qunused-arguments" => self.quiet_unused_arguments = true,
            "-ftime-trace" => self.time_trace.flag(arg, None),
            "-ftime-trace-verbose" => {
                self.time_trace.verbose = true;
                self.time_trace.written.push(arg.to_owned());
            }
            "-disable-llvm-passes" => self.disable_llvm_passes = true,
            "-moutline-atomics" => self.outline_atomics = Some(true),
            "-mno-outline-atomics" => self.outline_atomics = Some(false),
            "-fomit-frame-pointer" => self.omit_frame_pointer = Some(true),
            "-fno-omit-frame-pointer" => self.omit_frame_pointer = Some(false),
            "-momit-leaf-frame-pointer" => self.omit_leaf_frame_pointer = Some(true),
            "-mno-omit-leaf-frame-pointer" => self.omit_leaf_frame_pointer = Some(false),
            "-fstrict-aliasing" => self.strict_aliasing = Some(true),
            "-fno-strict-aliasing" => self.strict_aliasing = Some(false),
            // The link-mode options (WP-1453): the linking clang++ gets
            // them as written, so the start files and default libraries
            // are clang's. A compile-only run warns about them as clang
            // does ([`LinkOptKind`]).
            "-static" | "-nostdlib" | "-nodefaultlibs" | "-nostdlib++" | "-shared"
            | "-rdynamic" | "-pie" | "-no-pie" | "-nostartfiles" | "-nolibc" | "-static-pie"
            | "-static-libgcc" | "-static-libstdc++" | "-shared-libgcc" | "-r" => {
                let kind = match arg {
                    "-static" | "-nostdlib" | "-nodefaultlibs" | "-nostdlib++" => {
                        LinkOptKind::Silent
                    }
                    "-r" => LinkOptKind::Input,
                    _ => LinkOptKind::Option,
                };
                self.link.push(LinkOpt { pos: self.inputs.len(), arg: arg.to_owned(), kind });
            }
            "--version" => self.version = true,
            "-v" | "--verbose" => self.verbose = true,
            "--help" | "-help" => self.help = true,
            "-print-resource-dir" | "--print-resource-dir" => self.print_resource_dir = true,
            "-dumpversion" => self.probe.dumpversion = true,
            "-dumpmachine" => self.probe.dumpmachine = true,
            "-print-search-dirs" | "--print-search-dirs" => self.probe.search_dirs = true,
            "-print-libgcc-file-name" | "--print-libgcc-file-name" => {
                self.probe.libgcc_file_name = true;
            }
            "-print-target-triple" | "--print-target-triple" => self.probe.target_triple = true,
            "-print-multiarch" | "--print-multiarch" => self.probe.multiarch = true,
            "-print-sysroot" | "--print-sysroot" => self.probe.sysroot = true,
            "-P" => self.print.no_line_markers = true,
            "-C" => self.print.comments = true,
            "-CC" => self.print.macro_comments = true,
            "-dM" => self.print.macros_only = true,
            "-dD" => self.print.defines_too = true,
            "-dI" => self.print.includes_too = true,
            "-nostdinc" | "--no-standard-includes" => self.nostdinc = true,
            "-nostdinc++" => self.nostdincxx = true,
            "-nostdlibinc" => self.nostdlibinc = true,
            "-nobuiltininc" => self.nobuiltininc = true,
            "-M" | "--dependencies" => self.deps.only = Some(DepHeaders::All),
            "-MM" | "--user-dependencies" => self.deps.only = Some(DepHeaders::User),
            "-MD" | "--write-dependencies" => self.deps.side = Some(DepHeaders::All),
            "-MMD" | "--write-user-dependencies" => self.deps.side = Some(DepHeaders::User),
            "-MP" => self.deps.phony = true,
            "-fmodule-file-deps" => self.deps.module_files = Some(true),
            "-fno-module-file-deps" => self.deps.module_files = Some(false),
            "-MG" => self.deps.missing_generated = true,
            "-trigraphs" | "--trigraphs" | "-ftrigraphs" => self.trigraphs = Some(true),
            "-ansi" | "--ansi" => self.ansi = true,
            "-fno-trigraphs" => self.trigraphs = Some(false),
            "-fdollars-in-identifiers" => self.dollars = Some(true),
            "-fno-dollars-in-identifiers" => self.dollars = Some(false),
            "-fkiln-reproducible-time" => self.reproducible_time = true,
            "-fdump-ast" => self.dump_ast = Some(String::new()),
            "-fdump-record-layouts" | "-fdump-record-layouts-complete" => {
                self.dump_record_layouts = true;
            }
            "-fdump-vtable-layouts" => self.dump_vtable_layouts = true,
            "-fkiln-dump-cfg" => self.dump_cfg = true,
            "-fkiln-dump-used-but-undefined" => self.dump_used_but_undefined = true,
            "-fkiln-dump-written-refs" => {
                self.written_refs = true;
                self.dump_written_refs = true;
            }
            "-fkiln-dump-written-ref-census" => {
                self.written_refs = true;
                self.written_ref_keys = true;
                self.dump_written_ref_census = true;
            }
            "-fkiln-dump-selection-coverage" => {
                self.written_refs = true;
                self.written_ref_keys = true;
                self.dump_selection_coverage = true;
            }
            "-fkiln-dump-written-ref-spellings" => {
                self.written_refs = true;
                self.written_ref_keys = true;
                self.dump_written_refs = true;
                self.dump_written_ref_spellings = true;
            }
            "-fkiln-dump-key-entities" => {
                self.written_refs = true;
                self.written_ref_keys = true;
                self.dump_written_refs = true;
                self.dump_key_entities = true;
            }
            "-fkiln-dump-deduction-inputs" => {
                self.written_refs = true;
                self.written_ref_keys = true;
                self.dump_deduction_inputs = true;
            }
            "-fkiln-written-refs" => self.written_refs = true,
            "-fkiln-written-ref-keys" => {
                self.written_refs = true;
                self.written_ref_keys = true;
            }
            "-fkiln-written-ref-marks" => {
                self.written_refs = true;
                self.written_ref_marks = true;
            }
            "-fkiln-static-init-facts" => self.static_init_facts = true,
            "-fkiln-fn-names" => self.fn_names = true,
            "-fkiln-odr-uses" => self.odr_uses = true,
            "-fkiln-dump-odr-uses" => {
                self.odr_uses = true;
                self.dump_odr_uses = true;
            }
            "-fkiln-dump-fn-names" => {
                self.fn_names = true;
                self.dump_fn_names = true;
            }
            "-fkiln-decl-extents" => self.decl_extents = true,
            "-fkiln-clause-extents" => self.clause_extents = true,
            "-fkiln-dump-decl-extents" => {
                self.decl_extents = true;
                self.dump_decl_extents = true;
            }
            "-fkiln-dump-expr-extents" => self.dump_expr_extents = true,
            "-fkiln-dump-stmt-extents" => self.dump_stmt_extents = true,
            "-fkiln-dump-friend-forms" => self.dump_friend_forms = true,
            "-fkiln-dump-friend-bindings" => self.dump_friend_bindings = true,
            "-fkiln-pp-record" | "-fkiln-pp-record=full" => {
                self.pp_record = true;
                self.pp_record_scope = kiln_pp::PpRecordScope::Full;
            }
            "-fkiln-pp-record=structure" => {
                self.pp_record = true;
                self.pp_record_scope = kiln_pp::PpRecordScope::Structure;
            }
            "-fkiln-pp-record-resolve-skipped" => {
                self.pp_record = true;
                self.pp_record_resolve_skipped = true;
            }
            "-fkiln-builtin-literals" => self.builtin_literals = true,
            "-fkiln-pp-shadow-havoc=f1" => self.pp_shadow_havoc = Some(kiln_pp::Havoc::F1),
            "-fkiln-pp-shadow-havoc=all" => self.pp_shadow_havoc = Some(kiln_pp::Havoc::All),
            "-fkiln-pp-shadow-params" => self.pp_shadow_params = true,
            "-fkiln-dump-pp-record" => self.dump_pp_record = true,
            "-fkiln-dump-pp-record=source-order" => {
                self.dump_pp_record = true;
                self.dump_pp_record_source_order = true;
            }
            "-fkiln-dump-pp-record=fates" => {
                self.dump_pp_record = true;
                self.dump_pp_record_fates = true;
            }
            "-fkiln-cfg-stats" => self.cfg_stats = true,
            "-fkiln-memory-report" => self.memory_report = true,
            "-fkiln-bmi-image" => self.bmi_image = true,
            "-fno-kiln-bmi-image" => self.bmi_image = false,
            "-fkiln-bmi-image-census" => self.bmi_image_census = true,
            "-fkiln-verify-subst-failed" => self.verify_subst_failed = true,
            "-fkiln-bmi-image-census=all" => {
                self.bmi_image_census = true;
                self.bmi_image_census_all = true;
            }
            "-fkiln-pch-image"
            | "-fkiln-pch-image=write"
            | "-fkiln-pch-image=check"
            | "-fkiln-pch-image=load" => self.pch.image_ignored = Some(arg.to_owned()),
            "-fno-kiln-pch-image" => self.pch.image_ignored = None,
            // Deliberately not in `--help` until the snapshot is the
            // default (spec/pch.md).
            "-fkiln-pch-snapshot" => self.pch.snapshot = PchSnapshot::Both,
            "-fkiln-pch-snapshot=write" => self.pch.snapshot = PchSnapshot::Write,
            "-fkiln-pch-snapshot=load" => self.pch.snapshot = PchSnapshot::Load,
            "-fkiln-pch-snapshot=check" => self.pch.snapshot = PchSnapshot::Check,
            "-fno-kiln-pch-snapshot" => self.pch.snapshot = PchSnapshot::Off,
            "-fkiln-pch-validate=mtime" => self.pch.validate = PchValidate::Mtime,
            "-fkiln-pch-validate=content" => self.pch.validate = PchValidate::Content,
            "-fcrash-diagnostics" | "-fcrash-diagnostics=compiler" | "-fcrash-diagnostics=all" => {
                self.no_crash_diagnostics = false;
            }
            "-fno-crash-diagnostics" | "-fcrash-diagnostics=off" => {
                self.no_crash_diagnostics = true;
            }
            "-fpermissive" => self.permissive = true,
            "-fkiln-host-call-test-handler" => self.host_call_test_handler = true,
            "-fkiln-omit-completion-places-for-testing" => self.omit_completion_places = true,
            "-frange-for-ext-temps" => self.range_for_ext_temps = Some(true),
            "-fno-range-for-ext-temps" => self.range_for_ext_temps = Some(false),
            _ => {
                if let Some(v) = arg.strip_prefix("-fcrash-diagnostics-dir=") {
                    self.crash_diagnostics_dir = Some(v.to_owned());
                } else if let Some(v) = arg.strip_prefix("-fkiln-crash-for-testing=") {
                    match kiln_source::activity::Phase::parse(v) {
                        Some(p) => self.crash_for_testing = Some(p),
                        None => self
                            .errors
                            .push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned())),
                    }
                } else if let Some(v) = arg.strip_prefix("-fkiln-discard-marks=") {
                    match v {
                        "on" => self.discard_check = kiln_sema::DiscardCheck::Marks,
                        "off" => self.discard_check = kiln_sema::DiscardCheck::Off,
                        _ => self
                            .errors
                            .push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned())),
                    }
                } else if let Some(v) = arg.strip_prefix("-fkiln-discard-trials-log=") {
                    self.discard_check = kiln_sema::DiscardCheck::Log(v.into());
                } else if let Some(v) = arg.strip_prefix("-fkiln-discard-trials-skip=") {
                    self.discard_check = kiln_sema::DiscardCheck::Skip(v.into());
                } else if let Some(v) = arg.strip_prefix("-fkiln-backend=") {
                    match crate::hod::Backend::parse(v) {
                        Some(b) => self.backend = Some(b),
                        None => self
                            .errors
                            .push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned())),
                    }
                } else if let Some(v) = arg.strip_prefix("-fkiln-source-path-style=") {
                    match v {
                        "clang" => self.source_path_style = SourcePathStyle::Clang,
                        "gcc" => self.source_path_style = SourcePathStyle::Gcc,
                        _ => self.errors.push(ArgError::InvalidValue(
                            "-fkiln-source-path-style=".to_owned(),
                            v.to_owned(),
                        )),
                    }
                } else if let Some(v) = arg.strip_prefix("-fkiln-pp-record=") {
                    self.errors.push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned()));
                } else if let Some(v) = arg.strip_prefix("-fkiln-pp-shadow-volatile=") {
                    self.pp_shadow_volatile.push(v.to_owned());
                } else if let Some(v) = arg.strip_prefix("-fkiln-pp-shadow-havoc=") {
                    self.errors.push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned()));
                } else if let Some(v) = arg.strip_prefix("-fkiln-pch-image=") {
                    self.errors.push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned()));
                } else if let Some(v) = arg.strip_prefix("-fkiln-pch-snapshot=") {
                    self.errors.push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned()));
                } else if let Some(v) = arg.strip_prefix("-fkiln-pch-validate=") {
                    self.errors.push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned()));
                } else if let Some(v) = arg.strip_prefix("-fkiln-bmi-kind=") {
                    match v {
                        "1" => self.bmi_kind = Some(1),
                        "2" => self.bmi_kind = Some(2),
                        _ => self
                            .errors
                            .push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned())),
                    }
                } else if let Some(v) = arg.strip_prefix("-fkiln-reflection-mangling=") {
                    match kiln_abi::ReflectionMangling::parse(v) {
                        Some(m) => self.reflection_mangling = m,
                        None => self
                            .errors
                            .push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned())),
                    }
                } else if let Some(v) = arg.strip_prefix("-fkiln-outline-expansions=") {
                    match v.parse::<usize>() {
                        Ok(n) => self.outline_expansions = Some(n),
                        Err(_) => {
                            self.errors.push(ArgError::InvalidInt(arg.to_owned(), v.to_owned()));
                        }
                    }
                } else if let Some(v) = arg.strip_prefix("-fkiln-cfg-max-elems=") {
                    match v.parse::<usize>() {
                        Ok(n) => self.cfg_max_elems = Some(n),
                        Err(_) => {
                            self.errors.push(ArgError::InvalidInt(arg.to_owned(), v.to_owned()));
                        }
                    }
                } else if let Some(v) = arg.strip_prefix("--driver-mode=") {
                    match DriverMode::from_flag(v) {
                        Some(m) => self.mode = m,
                        None if v == "cl"
                            && self.errors.contains(&ArgError::ClangClMode { explicit: true }) => {}
                        None => self.errors.push(ArgError::UnsupportedValue(
                            "--driver-mode=".to_owned(),
                            v.to_owned(),
                        )),
                    }
                } else if let Some(v) = arg
                    .strip_prefix("-print-file-name=")
                    .or_else(|| arg.strip_prefix("--print-file-name="))
                {
                    self.probe.file_name = Some(v.to_owned());
                } else if let Some(v) = arg
                    .strip_prefix("-print-prog-name=")
                    .or_else(|| arg.strip_prefix("--print-prog-name="))
                {
                    self.probe.prog_name = Some(v.to_owned());
                } else if let Some(v) = arg.strip_prefix("--embed-dir=") {
                    self.embed_dirs.push(v.to_owned());
                } else if let Some(v) = arg.strip_prefix("-fmodule-file=") {
                    // `<path>` alone names a module file, whose header the
                    // driver reads for the name (spec/modules.md §11.6).
                    match v.split_once('=') {
                        Some((name, path)) => {
                            self.module_files.push((name.to_owned(), path.to_owned()));
                        }
                        None => self.nameless_module_files.push(v.to_owned()),
                    }
                } else if let Some(v) = arg.strip_prefix("-fmodule-output=") {
                    self.module_output = Some((arg.to_owned(), Some(v.to_owned())));
                    self.phase_args.push(arg.to_owned());
                } else if let Some((opt, v)) = ["-ffile-prefix-map=", "-fmacro-prefix-map="]
                    .iter()
                    .find_map(|p| arg.strip_prefix(p).map(|v| (p, v)))
                {
                    // `__FILE__` and source locations; `-ffile-prefix-map=`
                    // also remaps the debug information's paths.
                    match v.split_once('=') {
                        Some((old, new)) => {
                            self.macro_prefix_map.push((old.to_owned(), new.to_owned()));
                            if opt.starts_with("-ffile") {
                                self.debug.prefix_map.push((old.to_owned(), new.to_owned()));
                            }
                        }
                        None => self
                            .errors
                            .push(ArgError::InvalidValue((*opt).to_owned(), v.to_owned())),
                    }
                } else if let Some(v) = arg.strip_prefix("-ftime-trace=") {
                    self.time_trace.flag(arg, Some(v));
                } else if let Some(v) = arg.strip_prefix("-ftime-trace-granularity=") {
                    self.time_trace.granularity = Some(v.to_owned());
                    self.time_trace.written.push(arg.to_owned());
                } else if let Some(v) = arg.strip_prefix("-fprebuilt-module-path=") {
                    self.prebuilt_module_paths.push(v.to_owned());
                } else if let Some(v) = arg.strip_prefix("-fmodules-cache-path=") {
                    self.modules_cache_path = Some(v.to_owned());
                } else if let Some((opt, v)) =
                    ["-fmodules-prune-interval=", "-fmodules-prune-after="]
                        .iter()
                        .find_map(|p| arg.strip_prefix(p).map(|v| (*p, v)))
                {
                    match parse_clang_unsigned(v) {
                        Some(n) if opt == "-fmodules-prune-interval=" => {
                            self.modules_prune_interval = Some(n);
                        }
                        Some(n) => self.modules_prune_after = Some(n),
                        None => {
                            self.errors.push(ArgError::InvalidInt(arg.to_owned(), v.to_owned()));
                        }
                    }
                } else if let Some(v) = arg.strip_prefix("-fdump-ast-filter=") {
                    self.dump_ast_filter = Some(v.to_owned());
                } else if let Some(v) = arg.strip_prefix("-fdump-ast=") {
                    self.dump_ast = Some(v.to_owned());
                } else if let Some(v) = arg.strip_prefix("-Wa,") {
                    self.asm.push(AsmOpt {
                        arg: arg.to_owned(),
                        opt: "-Wa,",
                        values: v.split(',').map(str::to_owned).collect(),
                    });
                } else if arg.starts_with("-Wl,")
                    || arg.starts_with("-fuse-ld=")
                    || arg.starts_with("--unwindlib=")
                    || arg.starts_with("-unwindlib=")
                {
                    self.link.push(LinkOpt {
                        pos: self.inputs.len(),
                        arg: arg.to_owned(),
                        kind: if arg.starts_with("-Wl,") {
                            LinkOptKind::Input
                        } else {
                            LinkOptKind::Option
                        },
                    });
                } else {
                    return false;
                }
            }
        }
        true
    }

    /// The standard library flags: `-stdlib=` (also `--stdlib=`),
    /// `-f[no-]experimental-library`, `--gcc-toolchain=` and
    /// `--gcc-install-dir=` (joined only, as clang), and kiln's
    /// `--llvm-dir=` and `--hod=` (joined only).
    fn stdlib_flag(&mut self, arg: &str) -> bool {
        if let Some(v) = arg.strip_prefix("--llvm-dir=") {
            self.llvm_dir = Some(v.to_owned());
        } else if let Some(v) = arg.strip_prefix("--hod=") {
            self.hod = Some(v.to_owned());
        } else if let Some(v) = arg.strip_prefix("--gcc-toolchain=") {
            self.gcc_toolchain = Some(v.to_owned());
        } else if let Some(v) = arg.strip_prefix("--gcc-install-dir=") {
            self.gcc_install_dir = Some(v.to_owned());
        } else if let Some(v) =
            arg.strip_prefix("-stdlib=").or_else(|| arg.strip_prefix("--stdlib="))
        {
            match v {
                "libc++" => self.stdlib = Some(StdLib::LibCxx),
                "libstdc++" => self.stdlib = Some(StdLib::LibStdCxx),
                _ => self.errors.push(ArgError::InvalidStdlib(arg.to_owned())),
            }
        } else if matches!(arg, "-fexperimental-library" | "-fno-experimental-library") {
            self.experimental_library = arg == "-fexperimental-library";
        } else {
            return false;
        }
        true
    }

    /// `-ftrivial-auto-var-init=uninitialized|zero|pattern` and
    /// `-ftrivial-auto-var-init-max-size=N`.
    fn auto_var_init_flag(&mut self, arg: &str) -> bool {
        if let Some(v) = arg.strip_prefix("-ftrivial-auto-var-init=") {
            match v {
                "uninitialized" => self.auto_var_init = Some(AutoVarInit::Uninitialized),
                "zero" => self.auto_var_init = Some(AutoVarInit::Zero),
                "pattern" => self.auto_var_init = Some(AutoVarInit::Pattern),
                _ => self.errors.push(ArgError::UnsupportedValue(
                    "-ftrivial-auto-var-init=".to_owned(),
                    v.to_owned(),
                )),
            }
        } else if let Some(v) = arg.strip_prefix("-ftrivial-auto-var-init-max-size=") {
            match v.parse() {
                Ok(n) => self.auto_var_init_max_size = Some(n),
                Err(_) => self.errors.push(ArgError::InvalidInt(arg.to_owned(), v.to_owned())),
            }
        } else {
            return false;
        }
        true
    }

    /// `-fcontract-evaluation-semantic=<semantic>`, and the rest of GCC
    /// 16.1's contract options (spec/contracts.md §6.1): the values of
    /// `-fcontracts-client-check=` and `-fcontracts-definition-check=`
    /// that name what kiln does (`none`, `on`: checks in the callee only)
    /// are accepted, the other values are unsupported; the optimization
    /// knobs are not supported by kiln.
    fn contract_semantic_flag(&mut self, arg: &str) -> bool {
        use kiln_ast::stmt::ClientCheck;
        if let Some(v) = arg.strip_prefix("-fcontracts-client-check=") {
            match v {
                "none" => self.contract_checks.client = ClientCheck::None,
                "pre" => self.contract_checks.client = ClientCheck::Pre,
                "all" => self.contract_checks.client = ClientCheck::All,
                _ => self.errors.push(ArgError::UnsupportedValue(
                    "-fcontracts-client-check=".to_owned(),
                    v.to_owned(),
                )),
            }
            return true;
        }
        if let Some(v) = arg.strip_prefix("-fcontracts-definition-check=") {
            match v {
                "on" | "off" => self.contract_checks.definition = v == "on",
                _ => self.errors.push(ArgError::UnsupportedValue(
                    "-fcontracts-definition-check=".to_owned(),
                    v.to_owned(),
                )),
            }
            return true;
        }
        if let Some(knob) = arg.strip_prefix("-f").map(|f| f.strip_prefix("no-").unwrap_or(f))
            && matches!(
                knob,
                "contract-checks-outlined"
                    | "contract-disable-optimized-checks"
                    | "contracts-conservative-ipa"
            )
        {
            self.errors.push(ArgError::UnsupportedByKiln(arg.to_owned()));
            return true;
        }
        let Some(v) = arg.strip_prefix("-fcontract-evaluation-semantic=") else {
            return false;
        };
        match kiln_ast::stmt::ContractSemantic::from_flag(v) {
            Some(k) => self.contract_semantic = Some(k),
            None => self.errors.push(ArgError::UnsupportedValue(
                "-fcontract-evaluation-semantic=".to_owned(),
                v.to_owned(),
            )),
        }
        true
    }

    /// `-fvisibility=default|hidden|protected|internal` (`internal` is
    /// hidden, as clang's `LangOptions`), `-fvisibility-ms-compat` and
    /// `-f[no-]visibility-inlines-hidden`, plus the `dso_local` inputs
    /// `-f[no-]semantic-interposition` and
    /// `-f[no-]direct-access-external-data`; the last of each group wins;
    /// an unknown value is clang's "invalid value 'v' in
    /// '-fvisibility=v'" (from `-cc1`, so per input: [`Args::invalid_visibility`]).
    fn visibility_flag(&mut self, arg: &str) -> bool {
        match arg {
            "-fvisibility-inlines-hidden" => self.visibility_inlines_hidden = true,
            "-fno-visibility-inlines-hidden" => self.visibility_inlines_hidden = false,
            "-fsemantic-interposition" => self.semantic_interposition = Some(true),
            "-fno-semantic-interposition" => self.semantic_interposition = Some(false),
            "-fdirect-access-external-data" => self.direct_access_external_data = Some(true),
            "-fno-direct-access-external-data" => self.direct_access_external_data = Some(false),
            "-fvisibility-ms-compat" => {
                (self.visibility, self.visibility_ms_compat) = (Some(Visibility::Hidden), true);
                self.invalid_visibility = None;
            }
            _ => {
                let Some(v) = arg.strip_prefix("-fvisibility=") else { return false };
                let vis = match v {
                    "default" => Visibility::Default,
                    "hidden" | "internal" => Visibility::Hidden,
                    "protected" => Visibility::Protected,
                    _ => {
                        self.invalid_visibility = Some(arg.to_owned());
                        return true;
                    }
                };
                (self.visibility, self.visibility_ms_compat) = (Some(vis), false);
                self.invalid_visibility = None;
            }
        }
        true
    }

    /// clang's complex-range flags (`RenderComplexRangeOption`), ordered
    /// with the FP flags (`-ffast-math` and `-ffp-model=` set the range
    /// too). `-fcomplex-arithmetic=promoted` is an unsupported value.
    fn complex_flag(&mut self, arg: &str) -> bool {
        match arg {
            "-fcx-limited-range"
            | "-fcx-fortran-rules"
            | "-fno-cx-limited-range"
            | "-fno-cx-fortran-rules" => {}
            _ => {
                let Some(v) = arg.strip_prefix("-fcomplex-arithmetic=") else { return false };
                if ComplexRange::from_arg(v).is_none() {
                    self.errors.push(ArgError::UnsupportedValue(
                        "-fcomplex-arithmetic=".to_owned(),
                        v.to_owned(),
                    ));
                    return true;
                }
            }
        }
        self.fp.note_complex(arg);
        true
    }

    /// `-flax-vector-conversions[=v]` / `-fno-lax-vector-conversions`
    /// (clang `Options.td`); an unknown value is clang's
    /// "invalid value 'v' in '-flax-vector-conversions=v'".
    fn lax_vector_flag(&mut self, arg: &str) -> bool {
        self.lax_vector_conversions = match arg {
            "-flax-vector-conversions" => LaxVectorConversions::Integer,
            "-fno-lax-vector-conversions" => LaxVectorConversions::None,
            _ => {
                let Some(v) = arg.strip_prefix("-flax-vector-conversions=") else { return false };
                let Some(k) = LaxVectorConversions::from_arg(v) else {
                    self.errors.push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned()));
                    return true;
                };
                k
            }
        };
        true
    }

    /// `-finput-charset=v` / `-fexec-charset=v`: kiln, like clang, reads
    /// and writes UTF-8 only, so `v` must be `UTF-8` (any case); another
    /// value is clang's driver error "invalid value 'v' in
    /// '-finput-charset=v'".
    fn charset_flag(&mut self, arg: &str) -> bool {
        let Some(v) =
            arg.strip_prefix("-finput-charset=").or_else(|| arg.strip_prefix("-fexec-charset="))
        else {
            return false;
        };
        if !v.eq_ignore_ascii_case("utf-8") {
            self.errors.push(ArgError::InvalidFlagValue(arg.to_owned(), v.to_owned()));
        }
        true
    }

    /// The complex range in effect (spec/driver.md "Floating-point
    /// flags": the FP and complex-range flags in order, by the
    /// `-fclang-compat=` version's rules).
    #[must_use]
    pub fn complex_range(&self) -> ComplexRange {
        self.fp_model().complex_range
    }

    /// Whether complex multiplication and division are computed in a
    /// wider type (`-fcomplex-arithmetic=promoted`, clang 22's
    /// `-ffp-model=fast`): [`kiln_parse::ParseOptions::complex_promoted`].
    #[must_use]
    pub fn complex_promoted(&self) -> bool {
        self.complex_range() == ComplexRange::Promoted
    }

    /// Whether the odr-use records are recorded: `-fkiln-odr-uses`,
    /// `-fkiln-dump-odr-uses` or `KILN_VERIFY_ODR_USES=1` (spec/ast.md
    /// §29.6.8), not in a module built in process for an importer.
    #[must_use]
    pub fn records_odr_uses(&self) -> bool {
        !self.odr_uses_off && (self.odr_uses || self.verify_odr_uses())
    }

    /// Whether the odr-use records are checked at the end of the unit
    /// and against the module: `-fkiln-dump-odr-uses` or
    /// `KILN_VERIFY_ODR_USES=1` (spec/ast.md §29.6.10).
    #[must_use]
    pub fn verify_odr_uses(&self) -> bool {
        !self.odr_uses_off && (self.dump_odr_uses || crate::env::verify_odr_uses(&self.env))
    }

    /// `-fno-builtin` or `-ffreestanding` is in effect: no library
    /// function is recognized as a builtin (clang `LangOptions::NoBuiltin`
    /// = `-fno-builtin || -ffreestanding`; `-fbuiltin` cancels only
    /// `-fno-builtin`).
    #[must_use]
    pub fn no_builtin(&self) -> bool {
        self.predef.no_builtin == Some(true) || self.predef.freestanding == Some(true)
    }

    /// The `-fno-builtin-<name>` names, sorted and deduplicated; empty
    /// under [`Self::no_builtin`] (clang's driver forwards them only
    /// without `-fno-builtin`).
    #[must_use]
    pub fn no_builtin_fns(&self) -> Vec<String> {
        if self.no_builtin() {
            return Vec::new();
        }
        let mut v = self.no_builtin_names.clone();
        // WP-1863: clang's `SanitizerArgs::addArgs` keeps the calls
        // libFuzzer intercepts library calls under `fuzzer-no-link`.
        if self.sanitize.any()
            && self
                .sanitize(false, "")
                .0
                .opts
                .kinds
                .has_any(kiln_ast::sanitize::SanitizerSet::FUZZER_NO_LINK)
        {
            v.extend(
                [
                    "bcmp",
                    "memcmp",
                    "strncmp",
                    "strcmp",
                    "strncasecmp",
                    "strcasecmp",
                    "strstr",
                    "strcasestr",
                    "memmem",
                ]
                .map(str::to_owned),
            );
        }
        // clang `getAllNoBuiltinFuncValues` keeps only the names
        // `Builtin::Context::isBuiltinFunc` knows: library builtins, the
        // `std-` ones spelled with the prefix (so `memmem`, `strcasestr`
        // and unknown names give no attribute).
        let clang22 = self.clang22();
        v.retain(|n| {
            let (std, name) = n.strip_prefix("std-").map_or((false, n.as_str()), |s| (true, s));
            STD_BUILTINS.contains(&name) == std && kiln_pp::is_builtin_func(name, clang22)
        });
        v.sort_unstable();
        v.dedup();
        v
    }

    /// `-fnew-alignment=N` (clang) and `-faligned-new=N` (GCC, which
    /// clang 22 also accepts) (WP-1487). `N` is 0 or a power of two
    /// below 2^32 (clang `err_fe_invalid_alignment`). `-fnew-alignment=N`
    /// sets the alignment `::operator new(size_t)` guarantees (0: the
    /// target's) and leaves aligned allocation alone; `-faligned-new=N`
    /// also turns aligned allocation on, with GCC's meaning of 0 (off,
    /// as `-fno-aligned-new`; clang 22 takes it as on with the target's
    /// alignment) and 1 (on with the target's alignment; clang 22 takes
    /// it as an alignment of 1).
    fn new_alignment_flag(&mut self, arg: &str) -> bool {
        let (gcc, v) = if let Some(v) = arg.strip_prefix("-fnew-alignment=") {
            (false, v)
        } else if let Some(v) = arg.strip_prefix("-faligned-new=") {
            (true, v)
        } else {
            return false;
        };
        let Ok(n) = v.parse::<u32>() else {
            self.errors.push(ArgError::InvalidInt(arg.to_owned(), v.to_owned()));
            return true;
        };
        if n != 0 && !n.is_power_of_two() {
            self.errors.push(ArgError::InvalidAlignment(arg.to_owned(), v.to_owned()));
            return true;
        }
        let p = &mut self.predef;
        if gcc {
            p.aligned_allocation = Some(n != 0);
            if n > 1 {
                p.new_alignment = Some(u64::from(n));
            }
        } else {
            p.new_alignment = (n != 0).then_some(u64::from(n));
        }
        true
    }

    /// Flags that change predefined macros.
    fn predef_flag(&mut self, arg: &str) -> bool {
        if let Some(name) = arg.strip_prefix("-fno-builtin-")
            && !name.is_empty()
        {
            self.no_builtin_names.push(name.to_owned());
            return true;
        }
        if let Some(v) = arg.strip_prefix("-fclang-compat=") {
            self.predef.clang_compat_source = ClangCompatSource::Flag;
            match v.parse().ok().and_then(ClangCompat::from_major) {
                Some(c) => self.predef.clang_compat = c,
                None => self
                    .errors
                    .push(ArgError::UnsupportedValue("-fclang-compat=".to_owned(), v.to_owned())),
            }
            return true;
        }
        if self.new_alignment_flag(arg) {
            return true;
        }
        if matches!(
            arg,
            "-O0" | "-O" | "-O1" | "-O2" | "-O3" | "-O4" | "-Og" | "-Ofast" | "-Os" | "-Oz"
        ) {
            self.opt_flag = Some(arg.to_owned());
        }
        let p = &mut self.predef;
        match arg {
            "-O0" => (p.opt, p.ofast) = (OptLevel::None, false),
            "-O" | "-O1" | "-O2" | "-O3" | "-O4" | "-Og" => {
                (p.opt, p.ofast) = (OptLevel::Speed, false);
            }
            "-Ofast" => {
                (p.opt, p.ofast) = (OptLevel::Speed, true);
                self.fp.note_ofast();
            }
            "-Os" | "-Oz" => (p.opt, p.ofast) = (OptLevel::Size, false),
            "-fexceptions" | "-fcxx-exceptions" => p.exceptions = Some(true),
            "-fno-exceptions" | "-fno-cxx-exceptions" => p.exceptions = Some(false),
            "-freflection" => p.reflection = Some(true),
            "-fno-reflection" => p.reflection = Some(false),
            "-fcontracts" | "-fno-contracts" => {
                p.contracts = Some(arg == "-fcontracts");
                p.contracts_flag = true;
            }
            "-frtti" => p.rtti = Some(true),
            "-fno-rtti" => p.rtti = Some(false),
            "-faccess-control" => p.access_control = Some(true),
            "-fno-access-control" => p.access_control = Some(false),
            "-fchar8_t" => p.char8_t = Some(true),
            "-fno-char8_t" => p.char8_t = Some(false),
            "-fsigned-char" | "-fno-unsigned-char" => p.char_signed = Some(true),
            "-funsigned-char" | "-fno-signed-char" => p.char_signed = Some(false),
            "-fpic" => p.pic = Some(PicModel::Pic(1)),
            "-fPIC" => p.pic = Some(PicModel::Pic(2)),
            "-fpie" => p.pic = Some(PicModel::Pie(1)),
            "-fPIE" => p.pic = Some(PicModel::Pie(2)),
            "-fno-pic" | "-fno-PIC" | "-fno-pie" | "-fno-PIE" => p.pic = Some(PicModel::None),
            "-ffreestanding" => p.freestanding = Some(true),
            "-fhosted" => p.freestanding = Some(false),
            "-fbuiltin" => p.no_builtin = Some(false),
            "-fno-builtin" => p.no_builtin = Some(true),
            "-pthread" => p.pthread = true,
            "-fthreadsafe-statics" => p.threadsafe_statics = Some(true),
            "-fno-threadsafe-statics" => p.threadsafe_statics = Some(false),
            "-faligned-allocation" | "-faligned-new" => p.aligned_allocation = Some(true),
            "-fno-aligned-allocation" | "-fno-aligned-new" => p.aligned_allocation = Some(false),
            "-fsized-deallocation" => p.sized_deallocation = Some(true),
            "-fno-sized-deallocation" => p.sized_deallocation = Some(false),
            "-fshort-enums" => p.short_enums = true,
            "-fno-short-enums" => p.short_enums = false,
            "-fcoro-aligned-allocation" => p.coro_aligned_allocation = true,
            "-fno-coro-aligned-allocation" => p.coro_aligned_allocation = false,
            "-fno-inline" => p.no_inline = true,
            "-finline" => p.no_inline = false,
            "-fgnu89-inline" => p.gnu89_inline = Some(true),
            "-fno-gnu89-inline" => p.gnu89_inline = None,
            _ => return false,
        }
        true
    }

    /// Remove GCC-only settings from both the effective command and the
    /// diagnostic policy. Keep their original positions for command replay.
    fn apply_gcc_words(
        &mut self,
        words: Vec<(usize, GccWord)>,
        gcc: &crate::gcc_options::GccOptions<impl FnOnce() -> bool>,
        origins: &[usize],
        skipped: usize,
    ) {
        let mut ignored = Vec::new();
        let mut discarded = Vec::new();
        for (at, word) in words {
            let (option, len) = match word {
                GccWord::Ignored(option, len) => (option, len),
                GccWord::Warning(diag, warning) => {
                    let Some(ignore) =
                        gcc.ignore_warning(&warning, self.predef.clang_compat.major())
                    else {
                        continue;
                    };
                    discarded.push(diag);
                    let option = std::mem::take(&mut self.diag_args[diag]);
                    if !ignore {
                        self.errors.push(ArgError::Unknown(option));
                        continue;
                    }
                    (option, 1)
                }
            };
            ignored.extend(at..at + len);
            self.gcc_ignored_options.push(option);
        }
        for diag in discarded.into_iter().rev() {
            self.diag_args.remove(diag);
        }
        self.gcc_ignored_words = ignored.iter().map(|&at| skipped + origins[at]).collect();
        for at in ignored.into_iter().rev() {
            self.argv.remove(at);
        }
    }
}

/// A GCC option and its word count, or a possible GCC warning with its
/// index in the diagnostic options and its normalized spelling.
enum GccWord {
    Ignored(String, usize),
    Warning(usize, String),
}

/// The `-verify` family as given (clang `ParseDiagnosticArgs`).
#[derive(Default)]
struct VerifyRaw {
    /// `-verify` or `-verify=` seen.
    on: bool,
    /// Plain `-verify` seen (adds the `expected` prefix).
    bare: bool,
    /// The `-verify=` values, comma-split, in order.
    prefixes: Vec<String>,
    /// `-verify-ignore-unexpected[=...]`.
    ignore: [bool; 4],
    /// Invalid `-verify-ignore-unexpected=` values, reported after the
    /// prefix errors (clang's `ParseDiagnosticArgs` order).
    bad_levels: Vec<String>,
}

impl VerifyRaw {
    fn parse_arg(&mut self, arg: &str) -> bool {
        use kiln_diag::verify::VerifyLevel;
        if arg == "-verify" {
            (self.on, self.bare) = (true, true);
        } else if let Some(v) = arg.strip_prefix("-verify=") {
            self.on = true;
            self.prefixes.extend(v.split(',').map(str::to_owned));
        } else if arg == "-verify-ignore-unexpected" {
            self.ignore = [true; 4];
        } else if let Some(v) = arg.strip_prefix("-verify-ignore-unexpected=") {
            for level in v.split(',') {
                match VerifyLevel::from_name(level) {
                    Some(l) => self.ignore[l as usize] = true,
                    None => self.bad_levels.push(level.to_owned()),
                }
            }
        } else {
            return false;
        }
        true
    }

    /// clang `checkVerifyPrefixes`: an invalid prefix is an error and
    /// turns `-verify` off.
    fn finish(mut self, errors: &mut Vec<ArgError>) -> Option<kiln_diag::verify::VerifyOptions> {
        if self.bare {
            self.prefixes.push("expected".to_owned());
        }
        let mut ok = self.on;
        for p in &self.prefixes {
            if !kiln_diag::verify::VerifyOptions::is_valid_prefix(p) {
                errors.push(ArgError::InvalidVerifyPrefix(p.clone()));
                ok = false;
            }
        }
        for level in self.bad_levels.drain(..) {
            errors.push(ArgError::InvalidFlagValue("-verify-ignore-unexpected=".to_owned(), level));
        }
        if !ok {
            return None;
        }
        self.prefixes.sort();
        self.prefixes.dedup();
        Some(kiln_diag::verify::VerifyOptions {
            prefixes: self.prefixes,
            ignore_unexpected: self.ignore,
        })
    }
}

/// The link option `arg` starts, if it is `-z` (separate only), `-u` or
/// `-T` (joined or separate), as in clang's option table. The longer
/// options sharing a prefix are not these: `-undef` (not supported by
/// kiln) and clang's `-Tbss`, `-Tdata`, `-Ttext` (not supported) stay
/// unknown arguments.
fn separate_link_opt(arg: &str) -> Option<LinkOptKind> {
    if arg == "-z" {
        return Some(LinkOptKind::Z);
    }
    // (`-unwindlib=` is clang's alias of `--unwindlib=`, WP-1633.)
    if arg.starts_with("-u") && arg != "-undef" && !arg.starts_with("-unwindlib=") {
        return Some(LinkOptKind::Undefined);
    }
    if arg.starts_with("-T") && !["-Tbss", "-Tdata", "-Ttext"].iter().any(|p| arg.starts_with(p)) {
        return Some(LinkOptKind::Script);
    }
    None
}

pub(crate) enum Valued<'a> {
    Joined(&'a str),
    Next,
    Missing,
}

/// If `arg` is a valued option, the option and where its value is. Of
/// the options `arg` can be read as, the longest wins, as in clang's
/// option table (WP-1023): `-include-pch` is not `-include` with the
/// value `-pch`, `-isystem` is not `-I` with `system`, `-target-feature`
/// is not `-target`.
pub(crate) fn split_valued<'a>(
    arg: &'a str,
    next: Option<&str>,
) -> Option<(&'static str, Valued<'a>)> {
    let separate = |opt| (opt, if next.is_some() { Valued::Next } else { Valued::Missing });
    // The longest spelling wins (clang's `OptTable`); an alias names the
    // option it stands for.
    let mut best: Option<(usize, (&'static str, Valued<'a>))> = None;
    let mut consider = |spelled: &str, c: (&'static str, Valued<'a>)| {
        if best.as_ref().is_none_or(|(n, _)| spelled.len() > *n) {
            best = Some((spelled.len(), c));
        }
    };
    for &opt in SEPARATE {
        if arg == opt {
            consider(opt, separate(opt));
        }
    }
    let separate_or_eq = SEPARATE_OR_EQ.iter().map(|&o| (o, o));
    for (spelled, opt) in separate_or_eq.chain(SEPARATE_OR_EQ_ALIASES.iter().copied()) {
        if arg == spelled {
            consider(spelled, separate(opt));
        } else if let Some(v) = arg.strip_prefix(spelled).and_then(|r| r.strip_prefix('=')) {
            consider(spelled, (opt, Valued::Joined(v)));
        }
    }
    for &opt in JOINED_OR_SEPARATE {
        if arg == opt {
            consider(opt, separate(opt));
        } else if let Some(v) = arg.strip_prefix(opt) {
            consider(opt, (opt, Valued::Joined(v)));
        }
    }
    for &(spelled, opt) in JOINED_ALIASES {
        if let Some(v) = arg.strip_prefix(spelled) {
            consider(spelled, (opt, Valued::Joined(v)));
        }
    }
    best.map(|(_, c)| c)
}

/// `-f[no-]sanitize-merge[=<list>]` (clang 20+; WP-1044).
fn is_sanitize_merge(arg: &str) -> bool {
    ["-fsanitize-merge", "-fno-sanitize-merge"]
        .iter()
        .any(|f| arg.strip_prefix(f).is_some_and(|r| r.is_empty() || r.starts_with('=')))
}

/// `v` as clang's `-cc1` reads an `unsigned` option value
/// (`StringRef::getAsInteger` with radix 0): decimal, `0x`/`0X` hex,
/// `0b`/`0B` binary, `0o` or a leading `0` octal; no sign, no blanks, and
/// at most `u32::MAX` (`-fmodules-prune-interval=`).
pub(crate) fn parse_clang_unsigned(v: &str) -> Option<u32> {
    let (digits, radix) = if let Some(r) = v.strip_prefix("0x").or_else(|| v.strip_prefix("0X")) {
        (r, 16)
    } else if let Some(r) = v.strip_prefix("0b").or_else(|| v.strip_prefix("0B")) {
        (r, 2)
    } else if let Some(r) = v.strip_prefix("0o") {
        (r, 8)
    } else if v.len() > 1
        && let Some(r) = v.strip_prefix('0')
    {
        (r, 8)
    } else {
        (v, 10)
    };
    if digits.is_empty() || !digits.chars().all(|c| c.is_digit(radix)) {
        return None;
    }
    u32::from_str_radix(digits, radix).ok()
}

/// `KILN_VERIFY_SUBST_FAILED=1` turns `-fkiln-verify-subst-failed` on for
/// every compile (WP-3281; spec/harness.md "The silent-failure check"): a
/// harness run sets it once for all the compiles it starts.
pub(crate) fn verify_subst_failed_env() -> bool {
    std::env::var_os("KILN_VERIFY_SUBST_FAILED").is_some_and(|v| !v.is_empty() && v != "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn shadow_roots_match_canonical_directories_and_file_hard_links() {
        let dir = std::env::temp_dir().join(format!("kiln-shadow-roots-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("inc")).unwrap();
        std::fs::create_dir_all(dir.join("other")).unwrap();
        std::fs::write(dir.join("inc/x.h"), "int x;\n").unwrap();
        std::fs::write(dir.join("other/copy.h"), "int x;\n").unwrap();
        std::os::unix::fs::symlink("inc", dir.join("alias")).unwrap();
        std::fs::hard_link(dir.join("inc/x.h"), dir.join("other/hard.h")).unwrap();
        let cwd = dir.to_str().unwrap().to_owned();

        let directory = VolatileRoots::new(cwd.clone(), &["alias".to_owned()]);
        assert!(directory.contains("inc/x.h"));
        assert!(!directory.contains("other/hard.h"));
        let case_alias = dir.join("INC").exists();
        if !case_alias {
            std::fs::create_dir(dir.join("INC")).unwrap();
        }
        let alternate = VolatileRoots::new(cwd.clone(), &["INC".to_owned()]);
        assert_eq!(alternate.contains("inc/x.h"), case_alias);
        let file = VolatileRoots::new(cwd, &["alias/x.h".to_owned()]);
        assert!(file.contains("inc/x.h"));
        assert!(file.contains("other/hard.h"));
        assert!(!file.contains("other/copy.h"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn parse(s: &str) -> Args {
        Args::parse(&s.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
    }

    /// WP-2822: `-imacros` and the `-iprefix` family, joined or separate,
    /// with clang's aliases; `-iprefix` applies to the later
    /// `-iwithprefix`/`-iwithprefixbefore` only (spec/driver.md "Options").
    #[test]
    fn imacros_and_prefix_options() {
        let a = parse(
            "-imacros a.h -imacrosb.h --imacros c.h --imacrosd.h --imacros=e.h -imacros=f t.cpp",
        );
        assert_eq!(a.imacros, ["a.h", "b.h", "c.h", "d.h", "e.h", "=f"]);
        assert!(a.errors.is_empty() && a.includes.is_empty());
        let a = parse(
            "-iwithprefix w0 -iprefix=p -iwithprefix w1 -iprefix q/ -iwithprefixbefore b1 \
             --include-prefix=r/ --include-with-prefix w2 --include-with-prefix-after=w3 \
             --include-with-prefix-before b2 -iwithprefixw4 -iwithprefixbeforeb3 t.cpp",
        );
        assert_eq!(a.iprefix, "r/");
        let (after, angled) = (DirGroup::After, DirGroup::Angled);
        let dirs = [
            (after, "w0"),
            (after, "=pw1"),
            (angled, "q/b1"),
            (after, "r/w2"),
            (after, "r/w3"),
            (angled, "r/b2"),
            (after, "r/w4"),
            (angled, "r/b3"),
        ];
        assert_eq!(a.prefixed_dirs, dirs.map(|(g, d)| (g, d.to_owned())));
        assert!(a.errors.is_empty() && a.includes.is_empty() && a.dirs.is_empty());
        // `--include-prefixp` is `--include` with `-prefixp`, as in clang.
        let a = parse("--include-prefixp t.cpp");
        assert_eq!(
            (a.includes.as_slice(), a.iprefix.as_str()),
            (["-prefixp".to_owned()].as_slice(), "")
        );
        assert_eq!(parse("t.cpp -iprefix").errors.len(), 1);
    }

    /// WP-1397: the retired `-fkiln-pch-image` forms are accepted and only
    /// remembered for the warning; the last of them and `-fno-` wins, and
    /// another value is still an error (spec/pch.md "Options").
    #[test]
    fn retired_pch_image_option() {
        assert_eq!(parse("t.cpp").pch.image_ignored, None);
        for f in ["-fkiln-pch-image", "-fkiln-pch-image=write", "-fkiln-pch-image=check"] {
            let a = parse(&format!("{f} t.cpp"));
            assert_eq!((a.pch.image_ignored.as_deref(), a.errors.len()), (Some(f), 0));
        }
        let a = parse("-fkiln-pch-image=load -fno-kiln-pch-image t.cpp");
        assert_eq!(a.pch.image_ignored, None);
        let a = parse("-fno-kiln-pch-image -fkiln-pch-image=load t.cpp");
        assert_eq!(a.pch.image_ignored.as_deref(), Some("-fkiln-pch-image=load"));
        assert_eq!(a.pch.snapshot, parse("t.cpp").pch.snapshot);
        assert_eq!(parse("-fkiln-pch-image=sometimes t.cpp").errors.len(), 1);
    }

    #[test]
    fn clang_compat_level() {
        let def = parse("t.cpp");
        assert_eq!(def.predef.clang_compat, ClangCompat::Clang22);
        assert_eq!(def.predef.clang_compat_source, ClangCompatSource::Default);
        let a = parse("-fclang-compat=22 t.cpp");
        assert_eq!(a.predef.clang_compat, ClangCompat::Clang22);
        assert_eq!(a.predef.clang_compat_source, ClangCompatSource::Flag);
        assert_eq!(a.errors, []);
        let b = parse("-fclang-compat=22 -fclang-compat=19 t.cpp");
        assert_eq!(b.predef.clang_compat, ClangCompat::Clang19);
        assert_eq!(b.predef.clang_compat_source, ClangCompatSource::Flag);
        let bad = parse("-fclang-compat=20 t.cpp");
        assert_eq!(bad.errors, [ArgError::UnsupportedValue("-fclang-compat=".into(), "20".into())]);
    }

    #[test]
    fn clang_compat_inferred_from_program_name() {
        let p = |argv0: &str, args: &[&str]| {
            Args::parse_as(argv0, &args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
        };
        for (argv0, want) in [
            ("clang-19", ClangCompat::Clang19),
            ("clang++-19", ClangCompat::Clang19),
            ("clang-cpp-19", ClangCompat::Clang19),
            ("clang-c++-19", ClangCompat::Clang19),
            ("clang-g++-19", ClangCompat::Clang19),
            ("/usr/bin/clang++-19", ClangCompat::Clang19),
            ("x/clang-19.exe", ClangCompat::Clang19),
            ("clang++-19.exe", ClangCompat::Clang19),
            ("clang-cpp-19.exe", ClangCompat::Clang19),
            ("clang-c++-19.exe", ClangCompat::Clang19),
            ("clang-g++-19.exe", ClangCompat::Clang19),
            // Target-prefixed names (including triples with digits, underscores, dashes).
            ("x86_64-linux-gnu-clang++-19", ClangCompat::Clang19),
            ("aarch64-unknown-linux-gnu-clang-19", ClangCompat::Clang19),
            ("x86_64-pc-linux-gnu-clang++-19.exe", ClangCompat::Clang19),
            ("arm-none-eabi-clang-19", ClangCompat::Clang19),
            ("armv7a-linux-gnueabihf-clang-19", ClangCompat::Clang19),
            ("armv7a-linux-gnueabihf-clang++-19", ClangCompat::Clang19),
            ("aarch64-apple-darwin24-clang++-19", ClangCompat::Clang19),
            ("aarch64-apple-darwin24-clang-c++-19", ClangCompat::Clang19),
            ("x86_64-linux-gnu-clang-g++-19", ClangCompat::Clang19),
            ("x86_64-linux-gnu-clang-cpp-19", ClangCompat::Clang19),
            ("x86_64--linux-gnu-clang-19", ClangCompat::Clang19),
            ("/usr/bin/x86_64-linux-gnu-clang++-19", ClangCompat::Clang19),
            ("/opt/llvm-19/bin/aarch64-apple-darwin24-clang-g++-19.exe", ClangCompat::Clang19),
            ("clang-22", ClangCompat::Clang22),
            ("clang++-22", ClangCompat::Clang22),
            ("clang-c++-22", ClangCompat::Clang22),
            ("clang-g++-22", ClangCompat::Clang22),
            ("/usr/lib/llvm-22/bin/clang-cpp-22", ClangCompat::Clang22),
            ("x86_64-linux-gnu-clang++-22", ClangCompat::Clang22),
            ("aarch64-unknown-linux-gnu-clang-g++-22.exe", ClangCompat::Clang22),
        ] {
            assert_eq!(clang_compat_from_program_name(argv0), Some(want), "{argv0}");
            let a = p(argv0, &["t.cpp"]);
            assert_eq!(a.errors, [], "{argv0}");
            assert_eq!(a.predef.clang_compat, want, "{argv0}");
            assert_eq!(a.predef.clang_compat_source, ClangCompatSource::ProgramName, "{argv0}");
        }
        // Unversioned, non-clang, malformed triple, non-major, and unsupported majors stay 22 silently.
        for argv0 in [
            "clang",
            "clang++",
            "clang-cpp",
            "clang-c++",
            "clang-g++",
            "x86_64-linux-gnu-clang",
            "x86_64-linux-gnu-clang++",
            "x86_64-linux-gnu-clang-c++",
            "x86_64-linux-gnu-clang-g++",
            "kiln",
            "kiln++",
            "kiln++-0.1",
            "kiln++-19",
            "c++-14",
            "x86_64-linux-gnu-g++-19",
            "x86_64-linux-gnu-gcc-19",
            "foo-19",
            "myclang-19",
            "-clang-19",
            "--clang-19",
            "x86_64--clang-19",
            "foo+bar-clang-19",
            "clang-18",
            "clang-20",
            "clang++-20",
            "clang-cpp-21",
            "clang-c++-18",
            "clang-g++-20",
            "x86_64-linux-gnu-clang++-18",
            "aarch64-apple-darwin24-clang++-20",
            "clang++-99",
            "clang-19.1",
            "x86_64-linux-gnu-clang++-19.1",
            "clang-+19",
            "clang-19-19",
            "clang-scan-deps-19",
            "vendor-clang-c++-tot-19",
        ] {
            assert_eq!(clang_compat_from_program_name(argv0), None, "{argv0}");
            let a = p(argv0, &["t.cpp"]);
            assert_eq!(a.errors, [], "{argv0}");
            assert_eq!(a.predef.clang_compat, ClangCompat::Clang22, "{argv0}");
            assert_eq!(a.predef.clang_compat_source, ClangCompatSource::Default, "{argv0}");
        }
        // clang-cl-19 is refused as clang-cl mode and does not infer compat 19.
        assert_eq!(clang_compat_from_program_name("clang-cl-19"), None);
        let clang_cl = p("clang-cl-19", &["t.cpp"]);
        assert_eq!(clang_cl.predef.clang_compat, ClangCompat::Clang22);
        assert_eq!(clang_cl.predef.clang_compat_source, ClangCompatSource::Default);
    }

    #[test]
    fn clang_compat_explicit_flag_and_fallback_precedence() {
        let p = |argv0: &str, args: &[&str]| {
            Args::parse_as(argv0, &args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
        };
        // Explicit flag always wins regardless of position (including target-prefixed & other suffixes).
        for argv0 in [
            "/usr/bin/clang++-19",
            "x86_64-linux-gnu-clang++-19",
            "clang-c++-19",
            "aarch64-apple-darwin24-clang-g++-19.exe",
        ] {
            for args in [
                &["-fclang-compat=22", "t.cpp"][..],
                &["t.cpp", "-fclang-compat=22"][..],
                &["-O2", "-fclang-compat=22", "-Wall", "t.cpp"][..],
                &["-Xclang", "-fclang-compat=22", "t.cpp"][..],
            ] {
                let a = p(argv0, args);
                assert_eq!(a.errors, [], "{argv0} {args:?}");
                assert_eq!(a.predef.clang_compat, ClangCompat::Clang22, "{argv0} {args:?}");
                assert_eq!(
                    a.predef.clang_compat_source,
                    ClangCompatSource::Flag,
                    "{argv0} {args:?}"
                );
            }
        }
        let a = p("x86_64-linux-gnu-clang++-22", &["t.cpp", "-fclang-compat=19"]);
        assert_eq!(a.errors, []);
        assert_eq!(a.predef.clang_compat, ClangCompat::Clang19);
        assert_eq!(a.predef.clang_compat_source, ClangCompatSource::Flag);
        // Compat-19 driver checks observe inferred compat 19, and explicit 22 overrides them.
        for argv0 in ["clang++-19", "x86_64-linux-gnu-clang++-19", "clang-c++-19"] {
            let c19 = p(argv0, &["-fsanitize-merge=undefined", "t.cpp"]);
            assert!(
                c19.errors.iter().any(
                    |e| matches!(e, ArgError::Unknown(s) if s == "-fsanitize-merge=undefined")
                ),
                "{argv0}"
            );
            let c22 = p(argv0, &["-fsanitize-merge=undefined", "-fclang-compat=22", "t.cpp"]);
            assert_eq!(c22.errors, [], "{argv0}");
        }
        // Fallback compat (from clang-scan-deps-NN): applies to unversioned compilers,
        // does not override versioned clang compilers or explicit -fclang-compat=.
        let pf = |argv0: &str, args: &[&str], fb: Option<ClangCompat>| {
            Args::parse_as_with_fallback_compat(
                argv0,
                &args.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>(),
                false,
                fb,
            )
        };
        for argv0 in ["clang", "clang++", "c++", "cc", "kiln", "kiln++", "x86_64-linux-gnu-clang++"]
        {
            let a = pf(argv0, &["t.cpp"], Some(ClangCompat::Clang19));
            assert_eq!(a.predef.clang_compat, ClangCompat::Clang19, "{argv0}");
            assert_eq!(a.predef.clang_compat_source, ClangCompatSource::ProgramName, "{argv0}");
        }
        // Versioned clang compiler wins over scanner fallback.
        for argv0 in ["clang++-22", "x86_64-linux-gnu-clang++-22", "clang-c++-22", "clang-g++-22"] {
            let a = pf(argv0, &["t.cpp"], Some(ClangCompat::Clang19));
            assert_eq!(a.predef.clang_compat, ClangCompat::Clang22, "{argv0}");
            assert_eq!(a.predef.clang_compat_source, ClangCompatSource::ProgramName, "{argv0}");
        }
        // Unsupported major on versioned clang compiler stays default 22 rather than taking scanner 19.
        let unsupported = pf("clang++-20", &["t.cpp"], Some(ClangCompat::Clang19));
        assert_eq!(unsupported.predef.clang_compat, ClangCompat::Clang22);
        assert_eq!(unsupported.predef.clang_compat_source, ClangCompatSource::Default);
        // Explicit flag wins over scanner fallback.
        let explicit = pf("clang++", &["-fclang-compat=22", "t.cpp"], Some(ClangCompat::Clang19));
        assert_eq!(explicit.predef.clang_compat, ClangCompat::Clang22);
        assert_eq!(explicit.predef.clang_compat_source, ClangCompatSource::Flag);
        // Fallback compat 19 runs before compat-19 driver checks.
        let scan19 =
            pf("clang++", &["-fsanitize-merge=undefined", "t.cpp"], Some(ClangCompat::Clang19));
        assert!(
            scan19
                .errors
                .iter()
                .any(|e| matches!(e, ArgError::Unknown(s) if s == "-fsanitize-merge=undefined"))
        );
    }

    /// WP-2121: `-working-directory <dir>` / `=<dir>` (clang's driver
    /// option); unset, nothing is joined (the executable is unchanged).
    #[test]
    fn working_directory_option() {
        use kiln_source::WorkDir;
        let a = parse("t.cpp");
        assert_eq!((a.working_directory, a.work_dir), (None, WorkDir::process()));
        for cl in ["-working-directory /w t.cpp", "-working-directory=/w t.cpp"] {
            let a = parse(cl);
            assert_eq!(a.errors, [], "{cl}");
            assert_eq!(a.working_directory.as_deref(), Some("/w"));
            assert_eq!(a.work_dir.dir(), Some(std::path::Path::new("/w")));
            assert_eq!(a.sanitize.work_dir, a.work_dir);
            assert_eq!(a.fs_path("inc/h.h"), std::path::Path::new("/w/inc/h.h"));
            assert_eq!(a.fs_path("/abs.h"), std::path::Path::new("/abs.h"));
        }
        // Resolved against a library entry's directory, relative or not.
        let mut a = parse("-working-directory=sub t.cpp");
        a.resolve_work_dir(&WorkDir::at(std::path::Path::new("/base")).unwrap());
        assert_eq!(a.work_dir.dir(), Some(std::path::Path::new("/base/sub")));
        assert!(!parse("-working-directory").errors.is_empty());
    }

    #[test]
    fn joined_and_separate() {
        let a = parse(
            "-E -Ia -I b -isystem c -isystemd -iquote e -idirafter f -DX=1 -D Y -UZ -o out t.cpp",
        );
        assert_eq!(a.action, Action::Preprocess);
        assert_eq!(
            a.dirs,
            [
                (DirGroup::Angled, "a".into()),
                (DirGroup::Angled, "b".into()),
                (DirGroup::System, "c".into()),
                (DirGroup::System, "d".into()),
                (DirGroup::Quoted, "e".into()),
                (DirGroup::After, "f".into()),
            ]
        );
        assert_eq!(
            a.macros,
            [
                CmdMacro::Define("X=1".into()),
                CmdMacro::Define("Y".into()),
                CmdMacro::Undef("Z".into())
            ]
        );
        assert_eq!(a.output.as_deref(), Some("out"));
        assert_eq!(
            a.inputs,
            [Input {
                path: "t.cpp".into(),
                lang: None,
                header: false,
                asm: None,
                header_unit: None,
                source_type: None
            }]
        );
        assert_eq!(a.errors, []);
    }

    #[test]
    fn equals_forms_and_x() {
        let a = parse(
            "--sysroot=/s -resource-dir r -std=c++26 --target=x86_64-linux-gnu -x c a.h -x none b.h -stdlib=libc++",
        );
        assert_eq!(a.sysroot.as_deref(), Some("/s"));
        assert_eq!(a.resource_dir.as_deref(), Some("r"));
        assert_eq!(a.std.as_deref(), Some("c++26"));
        assert_eq!(a.target.as_deref(), Some("x86_64-linux-gnu"));
        assert_eq!(a.stdlib, Some(StdLib::LibCxx));
        assert_eq!(a.inputs[0].lang, Some(Lang::C));
        assert_eq!(a.inputs[1].lang, None);
        assert!(a.errors.is_empty(), "{:?}", a.errors);
    }

    /// WP-525: clang's joined-only GCC installation options.
    #[test]
    fn gcc_toolchain_options() {
        let a = parse("--gcc-toolchain=/opt/gcc --gcc-install-dir=/g/lib/gcc/t/16 t.cpp");
        assert_eq!(a.gcc_toolchain.as_deref(), Some("/opt/gcc"));
        assert_eq!(a.gcc_install_dir.as_deref(), Some("/g/lib/gcc/t/16"));
        assert_eq!(a.errors, []);
        let a = parse("--gcc-toolchain /opt/gcc t.cpp");
        assert_eq!(a.errors, [ArgError::Unknown("--gcc-toolchain".into())]);
    }

    /// WP-1016: kiln's joined-only `--llvm-dir=`; the last one wins.
    #[test]
    fn llvm_dir_option() {
        let a = parse("--llvm-dir=/a --llvm-dir=/opt/llvm-22 t.cpp");
        assert_eq!((a.llvm_dir.as_deref(), a.errors.as_slice()), (Some("/opt/llvm-22"), &[][..]));
        let a = parse("--llvm-dir /opt/llvm-22 t.cpp");
        assert_eq!(a.errors, [ArgError::Unknown("--llvm-dir".into())]);
    }

    #[test]
    fn experimental_library() {
        assert!(!parse("t.cpp").experimental_library);
        let a = parse("-fexperimental-library t.cpp");
        assert!(a.experimental_library);
        assert_eq!(a.errors, []);
        assert!(
            !parse("-fexperimental-library -fno-experimental-library t.cpp").experimental_library
        );
    }

    #[test]
    fn errors() {
        let a = parse("-E -fbogus -x pascal -stdlib=libfoo -o");
        assert_eq!(
            a.errors,
            [
                ArgError::Unknown("-fbogus".into()),
                ArgError::InvalidValue("-x".into(), "pascal".into()),
                ArgError::InvalidStdlib("-stdlib=libfoo".into()),
                ArgError::MissingValue("-o".into()),
            ]
        );
    }

    #[test]
    fn diag_and_predef_flags() {
        let a = parse(
            "-Wall -Werror -w -ferror-limit=3 -fno-caret-diagnostics -O2 -fno-rtti -fPIC -pthread",
        );
        assert_eq!(
            a.diag_args,
            ["-Wall", "-Werror", "-w", "-ferror-limit=3", "-fno-caret-diagnostics"]
        );
        assert_eq!(a.predef.opt, OptLevel::Speed);
        assert_eq!(a.predef.rtti, Some(false));
        assert_eq!(a.predef.pic, Some(PicModel::Pic(2)));
        assert!(a.predef.pthread);
        assert_eq!(a.errors, []);
    }

    #[test]
    fn aligned_new_flags() {
        let p = |s| {
            let a = parse(s);
            (a.predef.aligned_allocation, a.predef.new_alignment, a.errors)
        };
        assert_eq!(p("a.cpp"), (None, None, vec![]));
        assert_eq!(p("-faligned-new=32 a.cpp"), (Some(true), Some(32), vec![]));
        // GCC: 0 turns aligned new off, 1 keeps the default threshold.
        assert_eq!(p("-faligned-new=0 a.cpp").0, Some(false));
        assert_eq!(p("-faligned-new=1 a.cpp"), (Some(true), None, vec![]));
        assert_eq!(p("-fnew-alignment=8 -fnew-alignment=0 a.cpp").1, None);
        assert_eq!(p("-faligned-new -fno-aligned-allocation a.cpp").0, Some(false));
        assert_eq!(
            p("-fnew-alignment=12 a.cpp").2,
            [ArgError::InvalidAlignment("-fnew-alignment=12".into(), "12".into())]
        );
        let a = parse("-fcheck-new a.cpp");
        assert!(a.check_new && !parse("-fcheck-new -fno-check-new a.cpp").check_new);
    }

    #[test]
    fn outline_atomics_last_wins() {
        assert_eq!(parse("a.cpp").outline_atomics, None);
        assert_eq!(parse("-mno-outline-atomics a.cpp").outline_atomics, Some(false));
        let a = parse("-mno-outline-atomics -moutline-atomics a.cpp");
        assert_eq!((a.outline_atomics, a.errors), (Some(true), vec![]));
    }

    #[test]
    fn strict_aliasing_last_wins() {
        assert_eq!(parse("a.cpp").strict_aliasing, None);
        let a = parse("-fstrict-aliasing -fno-strict-aliasing a.cpp");
        assert_eq!((a.strict_aliasing, a.errors), (Some(false), vec![]));
        assert_eq!(
            parse("-fno-strict-aliasing -fstrict-aliasing a.cpp").strict_aliasing,
            Some(true)
        );
    }

    #[test]
    fn contract_evaluation_semantic() {
        use kiln_ast::stmt::ContractSemantic as S;
        assert_eq!(parse("a.cpp").contract_semantic, None);
        for (v, k) in [
            ("ignore", S::Ignore),
            ("observe", S::Observe),
            ("enforce", S::Enforce),
            ("quick_enforce", S::QuickEnforce),
        ] {
            let a = parse(&format!("-fcontract-evaluation-semantic={v} a.cpp"));
            assert_eq!((a.contract_semantic, a.errors), (Some(k), vec![]));
        }
        assert_eq!(
            parse("-fcontract-evaluation-semantic=assume a.cpp").errors,
            [ArgError::UnsupportedValue("-fcontract-evaluation-semantic=".into(), "assume".into())]
        );
    }

    /// WP-1463: `-f[no-]contracts` (last wins; on by default exactly at
    /// C++26, C++ only) and GCC 16.1's other contract options: the values
    /// naming kiln's behaviour are accepted, the rest are diagnosed.
    #[test]
    fn contracts_flags() {
        use crate::toolchain::LangStd;
        use kiln_ast::stmt::{ClientCheck, ContractChecks};
        let (c23, c26, c11) = (
            LangStd::parse("c++23").unwrap(),
            LangStd::parse("c++26").unwrap(),
            LangStd::parse("c11").unwrap(),
        );
        let a = parse("a.cpp");
        assert!(!a.predef.contracts_for(&c23) && a.predef.contracts_for(&c26));
        assert!(!a.predef.contracts_flag);
        let a = parse("-fcontracts a.cpp");
        assert!(a.predef.contracts_for(&c23) && !a.predef.contracts_for(&c11));
        assert!(a.predef.contracts_flag && a.errors.is_empty());
        let a = parse("-fcontracts -fno-contracts a.cpp");
        assert!(!a.predef.contracts_for(&c26) && a.predef.contracts_flag);
        assert_eq!(parse("a.cpp").contract_checks, ContractChecks::default());
        for (ok, client, definition) in [
            ("-fcontracts-client-check=none", ClientCheck::None, true),
            ("-fcontracts-client-check=pre", ClientCheck::Pre, true),
            ("-fcontracts-client-check=all", ClientCheck::All, true),
            ("-fcontracts-client-check=all -fcontracts-client-check=none", ClientCheck::None, true),
            ("-fcontracts-definition-check=off", ClientCheck::None, false),
            (
                "-fcontracts-definition-check=off -fcontracts-definition-check=on",
                ClientCheck::None,
                true,
            ),
        ] {
            let a = parse(&format!("{ok} a.cpp"));
            assert_eq!(
                (a.contract_checks, a.errors),
                (ContractChecks { client, definition }, vec![]),
                "{ok}"
            );
        }
        assert_eq!(
            parse("-fcontracts-definition-check=no a.cpp").errors,
            [ArgError::UnsupportedValue("-fcontracts-definition-check=".into(), "no".into())]
        );
        for no in [
            "-fcontract-checks-outlined",
            "-fno-contract-checks-outlined",
            "-fcontract-disable-optimized-checks",
            "-fcontracts-conservative-ipa",
        ] {
            assert_eq!(
                parse(&format!("{no} a.cpp")).errors,
                [ArgError::UnsupportedByKiln(no.into())],
                "{no}"
            );
        }
        assert_eq!(
            parse("-fcontracts-client-check=some a.cpp").errors,
            [ArgError::UnsupportedValue("-fcontracts-client-check=".into(), "some".into())]
        );
    }

    /// WP-1453 (spec/driver.md "Link options"): the link-mode options
    /// and `-z`/`-u`/`-T` are link options in command-line order, with
    /// clang's compile-only kind; the longer options sharing a prefix
    /// are not.
    #[test]
    fn link_mode_options() {
        use LinkOptKind as K;
        let a = parse(
            "-nodefaultlibs -nostdlib++ a.o -nostartfiles -nolibc -static-pie -static-libgcc \
             -static-libstdc++ -shared-libgcc -r -z now -ufoo -u bar -Tx.ld -T y.ld b.o",
        );
        assert_eq!(a.errors, []);
        let link: Vec<_> = a.link.iter().map(|l| (l.pos, l.arg.as_str(), l.kind)).collect();
        assert_eq!(
            link,
            [
                (0, "-nodefaultlibs", K::Silent),
                (0, "-nostdlib++", K::Silent),
                (1, "-nostartfiles", K::Option),
                (1, "-nolibc", K::Option),
                (1, "-static-pie", K::Option),
                (1, "-static-libgcc", K::Option),
                (1, "-static-libstdc++", K::Option),
                (1, "-shared-libgcc", K::Option),
                (1, "-r", K::Input),
                (1, "now", K::Z),
                (1, "foo", K::Undefined),
                (1, "bar", K::Undefined),
                (1, "x.ld", K::Script),
                (1, "y.ld", K::Script),
            ]
        );
        assert!(K::Z.is_input() && K::Input.is_input() && !K::Undefined.is_input());
        assert_eq!(parse("a.o -z").errors, [ArgError::MissingValue("-z".into())]);
        assert_eq!(parse("a.o -u").errors, [ArgError::MissingValue("-u".into())]);
        assert_eq!(parse("a.o -T").errors, [ArgError::MissingValue("-T".into())]);
        // clang: `-z` is separate only; `-undef`, `-Ttext` are other options.
        for o in ["-znow", "-undef", "-Ttext=0", "-Tbss", "-Tdata", "-symbolic"] {
            assert_eq!(parse(&format!("{o} a.o")).errors, [ArgError::Unknown(o.into())]);
        }
    }

    #[test]
    fn build_system_flags_accepted() {
        // a downstream clang toolchain and a downstream generator compile.
        let a = parse("-m64 -pipe -fpermissive -fconstexpr-ops-limit=2000000000 a.cpp");
        assert_eq!(a.errors, []);
        assert!(a.permissive);
        assert_eq!(a.constexpr.steps, Some(2_000_000_000));
        assert_eq!(parse("-m32 a.cpp").errors, [ArgError::Unknown("-m32".into())]);
        // WP-1419: the last `-mcmodel=` is checked against the target
        // later (`features::resolve`).
        let a = parse("-mcmodel=medium -mcmodel=large a.cpp");
        assert_eq!((a.codegen.mcmodel.as_deref(), a.errors), (Some("large"), vec![]));
        let a = parse("-mcmodel=huge a.cpp");
        assert_eq!((a.codegen.code_model(false), a.errors), (None, vec![]));
        let a = parse("-B/opt/llvm/bin -B /x -fuse-ld=lld a.o");
        assert_eq!(a.errors, []);
        let link: Vec<_> = a.link.iter().map(|l| (l.arg.as_str(), l.kind)).collect();
        assert_eq!(
            link,
            [
                ("-B/opt/llvm/bin", LinkOptKind::Silent),
                ("-B/x", LinkOptKind::Silent),
                ("-fuse-ld=lld", LinkOptKind::Option)
            ]
        );
        let a = parse("-Xlinker --push-state -Xlinker --whole-archive a.o");
        assert_eq!(a.errors, []);
        let link: Vec<_> = a.link.iter().map(|l| (l.arg.as_str(), l.kind)).collect();
        assert_eq!(
            link,
            [("--push-state", LinkOptKind::Xlinker), ("--whole-archive", LinkOptKind::Xlinker)]
        );
        assert_eq!(parse("a.o -Xlinker").errors, [ArgError::MissingValue("-Xlinker".into())]);
        // WP-1288: `-rpath <dir>` and the assembler options.
        let a = parse("-rpath /opt/x -Wa,--noexecstack,-I,/inc -Xassembler -mbig-obj a.c");
        assert_eq!(a.errors, []);
        assert_eq!(a.inputs.len(), 1);
        let link: Vec<_> = a.link.iter().map(|l| (l.arg.as_str(), l.kind)).collect();
        assert_eq!(link, [("/opt/x", LinkOptKind::Rpath)]);
        assert_eq!(a.asm[0].values, ["--noexecstack", "-I", "/inc"]);
        assert_eq!(a.asm[1].arg, "-Xassembler -mbig-obj");
        let u = |o: &str, v: &str| ArgError::UnsupportedValue(o.into(), v.into());
        assert_eq!(a.asm_check().0, [u("-Xassembler", "-mbig-obj")]);
        assert_eq!(parse("a.c -rpath").errors, [ArgError::MissingValue("-rpath".into())]);
        let a = parse("-Wa,--compress-debug-sections=zstd a.c");
        assert_eq!(a.debug.compress, Some(crate::debug_flags::DebugCompression::Zstd));
        let a = parse("-gz=none -Wa,--compress-debug-sections a.c");
        assert_eq!(a.debug.compress, Some(crate::debug_flags::DebugCompression::None));
        let a = parse("-Wa,--compress-debug-sections=lz4,foo,-gdwarf-5,-march=armv8-a a.c");
        assert_eq!(
            a.asm_check().0,
            [
                ArgError::InvalidFlagValue("--compress-debug-sections=lz4".into(), "lz4".into()),
                u("-Wa,", "foo")
            ]
        );
        let a = parse("-fno-inline a.cpp");
        assert!(a.predef.no_inline);
        assert!(!parse("-fno-inline -finline a.cpp").predef.no_inline);
        assert_eq!(parse("-fgnu89-inline a.c").predef.gnu89_inline, Some(true));
        assert_eq!(parse("-fgnu89-inline -fno-gnu89-inline a.c").predef.gnu89_inline, None);
    }

    #[test]
    fn implicit_includes() {
        let a = parse("-include a.h -includeb.h -isystem /s t.cpp");
        assert_eq!(a.errors, []);
        assert_eq!(a.includes, ["a.h", "b.h"]);
        assert_eq!(parse("t.cpp -include").errors, [ArgError::MissingValue("-include".into())]);
    }

    /// WP-1037: the driver's own `-include`s are probed for a PCH, an
    /// `-Xclang -include` is not; an `-include-pch` after the first probed
    /// `-include`, or through `-Xclang`, overrides the probed PCH.
    #[test]
    fn probed_includes() {
        let a = parse("-Xclang -include -Xclang x.h -include a.h -includeb.h t.cpp");
        assert_eq!(a.includes, ["x.h", "a.h", "b.h"]);
        assert_eq!(a.pch.probed, [(1, "-include "), (2, "-include ")]);
        assert_eq!(a.pch.include_order, IncludePchOrder::BeforeProbe);
        assert_eq!(
            parse("-include-pch p.pch -include a.h t.cpp").pch.include_order,
            IncludePchOrder::BeforeProbe
        );
        assert_eq!(
            parse("-include a.h -include-pch p.pch t.cpp").pch.include_order,
            IncludePchOrder::OverridesProbe
        );
        let a = parse("-Xclang -include-pch -Xclang p.pch -include a.h t.cpp");
        assert_eq!(a.pch.include_order, IncludePchOrder::OverridesProbe);
        // The last `-include-pch` decides.
        let a = parse("-include a.h -include-pch p.pch -include-pch q.pch t.cpp");
        assert_eq!(a.pch.include_order, IncludePchOrder::OverridesProbe);
        assert_eq!(parse("t.cpp -include").pch.probed, []);
    }

    /// WP-1153: an `-Xclang -include-pch` wins over every driver
    /// `-include-pch`, before or after it (clang appends the `-Xclang`
    /// options to the frontend's command line); among `-Xclang` ones, and
    /// among driver ones, the last wins.
    #[test]
    fn xclang_include_pch_wins() {
        let pch = |s: &str| parse(s).pch;
        let a = pch("-Xclang -include-pch -Xclang x.pch -include-pch d.pch t.cpp");
        assert_eq!(a.include.as_deref(), Some("x.pch"));
        assert_eq!(a.include_order, IncludePchOrder::OverridesProbe);
        let a = pch("-include-pch d.pch -Xclang -include-pch -Xclang x.pch t.cpp");
        assert_eq!(a.include.as_deref(), Some("x.pch"));
        let a = pch("-Xclang -include-pch -Xclang x.pch -include-pch d.pch -Xclang -include-pch \
                     -Xclang y.pch -include-pch e.pch t.cpp");
        assert_eq!(a.include.as_deref(), Some("y.pch"));
        let a = pch("-Xclang -include-pch -Xclang x.pch -include a.h -include-pch d.pch t.cpp");
        assert_eq!(a.include.as_deref(), Some("x.pch"));
        assert_eq!(a.include_order, IncludePchOrder::OverridesProbe);
        assert_eq!(
            pch("-include-pch d.pch -include-pch e.pch t.cpp").include.as_deref(),
            Some("e.pch")
        );
    }

    /// WP-1153: `--include <h>`, `--include<h>` and `--include=<h>` are
    /// clang's `-include` (probed for a PCH, rendered as written); the
    /// longer `--include-*` options are not, and `--include-pch p` is
    /// `--include` with the value `-pch`.
    #[test]
    fn double_dash_include() {
        let a = parse(
            "--include a.h --includeb.h --include=c.h --include= -Xclang --include \
                       -Xclang d.h t.cpp",
        );
        assert_eq!(a.errors, []);
        assert_eq!(a.includes, ["a.h", "b.h", "c.h", "", "d.h"]);
        assert_eq!(
            a.pch.probed,
            [(0, "--include "), (1, "--include "), (2, "--include="), (3, "--include=")]
        );
        let names: Vec<&str> = a.inputs.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(names, ["t.cpp"]);
        let a = parse("--include-pch p.pch t.cpp");
        assert_eq!(
            (a.includes.as_slice(), a.pch.include.as_deref()),
            (&["-pch".to_owned()][..], None)
        );
        assert_eq!(a.inputs.len(), 2);
        assert_eq!(parse("t.cpp --include").errors, [ArgError::MissingValue("--include".into())]);
        for o in [
            "--include-directory=d",
            "--include-directory",
            "--include-directory-after=d",
            "--include-barrier",
        ] {
            let a = parse(&format!("{o} t.cpp"));
            assert_eq!(a.includes, [""; 0], "{o}");
            assert_eq!(a.errors, [ArgError::Unknown(o.into())], "{o}");
        }
        // WP-2822: the GCC `-iprefix` aliases are options of their own.
        for o in [
            "--include-prefix=p",
            "--include-with-prefix=p",
            "--include-with-prefix-after=p",
            "--include-with-prefix-before=p",
        ] {
            let a = parse(&format!("{o} t.cpp"));
            assert_eq!((a.includes.len(), a.errors.len()), (0, 0), "{o}");
        }
        // `Separate`-only: a joined value is `--include` with `-directoryd`.
        assert_eq!(parse("--include-directoryd t.cpp").includes, ["-directoryd"]);
    }

    #[test]
    fn prefix_maps() {
        let a = parse(
            "-ffile-prefix-map=/src/= -fmacro-prefix-map=/a=/b -fdebug-prefix-map=/c=/d a.cpp",
        );
        assert_eq!(a.errors, []);
        assert_eq!(
            a.macro_prefix_map,
            [("/src/".to_owned(), String::new()), ("/a".to_owned(), "/b".to_owned())]
        );
        assert_eq!(
            parse("-ffile-prefix-map=/src a.cpp").errors,
            [ArgError::InvalidValue("-ffile-prefix-map=".into(), "/src".into())]
        );
    }

    #[test]
    fn outline_expansions() {
        assert_eq!(parse("a.cpp").outline_expansions, None);
        let a = parse("-fkiln-outline-expansions=0 a.cpp");
        assert_eq!((a.outline_expansions, a.errors), (Some(0), vec![]));
        assert_eq!(
            parse("-fkiln-outline-expansions=x a.cpp").errors,
            [ArgError::InvalidInt("-fkiln-outline-expansions=x".into(), "x".into())]
        );
    }

    /// WP-1050: clang's module-cache pruning flags, `unsigned` values as
    /// `-cc1` reads them (an invalid one is clang's "invalid integral
    /// value").
    #[test]
    fn module_prune_flags() {
        let a = parse("a.cpp");
        assert_eq!((a.modules_prune_interval, a.modules_prune_after), (None, None));
        let a = parse("-fmodules-prune-interval=10 -fmodules-prune-after=0x10 a.cpp");
        assert_eq!(a.errors, []);
        assert_eq!((a.modules_prune_interval, a.modules_prune_after), (Some(10), Some(16)));
        let a = parse("-fmodules-prune-interval=5 -fmodules-prune-interval=0 a.cpp");
        assert_eq!(a.modules_prune_interval, Some(0));
        for (v, want) in [
            ("0", Some(0)),
            ("010", Some(8)),
            ("0o17", Some(15)),
            ("0b101", Some(5)),
            ("4294967295", Some(u32::MAX)),
            ("4294967296", None),
            ("-1", None),
            ("+5", None),
            ("08", None),
            ("0x", None),
            (" 5", None),
            ("", None),
            ("abc", None),
        ] {
            assert_eq!(parse_clang_unsigned(v), want, "{v:?}");
        }
        assert_eq!(
            parse("-fmodules-prune-after=-1 a.cpp").errors,
            [ArgError::InvalidInt("-fmodules-prune-after=-1".into(), "-1".into())]
        );
    }

    #[test]
    fn reflection_mangling() {
        use kiln_abi::ReflectionMangling as M;
        // The default is the gcc form (WP-909).
        assert_eq!(parse("a.cpp").reflection_mangling, M::Gcc);
        let a = parse("-fkiln-reflection-mangling=kiln a.cpp");
        assert_eq!((a.reflection_mangling, a.errors), (M::Kiln, vec![]));
        let a = parse("-fkiln-reflection-mangling=gcc a.cpp");
        assert_eq!((a.reflection_mangling, a.errors), (M::Gcc, vec![]));
        let a = parse("-fkiln-reflection-mangling=gcc -fkiln-reflection-mangling=kiln a.cpp");
        assert_eq!(a.reflection_mangling, M::Kiln);
        assert_eq!(
            parse("-fkiln-reflection-mangling=kiln-hashed a.cpp").reflection_mangling,
            M::KilnHashed
        );
        assert_eq!(
            parse("-fkiln-reflection-mangling=msvc a.cpp").errors,
            [ArgError::InvalidFlagValue("-fkiln-reflection-mangling=msvc".into(), "msvc".into())]
        );
    }

    #[test]
    fn crash_diagnostics() {
        use kiln_source::activity::Phase;
        let a = parse("a.cpp");
        assert_eq!(
            (a.no_crash_diagnostics, a.crash_diagnostics_dir, a.crash_for_testing),
            (false, None, None)
        );
        assert!(parse("-fno-crash-diagnostics a.cpp").no_crash_diagnostics);
        assert!(parse("-fcrash-diagnostics=off a.cpp").no_crash_diagnostics);
        assert!(!parse("-fno-crash-diagnostics -fcrash-diagnostics a.cpp").no_crash_diagnostics);
        assert!(
            !parse("-fcrash-diagnostics=off -fcrash-diagnostics=all a.cpp").no_crash_diagnostics
        );
        let a = parse("-fcrash-diagnostics-dir=/x/y a.cpp");
        assert_eq!((a.crash_diagnostics_dir.as_deref(), a.errors), (Some("/x/y"), vec![]));
        let a = parse("-fkiln-crash-for-testing=oven a.cpp");
        assert_eq!((a.crash_for_testing, a.errors), (Some(Phase::Oven), vec![]));
        assert_eq!(
            parse("-fkiln-crash-for-testing=lex a.cpp").crash_for_testing,
            Some(Phase::Preprocess)
        );
        assert_eq!(
            parse("-fkiln-crash-for-testing=link a.cpp").errors,
            [ArgError::InvalidFlagValue("-fkiln-crash-for-testing=link".into(), "link".into())]
        );
    }

    #[test]
    fn source_path_style() {
        assert_eq!(parse("a.cpp").source_path_style, SourcePathStyle::Clang);
        let a = parse("-fkiln-source-path-style=gcc a.cpp");
        assert_eq!((a.source_path_style, a.errors), (SourcePathStyle::Gcc, vec![]));
        let a = parse("-fkiln-source-path-style=gcc -fkiln-source-path-style=clang a.cpp");
        assert_eq!(a.source_path_style, SourcePathStyle::Clang);
        assert_eq!(
            parse("-fkiln-source-path-style=msvc a.cpp").errors,
            [ArgError::InvalidValue("-fkiln-source-path-style=".into(), "msvc".into())]
        );
    }

    #[test]
    fn frame_pointer_flags_last_win() {
        let a = parse("a.cpp");
        assert_eq!((a.omit_frame_pointer, a.omit_leaf_frame_pointer), (None, None));
        let a = parse("-fomit-frame-pointer -fno-omit-frame-pointer a.cpp");
        assert_eq!((a.omit_frame_pointer, a.errors), (Some(false), vec![]));
        let a = parse("-fno-omit-frame-pointer -fomit-frame-pointer a.cpp");
        assert_eq!(a.omit_frame_pointer, Some(true));
        let a = parse("-mno-omit-leaf-frame-pointer -momit-leaf-frame-pointer a.cpp");
        assert_eq!((a.omit_leaf_frame_pointer, a.errors), (Some(true), vec![]));
        let a = parse("-momit-leaf-frame-pointer -mno-omit-leaf-frame-pointer a.cpp");
        assert_eq!(a.omit_leaf_frame_pointer, Some(false));
    }

    #[test]
    fn visibility_flags_last_win() {
        use Visibility::{Default, Hidden, Protected};
        let v = |s| {
            let a = parse(s);
            (a.visibility, a.visibility_ms_compat, a.visibility_inlines_hidden, a.errors)
        };
        assert_eq!(v("a.cpp"), (None, false, false, vec![]));
        assert_eq!(v("-fvisibility=hidden a.cpp"), (Some(Hidden), false, false, vec![]));
        assert_eq!(v("-fvisibility=hidden -fvisibility=default a.cpp").0, Some(Default));
        assert_eq!(v("-fvisibility=internal a.cpp").0, Some(Hidden));
        assert_eq!(v("-fvisibility=protected a.cpp").0, Some(Protected));
        assert_eq!(v("-fvisibility=default -fvisibility-ms-compat a.cpp").0, Some(Hidden));
        assert!(v("-fvisibility-ms-compat a.cpp").1);
        assert!(!v("-fvisibility-ms-compat -fvisibility=hidden a.cpp").1);
        assert!(v("-fvisibility-inlines-hidden a.cpp").2);
        assert!(!v("-fvisibility-inlines-hidden -fno-visibility-inlines-hidden a.cpp").2);
        let bad = |s| parse(s).invalid_visibility;
        assert_eq!(bad("-fvisibility=bogus a.cpp").as_deref(), Some("-fvisibility=bogus"));
        assert_eq!(bad("-fvisibility=bogus -fvisibility=hidden a.cpp"), None);
        let si = |s| parse(s).semantic_interposition;
        assert_eq!(si("a.cpp"), None);
        assert_eq!(si("-fsemantic-interposition -fno-semantic-interposition a.cpp"), Some(false));
        let da = |s| parse(s).direct_access_external_data;
        assert_eq!(da("-fno-direct-access-external-data a.cpp"), Some(false));
    }

    #[test]
    fn complex_range_last_wins() {
        use ComplexRange::{Basic, Full, Improved, Promoted};
        let r = |s| parse(s).complex_range();
        assert_eq!(r("a.cpp"), Full);
        assert_eq!(r("-fcx-limited-range a.cpp"), Basic);
        assert_eq!(r("-fcx-limited-range -fno-cx-limited-range a.cpp"), Full);
        assert_eq!(r("-fcx-fortran-rules a.cpp"), Improved);
        assert_eq!(r("-fcx-fortran-rules -fno-cx-fortran-rules a.cpp"), Full);
        assert_eq!(r("-fcomplex-arithmetic=improved -fcx-limited-range a.cpp"), Basic);
        assert_eq!(r("-fcx-limited-range -fcomplex-arithmetic=full a.cpp"), Full);
        assert_eq!(r("-ffast-math a.cpp"), Basic);
        assert_eq!(r("-ffast-math -fno-cx-limited-range a.cpp"), Full);
        assert_eq!(r("-Ofast a.cpp"), Basic);
        assert_eq!(r("-ffp-model=aggressive a.cpp"), Basic);
        assert_eq!(r("-ffast-math -ffp-model=precise a.cpp"), Full);
        // clang 22: -fno-fast-math drops any range; clang 19 keeps it.
        assert_eq!(r("-fcx-limited-range -fno-fast-math a.cpp"), Full);
        assert_eq!(r("-Ofast -fno-fast-math a.cpp"), Full);
        assert_eq!(r("-fclang-compat=19 -fcx-limited-range -fno-fast-math a.cpp"), Basic);
        assert_eq!(r("-fclang-compat=19 -Ofast -fno-fast-math a.cpp"), Basic);
        assert_eq!(r("-fclang-compat=19 -ffp-model=fast a.cpp"), Basic);
        assert_eq!(r("-fclang-compat=19 -ffast-math -ffp-model=precise a.cpp"), Basic);
        assert_eq!(r("-ffp-model=fast -fcomplex-arithmetic=basic a.cpp"), Basic);
        // WP-1795: promoted complex arithmetic (clang 22's
        // -ffp-model=fast, and -fcomplex-arithmetic=promoted in both).
        assert_eq!(r("-ffp-model=fast a.cpp"), Promoted);
        assert_eq!(r("-fcomplex-arithmetic=promoted a.cpp"), Promoted);
        assert_eq!(r("-fclang-compat=19 -fcomplex-arithmetic=promoted a.cpp"), Promoted);
        assert_eq!(r("-Ofast -ffp-model=fast a.cpp"), Basic);
        let a = parse("-fcomplex-arithmetic=bogus a.cpp");
        let e = ArgError::UnsupportedValue("-fcomplex-arithmetic=".into(), "bogus".into());
        assert_eq!((a.complex_range(), a.errors), (Full, vec![e]));
        let e = |s| parse(s).errors;
        assert_eq!(e("-ffp-model=fast a.cpp"), vec![]);
        assert_eq!(e("-ffp-model=fast -fcx-limited-range a.cpp"), vec![]);
        assert_eq!(
            e("-fclang-compat=19 -ffp-model=aggressive a.cpp"),
            vec![ArgError::UnsupportedValue("-ffp-model=".into(), "aggressive".into())]
        );
    }

    #[test]
    fn lax_vector_conversions() {
        use LaxVectorConversions::{All, Integer, None};
        let l = |s: &str| parse(s).lax_vector_conversions;
        assert_eq!(l("a.cpp"), All);
        assert_eq!(l("-flax-vector-conversions a.cpp"), Integer);
        assert_eq!(l("-fno-lax-vector-conversions a.cpp"), None);
        assert_eq!(l("-flax-vector-conversions=none -flax-vector-conversions=all a.cpp"), All);
        assert_eq!(l("-flax-vector-conversions=integer a.cpp"), Integer);
        let a = parse("-flax-vector-conversions=bogus a.cpp");
        let e = ArgError::InvalidFlagValue("-flax-vector-conversions=bogus".into(), "bogus".into());
        assert_eq!((a.lax_vector_conversions, a.errors), (All, vec![e]));
    }

    #[test]
    fn deps_and_print() {
        let a = parse("-MD -MF d -MT t -MQ q -MP -P -C -dM -");
        assert_eq!(a.deps.side, Some(DepHeaders::All));
        assert_eq!(a.deps.file.as_deref(), Some("d"));
        assert_eq!(a.deps.targets, [("t".into(), false), ("q".into(), true)]);
        assert!(a.deps.phony && a.print.no_line_markers && a.print.comments && a.print.macros_only);
        assert_eq!(a.inputs[0].path, "-");
    }

    #[test]
    fn keep_comments_only_with_e() {
        assert!(parse("-E -C -CC x.cpp").errors.is_empty());
        let only_e = |f: &str| vec![ArgError::OnlyAllowedWith(f.to_owned(), "-E".to_owned())];
        assert_eq!(parse("-fsyntax-only -C x.cpp").errors, only_e("-C"));
        assert_eq!(parse("-c -CC x.cpp").errors, only_e("-CC"));
        assert_eq!(parse("-M -C x.cpp").errors, only_e("-C"));
    }

    #[test]
    fn lang_by_extension_and_mode() {
        use DriverMode::{Gcc, Gxx};
        let c = |p| Lang::of_input(p, Gcc);
        assert_eq!(c("a.c"), (Lang::C, None));
        assert_eq!(c("a.h"), (Lang::C, None));
        assert_eq!(c("a.i"), (Lang::C, None));
        assert_eq!(c("-"), (Lang::C, None));
        for p in ["a.cpp", "a.cc", "a.C", "a.H", "a.hpp", "a.ii", "a.cppm", "dir.c/a", "a"] {
            assert_eq!(c(p), (Lang::Cxx, None), "{p}");
        }
        let cxx = |p| Lang::of_input(p, Gxx);
        assert_eq!(cxx("a.c"), (Lang::Cxx, Some(("c", "c++"))));
        assert_eq!(cxx("d/a.h"), (Lang::Cxx, Some(("c-header", "c++-header"))));
        assert_eq!(cxx("a.i"), (Lang::Cxx, Some(("cpp-output", "c++-cpp-output"))));
        assert_eq!(cxx("-"), (Lang::Cxx, None));
        assert_eq!(cxx("a.cpp"), (Lang::Cxx, None));
    }

    #[test]
    fn mode_from_program_name() {
        use DriverMode::{Gcc, Gxx};
        for n in [
            "kiln++",
            "/usr/bin/kiln++",
            "kiln++.exe",
            "kiln++-0.1",
            "x/clang++-19",
            "c++",
            "clang-c++-19",
            "clang-g++-19",
            "clang-c++-19.exe",
            "clang-g++-22.exe",
            "x86_64-linux-gnu-clang++-19",
            "x86_64-pc-linux-gnu-clang++-19.exe",
            "aarch64-apple-darwin24-clang-c++-19",
            "x86_64-linux-gnu-clang-g++-19",
        ] {
            assert_eq!(DriverMode::from_program_name(n), Gxx, "{n}");
        }
        let gcc = [
            "kiln",
            "/a/b/kiln",
            "kiln.exe",
            "kiln-0.1",
            "clang-19",
            "",
            "kiln++/kiln",
            "aarch64-unknown-linux-gnu-clang-19",
            "arm-none-eabi-clang-19",
            "armv7a-linux-gnueabihf-clang-19",
            "x86_64-linux-gnu-clang-cpp-19",
        ];
        for n in gcc.into_iter().chain(["kiln-cpp", "clang-cpp-19", "cpp"]) {
            assert_eq!(DriverMode::from_program_name(n), Gcc, "{n}");
        }
        assert_eq!(program_basename("/usr/bin/kiln++"), "kiln++");
        assert_eq!(program_basename(""), "kiln");
    }

    #[test]
    fn driver_mode_flag_last_wins() {
        let p = |a: &[&str]| {
            Args::parse_as("kiln", &a.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>())
        };
        let a = p(&["a.c"]);
        assert_eq!((a.program.as_str(), a.mode), ("kiln", DriverMode::Gcc));
        let a = p(&["--driver-mode=g++", "a.c"]);
        assert_eq!((a.program.as_str(), a.mode), ("kiln", DriverMode::Gxx));
        let a = p(&["--driver-mode=g++", "a.c", "--driver-mode=gcc"]);
        assert_eq!((a.mode, a.errors), (DriverMode::Gcc, vec![]));
        let a = p(&["--driver-mode=cl", "a.c"]);
        assert_eq!(a.errors, [ArgError::ClangClMode { explicit: true }]);
        assert_eq!(parse("a.c").mode, DriverMode::Gxx);
    }

    /// `-x` beats the mode and the extension; `-x none` gives them back.
    #[test]
    fn x_precedence() {
        let a = parse("-x c a.cpp b.c -x none c.c -x c++ d.c");
        let langs: Vec<Lang> = a.inputs.iter().map(|i| a.input_lang(i)).collect();
        assert_eq!(langs, [Lang::C, Lang::C, Lang::Cxx, Lang::Cxx]);
        let refs: Vec<&Input> = a.inputs.iter().collect();
        let promoted: Vec<&str> =
            a.promoted_inputs(&refs).iter().map(|(i, _)| i.path.as_str()).collect();
        assert_eq!(promoted, ["c.c"]);
        let mut g = a.clone();
        g.mode = DriverMode::Gcc;
        let langs: Vec<Lang> = g.inputs.iter().map(|i| g.input_lang(i)).collect();
        assert_eq!(langs, [Lang::C, Lang::C, Lang::C, Lang::Cxx]);
        assert_eq!(g.promoted_inputs(&refs), []);
    }

    /// spec/driver.md "-verify": clang `ParseDiagnosticArgs` semantics:
    /// bare `-verify` adds `expected`, `-verify=` values are comma-split,
    /// all prefixes are sorted and deduplicated; `-Xclang` forwards the
    /// next argument to the same parser.
    #[test]
    fn verify_prefixes() {
        use kiln_diag::verify::VerifyLevel;
        assert_eq!(parse("-fsyntax-only t.cpp").verify, None);
        let a = parse("-fsyntax-only -verify t.cpp");
        assert_eq!(a.verify.as_ref().map(|v| v.prefixes.clone()), Some(vec!["expected".into()]));
        let a = parse("-Xclang -verify=foo,bar -Xclang -verify=foo -verify t.cpp");
        let v = a.verify.unwrap();
        assert_eq!(v.prefixes, ["bar", "expected", "foo"]);
        assert_eq!(v.ignore_unexpected, [false; 4]);
        assert_eq!(a.errors, []);
        let v = parse("-verify -verify-ignore-unexpected t.cpp").verify.unwrap();
        assert_eq!(v.ignore_unexpected, [true; 4]);
        let v =
            parse("-verify -Xclang -verify-ignore-unexpected=note,warning t.cpp").verify.unwrap();
        let mut want = [false; 4];
        want[VerifyLevel::Note as usize] = true;
        want[VerifyLevel::Warning as usize] = true;
        assert_eq!(v.ignore_unexpected, want);
    }

    /// spec/driver.md "-verify": an invalid prefix is an error and turns
    /// verify off; invalid ignore levels are reported after the prefixes;
    /// a trailing `-Xclang` is a missing value.
    #[test]
    fn verify_errors() {
        let a = parse("-verify=9x,ok,a.b -verify-ignore-unexpected=bogus,note t.cpp");
        assert_eq!(a.verify, None);
        assert_eq!(
            a.errors,
            [
                ArgError::InvalidVerifyPrefix("9x".into()),
                ArgError::InvalidVerifyPrefix("a.b".into()),
                ArgError::InvalidFlagValue("-verify-ignore-unexpected=".into(), "bogus".into()),
            ]
        );
        let a = parse("-verify= t.cpp");
        assert_eq!(a.errors, [ArgError::InvalidVerifyPrefix(String::new())]);
        let a = parse("t.cpp -Xclang");
        assert_eq!(a.errors, [ArgError::MissingValue("-Xclang".into())]);
        let a = parse("-verify=a-b_c1 t.cpp");
        assert_eq!(a.verify.unwrap().prefixes, ["a-b_c1"]);
    }

    /// WP-1023: the longest option wins (spec/driver.md "Precompiled
    /// headers"): one test per prefix collision in the option tables.
    #[test]
    fn longest_option_wins() {
        let a = parse("-include-pch p.pch t.cpp");
        assert_eq!(a.pch.include.as_deref(), Some("p.pch"));
        assert!(a.includes.is_empty() && a.errors.is_empty());
        // `-include-pch` is separate-only: joined, it is `-include`.
        let a = parse("-include-pchfoo t.cpp");
        assert_eq!(a.includes, ["-pchfoo"]);
        assert_eq!(a.pch.include, None);
        let a = parse("-include h.h -includeg.h t.cpp");
        assert_eq!(a.includes, ["h.h", "g.h"]);
        let a = parse("-include-pch");
        assert_eq!(a.errors, [ArgError::MissingValue("-include-pch".into())]);
        // The last `-include-pch` wins, as in clang.
        let a = parse("-include-pch a.pch -include-pch b.pch t.cpp");
        assert_eq!(a.pch.include.as_deref(), Some("b.pch"));
        let a = parse("-isystem d -isystemd2 -Isystem t.cpp");
        assert_eq!(
            a.dirs,
            [
                (DirGroup::System, "d".to_owned()),
                (DirGroup::System, "d2".to_owned()),
                (DirGroup::Angled, "system".to_owned()),
            ]
        );
        let a = parse("-cxx-isystem d t.cpp");
        assert_eq!(a.dirs, [(DirGroup::CxxSystem, "d".to_owned())]);
        let a = parse("-target-feature +sve -target aarch64-linux-gnu t.cpp");
        assert_eq!(a.target_features, ["+sve"]);
        assert_eq!(a.target.as_deref(), Some("aarch64-linux-gnu"));
        let a = parse("-MF d -MTt -MQ q t.cpp");
        assert_eq!(a.deps.file.as_deref(), Some("d"));
        assert_eq!(a.deps.targets, [("t".to_owned(), false), ("q".to_owned(), true)]);
    }

    /// WP-1023: `CMake`'s PCH command lines (`-Xclang -include -Xclang X`
    /// is `-include X`).
    #[test]
    fn pch_flags() {
        let a = parse(
            "-Winvalid-pch -fpch-instantiate-templates -Xclang -emit-pch -Xclang -include \
             -Xclang p.hxx -x c++-header -c p.hxx.cxx",
        );
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert!(a.pch.emit);
        assert_eq!(a.includes, ["p.hxx"]);
        assert!(a.is_header_input(&a.inputs[0]));
        let a =
            parse("-Xclang -include-pch -Xclang p.hxx.pch -Xclang -include -Xclang p.hxx -c m.cpp");
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert_eq!(a.pch.include.as_deref(), Some("p.hxx.pch"));
        assert_eq!(a.includes, ["p.hxx"]);
        assert!(!a.is_header_input(&a.inputs[0]));
        let a = parse(
            "-fno-pch-instantiate-templates -fpch-validate-input-files-content \
             -fno-pch-validate-input-files-content -fpch-codegen -fno-pch-codegen \
             -fpch-debuginfo -fno-pch-debuginfo -Xclang -fno-validate-pch t.cpp",
        );
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert!(a.pch.no_validate && !a.pch.emit);
        let a = parse("a.h b.hh c.hpp d.hxx e.H f.inc -x c++ g.hpp -x c-header h.c -x none i.hpp");
        let headers: Vec<bool> = a.inputs.iter().map(|i| a.is_header_input(i)).collect();
        assert_eq!(headers, [true, true, true, true, true, false, false, true, true]);
    }

    /// WP-3729: `-fkiln-pp-record[=full|structure]` scope flag parsing.
    #[test]
    fn pp_record_scope_flags() {
        use kiln_pp::PpRecordScope;
        let a = parse("t.cpp");
        assert!(!a.pp_record && !a.dump_pp_record);
        assert_eq!(a.pp_record_scope, PpRecordScope::Full);

        let a = parse("-fkiln-pp-record t.cpp");
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert!(a.pp_record);
        assert_eq!(a.pp_record_scope, PpRecordScope::Full);

        let a = parse("-fkiln-pp-record=full t.cpp");
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert!(a.pp_record);
        assert_eq!(a.pp_record_scope, PpRecordScope::Full);

        let a = parse("-fkiln-pp-record=structure t.cpp");
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert!(a.pp_record);
        assert_eq!(a.pp_record_scope, PpRecordScope::Structure);

        // Last scope flag wins.
        let a = parse("-fkiln-pp-record=structure -fkiln-pp-record=full t.cpp");
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert_eq!(a.pp_record_scope, PpRecordScope::Full);
        let a = parse("-fkiln-pp-record=structure -fkiln-pp-record t.cpp");
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert_eq!(a.pp_record_scope, PpRecordScope::Full);
        let a = parse("-fkiln-pp-record -fkiln-pp-record=structure t.cpp");
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert_eq!(a.pp_record_scope, PpRecordScope::Structure);

        // Combining with `-fkiln-dump-pp-record` in either order keeps Structure scope.
        for cl in [
            "-fkiln-pp-record=structure -fkiln-dump-pp-record t.cpp",
            "-fkiln-dump-pp-record -fkiln-pp-record=structure t.cpp",
        ] {
            let a = parse(cl);
            assert!(a.errors.is_empty(), "{cl}: {:?}", a.errors);
            assert!(a.dump_pp_record);
            assert_eq!(a.pp_record_scope, PpRecordScope::Structure);
        }

        // WP-3865: `-fkiln-pp-record-resolve-skipped` defaults to off and
        // enables `pp_record` without clobbering `pp_record_scope`.
        assert!(!parse("t.cpp").pp_record_resolve_skipped);
        let a = parse("-fkiln-pp-record-resolve-skipped t.cpp");
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert!(a.pp_record && a.pp_record_resolve_skipped);
        assert_eq!(a.pp_record_scope, PpRecordScope::Full);
        let a = parse("-fkiln-pp-record=structure -fkiln-pp-record-resolve-skipped t.cpp");
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert!(a.pp_record && a.pp_record_resolve_skipped);
        assert_eq!(a.pp_record_scope, PpRecordScope::Structure);

        // Invalid value is rejected.
        let a = parse("-fkiln-pp-record=bogus t.cpp");
        assert_eq!(
            a.errors,
            [ArgError::InvalidFlagValue("-fkiln-pp-record=bogus".into(), "bogus".into())]
        );
    }

    /// WP-3906: the shadow-preprocessing flags, which need the full
    /// preprocessing record.
    #[test]
    fn pp_shadow_flags() {
        let a = parse(
            "-fkiln-pp-record -fkiln-pp-shadow-volatile=own -fkiln-pp-shadow-volatile=./b t.cpp",
        );
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        assert_eq!(a.pp_shadow_volatile, ["own", "./b"]);
        let sh = a.pp_shadow().expect("shadow on");
        assert_eq!(sh.havoc, kiln_pp::Havoc::F1);
        assert!(!sh.params);
        let pre =
            [lexical_abs("/w", "own"), lexical_abs("/w", "./b/"), lexical_abs("/w", "/x/../y")];
        let f = |n: &str| under_prefix(&pre, "/w", n);
        assert!(f("own/a.h") && f("./own/a.h") && f("own") && f("b/c.h") && f("./b"));
        assert!(f("/w/own/a.h") && f("x/../own/a.h") && f("/y/z.h") && f("../y/z.h"));
        assert!(!f("owner/a.h") && !f("x/own/a.h") && !f("bb.h") && !f("/own/a.h"));
        let a =
            parse("-fkiln-dump-pp-record -fkiln-pp-shadow-havoc=all -fkiln-pp-shadow-params t.cpp");
        assert!(a.errors.is_empty(), "{:?}", a.errors);
        let sh = a.pp_shadow().expect("shadow on");
        assert_eq!(sh.havoc, kiln_pp::Havoc::All);
        assert!(sh.params);
        assert!(parse("-fkiln-pp-record t.cpp").pp_shadow().is_none());
        let need = |f: &str| {
            vec![ArgError::OnlyAllowedWith(f.to_owned(), "-fkiln-pp-record=full".to_owned())]
        };
        assert_eq!(parse("-fkiln-pp-shadow-params t.cpp").errors, need("-fkiln-pp-shadow-params"));
        assert_eq!(
            parse("-fkiln-pp-record=structure -fkiln-pp-shadow-volatile=a t.cpp").errors,
            need("-fkiln-pp-shadow-volatile=a")
        );
        assert_eq!(
            parse("-fkiln-pp-record -fkiln-pp-shadow-havoc=stacked t.cpp").errors,
            [ArgError::InvalidFlagValue(
                "-fkiln-pp-shadow-havoc=stacked".to_owned(),
                "stacked".to_owned()
            )]
        );
    }
}
