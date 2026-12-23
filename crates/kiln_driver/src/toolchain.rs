//! The target, the language standard and the toolchain layout: where the
//! resource directory, the C++ standard library, GCC and the system headers
//! are, and the system part of the header search list clang 19's Linux
//! toolchain builds from them (`spec/driver.md` "Toolchain").

use std::path::{Path, PathBuf};

use kiln_pp::{DirGroup, SearchDirOrigin, SearchDirSpec, join_path};

use crate::compiler_identity::CommandProgram;
use crate::gcc_selection::{GccOrigin, ProgramGcc, ProgramGccUnused, program_gcc};
use crate::llvm::{DEFAULT_LLVM_MAJOR, LlvmError, LlvmSelection, Search};

/// A supported target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// The normalized triple (`resource/predefines/<triple>.<std>.txt`).
    pub triple: &'static str,
    /// The architecture name (`__is_target_arch`).
    pub arch: &'static str,
    /// Debian's multiarch directory name (`/usr/include/<multiarch>`).
    pub multiarch: &'static str,
    /// GCC installation triples to look for, in clang's order.
    gcc_triples: &'static [&'static str],
}

const AARCH64: Target = Target {
    triple: "aarch64-unknown-linux-gnu",
    arch: "aarch64",
    multiarch: "aarch64-linux-gnu",
    gcc_triples: &[
        "aarch64-unknown-linux-gnu",
        "aarch64-linux-gnu",
        "aarch64-none-linux-gnu",
        "aarch64-redhat-linux",
        "aarch64-suse-linux",
    ],
};

const X86_64: Target = Target {
    triple: "x86_64-unknown-linux-gnu",
    arch: "x86_64",
    multiarch: "x86_64-linux-gnu",
    gcc_triples: &[
        "x86_64-unknown-linux-gnu",
        "x86_64-linux-gnu",
        "x86_64-pc-linux-gnu",
        "x86_64-redhat-linux",
        "x86_64-suse-linux",
        "x86_64-unknown-linux",
    ],
};

impl Target {
    /// The triples a GCC for this target is installed under.
    pub(crate) fn gcc_triples(&self) -> &'static [&'static str] {
        self.gcc_triples
    }

    /// The target of `--target=<s>`: an `aarch64`/`arm64` or
    /// `x86_64`/`amd64` Linux triple (vendor and environment may be
    /// omitted). `None` for anything else.
    pub fn parse(s: &str) -> Option<Target> {
        let mut parts = s.split('-');
        let t = match parts.next()? {
            "aarch64" | "arm64" => AARCH64,
            "x86_64" | "amd64" => X86_64,
            _ => return None,
        };
        let rest: Vec<&str> = parts.collect();
        // `<arch>`, `<arch>-<vendor>-linux[-<env>]` or `<arch>-linux[-<env>]`.
        let os_ok = rest.is_empty()
            || (rest.len() <= 3 && rest.iter().take(2).any(|p| p.starts_with("linux")));
        os_ok.then_some(t)
    }

    /// The host's target.
    pub fn host() -> Target {
        if cfg!(target_arch = "x86_64") { X86_64 } else { AARCH64 }
    }

    /// The target is `AArch64`.
    pub fn is_aarch64(&self) -> bool {
        self.arch == "aarch64"
    }
}

/// The platform clang's `availability` attribute names for `--target=<t>`
/// (clang `TargetInfo::getPlatformName`): `android` for an Android
/// triple (`aarch64-linux-android30`), with the triple's version
/// (`getPlatformMinVersion`, `30`; empty when none is written); `None`
/// for a GNU/Linux one, where clang ignores every `availability`
/// attribute (WP-4305, WP-4306).
pub fn availability_target(
    target: Option<&str>,
) -> Option<(&'static str, kiln_ast::availability::Version)> {
    let env = target?.split('-').skip(1).find(|p| p.starts_with("android"))?;
    // clang `Triple::getEnvironmentVersion`: the `major[.minor[.micro]]`
    // after the environment name; a component that is not a number ends
    // it (WP-4306).
    let mut parts = [0u32; 3];
    let mut written = 0;
    for (i, c) in env["android".len()..].split('.').take(3).enumerate() {
        let digits: String = c.chars().take_while(char::is_ascii_digit).collect();
        let Ok(n) = digits.parse::<u32>() else { break };
        parts[i] = n;
        written = i + 1;
        if digits.len() != c.len() {
            break;
        }
    }
    let version = kiln_ast::availability::Version {
        major: parts[0],
        minor: (written > 1).then_some(parts[1]),
        subminor: (written > 2).then_some(parts[2]),
    };
    Some(("android", version))
}

/// A language standard (`-std=`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LangStd {
    /// The standard's predefines name (`c++17`, `c11`, ...).
    pub base: &'static str,
    /// C++ (else C).
    pub cplusplus: bool,
    /// A GNU dialect (`gnu++17`, `gnu11`).
    pub gnu: bool,
    /// The lexer's standard. C is lexed as the closest C++ standard (see
    /// `spec/driver.md` "Deviations").
    pub lex: kiln_lex::Std,
    /// The C standard of a C input (`None` for C++): the one source of
    /// the language mode the lexer, preprocessor, parser, `Sema` and
    /// codegen receive (spec/driver.md "Language mode").
    pub c: Option<kiln_lex::CStd>,
}

impl LangStd {
    /// The standard named by `-std=<s>`.
    pub fn parse(s: &str) -> Option<LangStd> {
        use kiln_lex::CStd as C;
        use kiln_lex::Std as S;
        let (gnu, rest) = match s.strip_prefix("gnu") {
            Some(r) => (true, r),
            None => (false, s),
        };
        if let Some(v) = rest.strip_prefix("++") {
            if !gnu {
                return None;
            }
            return Self::cxx(v, true);
        }
        if !gnu && let Some(v) = s.strip_prefix("c++") {
            return Self::cxx(v, false);
        }
        let v = if gnu { rest } else { s };
        let (base, lex, c) = match v {
            "c89" | "c90" | "iso9899:1990" | "89" | "90" => ("c89", S::Cxx98, C::C89),
            // C94 (C90 with amendment 1): C89 with digraphs and
            // `__STDC_VERSION__ 199409L`; there is no `gnu94`.
            "iso9899:199409" => ("c94", S::Cxx98, C::C89),
            "c99" | "c9x" | "iso9899:1999" | "iso9899:199x" | "99" | "9x" => {
                ("c99", S::Cxx98, C::C99)
            }
            "c11" | "c1x" | "iso9899:2011" | "iso9899:201x" | "11" | "1x" => {
                ("c11", S::Cxx11, C::C11)
            }
            "c17" | "c18" | "iso9899:2017" | "iso9899:2018" | "17" | "18" => {
                ("c17", S::Cxx11, C::C17)
            }
            "c23" | "c2x" | "iso9899:2024" | "23" | "2x" => ("c23", S::Cxx17, C::C23),
            // The C2y working draft: C23's language with
            // `__STDC_VERSION__ 202400L` (spec/driver.md "Language mode").
            "c2y" | "2y" => ("c2y", S::Cxx17, C::C23),
            _ => return None,
        };
        // `gnu89` but not `gnuc89`; `c89` but not `89`.
        let spelled_ok = if gnu {
            !v.starts_with('c') && !v.starts_with("iso")
        } else {
            v.starts_with('c') || v.starts_with("iso")
        };
        spelled_ok.then_some(LangStd { base, cplusplus: false, gnu, lex, c: Some(c) })
    }

    fn cxx(v: &str, gnu: bool) -> Option<LangStd> {
        use kiln_lex::Std as S;
        let (base, lex) = match v {
            "98" => ("c++98", S::Cxx98),
            "03" => ("c++98", S::Cxx03),
            "11" | "0x" => ("c++11", S::Cxx11),
            "14" | "1y" => ("c++14", S::Cxx14),
            "17" | "1z" => ("c++17", S::Cxx17),
            "20" | "2a" => ("c++20", S::Cxx20),
            "23" | "2b" => ("c++23", S::Cxx23),
            "26" | "2c" => ("c++26", S::Cxx26),
            _ => return None,
        };
        Some(LangStd { base, cplusplus: true, gnu, lex, c: None })
    }

    /// clang's default: `gnu++17` for C++, `gnu17` for C.
    pub fn default_for(cplusplus: bool) -> LangStd {
        if cplusplus {
            LangStd { base: "c++17", cplusplus, gnu: true, lex: kiln_lex::Std::Cxx17, c: None }
        } else {
            LangStd {
                base: "c17",
                cplusplus,
                gnu: true,
                lex: kiln_lex::Std::Cxx11,
                c: Some(kiln_lex::CStd::C17),
            }
        }
    }

    /// The parser options of the language mode: the standard, the C
    /// standard and the GNU dialect, the rest defaulted (spec/driver.md
    /// "Language mode").
    pub fn parse_options(&self) -> kiln_parse::ParseOptions {
        kiln_parse::ParseOptions {
            std: self.lex,
            c: self.c,
            gnu: self.gnu,
            aligned_allocation: self.lex >= kiln_lex::Std::Cxx17,
            ..kiln_parse::ParseOptions::default()
        }
    }

    /// The `resource/predefines` base file's standard: C94 shares C89's
    /// and C2y C23's, [`Self::stdc_version`] overriding the one macro
    /// that differs.
    pub fn predefines_base(&self) -> &'static str {
        match self.base {
            "c94" => "c89",
            "c2y" => "c23",
            b => b,
        }
    }

    /// The `__STDC_VERSION__` that differs from the predefines base
    /// file's (clang 19/22 `InitializeStandardPredefinedMacros`).
    pub fn stdc_version(&self) -> Option<&'static str> {
        match self.base {
            "c94" => Some("199409L"),
            "c2y" => Some("202400L"),
            _ => None,
        }
    }

    /// Digraphs are tokens: everywhere but strict C89 (clang 19/22
    /// `LangStandard::hasDigraphs`; `iso9899:199409` and `gnu89` have
    /// them).
    pub fn digraphs(&self) -> bool {
        self.base != "c89" || self.gnu
    }

    /// C++20 or later.
    pub fn cxx20(&self) -> bool {
        self.cplusplus && self.lex >= kiln_lex::Std::Cxx20
    }
}

/// `-std=<s>` names an `OpenCL` or HLSL standard (clang 19/22
/// `LangStandards.def`, aliases included; `hlsl202y` is clang 22's). kiln
/// compiles neither language, so clang's "not allowed with" error for a C
/// or C++ input is the answer (spec/driver.md "Language mode").
pub fn foreign_std(s: &str, compat19: bool) -> bool {
    matches!(
        s,
        "cl" | "CL"
            | "cl1.0"
            | "cl1.1"
            | "CL1.1"
            | "cl1.2"
            | "CL1.2"
            | "cl2.0"
            | "CL2.0"
            | "cl3.0"
            | "CL3.0"
            | "clc++"
            | "CLC++"
            | "clc++1.0"
            | "CLC++1.0"
            | "clc++2021"
            | "CLC++2021"
            | "hlsl"
            | "hlsl2015"
            | "hlsl2016"
            | "hlsl2017"
            | "hlsl2018"
            | "hlsl2021"
            | "hlsl202x"
    ) || (s == "hlsl202y" && !compat19)
}

/// The notes after an invalid `-std=` value: the language's standards
/// with their spellings, as (spellings, description) (clang 19/22
/// `LangStandards.def` order; clang 20 renamed C23 and added
/// `iso9899:2024`).
pub fn std_notes(cplusplus: bool, compat19: bool) -> Vec<(&'static str, &'static str)> {
    if cplusplus {
        return vec![
            ("'c++98' or 'c++03'", "ISO C++ 1998 with amendments"),
            ("'gnu++98' or 'gnu++03'", "ISO C++ 1998 with amendments and GNU extensions"),
            ("'c++11'", "ISO C++ 2011 with amendments"),
            ("'gnu++11'", "ISO C++ 2011 with amendments and GNU extensions"),
            ("'c++14'", "ISO C++ 2014 with amendments"),
            ("'gnu++14'", "ISO C++ 2014 with amendments and GNU extensions"),
            ("'c++17'", "ISO C++ 2017 with amendments"),
            ("'gnu++17'", "ISO C++ 2017 with amendments and GNU extensions"),
            ("'c++20'", "ISO C++ 2020 DIS"),
            ("'gnu++20'", "ISO C++ 2020 DIS with GNU extensions"),
            ("'c++23'", "ISO C++ 2023 DIS"),
            ("'gnu++23'", "ISO C++ 2023 DIS with GNU extensions"),
            ("'c++2c' or 'c++26'", "Working draft for C++2c"),
            ("'gnu++2c' or 'gnu++26'", "Working draft for C++2c with GNU extensions"),
        ];
    }
    let (c23, gnu23) = if compat19 {
        (
            ("'c23'", "Working Draft for ISO C23"),
            ("'gnu23'", "Working Draft for ISO C23 with GNU extensions"),
        )
    } else {
        (("'c23' or 'iso9899:2024'", "ISO C 2023"), ("'gnu23'", "ISO C 2023 with GNU extensions"))
    };
    vec![
        ("'c89', 'c90', or 'iso9899:1990'", "ISO C 1990"),
        ("'iso9899:199409'", "ISO C 1990 with amendment 1"),
        ("'gnu89' or 'gnu90'", "ISO C 1990 with GNU extensions"),
        ("'c99' or 'iso9899:1999'", "ISO C 1999"),
        ("'gnu99'", "ISO C 1999 with GNU extensions"),
        ("'c11' or 'iso9899:2011'", "ISO C 2011"),
        ("'gnu11'", "ISO C 2011 with GNU extensions"),
        ("'c17', 'iso9899:2017', 'c18', or 'iso9899:2018'", "ISO C 2017"),
        ("'gnu17' or 'gnu18'", "ISO C 2017 with GNU extensions"),
        c23,
        gnu23,
        ("'c2y'", "Working Draft for ISO C2y"),
        ("'gnu2y'", "Working Draft for ISO C2y with GNU extensions"),
    ]
}

/// The C++ standard library (`-stdlib=`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum StdLib {
    /// GNU libstdc++ (Debian's default).
    #[default]
    LibStdCxx,
    /// LLVM libc++.
    LibCxx,
}

/// A GCC installation (clang `GCCInstallationDetector`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GccInstall {
    /// `<prefix>/lib/gcc/<triple>/<version>`.
    pub path: String,
    /// The installation's triple (`aarch64-linux-gnu`).
    pub triple: String,
    /// The version directory name (`14`).
    pub version: String,
}

/// The header search options that select system directories.
#[allow(clippy::struct_excessive_bools)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SystemIncludes {
    /// `-nostdinc`: no system directories at all.
    pub nostdinc: bool,
    /// `-nostdinc++`: no C++ standard library directories.
    pub nostdincxx: bool,
    /// `-nostdlibinc`: no system or C++ directories (the resource
    /// directory stays).
    pub nostdlibinc: bool,
    /// `-nobuiltininc`: no resource directory.
    pub nobuiltininc: bool,
    /// The C++ standard library.
    pub stdlib: StdLib,
    /// The clang compatibility level's major version (`19`, `22`;
    /// `-fclang-compat`): from 22, `<resource>/include-clang22` (clang
    /// 22's `arm_sve.h`, `arm_sme.h` and `arm_vector_types.h`, WP-1842)
    /// is searched before `<resource>/include`.
    pub clang_major: u32,
}

/// The toolchain: everything the driver locates on disk.
#[derive(Clone, Debug)]
pub struct Toolchain {
    /// The target.
    pub target: Target,
    /// `--sysroot` (empty for none).
    pub sysroot: String,
    /// The resource directory (`<dir>/include` holds the builtin headers).
    pub resource_dir: String,
    /// kiln's own data directory (`predefines/`), normally the same as the
    /// resource directory.
    pub data_dir: PathBuf,
    /// The LLVM installation whose tools run and whose libc++ headers are
    /// used, or why there is none ([`crate::llvm`]).
    pub llvm: LlvmSelection,
    /// The GCC installation, if one was found.
    pub gcc: Option<GccInstall>,
    /// The installations the search saw, in its order (`-v`'s `Found
    /// candidate GCC installation` lines; empty for `--gcc-install-dir`).
    pub gcc_candidates: Vec<String>,
    /// The step that supplied `gcc`. The link step names an installation
    /// that `clang++` would not find by itself ([`GccOrigin::Program`],
    /// [`GccOrigin::BuildDefault`]) with `--gcc-install-dir`.
    pub gcc_origin: GccOrigin,
    /// Why the GCC installation of the command's program was not used
    /// ([`crate::gcc_selection::GccSelection::program_unused`]).
    pub gcc_program_unused: Option<ProgramGccUnused>,
    /// The path of `gcc`'s C++ headers below its sysroot, for a program's
    /// GCC that has them there: `--sysroot` moves them (spec/driver.md
    /// "GCC installation").
    pub(crate) gcc_sysroot_headers: Option<String>,
    /// The working directory the tools run in ([`crate::link::Command`];
    /// spec/driver.md "Working directory"): the process's unless the
    /// command line or the library entry names one.
    pub work_dir: kiln_source::WorkDir,
}

/// Where the GCC installation search looks (clang 19/22
/// `GCCInstallationDetector::init`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GccSearch<'a> {
    /// `<sysroot>/usr`.
    #[default]
    Default,
    /// `--gcc-toolchain=<dir>`: `<dir>` is the only prefix.
    Toolchain(&'a str),
    /// `--gcc-install-dir=<dir>`: `<dir>` is the installation
    /// (`.../<triple>/<version>`), if it has a `crtbegin.o`.
    InstallDir(&'a str),
}

/// What a command names for the choice of its GCC installation
/// ([`Toolchain::choose_gcc`]).
#[derive(Clone, Copy, Default)]
pub(crate) struct GccRequest<'a> {
    /// `--gcc-install-dir`.
    pub(crate) install_dir: Option<&'a str>,
    /// `--gcc-toolchain`.
    pub(crate) toolchain: Option<&'a str>,
    /// The command's program and its file.
    pub(crate) program: Option<(&'a str, &'a CommandProgram)>,
    /// The build default ([`DEFAULT_GCC`]).
    pub(crate) default_gcc: Option<&'a str>,
}

/// The GCC driver whose installation is used when there is no `--sysroot`,
/// `--gcc-toolchain` or `--gcc-install-dir` and the command's program is
/// not a GCC driver with an installation of its own: the `KILN_DEFAULT_GCC`
/// kiln was built with, if set and non-empty (a distribution whose C++
/// compiler is a GCC outside `/usr`, reached through a wrapper, sets it).
/// The installation is the `install:` line of its `-print-search-dirs`;
/// when that fails or names an installation for another target, the
/// `<sysroot>/usr` search runs as usual.
pub const DEFAULT_GCC: Option<&str> = match option_env!("KILN_DEFAULT_GCC") {
    Some(d) if !d.is_empty() => Some(d),
    _ => None,
};

/// The resource directory below an installation prefix (spec/driver.md
/// "Installation layout"): `<prefix>/lib/kiln/<major>`, beside
/// `<prefix>/bin/kiln`, as clang's `lib/clang/<major>`.
pub const INSTALL_RESOURCE_SUBDIR: [&str; 2] = ["lib", "kiln"];

/// The installed resource directory for the executable `exe` (symlinks
/// already resolved): `<exe dir>/../lib/kiln/<major>`.
pub fn install_resource_dir(exe: &Path) -> Option<PathBuf> {
    let prefix = exe.parent()?.parent()?;
    let mut d = prefix.to_path_buf();
    d.extend(INSTALL_RESOURCE_SUBDIR);
    d.push(crate::version::MAJOR.to_string());
    Some(d)
}

/// kiln's default resource directory (spec/driver.md "Toolchain"), the
/// first of:
///
/// 1. `$KILN_RESOURCE_DIR` (non-empty);
/// 2. the installed resource directory of the executable, resolved
///    through symlinks ([`install_resource_dir`]), if it has a
///    `predefines/` directory;
/// 3. the nearest `resource/` with a `predefines/` directory above the
///    executable (a checkout's `target/<profile>/kiln`);
/// 4. in a development build, the source tree's `resource/`; in a `dist`
///    build (feature `dist`, `cargo xtask dist`), which must never name
///    the build host's checkout, the installed path of 2 even though it is
///    missing, so the error names where the files belong.
pub fn default_resource_dir() -> PathBuf {
    default_resource_dir_in(&crate::env::Environment::process())
}

/// [`default_resource_dir`] with `KILN_RESOURCE_DIR` read from `env`.
pub fn default_resource_dir_in(env: &crate::env::Environment) -> PathBuf {
    if let Some(d) = env.var_os("KILN_RESOURCE_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(d);
    }
    let exe = std::env::current_exe().ok().map(|e| std::fs::canonicalize(&e).unwrap_or(e));
    let installed = exe.as_deref().and_then(install_resource_dir);
    if let Some(d) = &installed
        && d.join("predefines").is_dir()
    {
        return d.clone();
    }
    if let Some(exe) = &exe {
        for anc in exe.ancestors().skip(1) {
            let cand = anc.join("resource");
            if cand.join("predefines").is_dir() {
                return cand;
            }
        }
    }
    fallback_resource_dir(installed)
}

/// Step 4 of [`default_resource_dir`] in a development build: the source
/// tree's `resource/`.
#[cfg(not(feature = "dist"))]
fn fallback_resource_dir(_installed: Option<PathBuf>) -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(Path::parent)
        .map_or_else(|| PathBuf::from("resource"), |r| r.join("resource"))
}

/// Step 4 of [`default_resource_dir`] in a `dist` build: the installed
/// path, which does not exist (no build-host path is compiled in).
#[cfg(feature = "dist")]
fn fallback_resource_dir(installed: Option<PathBuf>) -> PathBuf {
    installed.unwrap_or_else(|| {
        let mut d: PathBuf = INSTALL_RESOURCE_SUBDIR.iter().collect();
        d.push(crate::version::MAJOR.to_string());
        d
    })
}

impl Toolchain {
    /// Locates the toolchain for `target`; `llvm_dir` is `--llvm-dir=`
    /// (spec/driver.md "LLVM discovery").
    pub fn new(
        target: Target,
        sysroot: Option<&str>,
        resource_dir: Option<&str>,
        llvm_dir: Option<&str>,
    ) -> Toolchain {
        Toolchain::new_in(
            target,
            sysroot,
            resource_dir,
            llvm_dir,
            &crate::env::Environment::process(),
        )
    }

    /// [`Toolchain::new`] with the environment variables read from `env`
    /// (`KILN_RESOURCE_DIR`, `KILN_LLVM_DIR`, `PATH`), which is also the
    /// environment of the GCC driver it runs.
    pub fn new_in(
        target: Target,
        sysroot: Option<&str>,
        resource_dir: Option<&str>,
        llvm_dir: Option<&str>,
        env: &crate::env::Environment,
    ) -> Toolchain {
        let mut tc = Toolchain::without_gcc(target, sysroot, resource_dir, llvm_dir, env);
        let build_default = GccRequest { default_gcc: DEFAULT_GCC, ..GccRequest::default() };
        // Only `--gcc-install-dir` can fail.
        let _ = tc.choose_gcc(&build_default, env);
        tc
    }

    /// [`Toolchain::new_in`] before a GCC installation is chosen
    /// ([`Self::choose_gcc`]).
    pub(crate) fn without_gcc(
        target: Target,
        sysroot: Option<&str>,
        resource_dir: Option<&str>,
        llvm_dir: Option<&str>,
        env: &crate::env::Environment,
    ) -> Toolchain {
        let default_res = default_resource_dir_in(env);
        let resource_dir =
            resource_dir.map_or_else(|| default_res.to_string_lossy().into_owned(), str::to_owned);
        let data_dir = if Path::new(&resource_dir).join("predefines").is_dir() {
            PathBuf::from(&resource_dir)
        } else {
            default_res
        };
        let sysroot = sysroot.unwrap_or("").to_owned();
        let llvm = Search::from_environment(llvm_dir, env).run();
        Toolchain {
            target,
            sysroot,
            resource_dir,
            data_dir,
            llvm,
            gcc: None,
            gcc_candidates: Vec::new(),
            gcc_origin: GccOrigin::default(),
            gcc_program_unused: None,
            gcc_sysroot_headers: None,
            work_dir: kiln_source::WorkDir::process(),
        }
    }

    /// Chooses the GCC installation (spec/driver.md "GCC installation").
    /// The steps in order, the first that applies decides:
    ///
    /// 1. `--gcc-install-dir`, then `--gcc-toolchain`;
    /// 2. the installation of the command's program, a GCC driver. As with
    ///    the real driver, `--sysroot` does not replace it;
    /// 3. the search below `<sysroot>/usr`, with `--sysroot`;
    /// 4. the build default;
    /// 5. the search below `/usr`.
    ///
    /// # Errors
    /// As [`Self::select_gcc`].
    pub(crate) fn choose_gcc(
        &mut self,
        request: &GccRequest<'_>,
        env: &crate::env::Environment,
    ) -> Result<(), String> {
        if let Some(dir) = request.install_dir {
            return self.select_gcc(GccSearch::InstallDir(dir));
        }
        if let Some(dir) = request.toolchain {
            return self.select_gcc(GccSearch::Toolchain(dir));
        }
        let program = request.program.map(|(argv0, p)| program_gcc(argv0, p, &self.target));
        let unused = match program {
            Some(Ok(Some(ProgramGcc { gcc, seen, sysroot_headers }))) => {
                self.use_gcc(gcc, seen, GccOrigin::Program);
                self.gcc_sysroot_headers = sysroot_headers;
                return Ok(());
            }
            Some(Err(reason)) => Some(reason),
            None | Some(Ok(None)) => None,
        };
        let build_default = request
            .default_gcc
            .filter(|_| self.sysroot.is_empty())
            .and_then(|gcc| driver_gcc_install(gcc, env))
            .filter(|gcc| self.target.gcc_triples.contains(&gcc.triple.as_str()));
        match build_default {
            Some(gcc) => self.use_gcc(gcc, Vec::new(), GccOrigin::BuildDefault),
            None => self.select_gcc(GccSearch::Default)?,
        }
        self.gcc_program_unused = unused;
        Ok(())
    }

    fn use_gcc(&mut self, gcc: GccInstall, seen: Vec<String>, origin: GccOrigin) {
        (self.gcc, self.gcc_candidates) = (Some(gcc), seen);
        (self.gcc_origin, self.gcc_program_unused) = (origin, None);
        self.gcc_sysroot_headers = None;
    }

    /// Redoes the GCC installation search for `--gcc-toolchain=` or
    /// `--gcc-install-dir=` (the latter wins, as in clang). `Err(dir)` when
    /// the install directory holds no GCC installation (clang
    /// `err_drv_invalid_gcc_install_dir`); there is then no GCC.
    pub fn select_gcc(&mut self, search: GccSearch<'_>) -> Result<(), String> {
        (self.gcc_program_unused, self.gcc_sysroot_headers) = (None, None);
        self.gcc_origin = match search {
            GccSearch::Default if self.sysroot.is_empty() => GccOrigin::Search,
            _ => GccOrigin::Flag,
        };
        match search {
            GccSearch::Default => {
                (self.gcc, self.gcc_candidates) =
                    detect_gcc(&format!("{}/usr", self.sysroot), &self.target);
            }
            GccSearch::Toolchain(dir) => {
                let prefix = dir.strip_suffix('/').unwrap_or(dir);
                (self.gcc, self.gcc_candidates) = detect_gcc(prefix, &self.target);
            }
            GccSearch::InstallDir(dir) => {
                self.gcc_candidates.clear();
                self.gcc = gcc_install_dir(dir);
                if self.gcc.is_none() {
                    return Err(dir.to_owned());
                }
            }
        }
        Ok(())
    }

    /// The installation, when `clang++` has to be told of it because its
    /// own search below `<sysroot>/usr` could choose another.
    pub(crate) fn gcc_unknown_to_clang(&self) -> Option<&GccInstall> {
        let told = matches!(self.gcc_origin, GccOrigin::Program | GccOrigin::BuildDefault);
        self.gcc.as_ref().filter(|_| told)
    }

    /// Whether `-moutline-atomics` is the default on `AArch64` (clang 19/22
    /// `Linux::IsAArch64OutlineAtomicsDefault`, the libgcc runtime): only
    /// with a GCC installation of 9.3.1 or later, whose libgcc has the
    /// helpers. Without one (an `AArch64` cross compile with no `AArch64`
    /// GCC found) the atomics are inline.
    pub fn aarch64_outline_atomics_default(&self) -> bool {
        self.gcc.as_ref().is_some_and(|g| !gcc_version_older_than(&g.version, (9, 3, 1)))
    }

    /// The predefines base file for `std`.
    pub fn predefines_path(&self, std: &LangStd) -> PathBuf {
        self.data_dir.join("predefines").join(format!(
            "{}.{}.txt",
            self.target.triple,
            std.predefines_base()
        ))
    }

    /// The C++ standard library's directories in driver search order.
    ///
    /// Paths retain their driver spelling, including directories that
    /// header search later drops as nonexistent or duplicate. An empty
    /// list means no headers were located for `lib`. Use
    /// [`Self::system_include_specs`] for per-invocation include flags.
    pub fn cxx_stdlib_dirs(&self, lib: StdLib) -> Vec<PathBuf> {
        match lib {
            StdLib::LibCxx => self.libcxx_dirs(),
            StdLib::LibStdCxx => self.libstdcxx_dirs(),
        }
    }

    /// The toolchain's include directories, after the user's, in clang's
    /// order (`Linux::AddClangCXXStdlibIncludeArgs`, then
    /// `Linux::AddClangSystemIncludeArgs`).
    pub fn system_include_specs(&self, o: &SystemIncludes, cplusplus: bool) -> Vec<SearchDirSpec> {
        let mut v = Vec::new();
        if o.nostdinc {
            return v;
        }
        let sys = |v: &mut Vec<SearchDirSpec>, p: String, origin: SearchDirOrigin| {
            v.push(SearchDirSpec::of_toolchain(p, DirGroup::System, origin));
        };
        if cplusplus && !o.nostdincxx && !o.nostdlibinc {
            for path in self.cxx_stdlib_dirs(o.stdlib) {
                sys(&mut v, path.to_string_lossy().into_owned(), SearchDirOrigin::CxxStdlib);
            }
        }
        if !o.nobuiltininc {
            // WP-1842: the clang 22 overlay, when the resource directory
            // has one (clang's own resource directories do not).
            let overlay = join_path(&self.resource_dir, "include-clang22");
            if o.clang_major >= 22 && Path::new(&overlay).is_dir() {
                sys(&mut v, overlay, SearchDirOrigin::ResourceDir);
            }
            sys(&mut v, join_path(&self.resource_dir, "include"), SearchDirOrigin::ResourceDir);
        }
        if o.nostdlibinc {
            return v;
        }
        let root = &self.sysroot;
        sys(&mut v, format!("{root}/usr/local/include"), SearchDirOrigin::System);
        if let Some(g) = &self.gcc {
            sys(
                &mut v,
                format!("{}/../../../../{}/include", g.path, g.triple),
                SearchDirOrigin::System,
            );
        }
        let externc = |v: &mut Vec<SearchDirSpec>, p: String| {
            v.push(SearchDirSpec::of_toolchain(
                p,
                DirGroup::ExternCSystem,
                SearchDirOrigin::ExternCSystem,
            ));
        };
        let multiarch = format!("{root}/usr/include/{}", self.target.multiarch);
        if Path::new(&multiarch).is_dir() {
            externc(&mut v, multiarch);
        }
        externc(&mut v, format!("{root}/include"));
        externc(&mut v, format!("{root}/usr/include"));
        v
    }

    /// Whether the C++ standard library `stdlib` ships a `<contracts>`
    /// header, and with it its own default contract-violation handler
    /// (libstdc++ from GCC 16; spec/contracts.md §6.3). Otherwise kiln's
    /// resource-directory `<contracts>` is the one found, and codegen
    /// emits the default handler.
    pub fn stdlib_ships_contracts(&self, stdlib: StdLib) -> bool {
        self.cxx_stdlib_dirs(stdlib).iter().any(|dir| dir.join("contracts").is_file())
    }

    /// libstdc++'s `libstdc++exp.a` in the selected GCC installation (GCC
    /// 16.1's default contract-violation handler; spec/driver.md "Link
    /// options"): the version directory (Debian's layout) or the
    /// installation's own library directories (`<prefix>/lib64`, `lib`,
    /// `<prefix>/<triple>/lib64`, `lib`), the directories clang's GCC
    /// toolchain searches for `-l` there. `None` without one.
    pub fn libstdcxx_exp_archive(&self) -> Option<PathBuf> {
        let g = self.gcc.as_ref()?;
        let prefix = format!("{}/../../../..", g.path);
        [
            g.path.clone(),
            format!("{prefix}/lib64"),
            format!("{prefix}/lib"),
            format!("{prefix}/{}/lib64", g.triple),
            format!("{prefix}/{}/lib", g.triple),
        ]
        .into_iter()
        .map(|d| Path::new(&d).join("libstdc++exp.a"))
        .find(|p| p.is_file())
    }

    /// clang `Linux::addLibCxxIncludePaths`: the first of
    /// `<llvm>/bin/../include`, `<sysroot>/usr/local/include`,
    /// `<sysroot>/usr/include` with a `c++/v1`, the per-target directory
    /// first if it exists.
    fn libcxx_dirs(&self) -> Vec<PathBuf> {
        let Some(base) = self.libcxx_include_base() else { return Vec::new() };
        let mut dirs = Vec::new();
        let per_target = PathBuf::from(format!("{base}/{}/c++/v1", self.target.triple));
        if per_target.is_dir() {
            dirs.push(per_target);
        }
        dirs.push(PathBuf::from(format!("{base}/c++/v1")));
        dirs
    }

    /// The include base holding libc++'s `c++/v1`, from the selected LLVM
    /// installation, `<sysroot>/usr/local/include`, or
    /// `<sysroot>/usr/include`, in that order. Use [`Self::cxx_stdlib_dirs`]
    /// to get the ordered header search list, including the per-target
    /// directory when present.
    pub fn libcxx_include_base(&self) -> Option<String> {
        let llvm = self.llvm_dir().map(|d| format!("{}/bin/../include", d.display()));
        llvm.into_iter()
            .chain([
                format!("{}/usr/local/include", self.sysroot),
                format!("{}/usr/include", self.sysroot),
            ])
            .find(|base| Path::new(&format!("{base}/c++/v1")).is_dir())
    }

    /// Where libc++'s module interface sources (`std.cppm`,
    /// `std.compat.cppm`) are (spec/modules.md §2): `<prefix>/share/libc++/v1`
    /// for the `<prefix>/include/c++/v1` that `-stdlib=libc++` uses, with
    /// symlinks resolved (Debian's `/usr/include/c++/v1` points into
    /// `/usr/lib/llvm-N`), else `<llvm>/share/libc++/v1`.
    pub fn libcxx_module_dir(&self) -> PathBuf {
        let fallback = self
            .llvm_dir()
            .unwrap_or_else(|| Path::new("/usr"))
            .join("share")
            .join("libc++")
            .join("v1");
        let Some(base) = self.libcxx_include_base() else { return fallback };
        let v1 = Path::new(&base).join("c++").join("v1");
        let v1 = std::fs::canonicalize(&v1).unwrap_or(v1);
        // `<prefix>/include/c++/v1` -> `<prefix>/share/libc++/v1`.
        match v1.parent().and_then(Path::parent).and_then(Path::parent) {
            Some(prefix) => {
                let share = prefix.join("share").join("libc++").join("v1");
                if share.is_dir() { share } else { fallback }
            }
            None => fallback,
        }
    }

    /// libc++'s module manifest, `libc++.modules.json` (what
    /// `-print-file-name=libc++.modules.json` prints, and what `cmake`
    /// reads for `CXX_MODULE_STD`): beside the libc++ whose module sources
    /// [`Self::libcxx_module_dir`] names, so its relative `source-path`
    /// entries resolve to those sources: `<prefix>/lib/<triple>/` or
    /// `<prefix>/lib/`, else the LLVM directory's `lib/`.
    pub fn libcxx_modules_json(&self) -> Option<PathBuf> {
        const NAME: &str = "libc++.modules.json";
        let dir = self.libcxx_module_dir();
        // `<prefix>/share/libc++/v1` -> `<prefix>`.
        let prefix = dir.parent().and_then(Path::parent).and_then(Path::parent);
        let mut candidates = Vec::new();
        if let Some(prefix) = prefix {
            candidates.push(prefix.join("lib").join(self.target.triple).join(NAME));
            candidates.push(prefix.join("lib").join(NAME));
        }
        if let Some(llvm) = self.llvm_dir() {
            candidates.push(llvm.join("lib").join(NAME));
        }
        candidates.into_iter().find(|p| p.is_file())
    }

    /// The libstdc++ directories of the installation, below `--sysroot`
    /// when the program's GCC has its headers in its sysroot.
    fn libstdcxx_dirs(&self) -> Vec<PathBuf> {
        let Some(g) = &self.gcc else { return Vec::new() };
        let Some(base) = self.libstdcxx_dir_in_sysroot() else { return gcc_libstdcxx_dirs(g) };
        // As the real driver: only there, also when there are none.
        if !base.is_dir() {
            return Vec::new();
        }
        let (target_dir, backward) = (base.join(&g.triple), base.join("backward"));
        vec![base, target_dir, backward]
    }

    /// Where `--sysroot` moves the C++ headers of a program's GCC that has
    /// them in its sysroot. `None` for any other GCC and without
    /// `--sysroot`.
    pub(crate) fn libstdcxx_dir_in_sysroot(&self) -> Option<PathBuf> {
        let path = self.gcc_sysroot_headers.as_ref().filter(|_| !self.sysroot.is_empty())?;
        let sysroot = self.sysroot.strip_suffix('/').unwrap_or(&self.sysroot);
        Some(PathBuf::from(format!("{sysroot}{path}")))
    }
}

/// clang `Generic_GCC::addGCCLibStdCxxIncludePaths`.
pub(crate) fn gcc_libstdcxx_dirs(g: &GccInstall) -> Vec<PathBuf> {
    // clang `addGCCLibStdCxxIncludePaths`, first: `<libdir>/../<triple>
    // /include/c++/<v>` (a cross GCC, such as Debian's `gcc-cross`
    // packages), whose target directory is `.../<v>/<triple>`.
    let cross = format!("{}/../../../../{}/include/c++/{}", g.path, g.triple, g.version);
    if Path::new(&cross).is_dir() {
        let target_dir = PathBuf::from(format!("{cross}/{}", g.triple));
        let backward = PathBuf::from(format!("{cross}/backward"));
        return vec![PathBuf::from(cross), target_dir, backward];
    }
    let inc = format!("{}/../../../../include", g.path);
    let base = format!("{inc}/c++/{}", g.version);
    if !Path::new(&base).is_dir() {
        return Vec::new();
    }
    let triple_dir = PathBuf::from(format!("{inc}/{}/c++/{}", g.triple, g.version));
    // clang `addLibStdCXXIncludePaths`: Debian's multiarch directory if
    // it exists, else the nested one (listed even when missing, so `-v`
    // reports it as nonexistent).
    let target_dir = if triple_dir.is_dir() {
        triple_dir
    } else {
        PathBuf::from(format!("{base}/{}", g.triple))
    };
    let backward = PathBuf::from(format!("{base}/backward"));
    vec![PathBuf::from(base), target_dir, backward]
}

/// An external LLVM tool the driver runs (`spec/codegen.md` §5).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    /// `llc`: IR to assembly (`-S`) or an object file (`-c`, linking).
    Llc,
    /// `llvm-as`: IR to bitcode (`-c -emit-llvm`).
    LlvmAs,
    /// `opt`: the coroutine lowering before `llc` (only for a module
    /// that declares an `llvm.coro.*` intrinsic).
    Opt,
    /// `clang++`: the link step.
    Linker,
    /// `llvm-objcopy`: `-gz` compresses an object's debug sections.
    Objcopy,
    /// `clang++ -c -x assembler`: the integrated assembler, for `.s`
    /// and preprocessed `.S` inputs (WP-1331; spec/driver.md "Assembler
    /// inputs").
    Assembler,
    /// hod, the `-O0` back end standing in for `opt` and `llc` under
    /// `-fkiln-backend=hod` (WP-1371; spec/driver.md "Back-end
    /// selection"). Not part of an LLVM installation: found by
    /// [`crate::hod::find`].
    Hod,
}

impl Tool {
    /// The name in an LLVM installation's `bin/` directory, as
    /// diagnostics and `-###` name a tool that was not found.
    pub fn name(self) -> &'static str {
        match self {
            Tool::Llc => "llc",
            Tool::LlvmAs => "llvm-as",
            Tool::Opt => "opt",
            Tool::Linker | Tool::Assembler => "clang++",
            Tool::Objcopy => "llvm-objcopy",
            Tool::Hod => "hod",
        }
    }

    /// The failure wording's stage: `<stage> command failed ...`.
    pub fn stage(self) -> &'static str {
        match self {
            Tool::Llc | Tool::LlvmAs | Tool::Opt | Tool::Objcopy | Tool::Hod => "backend",
            Tool::Linker => "linker",
            Tool::Assembler => "assembler",
        }
    }
}

impl Toolchain {
    /// The selected LLVM installation's prefix, if one was found.
    pub fn llvm_dir(&self) -> Option<&Path> {
        self.try_llvm_dir().ok()
    }

    /// The selected LLVM installation's prefix.
    ///
    /// # Errors
    /// The reason selection failed when there is no installation.
    pub fn try_llvm_dir(&self) -> Result<&Path, &LlvmError> {
        self.llvm.as_ref().map(|i| i.dir.as_path())
    }

    /// The major version of the LLVM installation that consumes kiln's IR
    /// ([`crate::llvm::dir_major`]), else [`DEFAULT_LLVM_MAJOR`] when none
    /// was found (`-S -emit-llvm` runs no tool; spec/driver.md "LLVM
    /// discovery").
    pub fn llvm_major(&self) -> u32 {
        self.llvm.as_ref().map_or(DEFAULT_LLVM_MAJOR, |i| i.major)
    }

    /// Where `tool` is: `<llvm>/bin/<tool>` of the selected installation.
    /// `None` without one, or if it has no such file.
    pub fn find_tool(&self, tool: Tool) -> Option<PathBuf> {
        let p = self.llvm_dir()?.join("bin").join(tool.name());
        p.is_file().then_some(p)
    }

    /// `<llvm>/bin/clang++` of the selected LLVM installation, or `None` if
    /// there is none (WP-4219). Same path [`Self::find_tool`]`(Tool::Linker)`
    /// returns.
    pub fn clang_driver(&self) -> Option<PathBuf> {
        self.find_tool(Tool::Linker)
    }
}

/// The newest GCC under `<prefix>/{lib64,lib}/{gcc,gcc-cross}/<triple>/<version>`
/// (with a `crtbegin.o`) for the target's candidate triples, ties going to
/// the first found, and every version directory seen, sorted (clang's
/// `ScanLibDirForGCCTriple` over `CandidateLibDirs`; its
/// `CandidateGCCInstallPaths` is a sorted set filled before the
/// `crtbegin.o` check).
fn detect_gcc(prefix: &str, target: &Target) -> (Option<GccInstall>, Vec<String>) {
    scan_gcc(prefix, target.gcc_triples, |_| true)
}

/// [`detect_gcc`] for `triples`, among the version directories `accept`
/// takes. The directories seen are listed whether accepted or not.
pub(crate) fn scan_gcc(
    prefix: &str,
    triples: &[&str],
    accept: impl Fn(&str) -> bool,
) -> (Option<GccInstall>, Vec<String>) {
    let mut best: Option<(Vec<u32>, GccInstall)> = None;
    let mut seen = std::collections::BTreeSet::new();
    for lib in ["lib64", "lib"] {
        // clang `ScanLibDirForGCCTriple`'s suffixes: `gcc/<triple>`, then
        // Debian's cross compilers under `gcc-cross/<triple>`.
        for (triple, sub) in triples.iter().flat_map(|t| [(t, "gcc"), (t, "gcc-cross")]) {
            let dir = format!("{prefix}/{lib}/{sub}/{triple}");
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for e in rd.flatten() {
                let version = e.file_name().to_string_lossy().into_owned();
                let Some(key) = gcc_version_key(&version) else { continue };
                let path = format!("{dir}/{version}");
                seen.insert(path.clone());
                if key < vec![4, 1, 1]
                    || !accept(&version)
                    || !Path::new(&path).join("crtbegin.o").is_file()
                {
                    continue;
                }
                if best.as_ref().is_none_or(|(k, _)| key > *k) {
                    best = Some((key, GccInstall { path, triple: (*triple).to_owned(), version }));
                }
            }
        }
    }
    (best.map(|(_, g)| g), seen.into_iter().collect())
}

/// The installation the GCC driver `gcc` reports: the `install:` line of
/// `gcc -print-search-dirs`, if it names an installation (see
/// [`gcc_install_dir`]). `None` when the driver is missing or fails.
fn driver_gcc_install(gcc: &str, env: &crate::env::Environment) -> Option<GccInstall> {
    let out = env
        .command(gcc)
        .arg("-print-search-dirs")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let dir = text.lines().find_map(|l| l.strip_prefix("install:"))?.trim();
    gcc_install_dir(dir)
}

/// The major version of a GCC version directory name (`14`, `16.1.0`);
/// 0 if it does not start with a number.
pub fn gcc_major(v: &str) -> u32 {
    let end = v.find(|c: char| !c.is_ascii_digit()).unwrap_or(v.len());
    v[..end].parse().unwrap_or(0)
}

/// A GCC 16 installation on `PATH`, for the note after a missing
/// `#include <meta>` (WP-1210): the first of `g++-16`, `g++` whose
/// `-print-search-dirs` names a GCC 16 installation, as its
/// `--gcc-toolchain` prefix (four levels above
/// `<prefix>/lib/gcc/<triple>/<version>`, canonicalized) and the executable's name. Run
/// only on that error path.
pub fn gcc16_on_path() -> Option<(String, String)> {
    gcc16_on_path_in(&crate::env::Environment::process())
}

/// [`gcc16_on_path`] in the environment `env` (its `PATH`).
pub fn gcc16_on_path_in(env: &crate::env::Environment) -> Option<(String, String)> {
    ["g++-16", "g++"].into_iter().find_map(|exe| {
        let g = driver_gcc_install(exe, env).filter(|g| gcc_major(&g.version) == 16)?;
        let prefix = Path::new(&g.path).ancestors().nth(4)?;
        // `install:` is often `<prefix>/bin/../lib/gcc/...`.
        let prefix = std::fs::canonicalize(prefix).unwrap_or_else(|_| prefix.to_path_buf());
        Some((prefix.display().to_string(), exe.to_owned()))
    })
}

/// clang `GCCVersion::isOlderThan` on the parsed version directory name
/// `v` (`GCCVersion::Parse`: up to three `.`-separated numbers, a
/// missing minor or patch is "any", so `9` is not older than 9.3.1; an
/// unparsable major is older than everything).
fn gcc_version_older_than(v: &str, (major, minor, patch): (i32, i32, i32)) -> bool {
    let num = |s: Option<&str>| -> i32 {
        let s = s.unwrap_or("");
        let end = s.find(|c: char| !c.is_ascii_digit()).unwrap_or(s.len());
        s[..end].parse().unwrap_or(-1)
    };
    let mut it = v.splitn(3, '.');
    let (v_major, v_minor, v_patch) = (num(it.next()), num(it.next()), num(it.next()));
    if v_major != major {
        return v_major < major;
    }
    if v_minor != minor {
        return v_minor != -1 && v_minor < minor;
    }
    v_patch != patch && v_patch != -1 && v_patch < patch
}

/// The installation `--gcc-install-dir=<dir>` names: `<dir>` (without a
/// trailing `/`) if it has a `crtbegin.o`; its triple and version are the
/// names of its parent and of itself.
fn gcc_install_dir(dir: &str) -> Option<GccInstall> {
    let path = dir.strip_suffix('/').unwrap_or(dir);
    if !Path::new(path).join("crtbegin.o").is_file() {
        return None;
    }
    let p = Path::new(path);
    let version = p.file_name()?.to_string_lossy().into_owned();
    let triple = p.parent()?.file_name()?.to_string_lossy().into_owned();
    Some(GccInstall { path: path.to_owned(), triple, version })
}

/// `14`, `13.2.0` -> `[14]`, `[13, 2, 0]`; `None` if not a version.
pub(crate) fn gcc_version_key(s: &str) -> Option<Vec<u32>> {
    s.split('.').map(|p| p.parse::<u32>().ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn availability_targets() {
        let p = |t| availability_target(Some(t)).map(|(p, v)| (p, v.to_string()));
        assert_eq!(p("aarch64-linux-android30"), Some(("android", "30".to_owned())));
        assert_eq!(p("aarch64-linux-android30.1"), Some(("android", "30.1".to_owned())));
        assert_eq!(p("aarch64-unknown-linux-android"), Some(("android", "0".to_owned())));
        assert_eq!(p("x86_64-linux-android21"), Some(("android", "21".to_owned())));
        assert_eq!(p("aarch64-linux-gnu"), None);
        assert_eq!(p("x86_64"), None);
        assert_eq!(availability_target(None), None);
    }

    #[test]
    fn targets() {
        assert_eq!(Target::parse("aarch64-unknown-linux-gnu"), Some(AARCH64));
        assert_eq!(Target::parse("aarch64-linux-gnu"), Some(AARCH64));
        assert_eq!(Target::parse("x86_64-pc-linux-gnu"), Some(X86_64));
        assert_eq!(Target::parse("x86_64"), Some(X86_64));
        assert_eq!(Target::parse("x86_64-apple-darwin"), None);
        assert_eq!(Target::parse("riscv64-unknown-linux-gnu"), None);
    }

    #[test]
    fn stds() {
        let s = LangStd::parse("gnu++2c").unwrap();
        assert!(s.cplusplus && s.gnu && s.base == "c++26");
        let s = LangStd::parse("c++03").unwrap();
        assert_eq!((s.base, s.lex), ("c++98", kiln_lex::Std::Cxx03));
        let s = LangStd::parse("c11").unwrap();
        assert!(!s.cplusplus && !s.gnu && s.base == "c11");
        let s = LangStd::parse("gnu99").unwrap();
        assert!(s.gnu && s.base == "c99");
        assert_eq!(LangStd::parse("iso9899:2017").map(|s| s.base), Some("c17"));
        // WP-1331: clang 19/22's whole C list, aliases included.
        for (v, base) in [
            ("iso9899:199409", "c94"),
            ("iso9899:199x", "c99"),
            ("iso9899:201x", "c11"),
            ("c2y", "c2y"),
            ("gnu2y", "c2y"),
            ("gnu9x", "c99"),
            ("gnu1x", "c11"),
            ("gnu18", "c17"),
            ("gnu2x", "c23"),
        ] {
            assert_eq!(LangStd::parse(v).map(|s| s.base), Some(base), "{v}");
        }
        let c94 = LangStd::parse("iso9899:199409").unwrap();
        assert_eq!((c94.predefines_base(), c94.stdc_version()), ("c89", Some("199409L")));
        assert!(c94.digraphs() && !LangStd::parse("c89").unwrap().digraphs());
        assert!(LangStd::parse("gnu89").unwrap().digraphs());
        for bad in [
            "c++27",
            "gnu",
            "c",
            "gnuc11",
            "99",
            "gnu++",
            "c++",
            "gnuiso9899:199409",
            "2y",
            "iso9899:2023",
        ] {
            assert_eq!(LangStd::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn gcc_versions() {
        assert_eq!(gcc_version_key("13.2.0"), Some(vec![13, 2, 0]));
        assert_eq!(gcc_version_key("14"), Some(vec![14]));
        assert_eq!(gcc_version_key("x"), None);
    }

    // clang `GCCVersion::isOlderThan` against 9.3.1 (WP-808).
    #[test]
    fn gcc_version_older_than_clang() {
        let old = |v| gcc_version_older_than(v, (9, 3, 1));
        assert!(old("8") && old("9.2") && old("9.3.0") && old("x"));
        assert!(!old("9") && !old("9.3") && !old("9.3.1") && !old("9.4.0") && !old("14"));
        assert!(!old("9.3.x") && !old("10-win32") && !old("16.1.0"));
    }

    // WP-4219: `Toolchain::clang_driver` returns `<llvm>/bin/clang++` (the
    // same path `find_tool(Tool::Linker)` returns), or `None` without one.
    #[test]
    fn clang_driver_matches_linker_tool() {
        let mut tc = Toolchain::new(Target::host(), None, None, None);
        assert_eq!(tc.clang_driver(), tc.find_tool(Tool::Linker));

        let root =
            std::env::temp_dir().join(format!("kiln-wp4219-clang-driver-{}", std::process::id()));
        let bin = root.join("bin");
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&bin).unwrap();

        tc.llvm = Ok(crate::llvm::LlvmInstall {
            dir: root.clone(),
            major: 22,
            origin: crate::llvm::Origin::Flag,
        });
        assert_eq!(tc.clang_driver(), None);
        assert_eq!(tc.clang_driver(), tc.find_tool(Tool::Linker));

        let clangxx = bin.join("clang++");
        std::fs::write(&clangxx, "").unwrap();
        assert_eq!(tc.clang_driver().as_deref(), Some(clangxx.as_path()));
        assert_eq!(tc.clang_driver(), tc.find_tool(Tool::Linker));

        tc.llvm = Err(LlvmError::NotFound { tried: Vec::new(), not_on_path: Vec::new() });
        assert_eq!(tc.clang_driver(), None);
        assert_eq!(tc.clang_driver(), tc.find_tool(Tool::Linker));

        let _ = std::fs::remove_dir_all(&root);
    }
}
