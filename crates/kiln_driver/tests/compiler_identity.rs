use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use kiln_driver::args::{Args, DriverMode};
use kiln_driver::compiler_identity::{
    CompilerFamily, Evidence, Fact, UnknownReason, identify_compiler,
};
use kiln_driver::env::Environment;
use kiln_driver::llvm::{LlvmInstall, Origin};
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
    const NAMES: &[u8] = b"\0.shstrtab\0.dynstr\0.dynsym\0.dynamic\0";
    let mut strings = vec![0];
    let symbol = strings.len() as u32;
    strings.extend_from_slice(b"_Z10clang_mainiPPcRKN4llvm11ToolContextE\0");
    let clang_lib = strings.len() as u64;
    strings.extend_from_slice(format!("libclang-cpp.so.{major}.1\0").as_bytes());
    let llvm_lib = strings.len() as u64;
    strings.extend_from_slice(format!("libLLVM.so.{major}.1\0").as_bytes());
    let mut symbols = [0; 24];
    u32_at(&mut symbols, 0, symbol);
    symbols[4] = 0x12;
    u16_at(&mut symbols, 6, 1);
    let mut dynamic = [0; 48];
    u64_at(&mut dynamic, 0, 1);
    u64_at(&mut dynamic, 8, clang_lib);
    u64_at(&mut dynamic, 16, 1);
    u64_at(&mut dynamic, 24, llvm_lib);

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
    let clang = Path::new("/usr/bin/clang++-19");
    let expected = PathBuf::from("/usr/lib/llvm-19/bin/clang");
    if clang.canonicalize().ok().as_ref() == Some(&expected) {
        let identity = identify_compiler("/usr/bin/clang++-19", &cwd, &env, None);
        assert_eq!(identity.driver_real.value(), Some(&expected));
        assert_eq!(identity.installed_dir.value().map(PathBuf::as_path), expected.parent());
        assert_eq!(identity.compat_for_command(), Some(19));
        assert_eq!(identity.llvm_major.value(), Some(&19));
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
