use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_diag::{DiagId, SharedBuffer};
use kiln_driver::args::{Args, DriverMode};
use kiln_driver::clang_config::{ClangConfigAssessment, ClangConfigError};
use kiln_driver::compiler_identity::{
    CompilerFamily, Evidence, Fact, UnknownReason, identify_compiler,
};
use kiln_driver::env::Environment;
use kiln_driver::exact_path::{
    ExactPathConfig, ExactPathEdit, ExactPathError, InvalidMoveReason, run_exact_path,
};
use kiln_driver::front_end::{FrontEndError, FrontEndOptions, run_front_end};
use kiln_driver::llvm::{LlvmInstall, Origin};
use kiln_driver::rsp::RspError;
use kiln_driver::session::{SessionRefused, with_eval_session};
use kiln_driver::{Io, SharedWriter, run_as};
use kiln_source::WorkDir;

struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let serial = NEXT.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("kiln-compiler-id-{}-{serial}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn executable(path: &Path, bytes: &[u8]) {
    fs::write(path, bytes).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn u16_at(out: &mut [u8], at: usize, value: u16) {
    out[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn u32_at(out: &mut [u8], at: usize, value: u32) {
    out[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn u64_at(out: &mut [u8], at: usize, value: u64) {
    out[at..at + 8].copy_from_slice(&value.to_le_bytes());
}

/// A synthetic ELF section table with the evidence contained in Debian's
/// Clang executable. It deliberately has no code to run.
fn clang_elf(major: u32) -> Vec<u8> {
    clang_elf_with_major(Some(major))
}

fn clang_elf_with_major(major: Option<u32>) -> Vec<u8> {
    const NAMES: &[u8] = b"\0.shstrtab\0.dynstr\0.dynsym\0.dynamic\0";
    let mut strings = vec![0];
    let symbol = strings.len() as u32;
    strings.extend_from_slice(b"_Z10clang_mainiPPcRKN4llvm11ToolContextE\0");
    let mut symbols = [0; 24];
    u32_at(&mut symbols, 0, symbol);
    symbols[4] = 0x12;
    u16_at(&mut symbols, 6, 1);
    let mut dynamic = [0; 48];
    if let Some(major) = major {
        let clang_lib = strings.len() as u64;
        strings.extend_from_slice(format!("libclang-cpp.so.{major}.1\0").as_bytes());
        let llvm_lib = strings.len() as u64;
        strings.extend_from_slice(format!("libLLVM.so.{major}.1\0").as_bytes());
        u64_at(&mut dynamic, 0, 1);
        u64_at(&mut dynamic, 8, clang_lib);
        u64_at(&mut dynamic, 16, 1);
        u64_at(&mut dynamic, 24, llvm_lib);
    }

    elf_with_sections(&[
        (1, 3, 0, 0, NAMES),
        (11, 3, 0, 0, strings.as_slice()),
        (19, 11, 2, 24, &symbols),
        (27, 6, 2, 16, &dynamic),
    ])
}

// The x86-64 layout: `COLLECT_GCC_OPTIONS=` is only an unterminated chunk.
fn gcc_elf() -> Vec<u8> {
    elf_with_sections(&[
        (1, 3, 0, 0, b"\0.shstrtab\0.rodata\0"),
        (
            11,
            1,
            0,
            0,
            b"gcc driver version %s %sexecuting gcc version %s\n\0%s %s%s\n\0\0\x0014.2.0\0\
              Configured with: %s\n\0Thread model: %s\n\0gcc version %s %s\n\0\
              x86_64-linux-gnuCOLLECT_GCC_OPTI\xff\0",
        ),
    ])
}

fn elf_with_sections(entries: &[(u32, u32, u32, u64, &[u8])]) -> Vec<u8> {
    let count = entries.len() + 1;
    let mut elf = vec![0; 64];
    elf[..7].copy_from_slice(b"\x7fELF\x02\x01\x01");
    u16_at(&mut elf, 16, 3);
    u64_at(&mut elf, 24, 1);
    u16_at(&mut elf, 58, 64);
    u16_at(&mut elf, 60, count as u16);
    u16_at(&mut elf, 62, 1);
    let mut sections = vec![0; count * 64];
    for (index, &(name, kind, link, entry_size, contents)) in entries.iter().enumerate() {
        let at = (index + 1) * 64;
        u32_at(&mut sections, at, name);
        u32_at(&mut sections, at + 4, kind);
        u64_at(&mut sections, at + 24, elf.len() as u64);
        u64_at(&mut sections, at + 32, contents.len() as u64);
        u32_at(&mut sections, at + 40, link);
        u64_at(&mut sections, at + 56, entry_size);
        elf.extend_from_slice(contents);
    }
    let section_offset = elf.len() as u64;
    u64_at(&mut elf, 40, section_offset);
    elf.extend(sections);
    elf
}

#[test]
fn legacy_installed_dir_skips_empty_path_entries_without_changing_driver_real() {
    let scratch = Scratch::new();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let alternate = scratch.0.join("alternate");
    fs::create_dir(&alternate).unwrap();
    executable(&alternate.join("clang"), &clang_elf(18));
    let env = Environment::fixed([("PATH", ":alternate")]);
    for major in [18, 19] {
        executable(&scratch.0.join("clang"), &clang_elf(major));
        let identity = identify_compiler("clang", &cwd, &env, None);
        assert_eq!(identity.driver_real.value(), Some(&scratch.0.join("clang")));
        let expected = if major == 18 { &alternate } else { &scratch.0 };
        assert_eq!(identity.installed_dir.value(), Some(expected));
    }
    executable(&scratch.0.join("clang"), &clang_elf(18));
    let env = Environment::fixed([("PATH", ":")]);
    let no_other = identify_compiler("clang", &cwd, &env, None);
    assert_eq!(no_other.installed_dir.value(), Some(&scratch.0));
}

#[test]
fn debian_symlinks_and_a_symlink_farm_resolve_to_the_same_installation() {
    let scratch = Scratch::new();
    let prefix = scratch.0.join("usr/lib/llvm-19");
    let installed = prefix.join("bin");
    fs::create_dir_all(&installed).unwrap();
    fs::create_dir(scratch.0.join("usr/bin")).unwrap();
    fs::create_dir(scratch.0.join("farm")).unwrap();
    executable(&installed.join("clang"), &clang_elf(19));
    symlink("clang", installed.join("clang++")).unwrap();
    symlink("../lib/llvm-19/bin/clang++", scratch.0.join("usr/bin/clang++-19")).unwrap();
    symlink("../usr/lib/llvm-19/bin/clang++", scratch.0.join("farm/clang++")).unwrap();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let mut args = Args::parse_as("clang++-19", &["-fclang-compat=22".to_owned()]);
    args.env = Environment::fixed([("PATH", "usr/bin")]);
    let selected = LlvmInstall { dir: prefix, major: 19, origin: Origin::Flag };
    let from_path = args.compiler_identity(&cwd, Some(&selected));
    let from_farm = identify_compiler("farm/clang++", &cwd, &args.env, Some(&selected));
    assert_eq!(from_path, from_farm);
    assert_eq!(from_path.family.value(), Some(&CompilerFamily::Clang));
    assert_eq!(from_path.driver_real.value(), Some(&installed.join("clang")));
    assert_eq!(from_path.installed_dir.value(), Some(&installed));
    assert_eq!(from_path.major, Fact::Known { value: 19, evidence: Evidence::ClangLibrary });
    assert_eq!(from_path.llvm_major, Fact::Known { value: 19, evidence: Evidence::LlvmLibrary });
    assert_eq!(from_path.selected.value(), Some(&true));
    assert_eq!(from_path.driver_mode.value(), Some(&DriverMode::Gxx));
    assert_eq!(from_path.compat_for_command(), Some(19));
    assert_eq!(args.predef.clang_compat.major(), 22);

    let invoked = Args::parse_as("farm/clang++", &[]);
    assert_eq!(invoked.compiler_identity(&cwd, Some(&selected)), from_farm);
}

#[test]
fn installed_directory_uses_the_clang_version_and_original_command_options() {
    let scratch = Scratch::new();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    fs::create_dir(scratch.0.join("farm")).unwrap();
    for major in [18, 19] {
        let file = format!("bin/clang-{major}");
        fs::create_dir_all(scratch.0.join("bin")).unwrap();
        executable(&scratch.0.join(&file), &clang_elf(major));
        let invoked = format!("farm/clang++-{major}");
        symlink(format!("../{file}"), scratch.0.join(&invoked)).unwrap();
        let identity = Args::parse_as(&invoked, &[]).compiler_identity(&cwd, None);
        let (dir, evidence) = if major == 18 {
            ("farm", Evidence::InvocationDirectory)
        } else {
            ("bin", Evidence::DriverDirectory)
        };
        assert_eq!(identity.driver_real.value(), Some(&scratch.0.join(&file)));
        assert_eq!(identity.installed_dir, Fact::Known { value: scratch.0.join(dir), evidence });

        let query = |args: &[&str]| {
            Args::parse_as(&invoked, &args.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>())
                .compiler_identity(&cwd, None)
        };
        for args in [
            &["-no-canonical-prefixes"][..],
            &["-canonical-prefixes", "-no-canonical-prefixes"],
            &["-no-canonical-prefixes", "-Wp,-canonical-prefixes"],
        ] {
            let without = query(args);
            assert_eq!(without.driver_real, identity.driver_real);
            assert_eq!(without.installed_dir, Fact::Unknown(UnknownReason::NonCanonicalPrefixes));
        }
        let restored = query(&["-no-canonical-prefixes", "-canonical-prefixes"]);
        assert_eq!(restored.installed_dir, identity.installed_dir);
        assert_eq!(
            query(&["-ccc-install-dir", "another"]).installed_dir,
            Fact::Unknown(UnknownReason::InstallDirectoryOverride)
        );
        assert_eq!(
            query(&["-ccc-install-dir=another"]).installed_dir,
            Fact::Unknown(UnknownReason::InstallDirectoryOverride)
        );
        assert_eq!(
            query(&["@options.rsp"]).installed_dir,
            Fact::Unknown(UnknownReason::UnexpandedResponseFile)
        );
    }
}

#[test]
fn only_supported_modes_are_reported_and_llvm_multicall_needs_a_clang_name() {
    let scratch = Scratch::new();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let env = Environment::fixed([("PATH", ".")]);
    executable(&scratch.0.join("clang"), &clang_elf(19));
    executable(&scratch.0.join("llvm-driver"), &clang_elf(19));
    executable(&scratch.0.join("llvm"), &clang_elf(22));
    for name in ["clang-cl-19", "clang-cpp", "clang-dxc", "flang", "flang-new"] {
        symlink("clang", scratch.0.join(name)).unwrap();
        let identity = identify_compiler(name, &cwd, &env, None);
        assert_eq!(identity.compat_for_command(), Some(19), "{name}");
        assert_eq!(identity.driver_mode, Fact::Unknown(UnknownReason::UnsupportedDriverMode));
    }
    symlink("llvm-driver", scratch.0.join("llvm-ar")).unwrap();
    let ar = identify_compiler("llvm-ar", &cwd, &env, None);
    assert_eq!(ar.family, Fact::Unknown(UnknownReason::UnrecognizedDriver));
    assert_eq!(ar.driver_real.value(), Some(&scratch.0.join("llvm-driver")));
    symlink("llvm-driver", scratch.0.join("clang-c++-19")).unwrap();
    let clang = identify_compiler("clang-c++-19", &cwd, &env, None);
    assert_eq!(clang.compat_for_command(), Some(19));
    assert_eq!(clang.driver_mode.value(), Some(&DriverMode::Gxx));
    symlink("llvm", scratch.0.join("llvm-strip")).unwrap();
    let strip = identify_compiler("llvm-strip", &cwd, &env, None);
    assert_eq!(strip.family, Fact::Unknown(UnknownReason::UnrecognizedDriver));
    assert_eq!(strip.driver_real.value(), Some(&scratch.0.join("llvm")));
    symlink("llvm", scratch.0.join("clang++-tot")).unwrap();
    let tagged = identify_compiler("clang++-tot", &cwd, &env, None);
    assert_eq!(tagged.compat_for_command(), Some(22));
    assert_eq!(tagged.driver_mode.value(), Some(&DriverMode::Gxx));
}

#[test]
fn clang_driver_mode_matches_the_name_and_last_original_override() {
    let scratch = Scratch::new();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let fixed_env = Environment::fixed([("PATH", ".")]);
    let query = |name: &str, flags: &[&str]| {
        let mut args =
            Args::parse_as(name, &flags.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>());
        args.env = fixed_env.clone();
        args.compiler_identity(&cwd, None).driver_mode
    };
    executable(&scratch.0.join("clang"), &clang_elf(19));
    executable(&scratch.0.join("clang-22"), &clang_elf(22));
    for (name, target, mode) in [
        ("clang++-tot", "clang", Some(DriverMode::Gxx)),
        ("clang++3.5.exe", "clang", Some(DriverMode::Gxx)),
        ("vendor-clang-c++-tot-19", "clang", Some(DriverMode::Gcc)),
        ("vendor-clang-g++-tot", "clang", Some(DriverMode::Gxx)),
        ("clang-cl-tot", "clang", None),
        ("clang-cpp-tot", "clang", None),
        ("clang-dxc-tot", "clang", None),
        ("flang-new-19", "clang", Some(DriverMode::Gcc)),
        ("flang-new-22", "clang-22", None),
        ("c++-19", "clang", Some(DriverMode::Gxx)),
    ] {
        symlink(target, scratch.0.join(name)).unwrap();
        let found = query(name, &[]);
        assert_eq!(found.value().copied(), mode, "{name}");
        if mode.is_none() {
            assert_eq!(found, Fact::Unknown(UnknownReason::UnsupportedDriverMode));
        }
    }
    for (name, flags, value) in [
        ("clang", &["--driver-mode=cl", "--driver-mode=g++"][..], DriverMode::Gxx),
        ("clang++-tot", &["--driver-mode=g++", "--driver-mode=gcc"], DriverMode::Gcc),
        ("clang-cpp-tot", &["--driver-mode=gcc"], DriverMode::Gcc),
        ("clang", &["-o", "--driver-mode=g++"], DriverMode::Gxx),
        ("clang", &["--", "--driver-mode=g++"], DriverMode::Gxx),
    ] {
        assert_eq!(query(name, flags), Fact::Known { value, evidence: Evidence::DriverModeOption });
    }
    for unsupported in ["", "cl", "cpp", "dxc", "flang", "unknown"] {
        let flag = format!("--driver-mode={unsupported}");
        assert_eq!(
            query("clang++-tot", &["--driver-mode=g++", &flag]),
            Fact::Unknown(UnknownReason::UnsupportedDriverMode)
        );
    }
    assert_eq!(query("clang", &["-Wp,--driver-mode=g++"]).value(), Some(&DriverMode::Gcc));
    assert_eq!(
        query("clang", &["--driver-mode=g++", "@args.rsp"]),
        Fact::Unknown(UnknownReason::UnexpandedResponseFile)
    );

    executable(&scratch.0.join("clang++"), &clang_elf(22));
    symlink("clang++", scratch.0.join("cc")).unwrap();
    assert_eq!(
        query("cc", &[]),
        Fact::Known { value: DriverMode::Gxx, evidence: Evidence::CanonicalProgramName }
    );
    assert_eq!(query("cc", &["-no-canonical-prefixes"]).value(), Some(&DriverMode::Gcc));
}

#[test]
fn clang_prefix_mode_is_independent_of_the_install_override_and_literal_at_words() {
    let scratch = Scratch::new();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let env = Environment::fixed([("PATH", ".")]);
    let real = scratch.0.join("clang++");
    let farm = scratch.0.join("foo");
    symlink("clang++", farm).unwrap();

    for major in [19, 22] {
        executable(&real, &clang_elf(major));
        let query = |flags: &[&str], expanded| {
            let flags = flags.iter().map(|arg| (*arg).to_owned()).collect::<Vec<_>>();
            let mut args = if expanded {
                Args::parse_expanded_as("foo", &flags)
            } else {
                Args::parse_as("foo", &flags)
            };
            args.env = env.clone();
            args.compiler_identity(&cwd, None)
        };

        let both = query(&["-no-canonical-prefixes", "-ccc-install-dir", "dir"], false);
        assert_eq!(both.installed_dir, Fact::Unknown(UnknownReason::InstallDirectoryOverride));
        assert_eq!(both.driver_mode.value(), Some(&DriverMode::Gcc));
        let restored = query(
            &["-no-canonical-prefixes", "-ccc-install-dir=dir", "-canonical-prefixes"],
            false,
        );
        assert_eq!(restored.installed_dir, Fact::Unknown(UnknownReason::InstallDirectoryOverride));
        assert_eq!(restored.driver_mode.value(), Some(&DriverMode::Gxx));

        let flags = ["-Xlinker", "@missing.rsp", "-no-canonical-prefixes"];
        let raw = query(&flags, false);
        assert_eq!(raw.driver_mode, Fact::Unknown(UnknownReason::UnexpandedResponseFile));
        let literal = query(&flags, true);
        assert_eq!(literal.installed_dir, Fact::Unknown(UnknownReason::NonCanonicalPrefixes));
        assert_eq!(literal.driver_mode.value(), Some(&DriverMode::Gcc));
        let output = query(&["-o", "@out"], true);
        assert_eq!(output.driver_mode.value(), Some(&DriverMode::Gxx));
        assert_eq!(output.installed_dir.value(), Some(&scratch.0));
    }
}

#[test]
fn renamed_clang_uses_elf_evidence_and_rejects_a_conflicting_resource_major() {
    let scratch = Scratch::new();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let env = Environment::fixed([] as [(&str, &str); 0]);
    let bin = scratch.0.join("bin");
    fs::create_dir(&bin).unwrap();
    executable(&bin.join("renamed"), &clang_elf(22));
    let alias = || identify_compiler("bin/renamed", &cwd, &env, None);
    assert_eq!(alias().major, Fact::Known { value: 22, evidence: Evidence::ClangLibrary });
    let resource = scratch.0.join("lib/clang/19/include");
    fs::create_dir_all(&resource).unwrap();
    fs::write(resource.join("stddef.h"), b"").unwrap();
    assert_eq!(alias().major, Fact::Unknown(UnknownReason::ConflictingVersions));
    assert_eq!(alias().llvm_major.value(), Some(&22));
}

#[test]
fn gcc_driver_mode_uses_the_resolved_binary_name() {
    let scratch = Scratch::new();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let env = Environment::fixed([("PATH", ".")]);
    for (invocation, real, expected) in [
        ("g++", "x86_64-linux-gnu-gcc-14", Some(DriverMode::Gcc)),
        ("gcc", "x86_64-linux-gnu-g++-14", Some(DriverMode::Gxx)),
        ("cc", "x86_64-linux-gnu-cpp-14", None),
    ] {
        executable(&scratch.0.join(real), &gcc_elf());
        symlink(real, scratch.0.join(invocation)).unwrap();
        let identity = identify_compiler(invocation, &cwd, &env, None);
        assert_eq!(identity.family.value(), Some(&CompilerFamily::Gcc));
        assert_eq!(identity.major.value(), Some(&14));
        let fact = expected.map_or(Fact::Unknown(UnknownReason::UnsupportedDriverMode), |value| {
            Fact::Known { value, evidence: Evidence::CanonicalProgramName }
        });
        assert_eq!(identity.driver_mode, fact);
    }
}

#[test]
fn clang_override_environment_invalidates_only_command_dependent_facts() {
    let scratch = Scratch::new();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    executable(&scratch.0.join("clang"), &clang_elf(22));
    for override_options in ["", "+--driver-mode=cl +-ccc-install-dir=/other"] {
        let mut args = Args::parse_as("clang", &["--driver-mode=g++".to_owned()]);
        args.env = Environment::fixed([("PATH", "."), ("CCC_OVERRIDE_OPTIONS", override_options)]);
        for identity in
            [args.compiler_identity(&cwd, None), identify_compiler("clang", &cwd, &args.env, None)]
        {
            assert_eq!(identity.compat_for_command(), Some(22));
            assert_eq!(identity.driver_real.value(), Some(&scratch.0.join("clang")));
            assert_eq!(identity.driver_mode, Fact::Unknown(UnknownReason::ClangOverrideOptions));
            assert_eq!(identity.installed_dir, Fact::Unknown(UnknownReason::ClangOverrideOptions));
        }
    }
}

#[test]
fn wrappers_and_missing_or_non_executable_paths_have_no_proven_family() {
    let scratch = Scratch::new();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let env = Environment::fixed([("PATH", ".")]);
    executable(
        &scratch.0.join("clang++-99"),
        b"#!/bin/sh\necho should-not-run > ran\necho clang version 99.0.0\n",
    );
    executable(&scratch.0.join("ccache"), &clang_elf(19));
    symlink("ccache", scratch.0.join("clang")).unwrap();
    for name in ["clang++-99", "clang"] {
        let identity = identify_compiler(name, &cwd, &env, None);
        assert_eq!(identity.family, Fact::Unknown(UnknownReason::Wrapper));
        assert!(identity.driver_real.value().is_some());
        assert_eq!(identity.compat_for_command(), None);
    }
    assert!(!scratch.0.join("ran").exists());
    let missing = identify_compiler("clang++-19", &cwd, &env, None);
    assert_eq!(missing.family, Fact::Unknown(UnknownReason::NotFound));
    fs::write(scratch.0.join("g++"), clang_elf(19)).unwrap();
    let no_exec = identify_compiler("g++", &cwd, &env, None);
    assert_eq!(no_exec.family, Fact::Unknown(UnknownReason::NotExecutable));
}

#[test]
fn system_clang_and_gcc_are_read_without_running_them() {
    let cwd = WorkDir::process();
    let env = Environment::fixed([] as [(&str, &str); 0]);
    for major in [19, 22] {
        let clang = format!("/usr/bin/clang++-{major}");
        let expected = PathBuf::from(format!("/usr/lib/llvm-{major}/bin/clang"));
        if Path::new(&clang).canonicalize().ok().as_ref() == Some(&expected) {
            let identity = identify_compiler(&clang, &cwd, &env, None);
            assert_eq!(identity.driver_real.value(), Some(&expected));
            assert_eq!(identity.installed_dir.value().map(PathBuf::as_path), expected.parent());
            assert_eq!(identity.compat_for_command(), Some(major));
            assert_eq!(identity.llvm_major.value(), Some(&major));
        }
    }
    if Path::new("/usr/bin/gcc-14").is_file() {
        let identity = identify_compiler("/usr/bin/gcc-14", &cwd, &env, None);
        assert_eq!(identity.family.value(), Some(&CompilerFamily::Gcc));
        assert_eq!(identity.major.value(), Some(&14));
        assert_eq!(identity.compat_for_command(), None);
    }
    if Path::new("/usr/bin/cpp-14").is_file() {
        let identity = identify_compiler("/usr/bin/cpp-14", &cwd, &env, None);
        assert_eq!(identity.family.value(), Some(&CompilerFamily::Gcc));
        assert_eq!(identity.driver_mode, Fact::Unknown(UnknownReason::UnsupportedDriverMode));
    }
}

fn words(words: &[&str]) -> Vec<String> {
    words.iter().map(|s| (*s).to_owned()).collect()
}

#[test]
fn clang_config_search_follows_target_mode_and_invoked_suffix() {
    for major in [16, 19, 22] {
        let scratch = Scratch::new();
        let installed = scratch.0.join("bin");
        fs::create_dir(&installed).unwrap();
        executable(&installed.join("clang"), &clang_elf(major));
        symlink("clang", installed.join("clang-g++-tot")).unwrap();
        let cwd = WorkDir::at(&scratch.0).unwrap();
        let args = |flags: &[&str]| {
            let mut args = Args::parse_as("bin/clang-g++-tot", &words(flags));
            args.env = Environment::fixed([] as [(&str, &str); 0]);
            args
        };
        let assess = |args: &Args| {
            let identity = args.compiler_identity(&cwd, None);
            args.clang_config_assessment(&identity).unwrap()
        };
        let assert_candidate = |args: &Args, name: Option<&str>| {
            assert_eq!(
                assess(args),
                ClangConfigAssessment::DriverDirectoryOnly {
                    directory: installed.clone(),
                    candidate: name.map(|name| installed.join(name)),
                },
            );
        };
        let flags = args(&["--target=x86_64-linux-gnu"]);
        fs::write(installed.join("aarch64-unknown-linux-gnu.cfg"), b"-DOTHER=1").unwrap();
        fs::write(installed.join("clang.cfg"), b"-DC=1").unwrap();
        assert_candidate(&flags, None);
        let by_target = "x86_64-unknown-linux-gnu.cfg";
        fs::write(installed.join(by_target), b"-DTARGET=1").unwrap();
        assert_candidate(&flags, Some(by_target));
        fs::write(installed.join("clang-g++.cfg"), b"-DSUFFIX=1").unwrap();
        assert_candidate(&flags, Some("clang-g++.cfg"));
        let by_suffix = "x86_64-unknown-linux-gnu-clang-g++.cfg";
        fs::write(installed.join(by_suffix), b"-DCOMBINED_SUFFIX=1").unwrap();
        assert_candidate(&flags, Some(by_suffix));
        let by_mode = "x86_64-unknown-linux-gnu-clang++.cfg";
        fs::write(installed.join(by_mode), b"-DCOMBINED_MODE=1").unwrap();
        assert_candidate(&flags, Some(by_mode));
        let gcc_mode = args(&["-target", "x86_64-linux-gnu", "--driver-mode=gcc"]);
        assert_candidate(&gcc_mode, Some(by_suffix));
        let by_gcc_mode = "x86_64-unknown-linux-gnu-clang.cfg";
        fs::write(installed.join(by_gcc_mode), b"-DCOMBINED_GCC=1").unwrap();
        assert_candidate(&gcc_mode, Some(by_gcc_mode));
        let last = args(&["--target=x86_64-linux-gnu", "--driver-mode=gcc", "--driver-mode=g++"]);
        assert_candidate(&last, Some(by_mode));
        let forwarded = args(&["--target=x86_64-linux-gnu", "-Wp,--driver-mode=gcc"]);
        assert_candidate(&forwarded, Some(by_mode));
        assert_eq!(assess(&args(&["--no-default-config"])), ClangConfigAssessment::Disabled);
        let mut env_disabled = args(&[]);
        env_disabled.env = Environment::fixed([("CLANG_NO_DEFAULT_CONFIG", "1")]);
        assert_eq!(assess(&env_disabled), ClangConfigAssessment::Disabled);
    }
}

#[test]
fn clang_config_uses_the_real_driver_directory_even_through_clang_18() {
    let scratch = Scratch::new();
    let installed = scratch.0.join("bin");
    let farm = scratch.0.join("farm");
    fs::create_dir(&installed).unwrap();
    fs::create_dir(&farm).unwrap();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    symlink("../bin/clang", farm.join("clang++")).unwrap();
    fs::write(farm.join("clang++.cfg"), b"-DLOCAL_CONFIG=1").unwrap();
    let mut args = Args::parse_as("farm/clang++", &[]);
    args.env = Environment::fixed([] as [(&str, &str); 0]);
    let cfg = installed.join("clang++.cfg");
    for major in [16, 18, 19, 22] {
        executable(&installed.join("clang"), &clang_elf(major));
        let identity = args.compiler_identity(&cwd, None);
        let expected_installed = if major <= 18 { &farm } else { &installed };
        assert_eq!(identity.installed_dir.value(), Some(expected_installed));
        assert_eq!(
            args.clang_config_assessment(&identity).unwrap(),
            ClangConfigAssessment::DriverDirectoryOnly {
                directory: installed.clone(),
                candidate: None
            }
        );
        fs::write(&cfg, b"-DREAL_DRIVER_CONFIG=1").unwrap();
        assert_eq!(
            args.clang_config_assessment(&identity).unwrap(),
            ClangConfigAssessment::DriverDirectoryOnly {
                directory: installed.clone(),
                candidate: Some(cfg.clone())
            }
        );
        fs::remove_file(&cfg).unwrap();
    }
}

#[test]
fn clang_config_unknown_target_and_earlier_compilers() {
    let scratch = Scratch::new();
    executable(&scratch.0.join("clang++"), &clang_elf(15));
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let args = Args::parse_as("./clang++", &[]);
    let path = scratch.0.join("aarch64-unknown-linux-gnu-clang++.cfg");
    fs::write(&path, b"-DCONFIG=1").unwrap();
    assert_eq!(
        args.clang_config_assessment(&args.compiler_identity(&cwd, None)).unwrap(),
        ClangConfigAssessment::NotApplicable,
    );
    executable(&scratch.0.join("clang++"), &clang_elf(22));
    assert_eq!(
        args.clang_config_assessment(&args.compiler_identity(&cwd, None)).unwrap(),
        ClangConfigAssessment::DriverDirectoryOnly {
            directory: scratch.0.clone(),
            candidate: Some(path)
        },
    );
    let mut injected = args;
    for value in ["", "+--config=example.cfg"] {
        injected.env = Environment::fixed([("CCC_OVERRIDE_OPTIONS", value)]);
        let identity = injected.compiler_identity(&cwd, None);
        assert_eq!(identity.installed_dir, Fact::Unknown(UnknownReason::ClangOverrideOptions));
        assert!(matches!(
            injected.clang_config_assessment(&identity),
            Err(ClangConfigError::Environment("CCC_OVERRIDE_OPTIONS")),
        ));
    }
}

#[test]
fn clang_config_searches_a_proven_clang_without_a_version() {
    let scratch = Scratch::new();
    executable(&scratch.0.join("clang"), &clang_elf_with_major(None));
    let config = scratch.0.join("clang.cfg");
    fs::write(&config, b"-DFROM_STATIC_CLANG_DIR").unwrap();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let mut args = Args::parse_as("./clang", &[]);
    args.env = Environment::fixed([] as [(&str, &str); 0]);
    let identity = args.compiler_identity(&cwd, None);
    assert_eq!(identity.family.value(), Some(&CompilerFamily::Clang));
    assert_eq!(identity.major, Fact::Unknown(UnknownReason::VersionUnavailable));
    assert_eq!(identity.installed_dir, Fact::Unknown(UnknownReason::VersionUnavailable));
    assert_eq!(
        args.clang_config_assessment(&identity).unwrap(),
        ClangConfigAssessment::DriverDirectoryOnly {
            directory: scratch.0.clone(),
            candidate: Some(config),
        }
    );
}

#[test]
fn clang_config_searches_any_cfg_for_unexpanded_response_files() {
    let scratch = Scratch::new();
    let installed = scratch.0.join("bin");
    let farm = scratch.0.join("farm");
    fs::create_dir(&installed).unwrap();
    fs::create_dir(&farm).unwrap();
    symlink("../bin/clang", farm.join("clang++")).unwrap();
    fs::write(farm.join("clang++.cfg"), b"-DINVOCATION_ONLY").unwrap();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    let candidate = installed.join("aarch64-unknown-linux-gnu-clang-cl.cfg");
    for major in [Some(15), Some(16), Some(22), None] {
        executable(&installed.join("clang"), &clang_elf_with_major(major));
        let mut args =
            Args::parse_as("farm/clang++", &words(&["--target=x86_64-linux-gnu", "@command.rsp"]));
        args.env = Environment::fixed([] as [(&str, &str); 0]);
        let identity = args.compiler_identity(&cwd, None);
        assert_eq!(identity.family.value(), Some(&CompilerFamily::Clang));
        assert_eq!(identity.major.value().copied(), major);
        let assess = || args.clang_config_assessment(&identity).unwrap();
        if major == Some(15) {
            fs::write(&candidate, b"-DOTHER_MODE").unwrap();
            assert_eq!(assess(), ClangConfigAssessment::NotApplicable);
        } else {
            assert_eq!(identity.driver_mode, Fact::Unknown(UnknownReason::UnexpandedResponseFile));
            assert_eq!(
                assess(),
                ClangConfigAssessment::Unknown(UnknownReason::UnexpandedResponseFile)
            );
            fs::write(&candidate, b"-DOTHER_MODE").unwrap();
            assert_eq!(
                assess(),
                ClangConfigAssessment::DriverDirectoryOnly {
                    directory: installed.clone(),
                    candidate: Some(candidate.clone()),
                }
            );
        }
        fs::remove_file(&candidate).unwrap();
    }
}

#[test]
fn clang_config_records_why_the_compiler_is_unknown() {
    let scratch = Scratch::new();
    let cwd = WorkDir::at(&scratch.0).unwrap();
    executable(&scratch.0.join("wrapper"), b"#!/bin/sh\nexit 1\n");
    executable(&scratch.0.join("gcc-14"), &gcc_elf());
    for (argv0, expected) in [
        ("./wrapper", ClangConfigAssessment::Unknown(UnknownReason::Wrapper)),
        ("./missing", ClangConfigAssessment::Unknown(UnknownReason::NotFound)),
        ("clang", ClangConfigAssessment::Unknown(UnknownReason::PathUnset)),
        ("./gcc-14", ClangConfigAssessment::NotApplicable),
    ] {
        let mut args = Args::parse_as(argv0, &[]);
        args.env = Environment::fixed([] as [(&str, &str); 0]);
        let identity = args.compiler_identity(&cwd, None);
        assert_eq!(args.clang_config_assessment(&identity).unwrap(), expected);
    }
}

#[test]
fn clang_config_refusal_precedes_compilation_on_the_library_and_cli_paths() {
    let scratch = Scratch::new();
    let installed = scratch.0.join("bin");
    fs::create_dir(&installed).unwrap();
    fs::create_dir(scratch.0.join("farm")).unwrap();
    fs::create_dir(scratch.0.join("job")).unwrap();
    executable(&installed.join("clang"), &clang_elf(19));
    symlink("../bin/clang", scratch.0.join("farm/clang++")).unwrap();
    fs::write(scratch.0.join("job/main.cc"), b"int main() { return 0; }").unwrap();
    fs::write(scratch.0.join("farm/clang++.cfg"), b"-DSYMLINK_CONFIG").unwrap();
    let opts = || {
        let mut options = FrontEndOptions::default();
        options.working_directory = Some(scratch.0.clone());
        options.environment = Environment::fixed([("PATH", "farm")]);
        options.own_thread = false;
        options
    };
    let command = |more: &[&str]| {
        [words(&["-fsyntax-only", "-working-directory", "job", "main.cc"]), words(more)].concat()
    };
    let run = |more: &[&str]| run_front_end("clang++", &command(more), opts(), |_| ()).unwrap();
    let config = installed.join("clang++.cfg");
    fs::create_dir(&config).unwrap();
    let clean = run(&[]);
    assert_eq!(clean.value, Some(()), "{clean:?}");
    let restored = ["-no-canonical-prefixes", "-canonical-prefixes"];
    assert_eq!(run(&restored).value, Some(()));
    fs::remove_dir(&config).unwrap();
    symlink("../farm/clang++.cfg", &config).unwrap();
    for flags in
        [&[][..], &restored, &["-Xclang", "--no-default-config"], &["-Wp,--no-default-config"]]
    {
        let refused = run(flags);
        assert_eq!(refused.value, None);
        assert_eq!(refused.driver_errors, 1);
        let error = refused.first_error.unwrap();
        assert_eq!(error.id, Some(DiagId::drv_clang_default_config));
        assert_eq!(error.args, [config.to_str().unwrap()]);
    }
    assert_eq!(run(&["--no-default-config"]).value, Some(()));
    let mut overridden = opts();
    overridden.environment = Environment::fixed([("PATH", "farm"), ("CCC_OVERRIDE_OPTIONS", "")]);
    let refused =
        run_front_end("clang++", &command(&["--no-default-config"]), overridden, |_| ()).unwrap();
    assert_eq!(refused.value, None);
    assert_eq!(refused.first_error.unwrap().id, Some(DiagId::drv_clang_config_environment));
    fs::write(scratch.0.join("disable.rsp"), b"--no-default-config").unwrap();
    assert_eq!(run(&["@disable.rsp"]).value, Some(()));

    for flags in [
        &["--config=other.cfg"][..],
        &["--config", "other.cfg"],
        &["--config-user-dir=other"],
        &["--config-system-dir=other"],
        &["-no-canonical-prefixes"],
        &["-canonical-prefixes", "-no-canonical-prefixes"],
        &["-ccc-install-dir", "other"],
        &["-ccc-install-dir=other"],
    ] {
        let mut with_disabled = vec!["--no-default-config"];
        with_disabled.extend_from_slice(flags);
        let refused = run(&with_disabled);
        assert_eq!(refused.value, None);
        assert_eq!(refused.driver_errors, 1);
        assert_eq!(refused.first_error.unwrap().id, Some(DiagId::drv_clang_config_option));
    }

    let cli = || Io {
        stdout: Box::new(std::io::sink()),
        stderr: SharedWriter::new(std::io::sink()),
        stdin: Box::new(std::io::empty()),
    };
    let argv0 = scratch.0.join("farm/clang++");
    assert_eq!(run_as(argv0.to_str().unwrap(), &words(&["--help"]), cli()), 1);
    assert_eq!(
        run_as(argv0.to_str().unwrap(), &words(&["--help", "--no-default-config"]), cli()),
        0,
    );
    let source = scratch.0.join("job/main.cc");
    let mut scan = words(&["--", argv0.to_str().unwrap(), "-c", source.to_str().unwrap()]);
    assert_eq!(run_as("kiln-scan-deps", &scan, cli()), 1);
    scan.push("--no-default-config".to_owned());
    assert_eq!(run_as("kiln-scan-deps", &scan, cli()), 0);
}

#[test]
fn clang_config_refuses_after_expansion_leaves_literal_at_operands() {
    let scratch = Scratch::new();
    let clang = scratch.0.join("clang++");
    executable(&clang, &clang_elf(22));
    let config = scratch.0.join("clang++.cfg");
    fs::write(&config, b"-DFROM_CONFIG").unwrap();
    fs::write(scratch.0.join("main.cc"), b"int main() { return 0; }").unwrap();
    let disable = scratch.0.join("disable.rsp");
    fs::write(&disable, b"--no-default-config").unwrap();
    let disable = format!("@{}", disable.display());
    let clang = clang.to_str().unwrap();
    let run = |args: &[&str]| {
        let path = ["-fsyntax-only", "main.cc"];
        let command =
            path.into_iter().chain(args.iter().copied()).map(str::to_owned).collect::<Vec<_>>();
        let mut opts = FrontEndOptions::default();
        opts.working_directory = Some(scratch.0.clone());
        opts.environment = Environment::fixed([] as [(&str, &str); 0]);
        opts.own_thread = false;
        run_front_end(clang, &command, opts, |_| ()).unwrap()
    };
    let cli = || Io {
        stdout: Box::new(std::io::sink()),
        stderr: SharedWriter::new(std::io::sink()),
        stdin: Box::new(std::io::empty()),
    };
    for [option, operand] in [["-Xlinker", "missing.rsp"], ["-o", "out"], ["-MF", "x.d"]] {
        let operand = format!("@{}", scratch.0.join(operand).display());
        let refused = run(&[option, &operand]);
        assert_eq!(refused.value, None);
        assert_eq!(refused.driver_errors, 1);
        let error = refused.first_error.unwrap();
        assert_eq!(error.id, Some(DiagId::drv_clang_default_config));
        assert_eq!(error.args, [config.to_str().unwrap()]);
        assert_eq!(run_as(clang, &words(&["--help", option, &operand]), cli()), 1);
        assert_eq!(run(&[option, &operand, &disable]).value, Some(()));
        assert_eq!(run_as(clang, &words(&["--help", option, &operand, &disable]), cli()), 0);
    }
    let refused =
        run(&["-Xlinker", "@missing.rsp", "-canonical-prefixes", "-no-canonical-prefixes"]);
    let error = refused.first_error.unwrap();
    assert_eq!(error.id, Some(DiagId::drv_clang_config_option));
    assert_eq!(error.args, ["-no-canonical-prefixes"]);
    let source = scratch.0.join("main.cc");
    let scan = ["--", clang, "-c", source.to_str().unwrap(), "-o", "@out"];
    assert_eq!(run_as("kiln-scan-deps", &words(&scan), cli()), 1);
}

fn capturing_io(stderr: &SharedBuffer) -> Io {
    Io {
        stdout: Box::new(std::io::sink()),
        stderr: SharedWriter::new(stderr.clone()),
        stdin: Box::new(std::io::empty()),
    }
}

fn config_test_options() -> FrontEndOptions {
    let mut options = FrontEndOptions::default();
    options.environment = Environment::fixed([] as [(&str, &str); 0]);
    options.own_thread = false;
    options.decl_extents = true;
    options.record_lookups = true;
    options
}

fn exact_path_config_refusal(program: &str, original: &[&str], command: &[String]) -> String {
    let error = run_front_end("kiln++", &words(original), config_test_options(), |fe| {
        let config = ExactPathConfig::from_front_end(fe);
        run_exact_path(
            fe.ast,
            fe.sm,
            &config,
            program,
            command,
            config_test_options(),
            &ExactPathEdit::default(),
            |_| (),
        )
    })
    .unwrap()
    .value
    .unwrap()
    .unwrap_err();
    let ExactPathError::InvalidMove {
        reason: InvalidMoveReason::DiagnosticErrorMismatch,
        detail,
        ..
    } = error
    else {
        panic!("{error:?}");
    };
    detail
}

#[test]
fn windows_quoted_responses_keep_config_evidence_unexpanded() {
    let scratch = Scratch::new();
    let clang = scratch.0.join("clang++");
    let clang_cl = scratch.0.join("clang-cl");
    executable(&clang, &clang_elf(22));
    symlink(&clang, &clang_cl).unwrap();
    let clang = clang.to_str().unwrap();
    let clang_cl = clang_cl.to_str().unwrap();
    let config = scratch.0.join("clang++.cfg");
    fs::write(&config, b"-DFROM_CONFIG").unwrap();
    let source = scratch.0.join("main.cc");
    fs::write(&source, b"namespace proof {}").unwrap();
    let base_command = ["-fsyntax-only", source.to_str().unwrap()];
    let rsp = scratch.0.join("flags.rsp");
    fs::write(&rsp, "-I'\"' --no-default-config -I'\"'").unwrap();
    let rsp_word = format!("@{}", rsp.display());
    let windows = "--rsp-quoting=windows";
    let cl_mode = "--driver-mode=cl";
    let binary = |program: &str, command: &[String]| {
        Command::new(env!("CARGO_BIN_EXE_kiln")).arg0(program).args(command).output().unwrap()
    };
    for (program, operands) in [
        (clang, &["-Xlinker", windows][..]),
        (clang, &["-o", windows]),
        (clang, &["-MF", windows]),
        (clang, &["-o", cl_mode]),
        (clang, &["-Xlinker", cl_mode]),
        (clang, &["--no-default-config", "-Xlinker", windows]),
        (clang_cl, &[]),
    ] {
        let command = [words(&base_command), words(operands), words(&[&rsp_word])].concat();
        let report = run_front_end(program, &command, config_test_options(), |_| ()).unwrap();
        assert_eq!(report.driver_errors, 1, "{program} {operands:?}: {report:?}");
        let error = report.first_error.unwrap();
        assert_eq!(error.id, Some(DiagId::drv_clang_default_config));
        assert_eq!(error.args, [config.to_str().unwrap()]);

        let err = SharedBuffer::new();
        assert_eq!(run_as(program, &command, capturing_io(&err)), 1);
        assert!(err.contents().contains(config.to_str().unwrap()), "{}", err.contents());
        let output = binary(program, &command);
        let text = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{program} {operands:?}: {text}");
        assert!(text.contains(config.to_str().unwrap()), "{program} {operands:?}: {text}");
    }

    let late = scratch.0.join("late.rsp");
    let missing_word = format!("@{}", scratch.0.join("missing.rsp").display());
    fs::write(&late, format!("{windows} --no-default-config -Xlinker {missing_word}")).unwrap();
    let late_word = format!("@{}", late.display());
    for operands in [&["-Xlinker", windows, "--rsp-quoting=posix", &rsp_word][..], &[&late_word]] {
        let command = [words(&base_command), words(operands)].concat();
        let output = binary(clang, &command);
        assert!(
            output.status.success(),
            "{operands:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let command = [words(&base_command), words(&["-Xlinker", windows, &rsp_word])].concat();
    let detail = exact_path_config_refusal(clang, &base_command, &command);
    assert!(detail.contains(config.to_str().unwrap()), "{detail}");

    // The Linux scanner expands the command with GNU quoting.
    let scanner = words(&["--", clang, "-c", base_command[1], "-Xlinker", windows, &rsp_word]);
    let err = SharedBuffer::new();
    assert_eq!(run_as("kiln-scan-deps", &scanner, capturing_io(&err)), 0, "{}", err.contents());

    // A Clang driver renamed to a scanner name is still a compiler command
    // when passed to the front-end library.
    let renamed = scratch.0.join("clang-scan-deps");
    symlink(clang, &renamed).unwrap();
    let report =
        run_front_end(renamed.to_str().unwrap(), &command, config_test_options(), |_| ()).unwrap();
    assert_eq!(report.first_error.unwrap().id, Some(DiagId::drv_clang_default_config));

    fs::remove_file(&config).unwrap();
    for (program, command, expected) in [
        (clang, command, "Windows-quoted response files"),
        (clang_cl, words(&base_command), "clang-cl driver mode"),
    ] {
        let err = SharedBuffer::new();
        assert_eq!(run_as(program, &command, capturing_io(&err)), 1);
        assert!(err.contents().contains(expected), "{}", err.contents());
    }
}

#[test]
fn clang_config_uses_clangs_response_file_words() {
    let scratch = Scratch::new();
    let clang = scratch.0.join("clang++");
    executable(&clang, &clang_elf(22));
    let clang = clang.to_str().unwrap();
    let config = scratch.0.join("clang++.cfg");
    fs::write(&config, b"-DFROM_CONFIG").unwrap();
    let source = scratch.0.join("main.cc");
    fs::write(&source, b"namespace proof {}").unwrap();
    let source = source.to_str().unwrap();
    let rsp = scratch.0.join("flags.rsp");
    let rsp_word = format!("@{}", rsp.display());
    let operand = "-o --no-default-config";
    let utf16 = |bom: [u8; 2], encode: fn(u16) -> [u8; 2]| {
        bom.into_iter().chain(operand.encode_utf16().flat_map(encode)).collect::<Vec<_>>()
    };
    let le = utf16([0xff, 0xfe], u16::to_le_bytes);
    let be = utf16([0xfe, 0xff], u16::to_be_bytes);
    for (contents, should_refuse) in [
        (b"-DX\x0b--no-default-config".as_slice(), true),
        (b"-DX\x0c--no-default-config", true),
        ("-DX\u{a0}--no-default-config".as_bytes(), true),
        (b"-o '' --no-default-config", true),
        (b"-DX\x0b--driver-mode=gcc", true),
        (b"-o\0out --no-default-config", true),
        (b"\xef\xbb\xbf-o --no-default-config", true),
        (&le, true),
        (&be, true),
        (b"-o '\0out' --no-default-config", false),
    ] {
        fs::write(&rsp, contents).unwrap();
        let frontend = words(&["-fsyntax-only", source, &rsp_word]);
        let mut options = FrontEndOptions::default();
        options.environment = Environment::fixed([] as [(&str, &str); 0]);
        let report = run_front_end(clang, &frontend, options, |_| ()).unwrap();
        assert_eq!(report.driver_errors, u32::from(should_refuse), "{contents:?}: {report:?}");
        if should_refuse {
            let error = report.first_error.unwrap();
            assert_eq!(error.id, Some(DiagId::drv_clang_default_config), "{contents:?}");
            assert_eq!(error.args, [config.to_str().unwrap()], "{contents:?}");
        } else {
            assert_eq!(report.value, Some(()), "{contents:?}: {report:?}");
        }

        let cli = words(&["--help", &rsp_word]);
        let scan = words(&["--", clang, "-c", source, &rsp_word]);
        for (program, command) in [(clang, cli), ("kiln-scan-deps", scan)] {
            let err = SharedBuffer::new();
            let status = run_as(program, &command, capturing_io(&err));
            let text = err.contents();
            assert_eq!(status, i32::from(should_refuse), "{program} {contents:?}: {text}");
            assert_eq!(
                text.contains("Clang default configuration file"),
                should_refuse,
                "{program} {contents:?}: {text}"
            );
            assert_eq!(text.contains(config.to_str().unwrap()), should_refuse, "{program}: {text}");
        }
    }
}

#[test]
fn clang_config_keeps_unread_response_files_unknown() {
    let scratch = Scratch::new();
    let clang = scratch.0.join("clang++");
    executable(&clang, &clang_elf(22));
    let clang = clang.to_str().unwrap();
    let source = scratch.0.join("main.cc");
    fs::write(&source, b"namespace proof {}").unwrap();
    let rsp = scratch.0.join("dm.rsp");
    fs::write(&rsp, b"--driver-mode=cl").unwrap();
    let rsp = format!("@{}", rsp.display());
    let command = words(&[
        "-fsyntax-only",
        "--target=x86_64-linux-gnu",
        source.to_str().unwrap(),
        "-Xlinker",
        &rsp,
    ]);
    let frontend = || {
        let mut options = FrontEndOptions::default();
        options.response_files = false;
        options.environment = Environment::fixed([] as [(&str, &str); 0]);
        run_front_end(clang, &command, options, |_| ()).unwrap()
    };
    let session =
        || with_eval_session(clang, &command, capturing_io(&SharedBuffer::new()), |r| r.map(drop));
    assert_eq!(frontend().value, Some(()));
    assert_eq!(session(), Ok(()));

    let config = scratch.0.join("clang-cl.cfg");
    fs::write(&config, b"-DFROM_CONFIG").unwrap();
    let refused = frontend();
    assert_eq!(refused.value, None);
    assert_eq!(refused.driver_errors, 1);
    let error = refused.first_error.unwrap();
    assert_eq!(error.id, Some(DiagId::drv_clang_default_config));
    assert_eq!(error.args, [config.to_str().unwrap()]);
    let refused = session();
    let Err(SessionRefused::CommandLine { message }) = refused else { panic!("{refused:?}") };
    assert!(message.contains(config.to_str().unwrap()), "{message}");
}

#[test]
fn clang_config_cannot_use_undecodable_response_files_as_evidence() {
    let scratch = Scratch::new();
    let clang = scratch.0.join("clang++");
    executable(&clang, &clang_elf(22));
    let clang = clang.to_str().unwrap();
    let source = scratch.0.join("main.cc");
    fs::write(&source, b"namespace proof {}").unwrap();
    let rsp = scratch.0.join("bad.rsp");
    fs::write(&rsp, b"@\xff --no-default-config").unwrap();
    let rsp_word = format!("@{}", rsp.display());
    let frontend = words(&["-fsyntax-only", source.to_str().unwrap(), &rsp_word]);
    let result = run_front_end(clang, &frontend, FrontEndOptions::default(), |_| ());
    assert!(
        matches!(result, Err(FrontEndError::ResponseFile(RspError::InvalidUtf8 { path })) if path == rsp)
    );
    let err = SharedBuffer::new();
    assert_eq!(run_as(clang, &words(&["--help", &rsp_word]), capturing_io(&err)), 1);
    assert!(err.contents().contains("is not valid UTF-8"), "{}", err.contents());

    fs::write(
        scratch.0.join("db.json"),
        r#"[{"directory": ".", "file": "main.cc",
              "arguments": ["./clang++", "-c", "main.cc", "-Xlinker",
                            "--rsp-quoting=windows", "-Xlinker", "@bad.rsp"]}]"#,
    )
    .unwrap();
    let scanner = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln-scan-deps");
    let scan = || {
        Command::new(&scanner)
            .args(["-compilation-database", "db.json"])
            .current_dir(&scratch.0)
            .output()
            .unwrap()
    };
    let output = scan();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    fs::write(scratch.0.join("custom.cfg"), b"-DFROM_CONFIG").unwrap();
    let output = scan();
    let text = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{text}");
    assert!(
        text.contains("Clang default configuration file") && text.contains("custom.cfg"),
        "{text}"
    );
}
