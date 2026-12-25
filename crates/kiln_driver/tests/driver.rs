//! End-to-end driver tests: the command line, exit codes, diagnostics,
//! `-v` against clang's search lists (`resource/include-paths`), `-M*`.
#![forbid(unsafe_code)]

mod scratch;

use std::path::{Path, PathBuf};

use scratch::scratch;

use kiln_diag::SharedBuffer;
use kiln_driver::{Io, SharedWriter, run, run_as};

struct Out {
    code: i32,
    stdout: String,
    stderr: String,
}

fn kiln(args: &[&str], stdin: &str) -> Out {
    kiln_named(None, args, stdin)
}

/// Runs the driver as `argv0` (`None`: [`run`], i.e. `kiln++`).
fn kiln_named(argv0: Option<&str>, args: &[&str], stdin: &str) -> Out {
    let out = SharedBuffer::new();
    let err = SharedBuffer::new();
    let io = Io {
        stdout: Box::new(out.clone()),
        stderr: SharedWriter::new(err.clone()),
        stdin: Box::new(std::io::Cursor::new(stdin.as_bytes().to_vec())),
    };
    let owned: Vec<String> = args.iter().map(|s| (*s).to_owned()).collect();
    let code = match argv0 {
        None => run(&owned, io),
        Some(a) => run_as(a, &owned, io),
    };
    Out { code, stdout: out.contents(), stderr: err.contents() }
}

fn repo() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// WP-2826: an `@file` that exists but cannot be read stops the driver
/// with clang's bare `cannot not open file` (its typo kept), one that
/// names itself with `recursive expansion of`, both exit 1; a missing one
/// stays an input that does not exist; an empty one expands to nothing
/// (spec/driver.md "Response files").
#[test]
fn response_file_errors_like_clang() {
    let d = scratch("rsp-errors");
    std::fs::create_dir_all(d.join("dir")).unwrap();
    std::fs::write(d.join("self.rsp"), format!("-c\n@{}\n", d.join("self.rsp").display())).unwrap();
    std::fs::write(d.join("empty.rsp"), "").unwrap();
    let at = |n: &str| format!("@{}", d.join(n).display());
    let o = kiln(&["-fsyntax-only", &at("dir")], "");
    assert_eq!(o.code, 1);
    assert_eq!(
        o.stderr,
        format!("cannot not open file '{}': Is a directory\n", d.join("dir").display())
    );
    let o = kiln(&["-fsyntax-only", &at("self.rsp")], "");
    assert_eq!(o.code, 1);
    assert_eq!(o.stderr, format!("recursive expansion of: '{}'\n", d.join("self.rsp").display()));
    let o = kiln(&["-fsyntax-only", &at("nope.rsp")], "");
    assert_eq!(o.code, 1);
    assert!(
        o.stderr.contains(&format!("no such file or directory: '{}'", at("nope.rsp"))),
        "{}",
        o.stderr
    );
    let o = kiln(&[&at("empty.rsp"), "--version"], "");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn version_and_no_inputs() {
    let o = kiln(&["--version"], "");
    assert_eq!(o.code, 0);
    assert!(o.stdout.starts_with("kiln version "), "{}", o.stdout);
    let o = kiln(&[], "");
    assert_eq!((o.code, o.stderr.as_str()), (1, "kiln++: error: no input files\n"));
}

/// spec/driver.md "`-v`, `--version`, `--help`": `-print-resource-dir`
/// (and `--print-resource-dir`) prints the resource directory and exits
/// 0 whatever else is given, as clang does; `CMake`'s compiler probe asks
/// for it (WP-667).
#[test]
fn print_resource_dir() {
    for flag in ["-print-resource-dir", "--print-resource-dir"] {
        let o = kiln(&[flag, "-resource-dir", "/some/res"], "");
        assert_eq!((o.code, o.stdout.as_str(), o.stderr.as_str()), (0, "/some/res\n", ""));
    }
    let o = kiln(&["-print-resource-dir", "-c", "/nonexistent.cpp"], "");
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(Path::new(o.stdout.trim_end()).join("include").is_dir(), "{}", o.stdout);
}

/// spec/driver.md "Toolchain probes" (WP-920): `-dumpversion` prints the
/// clang compatibility version, the one `__clang_major__`,
/// `__clang_minor__` and `__clang_patchlevel__` spell (configure probes
/// compare it with clang thresholds), not kiln's own version.
#[test]
fn dumpversion_is_the_clang_compat_version() {
    for (compat, want) in [(None, "22.1.8\n"), (Some("-fclang-compat=19"), "19.1.7\n")] {
        let mut args = vec!["-dumpversion"];
        args.extend(compat);
        let o = kiln(&args, "");
        assert_eq!((o.code, o.stdout.as_str(), o.stderr.as_str()), (0, want, ""));
        let mut args = vec!["-E", "-P", "-"];
        args.extend(compat);
        let o = kiln(&args, "__clang_major__.__clang_minor__.__clang_patchlevel__\n");
        assert_eq!(o.stdout.replace(' ', ""), want);
    }
}

/// WP-4725: invoking kiln through a versioned clang symlink (`clang++-19`)
/// infers `-fclang-compat=19` unless `-fclang-compat=` is passed explicitly,
/// and `-v` reports the compat level and its source.
#[test]
fn clang_compat_inferred_from_program_name_symlink() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let d = scratch("compat-symlink");
    let link = d.join("clang++-19");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_kiln"), &link).unwrap();

    let run_stdin = |exe: &Path, args: &[&str], stdin: &str| {
        let mut child = Command::new(exe)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    };

    // Inferred compat 19 via clang++-19 symlink.
    let (code, stdout, stderr) = run_stdin(&link, &["-E", "-P", "-"], "__clang_major__\n");
    assert_eq!((code, stdout.trim(), stderr.as_str()), (0, "19", ""));
    let (code, stdout, stderr) = run_stdin(&link, &["-v"], "");
    assert_eq!((code, stdout.as_str()), (0, ""));
    assert!(stderr.contains("Clang compat: 19 (program name)\n"), "{stderr}");

    // Explicit -fclang-compat=22 overrides the symlink name.
    let (code, stdout, stderr) =
        run_stdin(&link, &["-E", "-P", "-", "-fclang-compat=22"], "__clang_major__\n");
    assert_eq!((code, stdout.trim(), stderr.as_str()), (0, "22", ""));
    let (code, _, stderr) = run_stdin(&link, &["-v", "-fclang-compat=22"], "");
    assert_eq!(code, 0);
    assert!(stderr.contains("Clang compat: 22 (flag)\n"), "{stderr}");

    // Unversioned kiln++ keeps default 22; --version omits the verbose-only compat line.
    let o = kiln(&["-v"], "");
    assert_eq!(o.code, 0);
    assert!(o.stderr.contains("Clang compat: 22 (default)\n"), "{}", o.stderr);
    let o = kiln(&["--version"], "");
    assert_eq!(o.code, 0);
    assert!(!o.stdout.contains("Clang compat:"), "{}", o.stdout);

    // `-MJ` preserves the program-name-inferred `-fclang-compat=19` so replays
    // against the recorded kiln binary keep compat 19, without duplicating an
    // explicit flag or adding one for the default.
    let src = d.join("a.cpp");
    std::fs::write(&src, "int x = __clang_major__;\n").unwrap();
    let frag_inferred = d.join("inferred.json");
    let (code, _, stderr) = run_stdin(
        &link,
        &["-fsyntax-only", "-MJ", frag_inferred.to_str().unwrap(), src.to_str().unwrap()],
        "",
    );
    assert_eq!((code, stderr.as_str()), (0, ""));
    let text = std::fs::read_to_string(&frag_inferred).unwrap();
    assert!(text.contains("\"--driver-mode=g++\", \"-fclang-compat=19\""), "{text}");

    let frag_explicit = d.join("explicit.json");
    let (code, _, stderr) = run_stdin(
        &link,
        &[
            "-fsyntax-only",
            "-fclang-compat=22",
            "-MJ",
            frag_explicit.to_str().unwrap(),
            src.to_str().unwrap(),
        ],
        "",
    );
    assert_eq!((code, stderr.as_str()), (0, ""));
    let text = std::fs::read_to_string(&frag_explicit).unwrap();
    assert!(!text.contains("\"-fclang-compat=19\""), "{text}");
    assert_eq!(text.matches("\"-fclang-compat=").count(), 1, "{text}");

    let frag_default = d.join("default.json");
    let o =
        kiln(&["-fsyntax-only", "-MJ", frag_default.to_str().unwrap(), src.to_str().unwrap()], "");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    let text = std::fs::read_to_string(&frag_default).unwrap();
    assert!(!text.contains("-fclang-compat="), "{text}");

    std::fs::remove_dir_all(&d).unwrap();
}

/// WP-4729: target-prefixed versioned clang symlinks and clang's `clang-c++-NN`
/// / `clang-g++-NN` driver suffixes infer `-fclang-compat=NN` and select the
/// expected driver mode, while non-clang target-prefixed names stay at default.
#[test]
fn clang_compat_inferred_from_target_prefixed_and_suffix_symlinks() {
    use std::io::Write;
    use std::process::{Command, Stdio};

    let d = scratch("compat-target-symlinks");
    let run_stdin = |exe: &Path, args: &[&str], stdin: &str| {
        let mut child = Command::new(exe)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        (
            out.status.code().unwrap_or(-1),
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    };

    let probe = "#ifdef __cplusplus\nCXX\n#else\nC\n#endif\n__clang_major__\n";

    for (name, want_mode) in [
        ("x86_64-linux-gnu-clang++-19", "CXX"),
        ("aarch64-unknown-linux-gnu-clang-19", "C"),
        ("clang-c++-19", "CXX"),
        ("clang-g++-19", "CXX"),
        ("aarch64-apple-darwin24-clang-c++-19", "CXX"),
        ("x86_64-linux-gnu-clang-g++-19", "CXX"),
    ] {
        let link = d.join(name);
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_kiln"), &link).unwrap();

        let (code, stdout, stderr) = run_stdin(&link, &["-E", "-P", "-"], probe);
        assert_eq!((code, stderr.as_str()), (0, ""), "{name}");
        let lines: Vec<&str> = stdout.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        assert_eq!(lines, [want_mode, "19"], "{name}");

        let (code, stdout, stderr) = run_stdin(&link, &["-v"], "");
        assert_eq!((code, stdout.as_str()), (0, ""), "{name}");
        assert!(stderr.contains("Clang compat: 19 (program name)\n"), "{name}: {stderr}");

        // Explicit -fclang-compat=22 always overrides.
        let (code, stdout, stderr) =
            run_stdin(&link, &["-E", "-P", "-", "-fclang-compat=22"], "__clang_major__\n");
        assert_eq!((code, stdout.trim(), stderr.as_str()), (0, "22", ""), "{name}");
        let (code, _, stderr) = run_stdin(&link, &["-v", "-fclang-compat=22"], "");
        assert_eq!(code, 0, "{name}");
        assert!(stderr.contains("Clang compat: 22 (flag)\n"), "{name}: {stderr}");
    }

    // Non-clang target-prefixed name keeps default 22 silently.
    let gcc_link = d.join("x86_64-linux-gnu-g++-19");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_kiln"), &gcc_link).unwrap();
    let (code, stdout, stderr) = run_stdin(&gcc_link, &["-E", "-P", "-"], "__clang_major__\n");
    assert_eq!((code, stdout.trim(), stderr.as_str()), (0, "22", ""));
    let (code, _, stderr) = run_stdin(&gcc_link, &["-v"], "");
    assert_eq!(code, 0);
    assert!(stderr.contains("Clang compat: 22 (default)\n"), "{stderr}");

    std::fs::remove_dir_all(&d).unwrap();
}

/// WP-4728: invoking `kiln` through a symlink or directory whose path has
/// non-UTF-8 bytes never panics or aborts; `argv[0]` is decoded lossily for
/// driver mode, `-fclang-compat` inference, diagnostic prefixing, and the
/// panic hook.
#[cfg(unix)]
#[test]
fn non_utf8_argv0_does_not_abort() {
    use std::ffi::OsStr;
    use std::io::Write;
    use std::os::unix::ffi::OsStrExt;
    use std::process::{Command, Stdio};

    let d = scratch("non-utf8-argv0");
    let run_stdin = |exe: &Path, args: &[&str], stdin: &str| {
        let mut child = Command::new(exe)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };

    // Non-UTF-8 parent directory with a valid `clang++-19` symlink basename:
    // basename, G++ mode, and compat 19 inference all work identically.
    let bad_dir = d.join(OsStr::from_bytes(b"dir\xff"));
    std::fs::create_dir_all(&bad_dir).unwrap();
    let dir_link = bad_dir.join("clang++-19");
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_kiln"), &dir_link).unwrap();

    let (code, stdout, stderr) = run_stdin(&dir_link, &["--version"], "");
    assert_eq!((code, stderr.as_str()), (Some(0), ""));
    assert!(stdout.starts_with("kiln version "), "{stdout}");

    let (code, stdout, stderr) =
        run_stdin(&dir_link, &["-E", "-P", "-"], "__cplusplus __clang_major__\n");
    assert_eq!((code, stdout.trim(), stderr.as_str()), (Some(0), "201703L 19", ""));

    let (code, _, stderr) = run_stdin(&dir_link, &["-v"], "");
    assert_eq!(code, Some(0));
    assert!(stderr.contains("Clang compat: 19 (program name)\n"), "{stderr}");

    let (code, _, stderr) = run_stdin(&dir_link, &[], "");
    assert_eq!((code, stderr.as_str()), (Some(1), "clang++-19: error: no input files\n"));

    // Non-UTF-8 symlink basenames: never abort; mode follows the lossy name
    // and compat falls back to the default (22).
    let cases: &[(&[u8], bool)] = &[
        (b"kiln\xff++", true),
        (b"\xffclang++-19", true),
        (b"bad\xff", false),
        (b"clang++-19-\xff", false),
        (b"kiln++\xff", false),
    ];
    for &(name, expect_cxx) in cases {
        let link = d.join(OsStr::from_bytes(name));
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_kiln"), &link).unwrap();

        let (code, stdout, stderr) = run_stdin(&link, &["--version"], "");
        assert_eq!((code, stderr.as_str()), (Some(0), ""), "{name:?}");
        assert!(stdout.starts_with("kiln version "), "{name:?}: {stdout}");

        let (code, stdout, stderr) =
            run_stdin(&link, &["-E", "-P", "-"], "__cplusplus __STDC_VERSION__ __clang_major__\n");
        let want =
            if expect_cxx { "201703L __STDC_VERSION__ 22" } else { "__cplusplus 201710L 22" };
        assert_eq!((code, stdout.trim(), stderr.as_str()), (Some(0), want, ""), "{name:?}");
    }

    // Panic hook also uses `args_os()` lossily and does not abort on non-UTF-8 `argv[0]`.
    let crash_link = d.join(OsStr::from_bytes(b"bad\xff"));
    let (code, _, stderr) =
        run_stdin(&crash_link, &["-fkiln-crash-for-testing=driver", "-fno-crash-diagnostics"], "");
    assert_eq!(code, Some(70), "{stderr}");
    assert!(stderr.contains("bad\u{FFFD}: error: internal compiler error:"), "{stderr}");

    std::fs::remove_dir_all(&d).unwrap();
}

/// WP-4728: non-UTF-8 arguments after `argv[0]` produce a clean exit-1 driver
/// diagnostic rather than panicking or aborting.
#[cfg(unix)]
#[test]
fn non_utf8_later_arguments_diagnose_cleanly() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use std::process::Command;

    let d = scratch("non-utf8-args");
    let run_os = |exe: &Path, args: &[&OsStr]| {
        let out = Command::new(exe).args(args).output().unwrap();
        (
            out.status.code(),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    };

    let kiln_bin = Path::new(env!("CARGO_BIN_EXE_kiln"));
    let (code, _, stderr) =
        run_os(kiln_bin, &[OsStr::new("-fsyntax-only"), OsStr::from_bytes(b"foo\xff.cpp")]);
    assert_eq!(code, Some(1), "{stderr}");
    assert_eq!(stderr, "kiln: error: command-line argument 'foo\u{FFFD}.cpp' is not valid UTF-8\n");

    let (code, _, stderr) = run_os(
        kiln_bin,
        &[OsStr::from_bytes(b"-D\xff"), OsStr::new("-E"), OsStr::new("-P"), OsStr::new("-")],
    );
    assert_eq!(code, Some(1), "{stderr}");
    assert_eq!(stderr, "kiln: error: command-line argument '-D\u{FFFD}' is not valid UTF-8\n");

    // Non-UTF-8 `argv[0]` directory + non-UTF-8 later argument still uses the
    // clean basename as the diagnostic prefix.
    let bad_dir = d.join(OsStr::from_bytes(b"dir\xff"));
    std::fs::create_dir_all(&bad_dir).unwrap();
    let dir_link = bad_dir.join("clang++-19");
    std::os::unix::fs::symlink(kiln_bin, &dir_link).unwrap();
    let (code, _, stderr) = run_os(&dir_link, &[OsStr::from_bytes(b"-D\xff")]);
    assert_eq!(code, Some(1), "{stderr}");
    assert_eq!(
        stderr,
        "clang++-19: error: command-line argument '-D\u{FFFD}' is not valid UTF-8\n"
    );

    std::fs::remove_dir_all(&d).unwrap();
}

/// spec/driver.md "Toolchain probes": the target probes answer from the
/// target kiln compiles for, without a compile; the first probe in clang's
/// order (`HandleImmediateArgs`) wins.
#[test]
fn target_probes() {
    let t = "--target=x86_64-linux-gnu";
    let cases: [(&[&str], &str); 7] = [
        (&["-dumpmachine", t], "x86_64-unknown-linux-gnu\n"),
        (&["-print-target-triple", t], "x86_64-unknown-linux-gnu\n"),
        (&["-print-multiarch", t], "x86_64-linux-gnu\n"),
        (&["-print-sysroot"], "\n"),
        (&["-print-sysroot", "--sysroot=/some/root"], "/some/root\n"),
        (&["-dumpversion", "-dumpmachine", t], "x86_64-unknown-linux-gnu\n"),
        (&["-print-sysroot", "-dumpversion"], "22.1.8\n"),
    ];
    for (args, want) in cases {
        let o = kiln(args, "");
        assert_eq!((o.code, o.stdout.as_str(), o.stderr.as_str()), (0, want, ""), "{args:?}");
    }
}

/// spec/driver.md "Toolchain probes": `-print-file-name=` answers from the
/// resource directory first, and that, `-print-prog-name=`,
/// `-print-libgcc-file-name` and `-print-search-dirs` otherwise come from
/// the backing clang++ (the one kiln links with), which knows the GCC
/// installation and the runtime libraries.
#[test]
fn delegated_probes() {
    let d = scratch("probes");
    std::fs::create_dir_all(d.join("include")).unwrap();
    let res = d.to_str().unwrap();
    let o = kiln(&["-resource-dir", res, "-print-file-name=include"], "");
    assert_eq!((o.code, o.stdout.clone()), (0, format!("{res}/include\n")), "{}", o.stderr);
    let o = kiln(&["-print-file-name=kiln-no-such-file.zz"], "");
    assert_eq!((o.code, o.stdout.as_str()), (0, "kiln-no-such-file.zz\n"), "{}", o.stderr);
    let o = kiln(&["-print-prog-name=ld"], "");
    assert!(o.code == 0 && o.stdout.ends_with("ld\n"), "{} {}", o.stdout, o.stderr);
    let o = kiln(&["-print-libgcc-file-name"], "");
    assert!(
        o.code == 0 && Path::new(o.stdout.trim_end()).extension().is_some_and(|e| e == "a"),
        "{} {}",
        o.stdout,
        o.stderr
    );
    let o = kiln(&["-print-search-dirs"], "");
    assert!(o.code == 0 && o.stdout.starts_with("programs: ="), "{} {}", o.stdout, o.stderr);
    assert!(o.stdout.contains("\nlibraries: ="), "{}", o.stdout);
    std::fs::remove_dir_all(&d).unwrap();
}

/// spec/driver.md "Identity" (operator decision Q3, WP-920): `__VERSION__`
/// names kiln; the clang macros stay so headers take their clang branches.
#[test]
fn version_macro_names_kiln() {
    let o = kiln(&["-E", "-P", "-"], "__VERSION__ __clang__\n");
    assert_eq!(o.stdout, format!("\"kiln {}\" 1\n", kiln_driver::version::VERSION));
    let o = kiln(&["--version"], "");
    assert!(!o.stdout.contains("clang version"), "{}", o.stdout);
}

/// spec/driver.md "Reflection" (operator decision Q7, WP-920): reflection
/// is on at C++26 by default and the last `-f[no-]reflection` wins; below
/// C++26 `__cpp_impl_reflection` stays undefined whatever the flag.
#[test]
fn reflection_default_follows_the_standard() {
    let cases: [(&[&str], &str); 6] = [
        (&["-std=c++26"], "202603L\n"),
        (&["-std=gnu++26"], "202603L\n"),
        (&["-std=c++26", "-fno-reflection"], "__cpp_impl_reflection\n"),
        (&["-std=c++26", "-fno-reflection", "-freflection"], "202603L\n"),
        (&["-std=c++23"], "__cpp_impl_reflection\n"),
        (&["-std=c++23", "-freflection"], "__cpp_impl_reflection\n"),
    ];
    for (std, want) in cases {
        let mut args = vec!["-E", "-P", "-"];
        args.extend_from_slice(std);
        let o = kiln(&args, "__cpp_impl_reflection\n");
        assert_eq!((o.code, o.stdout.as_str()), (0, want), "{std:?}: {}", o.stderr);
    }
}

/// spec/driver.md "`-dD`, `-dI`": `-dD` keeps every `#define`/`#undef` in
/// the output (the predefines first), `-dI` every `#include` as a comment
/// line, as clang's.
#[test]
fn dump_defines_and_includes() {
    let d = scratch("dd");
    std::fs::write(d.join("x.h"), "int h;\n").unwrap();
    std::fs::write(d.join("t.cpp"), "#define A 1\nA\n#include \"x.h\"\n#undef A\nA\n").unwrap();
    let t = d.join("t.cpp");
    let t = t.to_str().unwrap();
    let o = kiln(&["-E", "-dD", "-P", t], "");
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("#define __cplusplus "), "{}", o.stdout);
    assert!(o.stdout.ends_with("\n#define A 1\n1\nint h;\n#undef A\nA\n"), "{}", o.stdout);
    let o = kiln(&["-E", "-dI", "-P", t], "");
    assert_eq!(o.stdout, "\n1\n#include \"x.h\" /* clang -E -dI */\nint h;\n\nA\n");
    std::fs::remove_dir_all(&d).unwrap();
}

/// spec/driver.md "Dependency files" (WP-596, WP-920): `-MG` lists a
/// missing header as a dependency (a generated one) under `-M`/`-MM`, and
/// needs one of them.
#[test]
fn missing_headers_as_generated() {
    let d = scratch("mg");
    std::fs::write(d.join("t.cpp"), "#include \"gen.h\"\n#include <gen2.h>\n").unwrap();
    let t = d.join("t.cpp");
    let t = t.to_str().unwrap();
    let o = kiln(&["-MM", "-MG", "-MP", t], "");
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        o.stdout.replace(" \\\n  ", " "),
        format!("t.o: {t} gen.h gen2.h\ngen.h:\ngen2.h:\n")
    );
    let o = kiln(&["-MM", t], "");
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("'gen.h' file not found"), "{}", o.stderr);
    for action in ["-E", "-c"] {
        let o = kiln(&[action, "-MG", t], "");
        assert_eq!(o.code, 1);
        assert_eq!(o.stderr, "kiln++: error: option '-MG' requires '-M' or '-MM'\n");
    }
    std::fs::remove_dir_all(&d).unwrap();
}

/// spec/driver.md "`-MJ`" (WP-920): one JSON compilation-database line per
/// frontend job, clang's format; `-###` writes none.
#[test]
fn compilation_database_fragment() {
    let d = scratch("mj");
    std::fs::write(d.join("t.cpp"), "int x;\n").unwrap();
    let t = d.join("t.cpp");
    let t = t.to_str().unwrap();
    let j = d.join("t.json");
    let j = j.to_str().unwrap();
    let o = kiln(&["-###", "-c", t, "-o", "t.o", "-MJ", j], "");
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(!d.join("t.json").exists());
    let obj = d.join("t.o");
    let obj = obj.to_str().unwrap();
    let o = kiln(&["-c", t, "-o", obj, "-DX=1", "-MJ", j, "--target=x86_64-linux-gnu"], "");
    assert_eq!(o.code, 0, "{}", o.stderr);
    let text = std::fs::read_to_string(j).unwrap();
    let cwd = std::env::current_dir().unwrap();
    let head = format!(
        "{{ \"directory\": \"{}\", \"file\": \"{t}\", \"output\": \"{obj}\", \"arguments\": [\"",
        cwd.display()
    );
    assert!(text.starts_with(&head), "{text}");
    let tail = format!(
        "\"-xc++\", \"{t}\", \"-o\", \"{obj}\", \"--driver-mode=g++\", \"-c\", \"-D\", \"X=1\", \"--target=x86_64-linux-gnu\", \"--target=x86_64-unknown-linux-gnu\"]}},\n"
    );
    assert!(text.ends_with(&tail), "{text}");
    let o = kiln(&["-fsyntax-only", t, "-MJ", j], "");
    assert_eq!(o.code, 0, "{}", o.stderr);
    let text = std::fs::read_to_string(j).unwrap();
    assert!(text.contains(&format!("\"file\": \"{t}\", \"arguments\": [")), "{text}");
    let o = kiln(&["-fsyntax-only", t, "-MJ", "/kiln-no-such-dir/t.json"], "");
    assert_eq!(o.code, 1);
    assert_eq!(
        o.stderr,
        "kiln++: error: compilation database '/kiln-no-such-dir/t.json' could not be opened: No such file or directory\n"
    );
    std::fs::remove_dir_all(&d).unwrap();
}

/// spec/driver.md "Inputs": linker inputs alone are inputs, as clang's
/// (`-Wl,--version` runs only the linker: Meson's linker probe, WP-920).
#[test]
fn linker_inputs_alone_are_inputs() {
    let o = kiln(&["-c", "-Wl,--version"], "");
    assert_eq!(o.code, 0);
    assert_eq!(
        o.stderr,
        "kiln++: warning: -Wl,--version: 'linker' input unused [-Wunused-command-line-argument]\n"
    );
}

/// spec/driver.md "Time trace": with `-fsyntax-only` clang runs no
/// compiler job that writes a trace, so each spelling of the family is
/// `argument unused during compilation` (silenced by
/// `-Qunused-arguments`) and nothing is written; a granularity that is not
/// an unsigned integer is an error whenever a trace would be written
/// (WP-1115; the compiling cases are in `tests/time_trace.rs`).
#[test]
fn time_trace_syntax_only() {
    let d = scratch("tt");
    let file = d.join("x.json");
    let file = file.to_str().unwrap();
    let eq = format!("-ftime-trace={file}");
    let flags =
        ["-ftime-trace", eq.as_str(), "-ftime-trace-granularity=10", "-ftime-trace-verbose"];
    let mut args = vec!["-std=c++26", "-fsyntax-only"];
    args.extend(flags);
    args.push("-");
    let o = kiln(&args, "int f();\n");
    assert_eq!(o.code, 0, "{}", o.stderr);
    let want: String = flags
        .iter()
        .map(|f| {
            "kiln++: warning: argument unused during compilation: '".to_owned()
                + f
                + "' [-Wunused-command-line-argument]\n"
        })
        .collect();
    assert_eq!(o.stderr, want);
    assert!(!Path::new(file).exists());
    args.insert(0, "-Qunused-arguments");
    let o = kiln(&args, "int f();\n");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    let o = kiln(&["-E", "-ftime-trace", "-ftime-trace-granularity=abc", "-"], "");
    assert_eq!(
        (o.code, o.stderr.as_str()),
        (1, "kiln++: error: invalid integral value 'abc' in '-ftime-trace-granularity=abc'\n")
    );
}

#[test]
fn argument_errors() {
    let o = kiln(&["-E", "-fbogus", "-x", "pascal", "-stdlib=libfoo", "/nonexistent.cpp"], "");
    assert_eq!(o.code, 1);
    assert_eq!(
        o.stderr,
        "kiln++: error: unknown argument: '-fbogus'\n\
         kiln++: error: language not recognized: 'pascal'\n\
         kiln++: error: invalid library name in argument '-stdlib=libfoo'\n\
         kiln++: error: no such file or directory: '/nonexistent.cpp'\n\
         kiln++: error: no input files\n"
    );
    let o = kiln(&["-E", "-o"], "");
    assert!(
        o.stderr.starts_with("kiln++: error: argument to '-o' is missing (expected 1 value)\n")
    );
    let o = kiln(&["-E", "-std=c++27", "-"], "");
    assert_eq!(o.code, 1);
    assert!(o.stderr.starts_with(
        "error: invalid value 'c++27' in '-std=c++27'\n\
         note: use 'c++98' or 'c++03' for 'ISO C++ 1998 with amendments' standard\n"
    ));
    let o = kiln(&["-E", "-std=c11", "-"], "");
    assert_eq!(o.stderr, "error: invalid argument '-std=c11' not allowed with 'C++'\n");
    // `-fno-elide-constructors` makes the elidable copies before C++17
    // too (spec/sema-class.md §5.5).
    let o = kiln(&["-fsyntax-only", "-std=c++14", "-fno-elide-constructors", "-"], "");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    let o = kiln(&["-fsyntax-only", "-ansi", "-fno-elide-constructors", "-"], "");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    let o = kiln(&["-fsyntax-only", "-std=c++17", "-fno-elide-constructors", "-"], "");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    let o = kiln(&["-fsyntax-only", "-std=c++14", "-felide-constructors", "-"], "");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    let o = kiln(&["-emit-llvm", "-"], "");
    assert_eq!(
        (o.code, o.stderr.as_str()),
        (1, "kiln++: error: -emit-llvm cannot be used when linking\n")
    );
}

/// The `-ftrapv` family's spellings (spec/driver.md "Code-generation
/// flags", WP-1044), as clang 19 and 22 read them: clang has no
/// `-fno-trapv` ("did you mean '-fno-wrapv'?"); the separate
/// `-ftrapv-handler <name>` is cc1-only, so as a driver option it takes
/// its value and is "argument unused during compilation", while behind
/// `-Xclang` it sets the handler and beats every `-ftrapv-handler=`
/// whatever the order; a trailing one is missing its value.
#[test]
fn trapv_spellings_like_clang() {
    let src = "int f(int a, int b) { return a + b; }\n";
    let ir = |extra: &[&str]| {
        let mut args = vec!["-S", "-emit-llvm", "-o", "-", "-ftrapv"];
        args.extend(extra);
        args.push("-");
        kiln(&args, src)
    };
    let o = kiln(&["-fsyntax-only", "-fno-trapv", "-"], src);
    assert_eq!(
        (o.code, o.stderr.as_str()),
        (1, "kiln++: error: unknown argument '-fno-trapv'; did you mean '-fno-wrapv'?\n")
    );
    let o = ir(&["-ftrapv-handler", "aa", "-ftrapv-handler=bb"]);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert_eq!(
        o.stderr,
        "kiln++: warning: argument unused during compilation: '-ftrapv-handler aa' \
         [-Wunused-command-line-argument]\n"
    );
    assert!(o.stdout.contains("@bb(") && !o.stdout.contains("@aa("), "{}", o.stdout);
    let o = ir(&["-Qunused-arguments", "-ftrapv-handler", "aa"]);
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    assert!(!o.stdout.contains("@aa("), "{}", o.stdout);
    for args in [
        ["-Xclang", "-ftrapv-handler", "-Xclang", "aa", "-ftrapv-handler=bb"],
        ["-ftrapv-handler=bb", "-Xclang", "-ftrapv-handler", "-Xclang", "aa"],
    ] {
        let o = ir(&args);
        assert_eq!((o.code, o.stderr.as_str()), (0, ""));
        assert!(o.stdout.contains("@aa(") && !o.stdout.contains("@bb("), "{}", o.stdout);
    }
    let o = kiln(&["-fsyntax-only", "-", "-ftrapv-handler"], src);
    assert_eq!(
        (o.code, o.stderr.as_str()),
        (1, "kiln++: error: argument to '-ftrapv-handler' is missing (expected 1 value)\n")
    );
}

/// `-f[no-]sanitize-merge[=<list>]` are clang 20 options: at
/// `-fclang-compat=19` each is clang 19's "unknown argument", wherever
/// `-fclang-compat=` stands (spec/driver.md "Sanitizers", WP-1044).
#[test]
fn sanitize_merge_unknown_at_compat_19() {
    let flags = ["-fsanitize-merge", "-fno-sanitize-merge", "-fsanitize-merge=undefined"];
    let mut args = vec!["-fsyntax-only", "-fsanitize=undefined"];
    args.extend(flags);
    args.extend(["-fno-sanitize-merge=alignment", "-fclang-compat=19", "-"]);
    let o = kiln(&args, "int f();\n");
    assert_eq!(o.code, 1);
    assert_eq!(
        o.stderr,
        "kiln++: error: unknown argument: '-fsanitize-merge'\n\
         kiln++: error: unknown argument: '-fno-sanitize-merge'\n\
         kiln++: error: unknown argument: '-fsanitize-merge=undefined'\n\
         kiln++: error: unknown argument: '-fno-sanitize-merge=alignment'\n"
    );
    args.retain(|a| *a != "-fclang-compat=19");
    let o = kiln(&args, "int f();\n");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
}

/// The visibility and interposition flags (spec/driver.md "Options",
/// "Visibility"): all accepted silently, as by clang; an unknown
/// `-fvisibility=` value is clang's per-input `-cc1` error, unless a later
/// valid `-fvisibility=` (clang forwards only the last) replaces it.
#[test]
fn visibility_flags() {
    let ok = [
        "-fvisibility=default",
        "-fvisibility=hidden",
        "-fvisibility=protected",
        "-fvisibility=internal",
        "-fvisibility-ms-compat",
        "-fvisibility-inlines-hidden",
        "-fno-visibility-inlines-hidden",
        "-fsemantic-interposition",
        "-fno-semantic-interposition",
        "-fdirect-access-external-data",
        "-fno-direct-access-external-data",
    ];
    for f in ok {
        let o = kiln(&["-fsyntax-only", f, "-x", "c++", "-"], "int x;\n");
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{f}");
    }
    let bad = "error: invalid value 'foo' in '-fvisibility=foo'\n";
    for mode in ["-E", "-fsyntax-only"] {
        let o = kiln(&[mode, "-fvisibility=foo", "-x", "c++", "-"], "int x;\n");
        assert_eq!((o.code, o.stderr.as_str()), (1, bad), "{mode}");
    }
    let o =
        kiln(&["-fsyntax-only", "-fvisibility=foo", "-fvisibility=hidden", "-x", "c++", "-"], "");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
}

#[test]
fn syntax_only() {
    let o = kiln(&["-std=c++26", "-fsyntax-only", "-"], "int f();\n");
    assert_eq!((o.code, o.stdout.as_str(), o.stderr.as_str()), (0, "", ""));
    let o = kiln(&["-std=c++26", "-fsyntax-only", "-"], "int x = ;\n");
    assert_eq!(o.code, 1);
    assert!(o.stderr.ends_with("1 error generated.\n"), "{}", o.stderr);
    let o = kiln(
        &["-std=c++26", "-fsyntax-only", "-fdump-ast", "-fdump-ast-filter=keep", "-"],
        "int keep_me;\nint drop_me;\n",
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("keep_me") && !o.stdout.contains("drop_me"), "{}", o.stdout);
    let o = kiln(&["-fsyntax-only", "-fdump-ast=bogus", "-"], "");
    assert_eq!(
        o.stderr,
        "error: invalid value 'bogus' in '-fdump-ast=bogus'\n1 error generated.\n"
    );
    // WP-1745: `-fdump-ast` is the action, as clang's `-ast-dump`: `-E`,
    // `-c` and `-S` dump the AST to standard output and write nothing else.
    for mode in [&["-E"][..], &["-c", "-o", "x.o"], &["-S", "-emit-llvm"]] {
        let mut a = mode.to_vec();
        a.extend(["-fdump-ast", "-fdump-ast-filter=keep", "-"]);
        let o = kiln(&a, "int keep_me;\n");
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{mode:?}");
        assert!(o.stdout.contains("VarDecl") && o.stdout.contains("keep_me"), "{}", o.stdout);
        assert!(!o.stdout.contains("ModuleID"), "{}", o.stdout);
    }
    // `-###` with `-E` and `-fsyntax-only` prints the in-process step.
    let o = kiln(&["-###", "-fsyntax-only", "-x", "c++", "-"], "");
    assert_eq!(o.code, 0);
    assert!(o.stderr.ends_with(" (in-process) frontend \"-\" -fsyntax-only\n"), "{}", o.stderr);
    let o = kiln(&["-###", "-E", "-o", "t.ii", "-x", "c++", "-"], "");
    assert_eq!(o.code, 0);
    assert!(o.stderr.ends_with(" (in-process) preprocessor \"-\" -> \"t.ii\"\n"), "{}", o.stderr);
    // C (WP-1275): `bool` is an identifier before C23.
    let o = kiln(&["-fsyntax-only", "-x", "c", "-"], "int bool, this;\n");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
}

#[test]
fn wp4875_ast_dump_dependent_template_qualifier_compat() {
    let src = "\
template <class X> struct Outer {
  template <class Q> struct In { using type = Q; };
  struct Mid { template <class Q> struct Deep { using type = Q; }; };
};
template <class X> struct Top {
  template <class Y> struct Level {
    template <class Z> struct Leaf { using type = Z; };
  };
};
template <class T> int f() {
  typename Outer<T>::template In<int>::type x = 1;
  typename Outer<T>::Mid::template Deep<int>::type y = 2;
  typename Top<T>::template Level<short>::template Leaf<int>::type z = 3;
  return x + y + z;
}
int r = f<char>();
";
    let o22 = kiln(
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fclang-compat=22",
            "-fdump-ast",
            "-fdump-ast-filter=f",
            "-",
        ],
        src,
    );
    assert_eq!((o22.code, o22.stderr.as_str()), (0, ""));
    for expected in [
        "VarDecl used x 'typename Outer<char>::template In<int>::type':'int' cinit",
        "VarDecl used y 'typename Outer<char>::Mid::template Deep<int>::type':'int' cinit",
        "VarDecl used z 'typename Top<char>::template Level<short>::template Leaf<int>::type':'int' cinit",
    ] {
        assert!(o22.stdout.contains(expected), "compat=22 missing `{expected}`:\n{}", o22.stdout);
    }
    assert!(!o22.stdout.contains("template template"), "compat=22:\n{}", o22.stdout);
    assert!(
        !o22.stdout.contains("Outer<char>::template Outer<char>"),
        "compat=22:\n{}",
        o22.stdout
    );

    let o19 = kiln(
        &[
            "-std=c++26",
            "-fsyntax-only",
            "-fclang-compat=19",
            "-fdump-ast",
            "-fdump-ast-filter=f",
            "-",
        ],
        src,
    );
    assert_eq!((o19.code, o19.stderr.as_str()), (0, ""));
    for expected in [
        "VarDecl used x 'typename Outer<char>::template template In<int>::type':'int' cinit",
        "VarDecl used y 'typename Outer<char>::Mid::template template Deep<int>::type':'int' cinit",
        "VarDecl used z 'typename Top<char>::template template Level<short>::template template Leaf<int>::type':'int' cinit",
    ] {
        assert!(o19.stdout.contains(expected), "compat=19 missing `{expected}`:\n{}", o19.stdout);
    }
    assert!(
        !o19.stdout.contains("Outer<char>::template Outer<char>"),
        "compat=19:\n{}",
        o19.stdout
    );
}

/// An alias template specialization before `::` that names a class
/// template specialization through a member typedef (`SelA<long>::value`,
/// `SelA` an alias of `typename Pick<..., IC<int, 1>, IC<int, 2>>::type`)
/// names an ordinary class, instantiated before the lookup into it
/// ([expr.prim.id.qual]/1, [temp.inst]/2); only the current instantiation
/// nests without completion. Before, the class was used incomplete and the
/// lookup said "no member named 'value' in 'IC<int, 2>'". clang 19 and 22
/// accept it in every standard.
#[test]
fn alias_template_qualifier_instantiates_the_class_it_names() {
    let src = "\
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC {
  static constexpr T value = V;
  static constexpr T get() { return V; }
  using value_type = T;
};
template <class U> using SelA = typename Pick<__is_same(U, int), IC<int, 1>, IC<int, 2>>::type;
template <class U> using SelB = SelA<U *>;
static_assert(SelA<long>::value == 2);
static_assert(SelA<int>::value == 1);
static_assert(SelA<char>::get() == 2);
static_assert(__is_same(SelA<int>::value_type, int));
static_assert(SelB<int>::value == 2);
template <class T> struct E {
  static constexpr int tag = sizeof(T);
  template <class U> using SelfT = E<U>;
  static constexpr int a = SelfT<T>::tag;
};
static_assert(E<short>::a == 2);
";
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        for std in ["-std=c++17", "-std=c++20", "-std=c++23"] {
            let o = kiln(&[std, compat, "-fsyntax-only", "-x", "c++", "-"], src);
            assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{std} {compat}");
        }
    }
    // Each shape alone, with a class nothing else instantiates: an alias
    // with dependent arguments whose type does not depend on them (used in
    // a function template and a class template), and non-dependent uses
    // looked up at a class or function template's definition.
    let prelude = "\
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T, T V> struct IC { static constexpr T value = V; };
";
    for shape in [
        "template <class U> using K3 = typename Pick<true, IC<int, 9>, int>::type;
template <class T> constexpr int k3() { return K3<T>::value; }
template <class T> struct W { static const int v = K3<T>::value; };
static_assert(k3<void>() == 9 && W<int>::v == 9);
",
        "template <class U> using S5 = typename Pick<__is_same(U, int), IC<int, 1>, IC<int, 2>>::type;
template <class T> struct User { static constexpr long w = S5<double>::value; };
static_assert(User<int>::w == 2);
",
        "template <class U> using S6 = typename Pick<__is_same(U, int), IC<int, 1>, IC<int, 2>>::type;
template <class T> constexpr long f() { return S6<char>::value; }
static_assert(f<int>() == 2);
",
    ] {
        for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
            let o = kiln(
                &["-std=c++20", compat, "-fsyntax-only", "-x", "c++", "-"],
                &format!("{prelude}{shape}"),
            );
            assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{compat}\n{shape}");
        }
    }
    // The class is instantiated, so an undefined one is diagnosed as such.
    let bad = "\
template <bool B, class A, class B2> struct Pick { using type = A; };
template <class A, class B2> struct Pick<false, A, B2> { using type = B2; };
template <class T> struct Inc;
template <class U> using SelI = typename Pick<__is_same(U, int), int, Inc<U>>::type;
int y = SelI<long>::value;
";
    let o = kiln(&["-std=c++20", "-fsyntax-only", "-x", "c++", "-"], bad);
    assert_eq!(o.code, 1);
    assert!(
        o.stderr.contains("5:9: error: implicit instantiation of undefined template 'Inc<long>'"),
        "{}",
        o.stderr
    );
}

/// `-flax-vector-conversions[=none|integer|all]`, `-fno-lax-vector-conversions`
/// (clang's driver flags; GNU vector extension, spec/sema.md §5.8): which
/// same-size vector bitcasts are implicit. clang is the oracle.
#[test]
fn lax_vector_conversions_like_clang() {
    let src = "typedef int i4 __attribute__((vector_size(16)));\n\
               typedef unsigned u4 __attribute__((vector_size(16)));\n\
               typedef float f4 __attribute__((vector_size(16)));\n\
               void f(u4 u, f4 b) { i4 x = u; i4 z = b; }\n";
    let int_err = "<stdin>:4:25: error: cannot initialize a variable of type 'i4' (vector of 4 \
                   'int' values) with an lvalue of type 'u4' (vector of 4 'unsigned int' values)\n";
    let float_err = "<stdin>:4:35: error: cannot initialize a variable of type 'i4' (vector of 4 \
                     'int' values) with an lvalue of type 'f4' (vector of 4 'float' values)\n";
    let run = |flag: &[&str]| {
        let mut args = vec!["-std=c++26", "-fsyntax-only", "-fno-caret-diagnostics"];
        args.extend_from_slice(flag);
        args.push("-");
        kiln(&args, src)
    };
    for f in [&[][..], &["-flax-vector-conversions=all"]] {
        let o = run(f);
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{f:?}");
    }
    for f in [&["-flax-vector-conversions"][..], &["-flax-vector-conversions=integer"]] {
        let o = run(f);
        assert_eq!(o.stderr, format!("{float_err}1 error generated.\n"), "{f:?}");
    }
    for f in [&["-fno-lax-vector-conversions"][..], &["-flax-vector-conversions=none"]] {
        let o = run(f);
        assert_eq!(o.stderr, format!("{int_err}{float_err}2 errors generated.\n"), "{f:?}");
    }
    // clang reports this from cc1 without a program prefix; kiln's driver
    // errors all carry `kiln++: `.
    let o = run(&["-flax-vector-conversions=bogus"]);
    assert_eq!(o.code, 1);
    assert!(
        o.stderr.ends_with("error: invalid value 'bogus' in '-flax-vector-conversions=bogus'\n"),
        "{}",
        o.stderr
    );
}

/// `-finput-charset=` / `-fexec-charset=` accept UTF-8 in any case and
/// nothing else, as clang's driver (folly passes `-finput-charset=UTF-8`).
#[test]
fn charset_flags_accept_utf8_only() {
    for f in ["-finput-charset=UTF-8", "-finput-charset=utf-8", "-fexec-charset=Utf-8"] {
        let o = kiln(&["-fsyntax-only", f, "-"], "int x;\n");
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{f}");
    }
    for (f, v) in [("-finput-charset=latin1", "latin1"), ("-fexec-charset=UTF8", "UTF8")] {
        let o = kiln(&["-fsyntax-only", f, "-"], "int x;\n");
        assert_eq!(o.code, 1, "{f}");
        assert!(o.stderr.contains(&format!("error: invalid value '{v}' in '{f}'")), "{}", o.stderr);
    }
}

#[test]
fn preprocess_stdin() {
    let o = kiln(&["-E", "-P", "-DX=42", "-"], "int a = X;\n#ifdef __KILN__\nkiln\n#endif\n");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    assert_eq!(o.stdout, "int a = 42;\nkiln\n");
    let o = kiln(&["-E", "-"], "x\n");
    assert!(o.stdout.starts_with("# 1 \"<stdin>\"\n"), "{}", o.stdout);
}

#[test]
fn builtin_buffer_like_clang() {
    // clang 19 pushes the interference sizes, so `-D` redefines them
    // without a warning and `pop_macro` restores the original (64; clang
    // 22's original is target-dependent, so the level is pinned).
    let src = "int a = __GCC_DESTRUCTIVE_SIZE;\n#pragma pop_macro(\"__GCC_DESTRUCTIVE_SIZE\")\n\
               int b = __GCC_DESTRUCTIVE_SIZE;\n";
    let o = kiln(&["-E", "-P", "-fclang-compat=19", "-D__GCC_DESTRUCTIVE_SIZE=128", "-"], src);
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    assert_eq!(o.stdout, "int a = 128;\nint b = 64;\n");
    // Before `<command line>`, the move back to the marker's line in
    // `<built-in>` (clang's `EnterFile` include location).
    let o = kiln(&["-E", "-"], "x\n");
    let lines: Vec<&str> = o.stdout.lines().take(5).collect();
    assert_eq!(lines[..3], ["# 1 \"<stdin>\"", "# 1 \"<built-in>\" 1", "# 1 \"<built-in>\" 3"]);
    assert!(lines[3].starts_with("# ") && lines[3].ends_with(" \"<built-in>\" 3"), "{lines:?}");
    assert_eq!(lines[4], "# 1 \"<command line>\" 1");
}

#[test]
fn errors_exit_1_with_summary() {
    let o = kiln(&["-E", "-P", "-"], "#error boom\n#warning hm\nok\n");
    assert_eq!(o.code, 1);
    assert!(o.stderr.contains("<stdin>:1:2: error: boom"), "{}", o.stderr);
    assert!(o.stderr.ends_with("1 warning and 1 error generated.\n"), "{}", o.stderr);
    // The output is still written.
    assert_eq!(o.stdout, "ok\n");
    let o = kiln(&["-E", "-P", "-w", "-"], "#warning hm\n");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
}

#[test]
fn macros_only() {
    let o = kiln(&["-E", "-dM", "-std=c++26", "-x", "c++", "/dev/null"], "");
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("#define __cplusplus 202400L\n"));
    assert!(o.stdout.contains("#define __KILN__ 1\n"));
    assert!(!o.stdout.contains("#define linux 1\n"));
    let o = kiln(&["-E", "-dM", "-x", "c++", "/dev/null"], "");
    assert!(o.stdout.contains("#define linux 1\n"));
    assert!(o.stdout.contains("#define __cplusplus 201703L\n"));
    let o = kiln(&["-E", "-dM", "-std=c11", "-x", "c", "/dev/null"], "");
    assert!(!o.stdout.contains("__cplusplus"));
    assert!(o.stdout.contains("#define __STDC_VERSION__ 201112L\n"));
    assert!(o.stdout.contains("#define __STRICT_ANSI__ 1\n"));
}

/// WP-1331: `-ansi`, the C94 and C2y spellings, clang's other `-std=`
/// aliases and the standards kiln cannot compile, as clang 19/22 answer
/// them (spec/driver.md "Language mode").
#[test]
fn std_spellings_like_clang() {
    let version = |args: &[&str]| {
        let mut v = vec!["-E", "-P", "-x", "c"];
        v.extend_from_slice(args);
        v.push("-");
        // Strict C89 has no digraphs: `%:define` is no directive there.
        let o = kiln(&v, "__STDC_VERSION__ __STRICT_ANSI__\n%:define D d\nD\n");
        assert_eq!(o.code, 0, "{args:?}: {}", o.stderr);
        o.stdout.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    assert_eq!(version(&["-ansi"]), "__STDC_VERSION__ 1 %:define D d D");
    assert_eq!(version(&["--ansi"]), "__STDC_VERSION__ 1 %:define D d D");
    assert_eq!(version(&["-std=c89"]), "__STDC_VERSION__ 1 %:define D d D");
    assert_eq!(version(&["-std=gnu89"]), "__STDC_VERSION__ __STRICT_ANSI__ d");
    assert_eq!(version(&["-std=iso9899:199409"]), "199409L 1 d");
    assert_eq!(version(&["-std=iso9899:199x"]), "199901L 1 d");
    assert_eq!(version(&["-std=iso9899:201x"]), "201112L 1 d");
    assert_eq!(version(&["-std=c2y"]), "202400L 1 d");
    assert_eq!(version(&["-std=gnu2y"]), "202400L __STRICT_ANSI__ d");
    // The last of `-ansi` and `-std=` wins.
    assert_eq!(version(&["-ansi", "-std=c11"]), "201112L 1 d");
    assert_eq!(version(&["-std=c11", "-ansi"]), "__STDC_VERSION__ 1 %:define D d D");
    // `iso9899:2024` is clang 20's.
    assert_eq!(version(&["-std=iso9899:2024"]), "202311L 1 d");
    let o = kiln(&["-E", "-fclang-compat=19", "-x", "c", "-std=iso9899:2024", "-"], "");
    assert!(o.stderr.starts_with("error: invalid value 'iso9899:2024' in '-std=iso9899:2024'\n"));
    assert!(o.stderr.contains("note: use 'c23' for 'Working Draft for ISO C23' standard\n"));
    let o = kiln(&["-E", "-x", "c", "-std=foo", "-"], "");
    assert!(o.stderr.contains("note: use 'c23' or 'iso9899:2024' for 'ISO C 2023' standard\n"));
    assert!(o.stderr.ends_with(
        "note: use 'gnu2y' for 'Working Draft for ISO C2y with GNU extensions' standard\n"
    ));
    // `-ansi` is `-std=c++98` for C++, in either driver mode.
    let o = kiln(&["-E", "-dM", "-ansi", "-x", "c++", "/dev/null"], "");
    assert!(o.stdout.contains("#define __cplusplus 199711L\n"));
    assert!(o.stdout.contains("#define __STRICT_ANSI__ 1\n"));
    let o = kiln_named(Some("kiln"), &["-E", "-dM", "-ansi", "-x", "c++", "/dev/null"], "");
    assert!(o.stdout.contains("#define __cplusplus 199711L\n"));
    // OpenCL and HLSL: clang's wrong-language error (`hlsl202y` is clang
    // 22's; clang 19 has never heard of it).
    for (args, lang) in [(&["-x", "c", "-std=cl2.0"][..], "C"), (&["-std=hlsl202x"][..], "C++")] {
        let mut v = vec!["-E"];
        v.extend_from_slice(args);
        v.push("-");
        let o = kiln(&v, "");
        let s = args.last().unwrap();
        assert_eq!(o.stderr, format!("error: invalid argument '{s}' not allowed with '{lang}'\n"));
    }
    let o = kiln(&["-E", "-std=hlsl202y", "-"], "");
    assert_eq!(o.stderr, "error: invalid argument '-std=hlsl202y' not allowed with 'C++'\n");
    let o = kiln(&["-E", "-fclang-compat=19", "-std=hlsl202y", "-"], "");
    assert!(o.stderr.starts_with("error: invalid value 'hlsl202y' in '-std=hlsl202y'\n"));
}

#[test]
fn reproducible_time() {
    let o = kiln(&["-E", "-P", "-fkiln-reproducible-time", "-"], "__DATE__ __TIME__\n");
    assert_eq!(o.stdout, "\"Jan  1 1970\" \"00:00:00\"\n");
}

/// WP-2323 (spec/driver.md "Reproducible time"; `__TIMESTAMP__` is the
/// GNU extension beside [cpp.predefined]'s `__DATE__` and `__TIME__`):
/// under a fixed epoch
/// `__TIMESTAMP__` is that epoch's spelling, the same in two files whose
/// modification times differ; `-fkiln-reproducible-time` and
/// `SOURCE_DATE_EPOCH` pin it as they pin `__DATE__` and `__TIME__`.
#[test]
fn reproducible_timestamp() {
    let d = scratch("timestamp");
    let h = d.join("h.h");
    let t = d.join("t.cpp");
    std::fs::write(&h, "const char *in_header = __TIMESTAMP__;\n").unwrap();
    std::fs::write(&t, "#include \"h.h\"\nconst char *in_main = __TIMESTAMP__;\n").unwrap();
    let day = std::time::Duration::from_hours(24 * 400);
    let touch = |p: &Path, t: std::time::SystemTime| {
        std::fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    };
    touch(&h, std::time::SystemTime::UNIX_EPOCH + day);
    touch(&t, std::time::SystemTime::UNIX_EPOCH + day * 20);
    let expect = |stamp: &str| {
        format!("const char *in_header = \"{stamp}\";\nconst char *in_main = \"{stamp}\";\n")
    };
    let o = kiln(&["-E", "-P", "-fkiln-reproducible-time", t.to_str().unwrap()], "");
    assert_eq!((o.code, o.stdout), (0, expect("Thu Jan  1 00:00:00 1970")), "{}", o.stderr);
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let o = std::process::Command::new(&kilnpp)
        .args(["-E", "-P", t.to_str().unwrap()])
        .env_remove("KILN_REPRODUCIBLE_TIME")
        .env("SOURCE_DATE_EPOCH", "1709214307")
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(String::from_utf8_lossy(&o.stdout), expect("Thu Feb 29 13:45:07 2024"));
    std::fs::remove_dir_all(&d).unwrap();
}

/// WP-2331 (spec/pp.md "Builtin macros"; `__TIMESTAMP__` is the GNU
/// extension beside [cpp.predefined]'s `__DATE__` and `__TIME__`): without
/// a fixed epoch `__TIMESTAMP__` is the modification time of the file it
/// is expanded in, in the local time of `TZ` (a POSIX rule here, so the
/// test needs no zone database), spelled as clang's `asctime` form;
/// standard input has time 0.
#[test]
fn file_timestamps() {
    let d = scratch("file-timestamp");
    let h = d.join("h.h");
    let t = d.join("t.cpp");
    std::fs::write(&h, "#define STAMP __TIMESTAMP__\nconst char *in_header = __TIMESTAMP__;\n")
        .unwrap();
    std::fs::write(&t, "#include \"h.h\"\nconst char *in_main = STAMP;\n").unwrap();
    let touch = |p: &Path, secs: u64| {
        let at = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(secs);
        std::fs::File::options().write(true).open(p).unwrap().set_modified(at).unwrap();
    };
    // 2026-11-23 02:05:00 UTC and 2026-07-04 16:00:00 UTC.
    touch(&h, 1_795_399_500);
    touch(&t, 1_783_180_800);
    let kilnpp = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let pp = |tz: &str, input: &str, stdin: &str| {
        use std::io::Write as _;
        let mut child = std::process::Command::new(&kilnpp)
            .args(["-E", "-P", input])
            .env_remove("KILN_REPRODUCIBLE_TIME")
            .env_remove("SOURCE_DATE_EPOCH")
            .env("TZ", tz)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        // The lines, not the blank ones `-P` keeps for the `#define`.
        String::from_utf8(out.stdout).unwrap().trim().to_owned()
    };
    let t = t.to_str().unwrap();
    // The header's own time, in standard time; the macro defined in the
    // header expands in the main file, so it is the main file's, in
    // daylight saving time.
    assert_eq!(
        pp("EST5EDT,M3.2.0,M11.1.0", t, ""),
        "const char *in_header = \"Sun Nov 22 21:05:00 2026\";\n\
         const char *in_main = \"Sat Jul  4 12:00:00 2026\";"
    );
    assert_eq!(
        pp("UTC0", t, ""),
        "const char *in_header = \"Mon Nov 23 02:05:00 2026\";\n\
         const char *in_main = \"Sat Jul  4 16:00:00 2026\";"
    );
    // Standard input: time 0.
    assert_eq!(
        pp("EST5EDT,M3.2.0,M11.1.0", "-", "__TIMESTAMP__\n"),
        "\"Wed Dec 31 19:00:00 1969\""
    );
    std::fs::remove_dir_all(&d).unwrap();
}

#[test]
fn dependencies() {
    let d = scratch("deps");
    std::fs::write(d.join("a b.h"), "").unwrap();
    std::fs::create_dir_all(d.join("sys")).unwrap();
    std::fs::write(d.join("sys/s.h"), "").unwrap();
    std::fs::write(d.join("t.cpp"), "#include \"a b.h\"\n#include <s.h>\n").unwrap();
    let sys = d.join("sys");
    let sys = sys.to_str().unwrap();
    let t = d.join("t.cpp");
    let t = t.to_str().unwrap();
    let o = kiln(&["-MM", "-MP", "-isystem", sys, t], "");
    assert_eq!(o.code, 0, "{}", o.stderr);
    let dir = d.to_str().unwrap();
    // (Long temporary paths wrap; the wrapping is unit-tested in `deps`.)
    let unwrap = |s: &str| s.replace(" \\\n  ", " ");
    assert_eq!(unwrap(&o.stdout), format!("t.o: {dir}/t.cpp {dir}/a\\ b.h\n{dir}/a\\ b.h:\n"));
    let o = kiln(&["-M", "-MT", "x y", "-MQ", "$z", "-isystem", sys, t], "");
    assert!(o.stdout.starts_with("x y $$z: "), "{}", o.stdout);
    assert!(o.stdout.contains("sys/s.h"), "{}", o.stdout);
    let dfile = d.join("out.d");
    let o = kiln(
        &["-E", "-P", "-MMD", "-MF", dfile.to_str().unwrap(), "-MT", "tgt", "-isystem", sys, t],
        "",
    );
    assert_eq!(o.code, 0);
    let written = std::fs::read_to_string(&dfile).unwrap();
    assert_eq!(unwrap(&written), format!("tgt: {dir}/t.cpp {dir}/a\\ b.h\n"));
    std::fs::remove_dir_all(&d).unwrap();
}

#[cfg(unix)]
#[test]
fn file_aliases_preserve_pragma_once_guards_and_include_spelling() {
    let d = scratch("include-aliases");
    let files = [
        (
            "once.h",
            "#pragma once\nONCE(__FILE__, __INCLUDE_LEVEL__, __LINE__)\n\
             #line 73 \"reported.h\"\nRENAMED(__FILE__, __INCLUDE_LEVEL__, __LINE__)\n",
        ),
        (
            "guarded.h",
            "#ifndef TEST_FILE_GUARD\n#define TEST_FILE_GUARD\n\
             GUARDED(__FILE__, __INCLUDE_LEVEL__, __LINE__)\n#endif\n",
        ),
        ("plain.h", "PLAIN(__FILE__, __INCLUDE_LEVEL__, __LINE__)\n"),
        ("nested.h", "#include \"plain.h\"\n"),
        (
            "aliases.cpp",
            "#include \"once-sym.h\"\n#include \"once-hard.h\"\n#include \"once.h\"\n\
             #include \"guarded-sym.h\"\n#include \"guarded-hard.h\"\n#include \"guarded.h\"\n\
             #undef TEST_FILE_GUARD\n#include \"guarded-hard.h\"\n#include \"guarded.h\"\n\
             #include \"plain.h\"\n#include \"nested.h\"\n",
        ),
    ];
    for (name, contents) in files {
        std::fs::write(d.join(name), contents).unwrap();
    }
    for stem in ["once", "guarded"] {
        let original = format!("{stem}.h");
        std::os::unix::fs::symlink(&original, d.join(format!("{stem}-sym.h"))).unwrap();
        std::fs::hard_link(d.join(original), d.join(format!("{stem}-hard.h"))).unwrap();
    }

    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let run = |program: &Path, flags: &[&str]| {
        std::process::Command::new(program)
            .args(["-std=c++26", "aliases.cpp"])
            .args(flags)
            .current_dir(&d)
            .output()
    };
    let output = |result: std::process::Output| {
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        String::from_utf8(result.stdout).unwrap()
    };
    let pp = output(run(&kiln, &["-E", "-P"]).unwrap());
    assert_eq!(
        pp.lines().filter(|l| !l.is_empty()).collect::<Vec<_>>(),
        [
            r#"ONCE("./once-sym.h", 1, 2)"#,
            r#"RENAMED("reported.h", 1, 73)"#,
            r#"GUARDED("./guarded-sym.h", 1, 3)"#,
            r#"GUARDED("./guarded-sym.h", 1, 3)"#,
            r#"PLAIN("./plain.h", 1, 1)"#,
            r#"PLAIN("./plain.h", 2, 1)"#,
        ]
    );
    let record = output(run(&kiln, &["-E", "-P", "-fkiln-dump-pp-record"]).unwrap());
    let includes = |outcome: &str| {
        record.lines().filter(|l| l.starts_with("inc ") && l.contains(outcome)).count()
    };
    assert_eq!(includes("skipped-once file once-sym.h"), 2, "{record}");
    assert_eq!(includes("skipped-guard file guarded-sym.h"), 3, "{record}");
    assert_eq!(includes("entered file guarded-sym.h"), 2, "{record}");
    assert_eq!(includes("entered file plain.h"), 2, "{record}");
    let deps = output(run(&kiln, &["-M"]).unwrap());
    assert_eq!(
        deps.split_whitespace().filter(|&word| word != "\\").collect::<Vec<_>>(),
        [
            "aliases.o:",
            "aliases.cpp",
            "once-sym.h",
            "once-hard.h",
            "once.h",
            "guarded-sym.h",
            "guarded-hard.h",
            "guarded.h",
            "plain.h",
            "nested.h",
        ]
    );
    for (oracle, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        let cxx = Path::new(oracle);
        for flags in [&["-E", "-P"][..], &["-M"][..]] {
            let want = match run(cxx, flags) {
                Ok(want) => want,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => panic!("{oracle} {flags:?}: {e}"),
            };
            let mut kiln_flags = flags.to_vec();
            kiln_flags.push(compat);
            let got = output(run(&kiln, &kiln_flags).unwrap());
            assert_eq!(got, output(want), "{oracle} {flags:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn directory_aliases_deduplicate_search_and_keep_dependency_spellings() {
    let d = scratch("include-dir-aliases");
    std::fs::create_dir_all(d.join("inc/sub")).unwrap();
    std::fs::create_dir(d.join("next")).unwrap();
    std::os::unix::fs::symlink("inc", d.join("alias")).unwrap();
    std::fs::write(d.join("inc/x.h"), "#pragma once\n#include_next <x.h>\nLOCAL\n").unwrap();
    std::fs::write(d.join("next/x.h"), "NEXT\n").unwrap();
    std::fs::write(
        d.join("probe.cpp"),
        "#include <x.h>\n#include <./x.h>\n#include \"inc/./x.h\"\n#include \"inc/x.h\"\n\
         #include \"inc//x.h\"\n#include \"inc/sub/../.././inc/x.h\"\n",
    )
    .unwrap();
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let run = |program: &Path, flags: &[&str]| {
        std::process::Command::new(program)
            .args(["-std=c++26", "-Iinc", "-Ialias", "-isystem", "./inc", "-isystem", "next"])
            .args(flags)
            .arg(".//./probe.cpp")
            .current_dir(&d)
            .output()
    };
    let output = |result: std::process::Output| {
        assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
        String::from_utf8(result.stdout).unwrap()
    };
    let pp = output(run(&kiln, &["-E", "-P"]).unwrap());
    assert_eq!(pp.split_whitespace().collect::<Vec<_>>(), ["NEXT", "LOCAL"]);
    assert_eq!(
        output(run(&kiln, &["-M"]).unwrap()),
        "probe.o: probe.cpp inc/x.h next/x.h inc/./x.h inc//x.h \\\n  inc/sub/../.././inc/x.h\n",
    );
    assert_eq!(
        output(run(&kiln, &["-MM"]).unwrap()),
        "probe.o: probe.cpp inc/./x.h inc/x.h inc//x.h inc/sub/../.././inc/x.h\n",
    );

    for (oracle, compat) in
        [("clang++-19", "-fclang-compat=19"), ("clang++-22", "-fclang-compat=22")]
    {
        for flags in [&["-E", "-P"][..], &["-M"][..], &["-MM"][..]] {
            let want = match run(Path::new(oracle), flags) {
                Ok(want) => want,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                Err(e) => panic!("{oracle} {flags:?}: {e}"),
            };
            let mut kiln_flags = flags.to_vec();
            kiln_flags.push(compat);
            assert_eq!(
                output(run(&kiln, &kiln_flags).unwrap()),
                output(want),
                "{oracle} {flags:?}"
            );
        }
    }
}

#[test]
fn include_directory_trailing_separators_match_clang_dependencies() {
    let d = scratch("include-dir-trailing-separators");
    std::fs::create_dir_all(d.join("inc/sub")).unwrap();
    std::fs::create_dir(d.join("next")).unwrap();
    std::fs::write(
        d.join("inc/x.h"),
        "#pragma once\n#include \"sibling.h\"\n#include_next <x.h>\n",
    )
    .unwrap();
    for path in ["inc/sibling.h", "next/x.h", "inc/sub/y.h", "inc/sub/z.h", "inc/t.h"] {
        std::fs::write(d.join(path), "").unwrap();
    }
    std::fs::write(
        d.join("probe.cpp"),
        "#include <x.h>\n#include <sub//y.h>\n#include \"inc//sub/z.h\"\n#include \"inc/./t.h\"\n",
    )
    .unwrap();
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let run = |program: &Path, include: &str, flags: &[&str]| {
        std::process::Command::new(program)
            .args(["-std=c++26", "-nostdinc", include, "-Iinc/", "-isystem", "next//"])
            .args(flags)
            .args(["-MT", "target", "probe.cpp"])
            .current_dir(&d)
            .output()
    };
    let paths = |out: std::process::Output| {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout)
            .unwrap()
            .split_whitespace()
            .filter(|word| *word != "\\")
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    for (include, prefix) in [("-Iinc/", "inc/"), ("-Iinc//", "inc/"), ("-Iinc///", "inc//")] {
        for (flags, system) in
            [(&["-M"][..], true), (&["-fsyntax-only", "-MMD", "-MF", "-"][..], false)]
        {
            let mut want = vec![
                "target:".to_owned(),
                "probe.cpp".to_owned(),
                format!("{prefix}x.h"),
                "inc/sibling.h".to_owned(),
            ];
            if system {
                want.push("next/x.h".to_owned());
            }
            want.extend([
                format!("{prefix}sub//y.h"),
                "inc//sub/z.h".to_owned(),
                "inc/./t.h".to_owned(),
            ]);
            assert_eq!(paths(run(&kiln, include, flags).unwrap()), want, "{include} {flags:?}");
            for oracle in ["clang++-19", "clang++-22"] {
                match run(Path::new(oracle), include, flags) {
                    Ok(out) => assert_eq!(paths(out), want, "{oracle} {include} {flags:?}"),
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => panic!("{oracle}: {e}"),
                }
            }
        }
    }
}

#[test]
fn gcc_source_paths_keep_the_requested_include_directory_spelling() {
    let d = scratch("gcc-source-trailing-separators");
    std::fs::create_dir_all(d.join("inc/sub")).unwrap();
    std::fs::write(
        d.join("inc/x.h"),
        "static_assert(__builtin_strcmp(__builtin_FILE(), \"inc//x.h\") == 0);\n\
         static_assert(__builtin_strcmp(__FILE__, \"inc/x.h\") == 0);\n\
         #include \"sub/../sibling.h\"\n",
    )
    .unwrap();
    std::fs::write(
        d.join("inc/sibling.h"),
        "static_assert(__builtin_strcmp(__builtin_FILE(), \"inc//sub/../sibling.h\") == 0);\n\
         static_assert(__builtin_strcmp(__FILE__, \"inc/sub/../sibling.h\") == 0);\n",
    )
    .unwrap();
    std::fs::write(d.join("probe.cpp"), "#include <x.h>\n").unwrap();
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let run = |flags: &[&str]| {
        let o = std::process::Command::new(&kiln)
            .args(["-std=c++26", "-nostdinc", "-Iinc//", "-fkiln-source-path-style=gcc"])
            .args(flags)
            .arg("probe.cpp")
            .current_dir(&d)
            .output()
            .unwrap();
        assert!(o.status.success(), "{flags:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8(o.stdout).unwrap()
    };
    run(&["-fsyntax-only"]);
    assert_eq!(run(&["-M", "-MT", "target"]), "target: probe.cpp inc/x.h inc/sub/../sibling.h\n");
}

#[cfg(unix)]
#[test]
fn search_and_once_verify_case_variant_headers() {
    let d = scratch::scratch_in(&std::env::temp_dir(), "include-dir-case");
    std::fs::create_dir(d.join("inc")).unwrap();
    std::fs::create_dir(d.join("next")).unwrap();
    std::fs::write(d.join("inc/x.h"), "#pragma once\nLOWER\n#include_next <x.h>\n").unwrap();
    std::fs::write(d.join("next/x.h"), "NEXT\n").unwrap();
    let is_alias = d.join("INC").exists();
    if !is_alias {
        std::fs::create_dir(d.join("INC")).unwrap();
        std::fs::write(d.join("INC/x.h"), "#pragma once\nUPPER\n").unwrap();
    }
    std::fs::write(d.join("case.cpp"), "#include <x.h>\n#include \"INC/x.h\"\n").unwrap();

    let run = |compiler: &Path| {
        std::process::Command::new(compiler)
            .args(["-std=c++26", "-Iinc", "-IINC", "-Inext", "-E", "-P", "case.cpp"])
            .current_dir(&d)
            .output()
    };
    let tokens = |out: std::process::Output| {
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8(out.stdout)
            .unwrap()
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let kiln = Path::new(env!("CARGO_BIN_EXE_kiln")).with_file_name("kiln++");
    let got = tokens(run(&kiln).unwrap());
    assert_eq!(got, ["LOWER", if is_alias { "NEXT" } else { "UPPER" }]);
    for oracle in ["clang++-19", "clang++-22"] {
        match run(Path::new(oracle)) {
            Ok(want) => assert_eq!(tokens(want), got, "{oracle}"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => panic!("{oracle}: {e}"),
        }
    }
}

/// The search block of a `-v` run (`ignoring ...` lines, both
/// `#include ... search starts here:` headers and the directories): from the
/// line after `<name> -cc1 version` through `End of search list.`.
fn search_block(stderr: &str, cc1: &str) -> String {
    let start = stderr.find(cc1).unwrap_or_else(|| panic!("no `{cc1}` line in\n{stderr}"));
    let rest = stderr[start..].split_once('\n').unwrap().1;
    rest.split("End of search list.\n").next().unwrap().to_owned() + "End of search list.\n"
}

/// `-v` prints clang's search list for each (target, stdlib) pair that has a
/// `resource/include-paths` file. The lists depend on the host's GCC
/// installations, so kiln is compared with clang++-19 run live on this host;
/// the files themselves are the reference container's (WP-228). Skipped
/// where clang++-19 or its resource directory is missing.
#[test]
fn verbose_search_lists_match_clang() {
    let clang_res = "/usr/lib/llvm-19/lib/clang/19";
    if !Path::new(clang_res).join("include").is_dir() {
        eprintln!("skipped: no {clang_res}");
        return;
    }
    let dir = repo().join("resource/include-paths");
    let mut n = 0;
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        let cmd = text.lines().nth(1).unwrap();
        let target = cmd.split_whitespace().find_map(|w| w.strip_prefix("--target=")).unwrap();
        let stdlib = cmd.split_whitespace().find(|w| w.starts_with("-stdlib=")).unwrap();
        let tflag = format!("--target={target}");
        let args =
            [&tflag, stdlib, "-resource-dir", clang_res, "-E", "-v", "-x", "c++", "/dev/null"];
        let Ok(clang) = std::process::Command::new("clang++-19").args(args).output() else {
            eprintln!("skipped: no clang++-19");
            return;
        };
        assert!(clang.status.success(), "clang++-19 {args:?} failed");
        let want = search_block(&String::from_utf8_lossy(&clang.stderr), "clang -cc1 version");
        // libc++'s headers are the LLVM installation's: clang 19's here
        // (kiln's default is LLVM 22, spec/driver.md "LLVM discovery").
        let mut kargs = args.to_vec();
        kargs.push("--llvm-dir=/usr/lib/llvm-19");
        let o = kiln(&kargs, "");
        assert_eq!(o.code, 0, "{}", o.stderr);
        let got = search_block(&o.stderr, "kiln -cc1 version");
        assert_eq!(got, want, "{target} {stdlib} ({})", path.display());
        n += 1;
    }
    assert!(n >= 4);
}

/// The GCC lines of a `-v` run (`Found candidate`/`Selected GCC
/// installation`).
fn gcc_lines(stderr: &str) -> Vec<&str> {
    stderr.lines().filter(|l| l.contains("GCC installation")).collect()
}

// spec: driver.md "Toolchain" (WP-525): `--gcc-toolchain=<dir>` makes
// `<dir>` the only prefix of the GCC installation search (clang 19/22
// `GCCInstallationDetector::init`), `--gcc-install-dir=<dir>` names the
// installation; the libstdc++ directories derive from it. A fake tree
// (two installations with a `crtbegin.o` and headers, one with neither)
// against clang++-19
// run live; skipped without it.
#[test]
fn gcc_toolchain_matches_clang() {
    let clang_res = "/usr/lib/llvm-19/lib/clang/19";
    if !Path::new(clang_res).join("include").is_dir() {
        eprintln!("skipped: no {clang_res}");
        return;
    }
    let d = scratch("gcc-toolchain");
    let tc = d.join("tc");
    for triple in ["aarch64-linux-gnu", "x86_64-linux-gnu"] {
        for v in ["15", "16.1.0", "17"] {
            let g = tc.join("lib/gcc").join(triple).join(v);
            std::fs::create_dir_all(&g).unwrap();
            if v != "17" {
                std::fs::write(g.join("crtbegin.o"), "").unwrap();
            }
        }
        let inc = tc.join("include/c++/16.1.0");
        std::fs::create_dir_all(inc.join(triple).join("bits")).unwrap();
        std::fs::write(inc.join(triple).join("bits/c++config.h"), "").unwrap();
    }
    std::fs::create_dir_all(tc.join("include/c++/16.1.0/backward")).unwrap();
    std::fs::create_dir_all(tc.join("include/c++/15")).unwrap();
    std::fs::write(tc.join("include/c++/16.1.0/vector"), "").unwrap();
    let tcs = tc.display().to_string();
    let mut n = 0;
    for target in ["--target=aarch64-linux-gnu", "--target=x86_64-linux-gnu"] {
        let triple = &target["--target=".len()..];
        let install = format!("{tcs}/lib/gcc/{triple}/15/");
        for gcc in [format!("--gcc-toolchain={tcs}/"), format!("--gcc-install-dir={install}")] {
            let args =
                [target, &gcc, "-resource-dir", clang_res, "-E", "-v", "-x", "c++", "/dev/null"];
            let Ok(clang) = std::process::Command::new("clang++-19").args(args).output() else {
                eprintln!("skipped: no clang++-19");
                return;
            };
            assert!(clang.status.success(), "clang++-19 {args:?} failed");
            let cerr = String::from_utf8_lossy(&clang.stderr);
            let o = kiln(&args, "");
            assert_eq!(o.code, 0, "{}", o.stderr);
            assert_eq!(gcc_lines(&o.stderr), gcc_lines(&cerr), "{args:?}");
            assert_eq!(
                search_block(&o.stderr, "kiln -cc1 version"),
                search_block(&cerr, "clang -cc1 version"),
                "{args:?}"
            );
            n += 1;
        }
    }
    assert_eq!(n, 4);
    let bad = format!("--gcc-install-dir={tcs}/lib/gcc/aarch64-linux-gnu/17");
    let o = kiln(&[&bad, "-fsyntax-only", "-x", "c++", "/dev/null"], "");
    assert_eq!(
        (o.code, o.stderr),
        (
            1,
            format!(
                "kiln++: error: '{tcs}/lib/gcc/aarch64-linux-gnu/17' does not contain a GCC installation\n"
            )
        )
    );
    std::fs::remove_dir_all(&d).unwrap();
}

// spec: driver.md "Toolchain" (WP-1002): Debian's cross GCCs live under
// `<prefix>/<lib>/gcc-cross/<triple>/<version>` (clang 19/22
// `ScanLibDirForGCCTriple`, after `gcc/<triple>`), and their libstdc++
// under `<libdir>/../<triple>/include/c++/<v>` with the target directory
// `.../<v>/<triple>` (clang `addGCCLibStdCxxIncludePaths`, first). A fake
// tree per target: a native GCC 13 and a cross GCC 14 (the newer wins),
// against clang++-19 run live; skipped without it.
#[test]
fn gcc_cross_toolchain_matches_clang() {
    let clang_res = "/usr/lib/llvm-19/lib/clang/19";
    if !Path::new(clang_res).join("include").is_dir() {
        eprintln!("skipped: no {clang_res}");
        return;
    }
    let d = scratch("gcc-cross");
    let mut n = 0;
    for triple in ["aarch64-linux-gnu", "x86_64-linux-gnu"] {
        let tc = d.join(triple);
        for (sub, v) in [("gcc", "13"), ("gcc-cross", "14")] {
            let g = tc.join("lib").join(sub).join(triple).join(v);
            std::fs::create_dir_all(&g).unwrap();
            std::fs::write(g.join("crtbegin.o"), "").unwrap();
        }
        let inc = tc.join(triple).join("include/c++/14");
        std::fs::create_dir_all(inc.join(triple).join("bits")).unwrap();
        std::fs::create_dir_all(inc.join("backward")).unwrap();
        std::fs::create_dir_all(tc.join("include/c++/13")).unwrap();
        let tcs = tc.display().to_string();
        let target = format!("--target={triple}");
        let gcc = format!("--gcc-toolchain={tcs}");
        let args =
            [&target, &gcc, "-resource-dir", clang_res, "-E", "-v", "-x", "c++", "/dev/null"];
        let Ok(clang) = std::process::Command::new("clang++-19").args(args).output() else {
            eprintln!("skipped: no clang++-19");
            return;
        };
        assert!(clang.status.success(), "clang++-19 {args:?} failed");
        let cerr = String::from_utf8_lossy(&clang.stderr);
        let o = kiln(&args, "");
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(
            o.stderr
                .contains(&format!("Selected GCC installation: {tcs}/lib/gcc-cross/{triple}/14")),
            "{}",
            o.stderr
        );
        assert_eq!(gcc_lines(&o.stderr), gcc_lines(&cerr), "{args:?}");
        assert_eq!(
            search_block(&o.stderr, "kiln -cc1 version"),
            search_block(&cerr, "clang -cc1 version"),
            "{args:?}"
        );
        n += 1;
    }
    assert_eq!(n, 2);
    std::fs::remove_dir_all(&d).unwrap();
}

// spec: driver.md "Target features" (WP-808): `+outline-atomics` is the
// AArch64 default only with a GCC installation of 9.3.1 or later (clang
// 19/22 `Linux::IsAArch64OutlineAtomicsDefault`), so a cross compile with
// no AArch64 GCC gets inline atomics; `-m[no-]outline-atomics` decides
// regardless. Fake installations are named, so the host's GCC does not
// matter; clang++-19, when present, must agree.
#[test]
fn aarch64_outline_atomics_follow_the_gcc_installation() {
    let d = scratch("outline-atomics");
    let mut cases = Vec::new();
    for (v, want) in [("9.3.0", false), ("9.3.1", true), ("14", true)] {
        let g = d.join(v).join("lib/gcc/aarch64-linux-gnu").join(v);
        std::fs::create_dir_all(&g).unwrap();
        std::fs::write(g.join("crtbegin.o"), "").unwrap();
        cases.push((format!("--gcc-toolchain={}", d.join(v).display()), None, want));
    }
    let none = d.join("none");
    std::fs::create_dir_all(&none).unwrap();
    let no_gcc = format!("--gcc-toolchain={}", none.display());
    cases.push((no_gcc.clone(), None, false));
    cases.push((no_gcc.clone(), Some("-moutline-atomics"), true));
    cases.push((cases[2].0.clone(), Some("-mno-outline-atomics"), false));
    let src = "int f(int *p) { return __atomic_fetch_add(p, 1, 5); }\n";
    for (gcc, flag, want) in &cases {
        let mut args = vec!["--target=aarch64-linux-gnu", gcc.as_str(), "-S", "-emit-llvm"];
        args.extend(flag.iter().copied());
        args.extend(["-o", "-", "-x", "c++", "-"]);
        let o = kiln(&args, src);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert_eq!(o.stdout.contains("+outline-atomics"), *want, "{args:?}");
        // `-outline-atomics` only when written, as clang.
        assert_eq!(o.stdout.contains("-outline-atomics"), *flag == Some("-mno-outline-atomics"));
        if let Ok(c) = std::process::Command::new("clang++-19")
            .args(&args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()
            .and_then(|mut c| {
                use std::io::Write as _;
                c.stdin.take().unwrap().write_all(src.as_bytes())?;
                c.wait_with_output()
            })
        {
            let cout = String::from_utf8_lossy(&c.stdout);
            if c.status.success() {
                let f = |s: &str| (s.contains("+outline-atomics"), s.contains("-outline-atomics"));
                assert_eq!(f(&cout), f(&o.stdout), "clang++-19 {args:?}");
            }
        }
    }
    std::fs::remove_dir_all(&d).unwrap();
}

// spec: driver.md "Floating-point flags" (WP-806): only
// `-fdenormal-fp-math=` gives `denormal-fp-math`. `-ffast-math` on x86-64
// with a GCC installation that has `crtfastmath.o` adds none, as clang 19
// and 22 (the link still adds `crtfastmath.o`). The host's own GCC must
// not matter, so a fake installation is named.
#[test]
fn fast_math_x86_64_crtfastmath_keeps_ieee_denormals() {
    let d = scratch("crtfastmath");
    let g = d.join("tc/lib/gcc/x86_64-linux-gnu/14");
    std::fs::create_dir_all(&g).unwrap();
    std::fs::write(g.join("crtbegin.o"), "").unwrap();
    std::fs::write(g.join("crtfastmath.o"), "").unwrap();
    let gcc = format!("--gcc-toolchain={}", d.join("tc").display());
    let src = "float f(float a, float b) { return a * b; }\n";
    for fast in ["-ffast-math", "-Ofast", "-funsafe-math-optimizations"] {
        let args = [
            "--target=x86_64-linux-gnu",
            &gcc,
            fast,
            "-S",
            "-emit-llvm",
            "-o",
            "-",
            "-x",
            "c++",
            "-",
        ];
        let o = kiln(&args, src);
        assert_eq!(o.code, 0, "{}", o.stderr);
        assert!(o.stdout.contains("\"no-signed-zeros-fp-math\"=\"true\""), "{fast}: {}", o.stdout);
        assert!(!o.stdout.contains("denormal-fp-math"), "{fast}: {}", o.stdout);
    }
    let o = kiln(
        &[
            "--target=x86_64-linux-gnu",
            &gcc,
            "-ffast-math",
            "-fdenormal-fp-math=preserve-sign",
            "-fno-fast-math",
            "-S",
            "-emit-llvm",
            "-o",
            "-",
            "-x",
            "c++",
            "-",
        ],
        src,
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("\"denormal-fp-math\"=\"preserve-sign,preserve-sign\""));
    std::fs::remove_dir_all(&d).unwrap();
}

/// clang 19's stderr for `clang -E <dir>/a.cpp` with `<dir>` replaced by
/// `@`: nested and repeated inclusions, a macro-expanded header name, a
/// note (which prints no include stack of its own) and a diagnostic back
/// in the main file.
const INCLUDE_STACK_GOLDEN: &str = "\
In file included from @/a.cpp:1:
In file included from @/b.h:2:
@/c.h:1:9: warning: 'M' macro redefined [-Wmacro-redefined]
    1 | #define M 2
      |         ^
@/b.h:1:9: note: previous definition is here
    1 | #define M 1
      |         ^
In file included from @/a.cpp:1:
In file included from @/b.h:2:
@/c.h:2:2: warning: in c [-W#warnings]
    2 | #warning in c
      |  ^
In file included from @/a.cpp:1:
@/b.h:3:2: warning: in b [-W#warnings]
    3 | #warning in b
      |  ^
In file included from @/a.cpp:3:
@/c.h:2:2: warning: in c [-W#warnings]
    2 | #warning in c
      |  ^
@/a.cpp:4:2: error: main
    4 | #error main
      |  ^
4 warnings and 1 error generated.
";

// spec: diag.md §9.6 (include stack); [cpp.include] (each inclusion is a
// distinct location range, `SourceManager::add_inclusion`)
#[test]
fn include_stack_like_clang() {
    let d = scratch("include-stack");
    std::fs::write(
        d.join("a.cpp"),
        "#include \"b.h\"\n#define HDR \"c.h\"\n#include HDR\n#error main\n",
    )
    .unwrap();
    std::fs::write(d.join("b.h"), "#define M 1\n#include \"c.h\"\n#warning in b\n").unwrap();
    std::fs::write(d.join("c.h"), "#define M 2\n#warning in c\n").unwrap();
    let a = d.join("a.cpp");
    let o = kiln(&["-E", "-o", "/dev/null", a.to_str().unwrap()], "");
    assert_eq!(o.code, 1);
    let dir = d.to_str().unwrap();
    assert_eq!(o.stderr, INCLUDE_STACK_GOLDEN.replace('@', dir));
    // The line markers are unchanged (clang 19's).
    let o = kiln(&["-E", a.to_str().unwrap()], "");
    let markers: Vec<&str> =
        o.stdout.lines().filter(|l| l.starts_with("# ") && !l.contains('<')).collect();
    let want = [
        "# 1 \"@/a.cpp\"",
        "# 1 \"@/a.cpp\" 2",
        "# 1 \"@/b.h\" 1",
        "# 1 \"@/c.h\" 1",
        "# 3 \"@/b.h\" 2",
        "# 2 \"@/a.cpp\" 2",
        "# 1 \"@/c.h\" 1",
        "# 4 \"@/a.cpp\" 2",
    ];
    assert_eq!(markers, want.map(|m| m.replace('@', dir)));
    let _ = std::fs::remove_dir_all(&d);
}

// clang 19's stderr for the files of `system_header_warnings_like_clang`
// (`@` is the scratch directory), without and with `-Wsystem-headers`.
const SYSTEM_HEADER_GOLDEN: &str = r"In file included from @/a.cpp:1:
@/sys/s.h:1:2: warning: in s [-W#warnings]
    1 | #warning in s
      |  ^
In file included from @/a.cpp:2:
@/u.h:1:10: warning: multi-character character constant [-Wmultichar]
    1 | int u1 = 'ef';
      |          ^
@/a.cpp:3:9: warning: multi-character character constant [-Wmultichar]
    3 | int m = M;
      |         ^
@/sys/s.h:2:11: note: expanded from macro 'M'
    2 | #define M 'ab'
      |           ^
3 warnings generated.
";
const SYSTEM_HEADER_ALL_GOLDEN: &str = r"In file included from @/a.cpp:1:
@/sys/s.h:1:2: warning: in s [-W#warnings]
    1 | #warning in s
      |  ^
@/sys/s.h:3:9: warning: multi-character character constant [-Wmultichar]
    3 | int s = 'cd';
      |         ^
In file included from @/a.cpp:2:
@/u.h:1:10: warning: multi-character character constant [-Wmultichar]
    1 | int u1 = 'ef';
      |          ^
@/u.h:3:10: warning: multi-character character constant [-Wmultichar]
    3 | int u2 = 'gh';
      |          ^
@/a.cpp:3:9: warning: multi-character character constant [-Wmultichar]
    3 | int m = M;
      |         ^
@/sys/s.h:2:11: note: expanded from macro 'M'
    2 | #define M 'ab'
      |           ^
5 warnings generated.
";

// spec: diag.md §5.4 (warnings in system headers); spec/source.md "File
// kinds"; spec/pp.md (`#pragma GCC system_header`, `-isystem`)
#[test]
fn system_header_warnings_like_clang() {
    let d = scratch("system-headers");
    std::fs::create_dir_all(d.join("sys")).unwrap();
    std::fs::write(d.join("a.cpp"), "#include <s.h>\n#include \"u.h\"\nint m = M;\n").unwrap();
    std::fs::write(d.join("sys/s.h"), "#warning in s\n#define M 'ab'\nint s = 'cd';\n").unwrap();
    std::fs::write(d.join("u.h"), "int u1 = 'ef';\n#pragma GCC system_header\nint u2 = 'gh';\n")
        .unwrap();
    let (a, sys) = (d.join("a.cpp"), d.join("sys"));
    let (a, sys) = (a.to_str().unwrap(), sys.to_str().unwrap());
    let dir = d.to_str().unwrap();
    let o = kiln(&["-fsyntax-only", "-isystem", sys, a], "");
    assert_eq!(o.code, 0);
    assert_eq!(o.stderr, SYSTEM_HEADER_GOLDEN.replace('@', dir));
    let o = kiln(&["-fsyntax-only", "-Wsystem-headers", "-isystem", sys, a], "");
    assert_eq!(o.code, 0);
    assert_eq!(o.stderr, SYSTEM_HEADER_ALL_GOLDEN.replace('@', dir));
    let _ = std::fs::remove_dir_all(&d);
}

/// `-m[no-]outline-atomics` on x86-64: clang 19's `-Woption-ignored` text,
/// naming the last spelling, in every mode; `-Werror` makes it an error
/// (no job runs), `-w` silences it, and `AArch64` takes the flag (WP-228).
#[test]
fn outline_atomics_ignored_on_x86_64() {
    let x86 = "--target=x86_64-unknown-linux-gnu";
    let warn = |flag: &str| {
        format!(
            "kiln++: warning: 'x86_64' does not support '{flag}'; flag ignored [-Woption-ignored]\n"
        )
    };
    let o = kiln(&[x86, "-moutline-atomics", "-fsyntax-only", "-x", "c++", "-"], "int x;\n");
    assert_eq!((o.code, o.stderr.as_str()), (0, warn("-moutline-atomics").as_str()));
    let o = kiln(
        &[x86, "-moutline-atomics", "-mno-outline-atomics", "-E", "-x", "c++", "-"],
        "int x;\n",
    );
    assert_eq!((o.code, o.stderr.as_str()), (0, warn("-mno-outline-atomics").as_str()));
    let o = kiln(&[x86, "-mno-outline-atomics", "-Werror", "-E", "-x", "c++", "-"], "int x;\n");
    assert_eq!(o.code, 1);
    assert_eq!(
        o.stderr,
        "kiln++: error: 'x86_64' does not support '-mno-outline-atomics'; flag ignored \
         [-Werror,-Woption-ignored]\n"
    );
    assert_eq!(o.stdout, "");
    for quiet in ["-w", "-Wno-option-ignored"] {
        let o = kiln(&[x86, "-moutline-atomics", quiet, "-fsyntax-only", "-x", "c++", "-"], "");
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{quiet}");
    }
    let a64 = "--target=aarch64-unknown-linux-gnu";
    let o = kiln(&[a64, "-mno-outline-atomics", "-fsyntax-only", "-x", "c++", "-"], "int x;\n");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
}

/// One driver, two names (spec/driver.md "Driver modes", "Input
/// languages"): the program name picks the mode and the diagnostics'
/// prefix; `kiln++` compiles `.c`/`.h`/`.i` as C++ with clang++'s
/// deprecated warning once per input (`-Werror` stops the run, `-w` and
/// `-Wno-deprecated` silence it); `kiln` takes them, and standard input,
/// as C; `-x` beats both; `--driver-mode=` overrides the name, the last
/// one winning.
#[test]
fn driver_modes() {
    let dir = scratch("modes");
    for (f, src) in [("a.c", "int a = __cplusplus;\n"), ("b.h", "int b;\n"), ("c.i", "int c;\n")] {
        std::fs::write(dir.join(f), src).unwrap();
    }
    let path = |f: &str| dir.join(f).display().to_string();
    let (c_src, h_src, i_src) = (path("a.c"), path("b.h"), path("c.i"));
    let warn = |from: &str, to: &str| {
        format!(
            "kiln++: warning: treating '{from}' input as '{to}' when in C++ mode, this behavior \
             is deprecated [-Wdeprecated]\n"
        )
    };
    let o = kiln(&["-E", "-P", &c_src, &h_src, &i_src], "");
    assert_eq!(o.code, 0);
    assert_eq!(
        o.stderr,
        warn("c", "c++") + &warn("c-header", "c++-header") + &warn("cpp-output", "c++-cpp-output")
    );
    assert!(o.stdout.starts_with("int a = 201703L;"), "{}", o.stdout);
    let o = kiln_named(Some("/usr/local/bin/kiln++"), &["-fsyntax-only", &c_src], "");
    assert_eq!((o.code, o.stderr), (0, warn("c", "c++")));
    let o = kiln(&["-fsyntax-only", "-Werror", &c_src], "");
    assert_eq!(o.code, 1);
    assert_eq!(
        o.stderr,
        "kiln++: error: treating 'c' input as 'c++' when in C++ mode, this behavior is \
         deprecated [-Werror,-Wdeprecated]\n"
    );
    for quiet in ["-w", "-Wno-deprecated"] {
        let o = kiln(&["-fsyntax-only", quiet, &c_src], "");
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{quiet}");
    }
    // `-x` beats the mode: no promotion, C.
    let o = kiln(&["-E", "-P", "-x", "c", &c_src], "");
    assert_eq!((o.code, o.stderr.as_str(), o.stdout.as_str()), (0, "", "int a = __cplusplus;\n"));

    // `kiln`: C by extension (a `.h` is a C header), C++ otherwise,
    // standard input C.
    let o = kiln_named(Some("kiln"), &["-E", "-P", &c_src], "");
    assert_eq!((o.code, o.stderr.as_str(), o.stdout.as_str()), (0, "", "int a = __cplusplus;\n"));
    let o = kiln_named(Some("kiln"), &["-fsyntax-only", &h_src], "");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    let o = kiln_named(Some("kiln"), &["-E", "-P", "-"], "__cplusplus __STDC_VERSION__\n");
    assert_eq!((o.code, o.stdout.as_str()), (0, "__cplusplus 201710L\n"));
    let o = kiln_named(Some("kiln"), &["-E", "-P", "-x", "c++", &c_src], "");
    assert!(o.stdout.starts_with("int a = 201703L;"), "{}", o.stdout);
    let o = kiln_named(Some("kiln"), &[], "");
    assert_eq!((o.code, o.stderr.as_str()), (1, "kiln: error: no input files\n"));

    // `--driver-mode=`: the last wins; the prefix stays the program's.
    let o = kiln_named(Some("kiln"), &["--driver-mode=g++", "-fsyntax-only", &c_src], "");
    assert_eq!((o.code, o.stderr), (0, warn("c", "c++").replace("kiln++:", "kiln:")));
    let o = kiln(&["--driver-mode=gcc", "-E", "-P", &c_src, "--driver-mode=gcc"], "");
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    let o = kiln(&["--driver-mode=cl", &c_src], "");
    assert_eq!(
        (o.code, o.stderr.as_str()),
        (1, "kiln++: error: unsupported argument 'cl' to option '--driver-mode='\n")
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// [except.spec]/5, [class.virtual]/2, [dcl.init.general]/16.9: clang 19's
/// stderr for `clang++ -std=c++26 -fsyntax-only -x c++ -` on
/// `EXC_SPEC_SOURCE`, fix-its after cv- and ref-qualifiers and the
/// initializer's range included (the corpus harness ignores both).
const EXC_SPEC_SOURCE: &str = r"struct A {
  void f() const noexcept;
  void g() & noexcept;
  void h() const volatile && noexcept;
  void i() volatile const noexcept;
};
void A::f() const {}
void A::g() & {}
void A::h() const volatile && {}
void A::i() volatile const {}
struct B { virtual void m() noexcept; };
struct C : B { void m(); };
void (*p)() noexcept = (void (*)())nullptr;
";
const EXC_SPEC_GOLDEN: &str = r"<stdin>:7:9: error: 'f' is missing exception specification 'noexcept'
    7 | void A::f() const {}
      |         ^
      |                   noexcept
<stdin>:2:8: note: previous declaration is here
    2 |   void f() const noexcept;
      |        ^
<stdin>:8:9: error: 'g' is missing exception specification 'noexcept'
    8 | void A::g() & {}
      |         ^
      |               noexcept
<stdin>:3:8: note: previous declaration is here
    3 |   void g() & noexcept;
      |        ^
<stdin>:9:9: error: 'h' is missing exception specification 'noexcept'
    9 | void A::h() const volatile && {}
      |         ^
      |                               noexcept
<stdin>:4:8: note: previous declaration is here
    4 |   void h() const volatile && noexcept;
      |        ^
<stdin>:10:9: error: 'i' is missing exception specification 'noexcept'
   10 | void A::i() volatile const {}
      |         ^
      |                            noexcept
<stdin>:5:8: note: previous declaration is here
    5 |   void i() volatile const noexcept;
      |        ^
<stdin>:12:21: error: exception specification of overriding function is more lax than base version
   12 | struct C : B { void m(); };
      |                     ^
<stdin>:11:25: note: overridden virtual function is here
   11 | struct B { virtual void m() noexcept; };
      |                         ^
<stdin>:13:8: error: cannot initialize a variable of type 'void (*)() noexcept' with an rvalue of type 'void (*)()': different exception specifications
   13 | void (*p)() noexcept = (void (*)())nullptr;
      |        ^               ~~~~~~~~~~~~~~~~~~~
6 errors generated.
";

#[test]
fn exception_spec_fixits_and_ranges_like_clang() {
    let o = kiln(&["-std=c++26", "-fsyntax-only", "-"], EXC_SPEC_SOURCE);
    assert_eq!((o.code, o.stderr.as_str()), (1, EXC_SPEC_GOLDEN));
}

/// [class.bit]/1, /3, [dcl.pre]/12: bit-field diagnostics underline the
/// width where clang does (zero width, non-integral field type, a
/// non-integral width, a static member or typedef with a width), and a
/// failed `static_assert` comparison's note underlines the whole
/// comparison (clang `DiagnoseStaticAssertDetails`) (WP-320).
const BIT_WIDTH_SOURCE: &str = r"struct A { int c : 0; int d : (0); float f : 3; int g : 2.0; };
struct C { static int s : 3; typedef int td : 2; };
constexpr struct D { unsigned u : 3; int s : 2; } d{5, 1};
static_assert(d.u == 4);
static_assert(d.s + 1 == 3);
";

/// clang 19's `-fsyntax-only` output for `BIT_WIDTH_SOURCE`.
const BIT_WIDTH_GOLDEN: &str = r"<stdin>:1:16: error: named bit-field 'c' has zero width
    1 | struct A { int c : 0; int d : (0); float f : 3; int g : 2.0; };
      |                ^   ~
<stdin>:1:27: error: named bit-field 'd' has zero width
    1 | struct A { int c : 0; int d : (0); float f : 3; int g : 2.0; };
      |                           ^   ~~~
<stdin>:1:42: error: bit-field 'f' has non-integral type 'float'
    1 | struct A { int c : 0; int d : (0); float f : 3; int g : 2.0; };
      |                                          ^   ~
<stdin>:1:57: error: integral constant expression must have integral or unscoped enumeration type, not 'double'
    1 | struct A { int c : 0; int d : (0); float f : 3; int g : 2.0; };
      |                                                         ^~~
<stdin>:2:23: error: static member 's' cannot be a bit-field
    2 | struct C { static int s : 3; typedef int td : 2; };
      |                       ^   ~
<stdin>:2:42: error: typedef member 'td' cannot be a bit-field
    2 | struct C { static int s : 3; typedef int td : 2; };
      |                                          ^    ~
<stdin>:4:15: error: static assertion failed due to requirement 'd.u == 4'
    4 | static_assert(d.u == 4);
      |               ^~~~~~~~
<stdin>:4:19: note: expression evaluates to '5 == 4'
    4 | static_assert(d.u == 4);
      |               ~~~~^~~~
<stdin>:5:15: error: static assertion failed due to requirement 'd.s + 1 == 3'
    5 | static_assert(d.s + 1 == 3);
      |               ^~~~~~~~~~~~
<stdin>:5:23: note: expression evaluates to '2 == 3'
    5 | static_assert(d.s + 1 == 3);
      |               ~~~~~~~~^~~~
8 errors generated.
";

#[test]
fn bit_width_and_static_assert_ranges_like_clang() {
    let o = kiln(&["-std=c++26", "-fsyntax-only", "-"], BIT_WIDTH_SOURCE);
    assert_eq!((o.code, o.stderr.as_str()), (1, BIT_WIDTH_GOLDEN));
}

/// [lex.string.uneval]/1: an invalid escape in an unevaluated string is
/// underlined whole, from the backslash to the end of the escape (clang
/// `ProcessCharEscape`), after the escape's own diagnostic; and display
/// columns follow LLVM 22's width tables (a wide CJK character is 2
/// columns, a combining mark 0, an unassigned code point prints as
/// `<U+0378>`, 8 columns) (WP-1268).
const UNEVAL_ESCAPE_SOURCE: &str = r#"static_assert(false, "a\x01b" "\101" "\o{7}");
static_assert(false, "\777\og");
[[deprecated("\x{41}\q")]] void f();
const char *漢́ = "͸\q";
static_assert(false, "\u00\x{}\u{4g}\N{abc");
"#;

/// clang 22's `-fsyntax-only` output for `UNEVAL_ESCAPE_SOURCE` (clang 19
/// differs only in not reporting `\x{}` as an invalid unevaluated escape).
const UNEVAL_ESCAPE_GOLDEN: &str = r#"<stdin>:1:24: error: invalid escape sequence '\x01b' in an unevaluated string literal
    1 | static_assert(false, "a\x01b" "\101" "\o{7}");
      |                        ^~~~~
<stdin>:1:32: error: invalid escape sequence '\101' in an unevaluated string literal
    1 | static_assert(false, "a\x01b" "\101" "\o{7}");
      |                                ^~~~
<stdin>:1:39: error: invalid escape sequence '\o{7}' in an unevaluated string literal
    1 | static_assert(false, "a\x01b" "\101" "\o{7}");
      |                                       ^~~~~
<stdin>:2:23: error: octal escape sequence out of range
    2 | static_assert(false, "\777\og");
      |                       ^~~~
<stdin>:2:23: error: invalid escape sequence '\777' in an unevaluated string literal
    2 | static_assert(false, "\777\og");
      |                       ^~~~
<stdin>:2:27: error: expected '{' after '\o' escape sequence
    2 | static_assert(false, "\777\og");
      |                           ^~
<stdin>:2:27: error: invalid escape sequence '\o' in an unevaluated string literal
    2 | static_assert(false, "\777\og");
      |                           ^~
<stdin>:3:15: error: invalid escape sequence '\x{41}' in an unevaluated string literal
    3 | [[deprecated("\x{41}\q")]] void f();
      |               ^~~~~~
<stdin>:3:21: warning: unknown escape sequence '\q' [-Wunknown-escape-sequence]
    3 | [[deprecated("\x{41}\q")]] void f();
      |                     ^~
<stdin>:3:21: error: invalid escape sequence '\q' in an unevaluated string literal
    3 | [[deprecated("\x{41}\q")]] void f();
      |                     ^~
<stdin>:4:24: warning: unknown escape sequence '\q' [-Wunknown-escape-sequence]
    4 | const char *漢́ = "<U+0378>\q";
      |                           ^~
<stdin>:5:23: error: incomplete universal character name
    5 | static_assert(false, "\u00\x{}\u{4g}\N{abc");
      |                       ^~~~
<stdin>:5:27: error: delimited escape sequence cannot be empty
    5 | static_assert(false, "\u00\x{}\u{4g}\N{abc");
      |                           ^~~
<stdin>:5:27: error: invalid escape sequence '\x{}' in an unevaluated string literal
    5 | static_assert(false, "\u00\x{}\u{4g}\N{abc");
      |                           ^~~~
<stdin>:5:31: error: invalid digit 'g' in escape sequence
    5 | static_assert(false, "\u00\x{}\u{4g}\N{abc");
      |                               ^~~~
<stdin>:5:37: error: incomplete universal character name
    5 | static_assert(false, "\u00\x{}\u{4g}\N{abc");
      |                                     ^~~
2 warnings and 14 errors generated.
"#;

#[test]
fn unevaluated_string_escape_ranges_like_clang() {
    let o = kiln(&["-std=c++26", "-fsyntax-only", "-"], UNEVAL_ESCAPE_SOURCE);
    assert_eq!((o.code, o.stderr.as_str()), (1, UNEVAL_ESCAPE_GOLDEN));
}

/// A compound literal is underlined to its `}` (clang
/// `CompoundLiteralExpr::getEndLoc`), also where its initializer is the
/// written element alone (a prvalue of the class, a conversion function's
/// result) and where an array literal is under the node that destroys its
/// elements (WP-6319).
const COMPOUND_LITERAL_RANGES_SOURCE: &str = r"struct C { int v; C(int); C(const C &); ~C(); };
struct K { operator C() const; };
struct Arr { C c; };
K conv;
void g();
void f() {
  (C){conv};
  (C){K()};
  (C){C(2)};
  (Arr){Arr{C(2)}};
  (C[2]){1, 2};
  (C){1};
  (C){conv} + g();
  (C){C(2)} + g();
  (C[2]){1, 2} + g();
  (C[1]){{conv}} + g();
  (Arr){Arr{C(2)}} + g();
  (int){1} + g();
}
";

/// clang 22's and 19's `-fsyntax-only` output for
/// `COMPOUND_LITERAL_RANGES_SOURCE`.
const COMPOUND_LITERAL_RANGES_GOLDEN: &str = r"<stdin>:13:13: error: invalid operands to binary expression ('C' and 'void')
   13 |   (C){conv} + g();
      |   ~~~~~~~~~ ^ ~~~
<stdin>:14:13: error: invalid operands to binary expression ('C' and 'void')
   14 |   (C){C(2)} + g();
      |   ~~~~~~~~~ ^ ~~~
<stdin>:15:16: error: invalid operands to binary expression ('C[2]' and 'void')
   15 |   (C[2]){1, 2} + g();
      |   ~~~~~~~~~~~~ ^ ~~~
<stdin>:16:18: error: invalid operands to binary expression ('C[1]' and 'void')
   16 |   (C[1]){{conv}} + g();
      |   ~~~~~~~~~~~~~~ ^ ~~~
<stdin>:17:20: error: invalid operands to binary expression ('Arr' and 'void')
   17 |   (Arr){Arr{C(2)}} + g();
      |   ~~~~~~~~~~~~~~~~ ^ ~~~
<stdin>:18:12: error: invalid operands to binary expression ('int' and 'void')
   18 |   (int){1} + g();
      |   ~~~~~~~~ ^ ~~~
<stdin>:7:3: warning: expression result unused [-Wunused-value]
    7 |   (C){conv};
      |   ^~~~~~~~~
<stdin>:8:3: warning: expression result unused [-Wunused-value]
    8 |   (C){K()};
      |   ^~~~~~~~
<stdin>:9:3: warning: expression result unused [-Wunused-value]
    9 |   (C){C(2)};
      |   ^~~~~~~~~
<stdin>:10:3: warning: expression result unused [-Wunused-value]
   10 |   (Arr){Arr{C(2)}};
      |   ^~~~~~~~~~~~~~~~
<stdin>:11:3: warning: expression result unused [-Wunused-value]
   11 |   (C[2]){1, 2};
      |   ^~~~~~~~~~~~
<stdin>:12:3: warning: expression result unused [-Wunused-value]
   12 |   (C){1};
      |   ^~~~~~
6 warnings and 6 errors generated.
";

#[test]
fn compound_literal_ranges_like_clang() {
    for level in ["-fclang-compat=22", "-fclang-compat=19"] {
        let o = kiln(&["-std=c++20", "-fsyntax-only", level, "-"], COMPOUND_LITERAL_RANGES_SOURCE);
        assert_eq!((o.code, o.stderr.as_str()), (1, COMPOUND_LITERAL_RANGES_GOLDEN), "{level}");
    }
}

/// C99 6.10.1 (WP-1290): an `#if` operator's diagnostics underline its
/// operands (clang `PPValue` ranges: a parenthesized operand includes the
/// parentheses, a unary operator its operand, `defined(X)` runs to the
/// token after the `)`), `x(` with `x` undefined is a call of an
/// undefined function-like macro; and in C a call of an undeclared
/// function is reported at its name, while an undeclared identifier is
/// underlined at clang 22 only (as in C++).
const C_RANGES_SOURCE: &str = r"#define F(x) x
#define H (1 + 2)
#if (F(1) + 2
#endif
#if H / (2 - 2)
#endif
#if 1 ? 2 : x(3)
#endif
#if (-1 < 0u) + 9223372036854775807 + 1 + defined(H) / 0
#endif
#if 9223372036854775807 + 1 1
#endif
#if 1 ? 2
#endif
int main(void) {
  foo(1);
  return bar + qux(2);
}
";

/// `clang-22 -x c -std=c99 -fsyntax-only` on `C_RANGES_SOURCE`.
const C_RANGES_GOLDEN_22: &str = r"<stdin>:3:14: error: expected ')' in preprocessor expression
    3 | #if (F(1) + 2
      |      ~~~~~~~~^
<stdin>:3:5: note: to match this '('
    3 | #if (F(1) + 2
      |     ^
<stdin>:5:7: error: division by zero in preprocessor expression
    5 | #if H / (2 - 2)
      |     ~ ^ ~~~~~~~
<stdin>:7:13: error: function-like macro 'x' is not defined
    7 | #if 1 ? 2 : x(3)
      |             ^
<stdin>:9:9: warning: left side of operator converted from negative value to unsigned: -1 to 18446744073709551615
    9 | #if (-1 < 0u) + 9223372036854775807 + 1 + defined(H) / 0
      |      ~~ ^ ~~
<stdin>:9:37: warning: integer overflow in preprocessor expression
    9 | #if (-1 < 0u) + 9223372036854775807 + 1 + defined(H) / 0
      |     ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~ ^ ~
<stdin>:9:54: error: division by zero in preprocessor expression
    9 | #if (-1 < 0u) + 9223372036854775807 + 1 + defined(H) / 0
      |                                           ~~~~~~~~~~~^ ~
<stdin>:11:29: error: token is not a valid binary operator in a preprocessor subexpression
   11 | #if 9223372036854775807 + 1 1
      |                           ~ ^
<stdin>:13:10: error: expected ':'
   13 | #if 1 ? 2
      |     ~   ~^
<stdin>:13:7: note: to match this '?'
   13 | #if 1 ? 2
      |       ^
<stdin>:16:3: error: call to undeclared function 'foo'; ISO C99 and later do not support implicit function declarations [-Wimplicit-function-declaration]
   16 |   foo(1);
      |   ^
<stdin>:17:10: error: use of undeclared identifier 'bar'
   17 |   return bar + qux(2);
      |          ^~~
<stdin>:17:16: error: call to undeclared function 'qux'; ISO C99 and later do not support implicit function declarations [-Wimplicit-function-declaration]
   17 |   return bar + qux(2);
      |                ^
2 warnings and 9 errors generated.
";

/// `clang-19 -x c -std=c99 -fsyntax-only` on `C_RANGES_SOURCE`: clang 19
/// reports the undeclared identifier last (its `TypoExpr`), unranged.
const C_RANGES_GOLDEN_19: &str = r"<stdin>:3:14: error: expected ')' in preprocessor expression
    3 | #if (F(1) + 2
      |      ~~~~~~~~^
<stdin>:3:5: note: to match this '('
    3 | #if (F(1) + 2
      |     ^
<stdin>:5:7: error: division by zero in preprocessor expression
    5 | #if H / (2 - 2)
      |     ~ ^ ~~~~~~~
<stdin>:7:13: error: function-like macro 'x' is not defined
    7 | #if 1 ? 2 : x(3)
      |             ^
<stdin>:9:9: warning: left side of operator converted from negative value to unsigned: -1 to 18446744073709551615
    9 | #if (-1 < 0u) + 9223372036854775807 + 1 + defined(H) / 0
      |      ~~ ^ ~~
<stdin>:9:37: warning: integer overflow in preprocessor expression
    9 | #if (-1 < 0u) + 9223372036854775807 + 1 + defined(H) / 0
      |     ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~ ^ ~
<stdin>:9:54: error: division by zero in preprocessor expression
    9 | #if (-1 < 0u) + 9223372036854775807 + 1 + defined(H) / 0
      |                                           ~~~~~~~~~~~^ ~
<stdin>:11:29: error: token is not a valid binary operator in a preprocessor subexpression
   11 | #if 9223372036854775807 + 1 1
      |                           ~ ^
<stdin>:13:10: error: expected ':'
   13 | #if 1 ? 2
      |     ~   ~^
<stdin>:13:7: note: to match this '?'
   13 | #if 1 ? 2
      |       ^
<stdin>:16:3: error: call to undeclared function 'foo'; ISO C99 and later do not support implicit function declarations [-Wimplicit-function-declaration]
   16 |   foo(1);
      |   ^
<stdin>:17:16: error: call to undeclared function 'qux'; ISO C99 and later do not support implicit function declarations [-Wimplicit-function-declaration]
   17 |   return bar + qux(2);
      |                ^
<stdin>:17:10: error: use of undeclared identifier 'bar'
   17 |   return bar + qux(2);
      |          ^
2 warnings and 9 errors generated.
";

#[test]
fn c_if_expression_and_undeclared_ranges_like_clang() {
    let args = ["-x", "c", "-std=c99", "-fsyntax-only", "-"];
    let o = kiln(&args, C_RANGES_SOURCE);
    assert_eq!((o.code, o.stderr.as_str()), (1, C_RANGES_GOLDEN_22));
    let o = kiln(&[&["-fclang-compat=19"], &args[..]].concat(), C_RANGES_SOURCE);
    assert_eq!((o.code, o.stderr.as_str()), (1, C_RANGES_GOLDEN_19));
}

/// [dcl.init.ref]/5: a reference binding that drops qualifiers underlines
/// the initializer, as clang streams its source range into
/// `err_reference_bind_drops_quals` (WP-818).
const DROPS_QUALS_SOURCE: &str = r"const int ci = 0;
volatile int vi = 0;
int &r1 = ci;
const int &r2 = (vi);
struct S { const volatile int m = 0; } s;
int &r3 = s.m;
int *const icp = nullptr;
const int *&r4 = icp;
";

/// clang 19's `-fsyntax-only` output for `DROPS_QUALS_SOURCE`.
const DROPS_QUALS_GOLDEN: &str = r"<stdin>:3:6: error: binding reference of type 'int' to value of type 'const int' drops 'const' qualifier
    3 | int &r1 = ci;
      |      ^    ~~
<stdin>:4:12: error: binding reference of type 'const int' to value of type 'volatile int' drops 'volatile' qualifier
    4 | const int &r2 = (vi);
      |            ^    ~~~~
<stdin>:6:6: error: binding reference of type 'int' to value of type 'const volatile int' drops 'const volatile' qualifiers
    6 | int &r3 = s.m;
      |      ^    ~~~
<stdin>:8:13: error: binding reference of type 'const int *' to value of type 'int *const' drops 'const' qualifier
    8 | const int *&r4 = icp;
      |             ^    ~~~
4 errors generated.
";

#[test]
fn reference_bind_drops_quals_ranges_like_clang() {
    let o = kiln(&["-std=c++26", "-fsyntax-only", "-"], DROPS_QUALS_SOURCE);
    assert_eq!((o.code, o.stderr.as_str()), (1, DROPS_QUALS_GOLDEN));
}

/// P2996 [expr.prim.splice]: an expression splice in a requires-clause
/// mangles as GCC 16's `DS <expression> [<template-args>] E`, not as an
/// error (WP-818; the reflection literal before it is still kiln's own).
#[test]
fn splice_in_requires_clause_mangles_like_gcc() {
    let src = "using info = decltype(^^int);
template <class T> constexpr bool Small = sizeof(T) <= 4;
template <info R, class T> requires (template [: R :]<T>) int pick() { return 1; }
constexpr int one = 1;
template <info R> requires ([: R :] == 1) int pick2() { return 2; }
int use() { return pick<^^Small, int>() + pick2<^^one>(); }
";
    let o = kiln(&["-std=c++26", "-freflection", "-S", "-emit-llvm", "-o", "-", "-"], src);
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("EiQDST_IT0_EEEiv("), "{}", o.stdout);
    assert!(o.stdout.contains("EQeqDST_ELi1EEiv("), "{}", o.stdout);
}

/// [conv.bool], [dcl.pre]/12: a -Wliteral-conversion range underlines a
/// whole `&&` or `||` operator, and a range whose ends come from a macro
/// argument covers its last token (clang `Lexer::getLocForEndOfToken`
/// on the spelling); a `static_assert` condition with cleanups (a
/// `__builtin_bit_cast` operand) still gets its "expression evaluates
/// to" note (WP-410).
const MACRO_RANGE_SOURCE: &str = r"bool f(bool x) { return x && 5.0; }
bool g(bool x) { return 5.0 || x; }
#define P(x) (x)
static_assert(P(2 + 1 == 4));
static_assert(__builtin_bit_cast(unsigned, 1.0f) == 0);
";

/// clang 19's and clang 22's `-fsyntax-only` output for
/// `MACRO_RANGE_SOURCE`.
const MACRO_RANGE_GOLDEN: &str = r"<stdin>:1:30: warning: implicit conversion from 'double' to 'bool' changes value from 5 to true [-Wliteral-conversion]
    1 | bool f(bool x) { return x && 5.0; }
      |                           ~~ ^~~
<stdin>:2:25: warning: implicit conversion from 'double' to 'bool' changes value from 5 to true [-Wliteral-conversion]
    2 | bool g(bool x) { return 5.0 || x; }
      |                         ^~~ ~~
<stdin>:4:17: error: static assertion failed due to requirement '2 + 1 == 4'
    4 | static_assert(P(2 + 1 == 4));
      |                 ^~~~~~~~~~
<stdin>:3:15: note: expanded from macro 'P'
    3 | #define P(x) (x)
      |               ^
<stdin>:4:23: note: expression evaluates to '3 == 4'
    4 | static_assert(P(2 + 1 == 4));
      |                 ~~~~~~^~~~
<stdin>:3:15: note: expanded from macro 'P'
    3 | #define P(x) (x)
      |               ^
<stdin>:5:15: error: static assertion failed due to requirement '__builtin_bit_cast(unsigned int, 1.F) == 0'
    5 | static_assert(__builtin_bit_cast(unsigned, 1.0f) == 0);
      |               ^~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~
<stdin>:5:50: note: expression evaluates to '1065353216 == 0'
    5 | static_assert(__builtin_bit_cast(unsigned, 1.0f) == 0);
      |               ~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~~^~~~
2 warnings and 2 errors generated.
";

#[test]
fn literal_conversion_and_macro_argument_ranges_like_clang() {
    let o = kiln(&["-std=c++26", "-fsyntax-only", "-"], MACRO_RANGE_SOURCE);
    assert_eq!((o.code, o.stderr.as_str()), (1, MACRO_RANGE_GOLDEN));
}

/// [expr.log.and], [stmt.if], [cpp.replace]: fix-its are file edits
/// (clang `Lexer::makeFileCharRange`, `edit::Commit`): a location that
/// begins or ends every macro expansion it is in maps to the invocation,
/// a macro argument to where it is written; otherwise the removal of
/// `-Wconstant-logical-operand`'s constant (`G(5)`) and both
/// `-Wunreachable-code` silencing insertions (`X 1`) are dropped while
/// the notes stay (WP-419).
const MACRO_FIXIT_SOURCE: &str = r"void g();
bool h();
#define LHS a
#define ID(x) x
#define G(x) x; (void)0
#define NOT !
#define X h() && !
bool f1(int a) { return LHS && 5; }
bool f2(int a) { return ID(a) && ID(5); }
bool f3(int a) { return a && G(5); }
void u1() { if (NOT 1) g(); }
void u2() { if (X 1) g(); }
";

/// clang 19's and clang 22's `-fsyntax-only -Wunreachable-code` output
/// for `MACRO_FIXIT_SOURCE`.
const MACRO_FIXIT_GOLDEN: &str = r"<stdin>:8:29: warning: use of logical '&&' with constant operand [-Wconstant-logical-operand]
    8 | bool f1(int a) { return LHS && 5; }
      |                             ^  ~
<stdin>:8:29: note: use '&' for a bitwise operation
    8 | bool f1(int a) { return LHS && 5; }
      |                             ^~
      |                             &
<stdin>:8:29: note: remove constant to silence this warning
    8 | bool f1(int a) { return LHS && 5; }
      |                             ^~~~
<stdin>:9:31: warning: use of logical '&&' with constant operand [-Wconstant-logical-operand]
    9 | bool f2(int a) { return ID(a) && ID(5); }
      |                               ^     ~
<stdin>:9:31: note: use '&' for a bitwise operation
    9 | bool f2(int a) { return ID(a) && ID(5); }
      |                               ^~
      |                               &
<stdin>:9:31: note: remove constant to silence this warning
    9 | bool f2(int a) { return ID(a) && ID(5); }
      |                               ^~~~~~~~
<stdin>:10:27: warning: use of logical '&&' with constant operand [-Wconstant-logical-operand]
   10 | bool f3(int a) { return a && G(5); }
      |                           ^    ~
<stdin>:10:27: note: use '&' for a bitwise operation
   10 | bool f3(int a) { return a && G(5); }
      |                           ^~
      |                           &
<stdin>:10:27: note: remove constant to silence this warning
<stdin>:11:24: warning: code will never be executed [-Wunreachable-code]
   11 | void u1() { if (NOT 1) g(); }
      |                        ^
<stdin>:11:17: note: silence by adding parentheses to mark code as explicitly dead
   11 | void u1() { if (NOT 1) g(); }
      |                 ^    
      |                 /* DISABLES CODE */ ( )
<stdin>:6:13: note: expanded from macro 'NOT'
    6 | #define NOT !
      |             ^
<stdin>:12:22: warning: code will never be executed [-Wunreachable-code]
   12 | void u2() { if (X 1) g(); }
      |                      ^
<stdin>:12:17: note: silence by adding parentheses to mark code as explicitly dead
   12 | void u2() { if (X 1) g(); }
      |                 ^
<stdin>:7:18: note: expanded from macro 'X'
    7 | #define X h() && !
      |                  ^
5 warnings generated.
";

#[test]
fn fixits_in_macro_expansions_like_clang() {
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let args = ["-std=c++26", "-fsyntax-only", compat, "-Wunreachable-code", "-"];
        let o = kiln(&args, MACRO_FIXIT_SOURCE);
        assert_eq!((o.code, o.stderr.as_str()), (0, MACRO_FIXIT_GOLDEN), "{compat}");
    }
}

/// [expr.log.and], [cpp.predefined] (WP-4976): diagnostic fix-its map with
/// `editable_range_raw` (skipping rule 6's volatile refusal), so
/// `-Wconstant-logical-operand` still attaches its removal fix-it and snippet
/// on `x && __COUNTER__` and `x && NEXT` as clang 19 and 22 do.
const COUNTER_FIXIT_SOURCE: &str = r"#define NEXT __COUNTER__
int f(int x) {
  (void)__COUNTER__;
  (void)__COUNTER__;
  return x && __COUNTER__;
}
int g(int x) {
  return x && NEXT;
}
";

const COUNTER_FIXIT_GOLDEN: &str = r"<stdin>:5:12: warning: use of logical '&&' with constant operand [-Wconstant-logical-operand]
    5 |   return x && __COUNTER__;
      |            ^  ~~~~~~~~~~~
<stdin>:5:12: note: use '&' for a bitwise operation
    5 |   return x && __COUNTER__;
      |            ^~
      |            &
<stdin>:5:12: note: remove constant to silence this warning
    5 |   return x && __COUNTER__;
      |            ^~~~~~~~~~~~~~
<stdin>:8:12: warning: use of logical '&&' with constant operand [-Wconstant-logical-operand]
    8 |   return x && NEXT;
      |            ^  ~~~~
<stdin>:8:12: note: use '&' for a bitwise operation
    8 |   return x && NEXT;
      |            ^~
      |            &
<stdin>:8:12: note: remove constant to silence this warning
    8 |   return x && NEXT;
      |            ^~~~~~~
2 warnings generated.
";

#[test]
fn fixits_over_counter_like_clang() {
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let args = ["-std=c++26", "-fsyntax-only", compat, "-"];
        let o = kiln(&args, COUNTER_FIXIT_SOURCE);
        assert_eq!((o.code, o.stderr.as_str()), (0, COUNTER_FIXIT_GOLDEN), "{compat}");
    }
}

/// [basic.indet]: the uninitialized-use warnings' fix-its (clang
/// `SuggestInitializationFixit` and the sometimes-uninitialized branch
/// notes, WP-862): ` = 0`, ` = nullptr`, ` = 0.0`, ` = false`, ` = '\0'`
/// after the declarator (after a function pointer's `)`), and the
/// branch-removal replacements for `if`, `&&`, `||`, `?:`, loops and
/// `switch` defaults.
const UNINIT_FIXIT_SOURCE: &str = r"int f1() { int i; return i; }
int *f2() { int *p; return p; }
double f3() { double d; return d; }
bool f4() { bool b; return b; }
char f5() { char c; return c; }
struct S { int m; };
int S::*f6() { int S::*mp; return mp; }
int f7(bool c) { int x; if (c) x = 1; return x; }
int f8(bool c) { int x; if (c) {} else x = 1; return x; }
int f9(bool c) { int x; if (c && (x = 1)) {} return x; }
int f10(bool c) { int x; if (c || (x = 1)) {} return x; }
int f11(bool c) { int x; c ? x = 1 : 0; return x; }
int f12(int n) { int x; for (int i = 0; i < n; ++i) x = i; return x; }
int f13(int n) { int x; while (n) { x = n; --n; } return x; }
int f14(int k) { int x; switch (k) { case 0: x = 1; break; default: break; } return x; }
int f15() { int x, y = 0; return x + y; }
int f16() { int (*fp)(int); return fp(0); }
";

/// clang 19's and clang 22's `-fsyntax-only -Wuninitialized` output for
/// `UNINIT_FIXIT_SOURCE`.
const UNINIT_FIXIT_GOLDEN: &str = r"<stdin>:1:26: warning: variable 'i' is uninitialized when used here [-Wuninitialized]
    1 | int f1() { int i; return i; }
      |                          ^
<stdin>:1:17: note: initialize the variable 'i' to silence this warning
    1 | int f1() { int i; return i; }
      |                 ^
      |                  = 0
<stdin>:2:28: warning: variable 'p' is uninitialized when used here [-Wuninitialized]
    2 | int *f2() { int *p; return p; }
      |                            ^
<stdin>:2:19: note: initialize the variable 'p' to silence this warning
    2 | int *f2() { int *p; return p; }
      |                   ^
      |                    = nullptr
<stdin>:3:32: warning: variable 'd' is uninitialized when used here [-Wuninitialized]
    3 | double f3() { double d; return d; }
      |                                ^
<stdin>:3:23: note: initialize the variable 'd' to silence this warning
    3 | double f3() { double d; return d; }
      |                       ^
      |                        = 0.0
<stdin>:4:28: warning: variable 'b' is uninitialized when used here [-Wuninitialized]
    4 | bool f4() { bool b; return b; }
      |                            ^
<stdin>:4:19: note: initialize the variable 'b' to silence this warning
    4 | bool f4() { bool b; return b; }
      |                   ^
      |                    = false
<stdin>:5:28: warning: variable 'c' is uninitialized when used here [-Wuninitialized]
    5 | char f5() { char c; return c; }
      |                            ^
<stdin>:5:19: note: initialize the variable 'c' to silence this warning
    5 | char f5() { char c; return c; }
      |                   ^
      |                    = '\0'
<stdin>:7:35: warning: variable 'mp' is uninitialized when used here [-Wuninitialized]
    7 | int S::*f6() { int S::*mp; return mp; }
      |                                   ^~
<stdin>:7:26: note: initialize the variable 'mp' to silence this warning
    7 | int S::*f6() { int S::*mp; return mp; }
      |                          ^
      |                           = nullptr
<stdin>:8:29: warning: variable 'x' is used uninitialized whenever 'if' condition is false [-Wsometimes-uninitialized]
    8 | int f7(bool c) { int x; if (c) x = 1; return x; }
      |                             ^
<stdin>:8:46: note: uninitialized use occurs here
    8 | int f7(bool c) { int x; if (c) x = 1; return x; }
      |                                              ^
<stdin>:8:25: note: remove the 'if' if its condition is always true
    8 | int f7(bool c) { int x; if (c) x = 1; return x; }
      |                         ^~~~~~
<stdin>:8:23: note: initialize the variable 'x' to silence this warning
    8 | int f7(bool c) { int x; if (c) x = 1; return x; }
      |                       ^
      |                        = 0
<stdin>:9:29: warning: variable 'x' is used uninitialized whenever 'if' condition is true [-Wsometimes-uninitialized]
    9 | int f8(bool c) { int x; if (c) {} else x = 1; return x; }
      |                             ^
<stdin>:9:54: note: uninitialized use occurs here
    9 | int f8(bool c) { int x; if (c) {} else x = 1; return x; }
      |                                                      ^
<stdin>:9:25: note: remove the 'if' if its condition is always false
    9 | int f8(bool c) { int x; if (c) {} else x = 1; return x; }
      |                         ^~~~~~~~~~~~~~
<stdin>:9:23: note: initialize the variable 'x' to silence this warning
    9 | int f8(bool c) { int x; if (c) {} else x = 1; return x; }
      |                       ^
      |                        = 0
<stdin>:10:29: warning: variable 'x' is used uninitialized whenever '&&' condition is false [-Wsometimes-uninitialized]
   10 | int f9(bool c) { int x; if (c && (x = 1)) {} return x; }
      |                             ^
<stdin>:10:53: note: uninitialized use occurs here
   10 | int f9(bool c) { int x; if (c && (x = 1)) {} return x; }
      |                                                     ^
<stdin>:10:29: note: remove the '&&' if its condition is always true
   10 | int f9(bool c) { int x; if (c && (x = 1)) {} return x; }
      |                             ^~~~
<stdin>:10:23: note: initialize the variable 'x' to silence this warning
   10 | int f9(bool c) { int x; if (c && (x = 1)) {} return x; }
      |                       ^
      |                        = 0
<stdin>:11:30: warning: variable 'x' is used uninitialized whenever '||' condition is true [-Wsometimes-uninitialized]
   11 | int f10(bool c) { int x; if (c || (x = 1)) {} return x; }
      |                              ^
<stdin>:11:54: note: uninitialized use occurs here
   11 | int f10(bool c) { int x; if (c || (x = 1)) {} return x; }
      |                                                      ^
<stdin>:11:30: note: remove the '||' if its condition is always false
   11 | int f10(bool c) { int x; if (c || (x = 1)) {} return x; }
      |                              ^~~~
<stdin>:11:24: note: initialize the variable 'x' to silence this warning
   11 | int f10(bool c) { int x; if (c || (x = 1)) {} return x; }
      |                        ^
      |                         = 0
<stdin>:12:26: warning: variable 'x' is used uninitialized whenever '?:' condition is false [-Wsometimes-uninitialized]
   12 | int f11(bool c) { int x; c ? x = 1 : 0; return x; }
      |                          ^
<stdin>:12:48: note: uninitialized use occurs here
   12 | int f11(bool c) { int x; c ? x = 1 : 0; return x; }
      |                                                ^
<stdin>:12:26: note: remove the '?:' if its condition is always true
   12 | int f11(bool c) { int x; c ? x = 1 : 0; return x; }
      |                          ^~~       ~~~
<stdin>:12:24: note: initialize the variable 'x' to silence this warning
   12 | int f11(bool c) { int x; c ? x = 1 : 0; return x; }
      |                        ^
      |                         = 0
<stdin>:15:60: warning: variable 'x' is used uninitialized whenever switch default is taken [-Wsometimes-uninitialized]
   15 | int f14(int k) { int x; switch (k) { case 0: x = 1; break; default: break; } return x; }
      |                                                            ^~~~~~~
<stdin>:15:85: note: uninitialized use occurs here
   15 | int f14(int k) { int x; switch (k) { case 0: x = 1; break; default: break; } return x; }
      |                                                                                     ^
<stdin>:15:23: note: initialize the variable 'x' to silence this warning
   15 | int f14(int k) { int x; switch (k) { case 0: x = 1; break; default: break; } return x; }
      |                       ^
      |                        = 0
<stdin>:16:34: warning: variable 'x' is uninitialized when used here [-Wuninitialized]
   16 | int f15() { int x, y = 0; return x + y; }
      |                                  ^
<stdin>:16:18: note: initialize the variable 'x' to silence this warning
   16 | int f15() { int x, y = 0; return x + y; }
      |                  ^
      |                   = 0
<stdin>:17:36: warning: variable 'fp' is uninitialized when used here [-Wuninitialized]
   17 | int f16() { int (*fp)(int); return fp(0); }
      |                                    ^~
<stdin>:17:27: note: initialize the variable 'fp' to silence this warning
   17 | int f16() { int (*fp)(int); return fp(0); }
      |                           ^
      |                            = nullptr
14 warnings generated.
";

#[test]
fn uninit_fixits_like_clang() {
    for compat in ["-fclang-compat=19", "-fclang-compat=22"] {
        let args = ["-std=c++26", "-fsyntax-only", compat, "-Wuninitialized", "-"];
        let o = kiln(&args, UNINIT_FIXIT_SOURCE);
        assert_eq!((o.code, o.stderr.as_str()), (0, UNINIT_FIXIT_GOLDEN), "{compat}");
    }
}

#[test]
fn module_missing_import_notes() {
    // [module.reach]: each missing-import error of
    // tests/conformance/module.reach/missing-import.cpp carries clang 22's
    // note at the declaration in the module source; the corpus matches
    // only notes located in the test file, so they are checked here.
    let dir = repo().join("tests/conformance/module.reach");
    let input = |f: &str| dir.join("Inputs").join(f).display().to_string();
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fmodule-file=mr.a={}", input("mr-a.cppm")),
        format!("-fmodule-file=mr.b={}", input("mr-b.cppm")),
        format!("-fmodule-file=mr.b:part={}", input("mr-p.cppm")),
        dir.join("missing-import.cpp").display().to_string(),
    ];
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let o = kiln(&args, "");
    assert_eq!(o.code, 1, "{}", o.stderr);
    let notes: Vec<&str> = o
        .stderr
        .lines()
        .filter(|l| l.contains(": note: "))
        .map(|l| l.rsplit('/').next().unwrap_or(l))
        .collect();
    let at = |l: &str| format!("{l}: note: declaration here is not visible");
    let want: Vec<String> = [
        "mr-a.cppm:5:12",
        "mr-p.cppm:4:12",
        "mr-b.cppm:6:5",
        "mr-b.cppm:8:5",
        "mr-b.cppm:8:5",
        "mr-b.cppm:18:5",
        "mr-b.cppm:21:5",
        "mr-b.cppm:9:8",
        "mr-b.cppm:19:8",
    ]
    .into_iter()
    .map(at)
    .collect();
    assert_eq!(notes, want, "{}", o.stderr);
}

#[test]
fn module_adl_example() {
    // [basic.lookup.argdep]/4-5: in the standard example's instantiation
    // of `apply` (tests/conformance/basic.lookup.argdep/module-example.cpp)
    // ADL does not find R::g, internal to module N's unit; clang 22
    // reports it in N's source with the instantiation note, which the
    // corpus cannot match (its primary is in Inputs/).
    let dir = repo().join("tests/conformance/basic.lookup.argdep");
    let input = |f: &str| dir.join("Inputs").join(f).display().to_string();
    let args = [
        "-std=c++20".to_owned(),
        "-fsyntax-only".to_owned(),
        format!("-fmodule-file=M={}", input("adl-m.cppm")),
        format!("-fmodule-file=N={}", input("adl-n.cppm")),
        format!("-fmodule-file=Q={}", input("adl-q.cppm")),
        dir.join("module-example.cpp").display().to_string(),
    ];
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let o = kiln(&args, "");
    assert_eq!(o.code, 1, "{}", o.stderr);
    let lines: Vec<&str> = o
        .stderr
        .lines()
        .filter(|l| l.contains(": error: ") || l.contains(": note: "))
        .map(|l| l.rsplit('/').next().unwrap_or(l))
        .collect();
    let want = [
        "module-example.cpp:27:6: error: no type named 'f' in namespace 'R'",
        "module-example.cpp:29:3: error: no matching function for call to 'f'",
        "adl-m.cppm:5:15: note: candidate function not viable: requires 1 argument, but 2 were provided",
        "adl-n.cppm:8:3: error: use of undeclared identifier 'g'",
        "module-example.cpp:31:3: note: in instantiation of function template specialization 'apply<R::X, S::Z>' requested here",
    ];
    assert_eq!(lines, want, "{}", o.stderr);
}

/// WP-469, spec/driver.md §Target features: clang 22's driver errors for
/// `-march=` / `-msve-vector-bits=` values it rejects, and the
/// `__ARM_FEATURE_SVE_BITS` they set when accepted.
#[test]
fn aarch64_target_feature_options() {
    let a64 = "--target=aarch64-unknown-linux-gnu";
    let src = "int x = __ARM_FEATURE_SVE_BITS;\n";
    let run = |args: &[&str]| {
        let o = kiln(&[&["-E", "-P", "-x", "c++", "-"], args].concat(), src);
        (o.code, o.stderr, o.stdout)
    };
    let err = |m: &str| (1, format!("kiln++: error: {m}\n"), String::new());
    assert_eq!(
        run(&["--target=x86_64-unknown-linux-gnu", "-msve-vector-bits=256"]),
        err("unsupported option '-msve-vector-bits=' for target 'x86_64-unknown-linux-gnu'")
    );
    assert_eq!(
        run(&[a64, "-msve-vector-bits=100"]),
        err("unsupported argument '100' to option '-msve-vector-bits='")
    );
    assert_eq!(
        run(&[a64, "-march=armv8-a+bogus"]),
        err("unsupported argument 'armv8-a+bogus' to option '-march='")
    );
    assert_eq!(
        run(&[a64, "-march=armv8-a+sve", "-msve-vector-bits=512"]),
        (0, String::new(), "int x = 512;\n".to_owned())
    );
}

/// `-fkiln-memory-report` (spec/driver.md): after the diagnostics, one
/// `memory:` line per producer row, then the total. The rows come from
/// the AST, the type context, sema and the Oven; no numbers are pinned.
#[test]
fn memory_report_rows() {
    let src = "template <class T> constexpr T sq(T x) { return x * x; }\n\
               static_assert(sq(3) == 9);\n\
               int f();\nint f();\nint g() { return sq<int>(f()); }\n";
    for mode in [&["-fsyntax-only"][..], &["-S", "-emit-llvm", "-o", "-"][..]] {
        let mut args = vec!["-std=c++26", "-fkiln-memory-report"];
        args.extend_from_slice(mode);
        args.extend_from_slice(&["-x", "c++", "-"]);
        let o = kiln(&args, src);
        assert_eq!(o.code, 0, "{mode:?}: {}", o.stderr);
        let lines: Vec<&str> = o.stderr.lines().collect();
        assert!(lines.iter().all(|l| l.starts_with("memory: ")), "{mode:?}: {}", o.stderr);
        let row = |name: &str| {
            let p = format!("memory: {name} count=");
            lines
                .iter()
                .any(|l| l.starts_with(&p) && l.contains(" live=") && l.contains(" reserved="))
        };
        for name in [
            "sema.redecl_index",
            "sema.explicit_memo",
            "journal.lookup",
            "instantiation.retained",
            "oven.code",
        ] {
            assert!(row(name), "{mode:?}: missing {name}: {}", o.stderr);
        }
        let prefixed = |p: &str| lines.iter().any(|l| l.starts_with(&format!("memory: {p}")));
        assert!(prefixed("types."), "{mode:?}: no type row: {}", o.stderr);
        assert!(prefixed("decls"), "{mode:?}: no AST row: {}", o.stderr);
        let last = lines.last().copied().unwrap_or_default();
        assert!(last.starts_with("memory: total live=") && last.contains(" reserved="), "{last}");
    }
    // Without the flag nothing is printed.
    let o = kiln(&["-std=c++26", "-fsyntax-only", "-x", "c++", "-"], src);
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
}

/// spec/oven.md "Memory report" (WP-1315): `oven.heap-peak` is the
/// translation unit's evaluation-memory high-water mark, exact: memory a
/// constant evaluation frees again still counts, churn at the same peak
/// does not add to it, and holding twice as much at once doubles what
/// the evaluation adds. The total counts it and `oven.static-peak` instead
/// of the `oven.mem.capacity` row (and leaves out `instantiation.*`).
#[test]
fn memory_report_oven_heap_peak() {
    let report = |held: u32, rounds: u32| {
        let src = format!(
            "constexpr int churn(int held, int rounds) {{\n\
               int s = 0;\n\
               for (int r = 0; r < rounds; ++r) {{\n\
                 char *p[64];\n\
                 for (int i = 0; i < held; ++i) p[i] = new char[4096]{{}};\n\
                 for (int i = 0; i < held; ++i) {{ s += p[i][0]; delete[] p[i]; }}\n\
               }}\n\
               return s + 1;\n\
             }}\n\
             static_assert(churn({held}, {rounds}) == 1);\n"
        );
        let o =
            kiln(&["-std=c++26", "-fkiln-memory-report", "-fsyntax-only", "-x", "c++", "-"], &src);
        assert_eq!(o.code, 0, "{}", o.stderr);
        let field = |name: &str, key: &str| -> u64 {
            let line = o
                .stderr
                .lines()
                .find(|l| l.starts_with(&format!("memory: {name} ")))
                .unwrap_or_else(|| panic!("no {name} row: {}", o.stderr));
            line.split_whitespace()
                .find_map(|w| w.strip_prefix(&format!("{key}=")))
                .and_then(|n| n.parse().ok())
                .unwrap_or_else(|| panic!("{line}"))
        };
        let rows: u64 = o
            .stderr
            .lines()
            .filter_map(|l| l.strip_prefix("memory: "))
            .filter(|l| {
                !l.starts_with("total ")
                    && !l.starts_with("instantiation")
                    && !l.contains(".capacity ")
            })
            .map(|l| {
                l.split_whitespace()
                    .find_map(|w| w.strip_prefix("reserved="))
                    .and_then(|n| n.parse::<u64>().ok())
                    .unwrap()
            })
            .sum();
        assert_eq!(field("total", "reserved"), rows, "{}", o.stderr);
        assert!(field("oven.mem.capacity", "reserved") > 0);
        field("oven.heap-peak", "reserved")
    };
    let one = report(8, 1);
    assert!(one >= 8 * 4096, "{one}");
    assert_eq!(report(8, 10), one, "churn at the same peak");
    let two = report(16, 1);
    assert_eq!(two - one, 8 * 4096, "twice as much held at once");
    assert_eq!(report(16, 1), two, "deterministic");
}

/// spec/oven.md "Trial folds" (WP-798): a failed outermost trial fold
/// gives its thunk's code back, so the `-Winteger-overflow` scan
/// ([expr.pre]/4) of many non-constant operands keeps no thunk per
/// operand alive (`oven.thunks` stays small; it held one per `+` before).
#[test]
fn failed_trial_folds_keep_no_thunks() {
    let mut src = String::from("int f(int);\nint g(int);\nint use(int x) {\n  int r = 0;\n");
    for _ in 0..200 {
        src.push_str("  r += f(x) + g(x);\n");
    }
    src.push_str("  return r;\n}\n");
    let o = kiln(&["-std=c++26", "-fkiln-memory-report", "-fsyntax-only", "-x", "c++", "-"], &src);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let count = o
        .stderr
        .lines()
        .find_map(|l| l.strip_prefix("memory: oven.thunks count="))
        .and_then(|r| r.split_whitespace().next())
        .and_then(|n| n.parse::<u64>().ok())
        .unwrap_or_else(|| panic!("no oven.thunks row: {}", o.stderr));
    assert!(count < 20, "{count} thunks kept for 200 failed folds");
}

/// spec/sema.md "-Winteger-overflow" (WP-798): an operand that calls a
/// non-`constexpr` member function on every evaluation ([expr.const]/10.2)
/// is not folded at all, so the scan of a body made of them compiles no
/// thunk; an overflow beside one is still diagnosed.
#[test]
fn overflow_scan_skips_folds_that_cannot_succeed() {
    let mut src = String::from(
        "struct A { int m; int get() const { return m; } };\n\
         struct B { A *a; A *operator->() const { return a; } };\n\
         struct C { B b; B operator->() const { return b; } };\n\
         int use(const C &p) {\n  int r = 0;\n",
    );
    for _ in 0..50 {
        src.push_str("  r += p->m + p->get();\n");
    }
    src.push_str("  return r + (2147483647 + 1);\n}\n");
    let o = kiln(&["-std=c++26", "-fkiln-memory-report", "-fsyntax-only", "-x", "c++", "-"], &src);
    assert_eq!(o.code, 0, "{}", o.stderr);
    let warns = o.stderr.matches("warning: overflow in expression; result is").count();
    assert_eq!(warns, 1, "{}", o.stderr);
    assert!(o.stderr.contains("memory: oven.thunks count=0 "), "{}", o.stderr);
}

/// spec/driver.md "Output, diagnostics, exit status" (WP-682): a compile
/// thread that cannot be created (its stack is reserved up front; here one
/// larger than any address space) is reported, not a silent exit 70.
#[test]
fn compile_thread_spawn_failure_is_diagnosed() {
    let o = std::process::Command::new(env!("CARGO_BIN_EXE_kiln"))
        .args(["-fkiln-stack-size=1000000000g", "-fsyntax-only", "-x", "c++", "-"])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(70), "{err}");
    assert!(
        err.starts_with(
            "kiln: error: cannot create the compile thread with a 1073741824000000000-byte stack: "
        ),
        "{err}"
    );
    assert!(err.ends_with("(lower it with -fkiln-stack-size=)\n"), "{err}");
}

#[cfg(target_os = "linux")]
fn capped_compile(mib: u32) -> std::process::Command {
    use std::process::{Command, Stdio};

    let kib = (u64::from(mib) * 1024).to_string();
    let mut cmd = Command::new("sh");
    cmd.args([
        "-c",
        r#"ulimit -c 0 2>/dev/null; ulimit -v "$1" || exit 125; shift; exec "$@""#,
        "kiln-mem-limit",
        &kib,
        env!("CARGO_BIN_EXE_kiln"),
        "-std=c++26",
        "-fsyntax-only",
        "-fno-crash-diagnostics",
    ])
    .stdin(Stdio::null());
    cmd
}

#[cfg(target_os = "linux")]
#[test]
fn compile_thread_handles_deep_constexpr_under_address_space_cap() {
    let dir = scratch("capped-constexpr-stack");
    let src = dir.join("depth.cpp");
    std::fs::write(
        &src,
        "constexpr int down(int n) { return n ? 1 + down(n - 1) : 0; }\n\
         static_assert(down(4096) == 4096);\n",
    )
    .unwrap();
    let compile = |stack: Option<&str>| {
        capped_compile(768).arg("-fconstexpr-depth=8192").args(stack).arg(&src).output().unwrap()
    };
    let default = compile(None);
    let explicit = compile(Some("-fkiln-stack-size=1G"));
    std::fs::remove_dir_all(&dir).unwrap();
    assert!(default.status.success(), "{}", String::from_utf8_lossy(&default.stderr));
    assert_eq!(explicit.status.code(), Some(70), "{}", String::from_utf8_lossy(&explicit.stderr));
    assert!(
        String::from_utf8_lossy(&explicit.stderr).contains("with a 1073741824-byte stack"),
        "{}",
        String::from_utf8_lossy(&explicit.stderr)
    );
}

#[cfg(target_os = "linux")]
#[test]
fn compile_thread_caps_oversized_constexpr_allocation() {
    use std::os::unix::process::ExitStatusExt;

    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../xtask/fixtures/memory-adaptive/over-cap.cpp");
    // The harness adds 86 MiB for the adaptive stack to a 256 MiB budget.
    let out = capped_compile(342)
        .env("MALLOC_ARENA_MAX", "1")
        .args(["-fconstexpr-memory=4294967296", "-fconstexpr-steps=67108864"])
        .arg(path)
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.signal().is_some(), "{stderr}");
    assert!(stderr.contains("memory allocation of 480000000 bytes failed"), "{stderr}");
}

/// The debug information flags end to end (spec/driver.md "Debug
/// information flags"): the last level wins, `-gdwarf-N` enables `-g` and
/// sets the version, `-fdebug-prefix-map=` rewrites the directory, and an
/// unimplemented flag is an error rather than a silent drop.
#[test]
fn debug_info_flags_reach_the_ir() {
    let src = "int f(int a) { int b = a + 1; return b; }\n";
    let ir = |flags: &[&str]| {
        let mut args = vec!["-S", "-emit-llvm", "-o", "-", "-x", "c++"];
        args.extend_from_slice(flags);
        args.push("-");
        let o = kiln(&args, src);
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{flags:?}");
        o.stdout
    };
    let full = ir(&["-g"]);
    assert!(full.contains("emissionKind: FullDebug"), "{full}");
    assert!(full.contains("!DILocalVariable(name: \"b\""), "{full}");
    assert!(full.contains("#dbg_declare("), "{full}");
    assert!(full.contains("!{i32 7, !\"Dwarf Version\", i32 5}"), "{full}");
    for off in [&["-g", "-g0"][..], &[]] {
        let o = ir(off);
        assert!(!o.contains("!llvm.dbg.cu") && !o.contains("!dbg"), "{off:?}: {o}");
    }
    let lines = ir(&["-g", "-gline-tables-only"]);
    assert!(lines.contains("emissionKind: LineTablesOnly"), "{lines}");
    assert!(!lines.contains("DILocalVariable"), "{lines}");
    let v4 = ir(&["-gdwarf-4"]);
    assert!(v4.contains("emissionKind: FullDebug"), "{v4}");
    assert!(v4.contains("!{i32 7, !\"Dwarf Version\", i32 4}"), "{v4}");
    let mapped = ir(&["-g", "-fdebug-prefix-map=/=/mapped/"]);
    assert!(mapped.contains("directory: \"/mapped/"), "{mapped}");
    let o = kiln(&["-g", "-gcodeview", "-S", "-emit-llvm", "-o", "-", "-x", "c++", "-"], src);
    assert_eq!(o.code, 1);
    assert_eq!(o.stderr, "kiln++: error: '-gcodeview' is not supported by kiln\n");
}

/// spec/driver.md "Debug information flags" (WP-1422): the compile
/// unit's `nameTableKind` follows the last of `-ggnu-pubnames`,
/// `-gno-gnu-pubnames`, `-gpubnames` and `-gno-pubnames`, and
/// `-gsplit-dwarf` (GNU pubnames unless negated), as clang 19's on Linux;
/// compared with clang++-19 when it is installed.
#[test]
fn pubnames_name_table_kind() {
    let src = "int f(int a) { return a; }\n";
    let kind = |line: &str| {
        line.split(", ")
            .find_map(|f| f.strip_prefix("nameTableKind: "))
            .map(|k| k.trim_end_matches(')').to_owned())
    };
    let cases: [&[&str]; 9] = [
        &["-g"],
        &["-g", "-ggnu-pubnames"],
        &["-g", "-gno-gnu-pubnames"],
        &["-g", "-ggnu-pubnames", "-gno-gnu-pubnames"],
        &["-g", "-gpubnames"],
        &["-g", "-gpubnames", "-ggnu-pubnames"],
        &["-g", "-ggnu-pubnames", "-gno-pubnames"],
        &["-g", "-gsplit-dwarf"],
        &["-g", "-gsplit-dwarf", "-gno-gnu-pubnames"],
    ];
    for flags in cases {
        let mut args = vec!["-S", "-emit-llvm", "-o", "-", "-x", "c++"];
        args.extend_from_slice(flags);
        args.push("-");
        let o = kiln(&args, src);
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{flags:?}");
        let line = o.stdout.lines().find(|l| l.contains("DICompileUnit(")).unwrap().to_owned();
        let want = match flags.last() {
            Some(&"-ggnu-pubnames" | &"-gsplit-dwarf") => Some("GNU"),
            Some(&"-gpubnames") => None,
            _ => Some("None"),
        };
        assert_eq!(kind(&line).as_deref(), want, "{flags:?}: {line}");
        let Ok(c) = std::process::Command::new("clang++-19")
            .args(&args[..args.len() - 1])
            .arg("/dev/null")
            .output()
        else {
            continue;
        };
        let theirs = String::from_utf8_lossy(&c.stdout);
        let cl = theirs.lines().find(|l| l.contains("DICompileUnit(")).unwrap_or_default();
        assert_eq!(kind(cl).as_deref(), want, "clang++-19 {flags:?}: {cl}");
    }
    let o = kiln(&["-g0", "-ggnu-pubnames", "-S", "-emit-llvm", "-o", "-", "-x", "c++", "-"], src);
    assert_eq!((o.code, o.stderr.as_str()), (0, ""));
    assert!(!o.stdout.contains("DICompileUnit"), "{}", o.stdout);
}

/// spec/driver.md "Debug information flags" (WP-1411): under `-g`,
/// `-grecord-gcc-switches` / `-grecord-command-line` put the command line
/// in the compile unit's `flags:` (clang's `-dwarf-debug-flags`: the
/// executable, `--driver-mode=g++` for a `++` name, then each argument
/// with spaces and backslashes escaped); the last of the pair and the
/// `-gno-` spellings wins; without debug information nothing is recorded.
#[test]
fn record_command_line_in_the_compile_unit() {
    let src = "int f(int a) { return a; }\n";
    let cu = |argv0: Option<&str>, flags: &[&str]| {
        let mut args = vec!["-S", "-emit-llvm", "-o", "-", "-x", "c++"];
        args.extend_from_slice(flags);
        args.push("-");
        let o = kiln_named(argv0, &args, src);
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{flags:?}");
        o.stdout.lines().find(|l| l.contains("DICompileUnit(")).map(str::to_owned)
    };
    let line = cu(None, &["-g", "-grecord-gcc-switches", "-DA=x y\\z"]).unwrap();
    let tail = " --driver-mode=g++ -S -emit-llvm -o - -x c++ -g -grecord-gcc-switches \
                -DA=x\\\\ y\\\\\\\\z -\", runtimeVersion: 0,";
    assert!(line.contains(tail), "{line}");
    assert!(line.contains("isOptimized: false, flags: \"/"), "{line}");
    let line = cu(Some("kiln"), &["-g", "-grecord-command-line"]).unwrap();
    assert!(line.contains(" -S -emit-llvm -o - -x c++ -g -grecord-command-line -\""), "{line}");
    assert!(!line.contains("--driver-mode"), "{line}");
    for off in [
        &["-g", "-grecord-command-line", "-gno-record-gcc-switches"][..],
        &["-g", "-grecord-gcc-switches", "-gno-record-command-line"],
        &["-g", "-gno-record-gcc-switches"],
        &["-g"],
    ] {
        assert!(!cu(None, off).unwrap().contains("flags:"), "{off:?}");
    }
    assert_eq!(cu(None, &["-grecord-gcc-switches"]), None);
    assert_eq!(cu(None, &["-g", "-grecord-gcc-switches", "-g0"]), None);
}

/// spec/driver.md "Debug information flags" (WP-1138): as clang 19/22's
/// `getDwarfVersion`, the last `-fdebug-default-version=` counts, a
/// `-gdwarf-N` wins over it in either order, and it is read (and checked)
/// only when DWARF is emitted.
#[test]
fn debug_default_version_last_wins() {
    let src = "int f(int a) { return a; }\n";
    let run = |flags: &[&str]| {
        let mut args = vec!["-S", "-emit-llvm", "-o", "-", "-x", "c++"];
        args.extend_from_slice(flags);
        args.push("-");
        kiln(&args, src)
    };
    let version = |flags: &[&str]| {
        let o = run(flags);
        assert_eq!((o.code, o.stderr.as_str()), (0, ""), "{flags:?}");
        (1..=7).find(|v| o.stdout.contains(&format!("!{{i32 7, !\"Dwarf Version\", i32 {v}}}")))
    };
    let dv = |v: u32| format!("-fdebug-default-version={v}");
    assert_eq!(version(&[&dv(3), &dv(4), "-g"]), Some(4));
    assert_eq!(version(&[&dv(4), &dv(3), "-g"]), Some(3));
    assert_eq!(version(&["-gdwarf-3", &dv(4)]), Some(3));
    assert_eq!(version(&[&dv(4), "-gdwarf-3"]), Some(3));
    assert_eq!(version(&["-gdwarf", &dv(4)]), Some(4));
    assert_eq!(version(&[&dv(4)]), None);
    assert_eq!(version(&[&dv(4), "-g", "-g0"]), None);
    // Unchecked without DWARF, and only the last one is checked.
    assert_eq!(version(&["-fdebug-default-version=7"]), None);
    assert_eq!(version(&["-fdebug-default-version=7", &dv(4), "-g"]), Some(4));
    let o = run(&[&dv(4), "-fdebug-default-version=7", "-g"]);
    assert_eq!(
        (o.code, o.stderr.as_str()),
        (1, "kiln++: error: invalid integral value '7' in '-fdebug-default-version=7'\n")
    );
}

/// spec/driver.md "Sanitizers" (WP-1138): as clang 19/22's
/// `SanitizerArgs`, the `memtag` sanitizers are "unsupported option ...
/// for target" on x86-64, by group name too, and `memtag-stack` on
/// `AArch64` needs `+memtag` (kiln implements none of them).
#[test]
fn memtag_sanitizers_by_target() {
    let errors = |target: &str, flags: &[&str]| {
        let mut args = vec!["-fsyntax-only", "-x", "c++"];
        let t = format!("--target={target}");
        args.push(&t);
        args.extend_from_slice(flags);
        args.push("-");
        let o = kiln(&args, "int main() {}\n");
        assert_eq!(o.code, 1, "{flags:?}");
        o.stderr
    };
    for v in ["memtag", "memtag-stack", "memtag-heap", "memtag-globals"] {
        let f = format!("-fsanitize={v}");
        assert_eq!(
            errors("x86_64-linux-gnu", &[&f]),
            format!(
                "kiln++: error: unsupported option '{f}' for target 'x86_64-unknown-linux-gnu'\n"
            )
        );
    }
    let hw = "kiln++: error: '-fsanitize=memtag-stack' requires hardware support (+memtag). \
              For Armv8 or Armv9, try compiling with -march=armv8a+memtag or \
              -march=armv9a+memtag\n";
    assert_eq!(
        errors("aarch64-linux-gnu", &["-fsanitize=memtag-stack"]),
        format!("kiln++: error: '-fsanitize=memtag-stack' is not supported by kiln\n{hw}")
    );
    assert_eq!(
        errors("aarch64-linux-gnu", &["-march=armv8.5-a+memtag", "-fsanitize=memtag-stack"]),
        "kiln++: error: '-fsanitize=memtag-stack' is not supported by kiln\n"
    );
    assert_eq!(
        errors("aarch64-linux-gnu", &["-march=armv8.5-a", "-fsanitize=memtag-heap"]),
        "kiln++: error: '-fsanitize=memtag-heap' is not supported by kiln\n"
    );
}

/// Runs `cxx` (an installed clang) on `args` with `stdin`: `None` when it
/// is not installed, else (stdout, stderr).
fn oracle(cxx: &str, args: &[&str], stdin: &str) -> Option<(String, String)> {
    use std::io::Write as _;
    use std::process::{Command, Stdio};
    let mut c = Command::new(cxx)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    c.stdin.take()?.write_all(stdin.as_bytes()).ok()?;
    let o = c.wait_with_output().ok()?;
    Some((String::from_utf8_lossy(&o.stdout).into(), String::from_utf8_lossy(&o.stderr).into()))
}

/// The `error: ...` texts of `stderr`, without kiln's own "not supported
/// by kiln" (clang implements the sanitizers kiln does not).
fn error_texts(stderr: &str) -> Vec<String> {
    stderr
        .lines()
        .filter_map(|l| l.find("error: ").map(|i| l[i..].to_owned()))
        .filter(|l| !l.ends_with("is not supported by kiln"))
        .collect()
}

/// spec/driver.md "Sanitizers" (WP-1151): clang's `IncompatibleGroups`
/// pairs of the memtag sanitizers with the address family come before the
/// `+memtag` hardware error, and `-fsanitize=shadow-call-stack` on
/// `AArch64` needs `-ffixed-x18` unless the target OS reserves x18
/// (Android, `OpenHarmony`). Checked literally and against clang++-19/22
/// where installed.
#[test]
fn memtag_pairs_and_shadow_call_stack() {
    let hw = "error: '-fsanitize=memtag-stack' requires hardware support (+memtag). For Armv8 \
              or Armv9, try compiling with -march=armv8a+memtag or -march=armv9a+memtag";
    let na = |a: &str, b: &str| format!("error: invalid argument '{a}' not allowed with '{b}'");
    let x18 = "error: invalid argument '-fsanitize=shadow-call-stack' only allowed with \
               '-ffixed-x18'";
    let x86 = "error: unsupported option '-ffixed-x18' for target 'x86_64-linux-gnu'";
    let cases: Vec<(&str, &str, Vec<String>)> = vec![
        (
            "aarch64-linux-gnu",
            "-fsanitize=memtag,address",
            vec![na("-fsanitize=memtag", "-fsanitize=address"), hw.into()],
        ),
        (
            "aarch64-linux-gnu",
            "-march=armv8.5-a+memtag -fsanitize=address -fsanitize=memtag-stack",
            vec![na("-fsanitize=memtag-stack", "-fsanitize=address")],
        ),
        (
            "aarch64-linux-gnu",
            "-mcpu=cortex-x2 -fsanitize=memtag-heap,hwaddress",
            vec![na("-fsanitize=memtag-heap", "-fsanitize=hwaddress")],
        ),
        (
            "aarch64-linux-gnu",
            "-fsanitize=memtag,kernel-hwaddress,address",
            vec![
                na("-fsanitize=kernel-hwaddress", "-fsanitize=address"),
                na("-fsanitize=memtag", "-fsanitize=kernel-hwaddress"),
                hw.into(),
            ],
        ),
        ("aarch64-linux-gnu", "-fsanitize=memtag,address -fno-sanitize=memtag", vec![]),
        (
            "x86_64-linux-gnu",
            "-fsanitize=kernel-memory,scudo,safe-stack,memory",
            vec![
                na("-fsanitize=scudo", "-fsanitize=memory"),
                na("-fsanitize=kernel-memory", "-fsanitize=scudo,safe-stack"),
            ],
        ),
        (
            "x86_64-linux-gnu",
            "-fsanitize=kcfi -fsanitize=undefined",
            vec![na("-fsanitize=kcfi", "-fsanitize=undefined")],
        ),
        ("aarch64-linux-gnu", "-mcpu=cortex-x2 -fsanitize=memtag", vec![]),
        ("aarch64-linux-gnu", "-mcpu=cortex-x2+nomemtag -fsanitize=memtag", vec![hw.into()]),
        ("aarch64-linux-gnu", "-mcpu=cortex-a76 -fsanitize=memtag-stack", vec![hw.into()]),
        ("aarch64-linux-gnu", "-fsanitize=shadow-call-stack", vec![x18.into()]),
        ("aarch64-linux-gnu", "-fsanitize=shadow-call-stack -ffixed-x18", vec![]),
        ("aarch64-linux-android", "-fsanitize=shadow-call-stack", vec![]),
        ("aarch64-linux-ohos", "-fsanitize=shadow-call-stack", vec![]),
        (
            "aarch64-linux-gnu",
            "-fsanitize=address,thread,shadow-call-stack",
            vec![x18.into(), na("-fsanitize=address", "-fsanitize=thread")],
        ),
        ("x86_64-linux-gnu", "-fsanitize=shadow-call-stack", vec![]),
        ("x86_64-linux-gnu", "-fsanitize=shadow-call-stack -ffixed-x18", vec![x86.into()]),
    ];
    for (target, flags, want) in &cases {
        let t = format!("--target={target}");
        let mut args = vec![t.as_str(), "-fsyntax-only", "-x", "c++"];
        args.extend(flags.split_whitespace());
        args.push("-");
        let o = kiln(&args, "int main() {}\n");
        assert_eq!(error_texts(&o.stderr), *want, "{target} {flags}");
        for v in ["19", "22"] {
            let c = format!("-fclang-compat={v}");
            let mut k = vec![c.as_str()];
            k.extend(&args);
            let o = kiln(&k, "int main() {}\n");
            if let Some((_, e)) = oracle(&format!("clang++-{v}"), &args, "int main() {}\n") {
                assert_eq!(error_texts(&o.stderr), error_texts(&e), "clang++-{v} {target} {flags}");
            }
        }
    }
}

/// spec/driver.md "Target features" (WP-1151): `-Xclang -target-feature
/// +mte` satisfies the memtag hardware check at `-fclang-compat=22` (clang
/// 22's `hasTargetFeatureMTE` reads the `-Xclang` items), not at `=19`.
#[test]
fn xclang_target_feature_mte_by_compat() {
    let hw = "error: '-fsanitize=memtag-stack' requires hardware support (+memtag). For Armv8 \
              or Armv9, try compiling with -march=armv8a+memtag or -march=armv9a+memtag";
    let base = ["--target=aarch64-linux-gnu", "-fsyntax-only", "-x", "c++"];
    let x = ["-Xclang", "-target-feature", "-Xclang"];
    for (v, flags, want) in [
        ("19", vec!["+mte"], vec![hw]),
        ("22", vec!["+mte"], vec![]),
        ("22", vec!["+mte", "-mte"], vec![]),
        ("19", vec!["-mte"], vec![hw]),
    ] {
        let mut args: Vec<&str> = base.to_vec();
        for f in &flags {
            args.extend(x);
            args.push(f);
        }
        args.extend(["-fsanitize=memtag-stack", "-"]);
        let c = format!("-fclang-compat={v}");
        let mut k = vec![c.as_str()];
        k.extend(&args);
        let o = kiln(&k, "int main() {}\n");
        assert_eq!(error_texts(&o.stderr), want, "{v} {flags:?}");
        if let Some((_, e)) = oracle(&format!("clang++-{v}"), &args, "int main() {}\n") {
            assert_eq!(error_texts(&e), want, "clang++-{v} {flags:?}");
        }
    }
}

/// spec/driver.md "Target features" (WP-1151): a `-mcpu=` CPU's
/// `target-cpu` and `target-features`, with modifiers and under
/// `-march=`, are clang 19's and clang 22's (where installed; literally
/// for `cortex-x2`'s `+mte` and `-march=`'s override otherwise).
#[test]
fn mcpu_target_features_match_clang() {
    let attrs = |ir: &str| {
        let mut v: Vec<String> = ["\"target-cpu\"=\"", "\"target-features\"=\""]
            .iter()
            .filter_map(|k| {
                let i = ir.find(k)? + k.len();
                Some(format!("{k}{}", &ir[i..i + ir[i..].find('"')?]))
            })
            .collect();
        v.sort();
        v
    };
    let cases = [
        "-mcpu=generic",
        "-mcpu=cortex-a53",
        "-mcpu=cortex-a76+nocrypto",
        "-mcpu=cortex-x2",
        "-mcpu=cortex-x2+nomemtag",
        "-mcpu=neoverse-v2+nosve",
        "-mcpu=neoverse-n1+sve2",
        "-mcpu=a64fx",
        "-mcpu=apple-m1",
        "-mcpu=apple-m4+nobf16",
        "-mcpu=Cortex-A72",
        "-march=armv8-a -mcpu=cortex-x2",
        "-march=armv8.5-a+memtag -mcpu=cortex-a53",
        "-ffixed-x18 -mcpu=cortex-a55",
    ];
    for v in ["19", "22"] {
        for flags in cases {
            let mut args = vec!["--target=aarch64-linux-gnu", "-S", "-emit-llvm", "-o", "-"];
            args.extend(flags.split_whitespace());
            args.extend(["-x", "c++", "-"]);
            let c = format!("-fclang-compat={v}");
            let mut k = vec![c.as_str()];
            k.extend(&args);
            let o = kiln(&k, "int f() { return 0; }\n");
            assert_eq!(o.code, 0, "{flags}: {}", o.stderr);
            let got = attrs(&o.stdout);
            if flags == "-mcpu=cortex-x2" {
                assert!(got[1].contains("+mte") && got[1].contains("+v9a"), "{got:?}");
                assert_eq!(got[0], "\"target-cpu\"=\"cortex-x2");
            }
            if flags == "-march=armv8-a -mcpu=cortex-x2" {
                assert!(!got[1].contains("+mte") && !got[1].contains("+v9a"), "{got:?}");
                assert_eq!(got[0], "\"target-cpu\"=\"cortex-x2");
            }
            if let Some((out, _)) =
                oracle(&format!("clang++-{v}"), &args, "int f() { return 0; }\n")
            {
                assert_eq!(got, attrs(&out), "clang++-{v} {flags}");
            }
        }
    }
}

/// spec/driver.md "Target features" (WP-1151): kiln's CPU table has every
/// A-profile CPU clang 19 / clang 22 lists (where installed), and its
/// unknown-CPU error is theirs.
#[test]
fn mcpu_table_covers_clang() {
    for v in ["19", "22"] {
        let Some((out, err)) = oracle(
            &format!("clang++-{v}"),
            &["--target=aarch64-linux-gnu", "--print-supported-cpus"],
            "",
        ) else {
            continue;
        };
        let text = format!("{out}{err}");
        let Some(body) = text.split("Available CPUs for this target:").nth(1) else {
            continue;
        };
        let body = body.split("Use -mcpu").next().unwrap_or("");
        let c = format!("-fclang-compat={v}");
        for cpu in body.split_whitespace().filter(|c| !c.starts_with("cortex-r82")) {
            let m = format!("-mcpu={cpu}");
            let o = kiln(
                &[&c, "--target=aarch64-linux-gnu", &m, "-fsyntax-only", "-x", "c++", "-"],
                "",
            );
            assert_eq!(o.code, 0, "clang++-{v} {m}: {}", o.stderr);
        }
    }
    let o = kiln(
        &["--target=aarch64-linux-gnu", "-mcpu=cortex-a1", "-fsyntax-only", "-x", "c++", "-"],
        "",
    );
    assert_eq!(
        error_texts(&o.stderr),
        ["error: unsupported argument 'cortex-a1' to option '-mcpu='"]
    );
}

/// The `target-features` of `-S -emit-llvm` output `ir`, or the
/// `#define __ARM_` lines of `-E -dM` output, sorted.
fn arm_target_state(out: &str) -> Vec<String> {
    let k = "\"target-features\"=\"";
    let mut v: Vec<String> = match out.find(k) {
        Some(i) => {
            out[i + k.len()..].split('"').next().unwrap_or("").split(',').map(Into::into).collect()
        }
        None => out.lines().filter(|l| l.starts_with("#define __ARM_")).map(Into::into).collect(),
    };
    v.sort();
    v
}

/// spec/driver.md "Target features" (WP-1167): every `+ext` / `+noext`
/// modifier clang 19 / clang 22 lists (where installed; plus the `rdma`
/// alias), on a bare `-march=armv8-a`, removed from the newest
/// architecture and from all of them at once, and on `-mcpu=cortex-a53`,
/// gives clang's `target-features` and `__ARM_*` predefines.
#[test]
fn march_modifiers_match_clang() {
    // The rejects-valid that motivated the generated table.
    let o = kiln(
        &["--target=aarch64-linux-gnu", "-march=armv9-a+sme2", "-E", "-dM", "-x", "c++", "-"],
        "",
    );
    assert_eq!(o.code, 0, "{}", o.stderr);
    assert!(o.stdout.contains("#define __ARM_FEATURE_SME2 1\n"), "{}", o.stdout);
    for (v, top) in [("19", "armv9.5-a"), ("22", "armv9.7-a")] {
        let cxx = format!("clang++-{v}");
        let Some((out, _)) =
            oracle(&cxx, &["--target=aarch64-linux-gnu", "--print-supported-extensions"], "")
        else {
            continue;
        };
        let body = out.split_once("Description").map_or("", |(_, b)| b);
        let mut names: Vec<&str> = body
            .lines()
            .filter(|l| l.starts_with("    "))
            .filter_map(|l| l.split_whitespace().next())
            .collect();
        assert!(names.len() > 70, "{cxx}: {names:?}");
        names.push("rdma");
        let all = names.join("+");
        let cases: Vec<String> = names
            .iter()
            .flat_map(|n| {
                [
                    format!("-march=armv8-a+{n}"),
                    format!("-march={top}+no{n}"),
                    format!("-march=armv8-a+{all}+no{n}"),
                    format!("-mcpu=cortex-a53+{n}"),
                ]
            })
            .collect();
        let compat = format!("-fclang-compat={v}");
        let check = |flag: &str| -> Vec<String> {
            let mut bad = Vec::new();
            for kind in [["-S", "-emit-llvm", "-o", "-"], ["-E", "-dM", "-o", "-"]] {
                let mut args = vec!["--target=aarch64-linux-gnu", flag];
                args.extend(kind);
                args.extend(["-x", "c++", "-"]);
                let mut k = vec![compat.as_str()];
                k.extend(&args);
                let o = kiln(&k, "int f() { return 0; }\n");
                let Some((c, cerr)) = oracle(&cxx, &args, "int f() { return 0; }\n") else {
                    continue;
                };
                let (got, want) = (arm_target_state(&o.stdout), arm_target_state(&c));
                if o.code != 0 || got != want {
                    let only = |a: &[String], b: &[String]| -> Vec<String> {
                        a.iter().filter(|x| !b.contains(x)).cloned().collect()
                    };
                    bad.push(format!(
                        "{cxx} {} {}: kiln-only {:?} clang-only {:?} {}{cerr}",
                        flag.replace(&all, "ALL"),
                        kind[1],
                        only(&got, &want),
                        only(&want, &got),
                        o.stderr
                    ));
                }
            }
            bad
        };
        let bad: Vec<String> = std::thread::scope(|s| {
            let chunk = cases.len().div_ceil(4);
            let hs: Vec<_> = cases
                .chunks(chunk)
                .map(|c| s.spawn(|| c.iter().flat_map(|f| check(f)).collect::<Vec<_>>()))
                .collect();
            hs.into_iter().flat_map(|h| h.join().unwrap_or_default()).collect()
        });
        assert!(
            bad.is_empty(),
            "{} of {} cases differ:\n{}",
            bad.len(),
            cases.len(),
            bad.join("\n")
        );
    }
}

/// The primary diagnostics of `src` (compiled from stdin with `args`), in
/// emission order, as `line:col: severity`: the harness's `//@ diag:`
/// matching is order-insensitive, so the order tests live here.
fn primary_order(args: &[&str], src: &str) -> Vec<String> {
    let mut all = vec!["-fsyntax-only", "-x", "c++"];
    all.extend_from_slice(args);
    all.push("-");
    let o = kiln(&all, src);
    o.stderr
        .lines()
        .filter_map(|l| l.strip_prefix("<stdin>:"))
        .filter_map(|l| {
            let mut it = l.splitn(4, ':');
            let (line, col, sev) = (it.next()?, it.next()?, it.next()?.trim());
            (sev == "error" || sev == "warning").then(|| format!("{line}:{col}: {sev}"))
        })
        .collect()
}

/// [dcl.fct.spec]/6 (now [dcl.inline]/6), [dcl.constexpr]/1,
/// [basic.def.odr]/1, [basic.link]/11, [dcl.stc]/4: an invalid
/// redeclaration after a definition gives the attribute merge's "attribute
/// declaration must precede definition" warning before its own error, as
/// clang merges the attributes first (functions, a friend in a class
/// template, variables, static data members). Checked against clang 22
/// and clang 19 (WP-1848, WP-1850).
#[test]
fn precede_definition_warning_before_redeclaration_errors() {
    let src = "void f1() {}\n\
               __attribute__((cold)) inline void f1();\n\
               void f2() {}\n\
               __attribute__((cold)) constexpr void f2();\n\
               int v1 = 1;\n\
               __attribute__((used)) int v1 = 2;\n\
               int v2 = 1;\n\
               __attribute__((used)) long v2;\n\
               int v3 = 1;\n\
               __attribute__((used)) thread_local int v3;\n\
               struct C { static int s; static int t; };\n\
               int C::s = 1;\n\
               __attribute__((used)) int C::s = 2;\n\
               int C::t = 1;\n\
               __attribute__((used)) long C::t;\n\
               void g() {}\n\
               template <class T> struct S { friend __attribute__((cold)) inline void g(); };\n";
    let want = [
        "2:16: warning",
        "2:35: error",
        "4:16: warning",
        "4:38: error",
        "6:16: warning",
        "6:27: error",
        "8:16: warning",
        "8:28: error",
        "10:16: warning",
        "10:40: error",
        "10:40: error",
        "13:16: warning",
        "13:30: error",
        "15:16: warning",
        "15:31: error",
        "17:53: warning",
        "17:72: error",
    ];
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        assert_eq!(primary_order(&[compat], src), want, "{compat}");
    }
}

/// [dcl.attr.grammar]/5: "unknown attribute ignored" is issued when the
/// declaration's attributes are processed, so after the syntax errors
/// later in its attribute-specifier-seq, as clang 22 and clang 19 order
/// them (WP-1854; the wording is pinned by
/// tests/conformance/dcl.attr.grammar/attribute-list-missing-token.cpp).
#[test]
fn unknown_attribute_after_attribute_list_errors() {
    let src = "[[qux(1, ][)]] int x;\n\
               [[qux2]] [[quux(1, ][)]] int y;\n\
               [[foo, 3 4]] int d;\n\
               [[bar]] int e;\n";
    let want = [
        "1:11: error",
        "1:3: warning",
        "2:21: error",
        "2:3: warning",
        "2:12: warning",
        "3:7: error",
        "3:3: warning",
        "4:3: warning",
    ];
    for compat in ["-fclang-compat=22", "-fclang-compat=19"] {
        assert_eq!(primary_order(&[compat], src), want, "{compat}");
    }
}

/// `-Wundef-prefix=<p>,...` shows its value as the warning's option, the
/// prefixes of every such flag joined, as clang 22 and 19 do (WP-1816).
#[test]
fn undef_prefix_option_shows_its_value() {
    let src = "#if FOO_X || BAR\n#endif\n";
    let o = kiln(
        &["-fsyntax-only", "-x", "c++", "-Wundef-prefix=FOO_,,BA", "-Wundef-prefix=Q", "-"],
        src,
    );
    assert!(
        o.stderr.contains(
            "<stdin>:1:5: warning: 'FOO_X' is not defined, evaluates to 0 [-Wundef-prefix=FOO_,BA,Q]"
        ),
        "{}",
        o.stderr
    );
    let o = kiln(
        &["-fsyntax-only", "-x", "c++", "-Wundef-prefix=FOO_", "-Werror=undef-prefix", "-"],
        src,
    );
    assert!(o.stderr.contains("[-Werror,-Wundef-prefix=FOO_]"), "{}", o.stderr);
}

struct FakeSearchTree {
    _root: scratch::ScratchDir,
    sysroot: String,
    res: String,
    res_c22: String,
    res_inc: String,
    user_q: String,
    user_i: String,
    user_s: String,
    multiarch: String,
    root_inc: String,
    usr_inc: String,
}

impl FakeSearchTree {
    fn new(name: &str) -> FakeSearchTree {
        let root = scratch(name);
        let sysroot = root.join("sysroot");
        let res = root.join("res");
        let user_q = root.join("q");
        let user_i = root.join("i");
        let user_s = root.join("s");
        let target = kiln_driver::toolchain::Target::host();
        let triple = target.triple;
        let gcc_dir = sysroot.join(format!("usr/lib/gcc/{triple}/14"));
        let cxx_base = sysroot.join("usr/include/c++/14");
        let cxx_target = sysroot.join(format!("usr/include/{triple}/c++/14"));
        let cxx_back = sysroot.join("usr/include/c++/14/backward");
        let res_c22 = res.join("include-clang22");
        let res_inc = res.join("include");
        let usr_local = sysroot.join("usr/local/include");
        let gcc_triple_inc = sysroot.join(format!("usr/{triple}/include"));
        let multiarch = sysroot.join(format!("usr/include/{}", target.multiarch));
        let root_inc = sysroot.join("include");
        let usr_inc = sysroot.join("usr/include");
        for p in [
            &user_q,
            &user_i,
            &user_s,
            &gcc_dir,
            &cxx_base,
            &cxx_target,
            &cxx_back,
            &res_c22,
            &res_inc,
            &usr_local,
            &gcc_triple_inc,
            &multiarch,
            &root_inc,
            &usr_inc,
        ] {
            std::fs::create_dir_all(p).unwrap();
        }
        std::fs::write(gcc_dir.join("crtbegin.o"), b"").unwrap();
        let s = |p: &Path| p.to_string_lossy().into_owned();
        FakeSearchTree {
            _root: root,
            sysroot: s(&sysroot),
            res: s(&res),
            res_c22: s(&res_c22),
            res_inc: s(&res_inc),
            user_q: s(&user_q),
            user_i: s(&user_i),
            user_s: s(&user_s),
            multiarch: s(&multiarch),
            root_inc: s(&root_inc),
            usr_inc: s(&usr_inc),
        }
    }

    fn parse_cxx(&self, extra: &[&str]) -> kiln_driver::args::Args {
        let mut argv: Vec<String> = vec![
            format!("--sysroot={}", self.sysroot),
            format!("-resource-dir={}", self.res),
            "-iquote".into(),
            self.user_q.clone(),
            "-I".into(),
            self.user_i.clone(),
            "-isystem".into(),
            self.user_s.clone(),
        ];
        argv.extend(extra.iter().map(|s| (*s).to_owned()));
        kiln_driver::args::Args::parse_as("kiln++", &argv)
    }
}

/// WP-4218 + WP-4220: `kiln_driver::search_list(&args)` builds the realized
/// search list with exact `SearchDirOrigin` tags across `-nobuiltininc`,
/// `-nostdinc++`, `-nostdlibinc`, `-nostdinc`, `-iquote`, `-I`, `-isystem`,
/// compat 19 vs 22, and C vs C++ mode.
#[test]
fn search_list_public_api_and_origins() {
    use kiln_driver::args::Args;
    use kiln_pp::{Characteristic, SearchDirOrigin};

    let t = FakeSearchTree::new("wp4220-search-list");
    let by_origin = |sl: &kiln_pp::SearchList, origin: SearchDirOrigin| -> Vec<String> {
        sl.dirs().iter().filter(|e| e.origin == origin).map(|e| e.path.clone()).collect()
    };

    // Full C++ search list (compat 22 default): every origin is represented.
    let full = kiln_driver::search_list(&t.parse_cxx(&["-x", "c++", "empty.cpp"]));
    assert_eq!(full.angled_start(), 1);
    let head: Vec<(&str, Characteristic, SearchDirOrigin)> =
        full.dirs()[..3].iter().map(|e| (e.path.as_str(), e.characteristic, e.origin)).collect();
    assert_eq!(
        head,
        [
            (t.user_q.as_str(), Characteristic::User, SearchDirOrigin::User),
            (t.user_i.as_str(), Characteristic::User, SearchDirOrigin::User),
            (t.user_s.as_str(), Characteristic::System, SearchDirOrigin::User),
        ]
    );
    assert_eq!(by_origin(&full, SearchDirOrigin::CxxStdlib).len(), 3);
    assert_eq!(
        by_origin(&full, SearchDirOrigin::ResourceDir),
        [t.res_c22.as_str(), t.res_inc.as_str()]
    );
    assert_eq!(by_origin(&full, SearchDirOrigin::System).len(), 2);
    assert_eq!(
        by_origin(&full, SearchDirOrigin::ExternCSystem),
        [t.multiarch.as_str(), t.root_inc.as_str(), t.usr_inc.as_str()]
    );
    assert!(
        full.dirs()
            .iter()
            .filter(|e| e.origin == SearchDirOrigin::ExternCSystem)
            .all(|e| e.characteristic == Characteristic::ExternCSystem)
    );

    // `-nobuiltininc` drops only the two `ResourceDir` entries.
    let no_bi =
        kiln_driver::search_list(&t.parse_cxx(&["-nobuiltininc", "-x", "c++", "empty.cpp"]));
    let removed: Vec<_> = full
        .dirs()
        .iter()
        .filter(|e| !no_bi.dirs().iter().any(|n| n.path == e.path))
        .map(|e| (e.path.as_str(), e.origin))
        .collect();
    assert_eq!(
        removed,
        [
            (t.res_c22.as_str(), SearchDirOrigin::ResourceDir),
            (t.res_inc.as_str(), SearchDirOrigin::ResourceDir),
        ]
    );
    assert!(by_origin(&no_bi, SearchDirOrigin::ResourceDir).is_empty());

    // `-fclang-compat=19` drops the clang-22 overlay, leaving `<resource>/include`.
    let c19 =
        kiln_driver::search_list(&t.parse_cxx(&["-fclang-compat=19", "-x", "c++", "empty.cpp"]));
    assert_eq!(by_origin(&c19, SearchDirOrigin::ResourceDir), [t.res_inc.as_str()]);

    // `-nostdinc++` drops only `CxxStdlib`.
    let no_cxx = kiln_driver::search_list(&t.parse_cxx(&["-nostdinc++", "-x", "c++", "empty.cpp"]));
    assert!(by_origin(&no_cxx, SearchDirOrigin::CxxStdlib).is_empty());
    assert_eq!(by_origin(&no_cxx, SearchDirOrigin::ResourceDir).len(), 2);
    assert_eq!(by_origin(&no_cxx, SearchDirOrigin::System).len(), 2);
    assert_eq!(by_origin(&no_cxx, SearchDirOrigin::ExternCSystem).len(), 3);

    // `-nostdlibinc` keeps only user dirs and `ResourceDir`.
    let no_stdlib =
        kiln_driver::search_list(&t.parse_cxx(&["-nostdlibinc", "-x", "c++", "empty.cpp"]));
    assert!(by_origin(&no_stdlib, SearchDirOrigin::CxxStdlib).is_empty());
    assert_eq!(by_origin(&no_stdlib, SearchDirOrigin::ResourceDir).len(), 2);
    assert!(by_origin(&no_stdlib, SearchDirOrigin::System).is_empty());
    assert!(by_origin(&no_stdlib, SearchDirOrigin::ExternCSystem).is_empty());

    // `-nostdinc` drops all toolchain dirs, keeping only `-iquote`/`-I`/`-isystem`.
    let no_std = kiln_driver::search_list(&t.parse_cxx(&["-nostdinc", "-x", "c++", "empty.cpp"]));
    assert!(no_std.dirs().iter().all(|e| e.origin == SearchDirOrigin::User));
    assert_eq!(
        no_std.dirs().iter().map(|e| e.path.as_str()).collect::<Vec<_>>(),
        vec![t.user_q.as_str(), t.user_i.as_str(), t.user_s.as_str()]
    );

    // C mode (`-x c` or `kiln` driver mode with no inputs) has no `CxxStdlib`.
    let c_mode = kiln_driver::search_list(&t.parse_cxx(&["-x", "c", "empty.c"]));
    assert!(by_origin(&c_mode, SearchDirOrigin::CxxStdlib).is_empty());
    assert_eq!(by_origin(&c_mode, SearchDirOrigin::ResourceDir).len(), 2);
    let c_driver = kiln_driver::search_list(&Args::parse_as(
        "kiln",
        &[format!("--sysroot={}", t.sysroot), format!("-resource-dir={}", t.res)],
    ));
    assert!(by_origin(&c_driver, SearchDirOrigin::CxxStdlib).is_empty());
}

fn parse_dm_defines(text: &str) -> std::collections::BTreeMap<String, String> {
    let mut map = std::collections::BTreeMap::new();
    for line in text.lines() {
        let Some(rest) = line.strip_prefix("#define ") else { continue };
        let (name, val) = rest.split_once(' ').unwrap_or((rest, ""));
        map.insert(name.to_owned(), val.to_owned());
    }
    map
}

/// Minimum `YYYYMML` values for kiln's C++26-ahead `__cpp_*` macros (WP-4221).
/// The third tuple element is `true` when the macro is enabled only under
/// `-fclang-compat=22` (P2841R7 `__cpp_template_parameters`).
const KILN_CXX26_AHEAD_MACROS: &[(&str, u64, bool)] = &[
    ("__cpp_consteval", 202_606, false),
    ("__cpp_constexpr_exceptions", 202_411, false),
    ("__cpp_contracts", 202_502, false),
    ("__cpp_expansion_statements", 202_506, false),
    ("__cpp_impl_reflection", 202_603, false),
    ("__cpp_template_parameters", 202_502, true),
    ("__cpp_trivial_union", 202_603, false),
];

fn parse_cpp_feature_date(val: &str) -> Option<u64> {
    val.strip_suffix('L').and_then(|digits| digits.parse::<u64>().ok())
}

fn is_intended_predef_diff(
    name: &str,
    compat: u32,
    std: &str,
    kv: Option<&str>,
    cv: Option<&str>,
    c22v: Option<&str>,
) -> bool {
    if name == "__VERSION__" {
        return true;
    }
    if kv.is_some()
        && cv.is_none()
        && matches!(name, "__KILN__" | "__KILN_MAJOR__" | "__KILN_MINOR__" | "__KILN_PATCH__")
    {
        return true;
    }
    // WP-361/380: GCC 14's P1467 extended-float limit macros and C++23+ alias macros.
    if kv.is_some()
        && cv.is_none()
        && (name == "__FLT16_IS_IEC_60559__"
            || name.starts_with("__BFLT16_")
            || name.starts_with("__FLT32_")
            || name.starts_with("__FLT64_")
            || name.starts_with("__FLT128_")
            || name.starts_with("__FLT32X_")
            || name.starts_with("__FLT64X_")
            || (matches!(std, "c++23" | "c++26")
                && matches!(
                    name,
                    "__STDCPP_FLOAT16_T__"
                        | "__STDCPP_FLOAT32_T__"
                        | "__STDCPP_FLOAT64_T__"
                        | "__STDCPP_FLOAT128_T__"
                        | "__STDCPP_BFLOAT16_T__"
                )))
    {
        return true;
    }
    // `__cpp_*` feature-test macros (docs/STANDARD_SUPPORT.md): compared against
    // clang++-22's set at every compat level, omitting P2786's removed
    // `__cpp_trivial_relocatability`, plus kiln's C++26-ahead macros (which must
    // be present at or above their pinned values).
    if name.starts_with("__cpp_") {
        if kv == c22v {
            return true;
        }
        if name == "__cpp_trivial_relocatability" && kv.is_none() && c22v.is_some() {
            return true;
        }
        if std == "c++26"
            && let Some(&(_, min_date, compat22_only)) =
                KILN_CXX26_AHEAD_MACROS.iter().find(|&&(n, _, _)| n == name)
            && (!compat22_only || compat == 22)
            && let Some(k) = kv
            && let Some(date) = parse_cpp_feature_date(k)
        {
            return date >= min_date;
        }
        return false;
    }
    // Host clang package revision or point-release differences for the same major;
    // pin kiln's exact emulated minor/patchlevel/version string.
    if let (Some(k), Some(c)) = (kv, cv) {
        let (want_minor, want_patch, want_ver) = match compat {
            19 => ("1", "7", "\"19.1.7 (3+b1)\""),
            22 => ("1", "8", "\"22.1.8 (1~deb13u4)\""),
            _ => return false,
        };
        return match name {
            "__clang_version__" => {
                let prefix = format!("\"{compat}.");
                k == want_ver && c.starts_with(&prefix)
            }
            "__clang_minor__" => k == want_minor && c.parse::<u32>().is_ok(),
            "__clang_patchlevel__" => k == want_patch && c.parse::<u32>().is_ok(),
            _ => false,
        };
    }
    false
}

/// The option lists WP-4221's test compares under: target, dialect and
/// year, and `-fPIC` or no third option.
fn predefine_configs() -> Vec<Vec<String>> {
    let mut configs: Vec<Vec<String>> = Vec::new();
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        for dialect in ["c++", "gnu++"] {
            for year in ["17", "20", "23", "26"] {
                for pic in [None, Some("-fPIC")] {
                    let mut flags =
                        vec![format!("--target={target}"), format!("-std={dialect}{year}")];
                    flags.extend(pic.map(str::to_owned));
                    configs.push(flags);
                }
            }
        }
    }
    configs
}

/// The predefined macros of `clang_bin` under `flags`.
fn clang_predefines(
    clang_bin: &str,
    flags: &[String],
) -> std::collections::BTreeMap<String, String> {
    let co = std::process::Command::new(clang_bin)
        .args(["-E", "-dM"])
        .args(flags)
        .args(["-x", "c++", "/dev/null"])
        .output()
        .unwrap();
    assert!(
        co.status.success(),
        "{clang_bin} {flags:?} failed: {}",
        String::from_utf8_lossy(&co.stderr)
    );
    parse_dm_defines(&String::from_utf8_lossy(&co.stdout))
}

/// WP-4221: `kiln++ -E -dM` at `-fclang-compat=N` matches `clang++-N -E -dM`
/// across `-std={c++,gnu++}{17,20,23,26}`, with and without `-fPIC`, on
/// x86-64 and aarch64 Linux, except for the documented intended classes
/// (`spec/driver.md` "Predefines"). WP-5911 added the gnu dialects, `-fPIC`
/// and the pinned targets.
#[test]
fn predefines_match_clang_except_intended_classes() {
    use std::collections::{BTreeMap, BTreeSet};

    let configs = predefine_configs();
    let has_bin = |bin: &str| {
        std::process::Command::new(bin).arg("--version").output().is_ok_and(|o| o.status.success())
    };
    let clang22_tables: Option<Vec<BTreeMap<String, String>>> = has_bin("clang++-22")
        .then(|| configs.iter().map(|flags| clang_predefines("clang++-22", flags)).collect());

    let mut checked = 0;
    for (compat, clang_bin) in [(19u32, "clang++-19"), (22u32, "clang++-22")] {
        if !has_bin(clang_bin) {
            eprintln!(
                "skipping WP-4221 predefines diff for -fclang-compat={compat}: {clang_bin} not installed"
            );
            continue;
        }
        checked += 1;
        let compat_flag = format!("-fclang-compat={compat}");
        for (index, flags) in configs.iter().enumerate() {
            let std_flag = flags.join(" ");
            // The intended classes depend on the year, not on the dialect.
            let gnu = flags[1].starts_with("-std=gnu++");
            let std = format!("c++{}", &flags[1][flags[1].len() - 2..]);
            let std = std.as_str();
            let mut args = vec!["-E", "-dM", &compat_flag];
            args.extend(flags.iter().map(String::as_str));
            args.extend(["-x", "c++", "/dev/null"]);
            let ko = kiln(&args, "");
            assert_eq!(ko.code, 0, "kiln++ {compat_flag} {std_flag}: {}", ko.stderr);
            let km = parse_dm_defines(&ko.stdout);
            assert_eq!(
                ["linux", "unix", "__STRICT_ANSI__"].map(|name| km.contains_key(name)),
                [gnu, gnu, !gnu],
                "linux, unix, __STRICT_ANSI__ at {compat_flag} {std_flag}"
            );
            assert_eq!(
                km.contains_key("__PIE__"),
                flags.len() == 2,
                "__PIE__ at {compat_flag} {std_flag}"
            );
            let cm = match (compat, &clang22_tables) {
                (22, Some(tables)) => tables[index].clone(),
                _ => clang_predefines(clang_bin, flags),
            };
            let map22 = clang22_tables.as_ref().map(|tables| &tables[index]);
            assert_eq!(
                km.get("__clang_major__").map(String::as_str),
                Some(compat.to_string().as_str()),
                "__clang_major__ mismatch at {compat_flag} {std_flag}"
            );
            // At C++26, every kiln-ahead macro must be present at or above its pinned value
            // (or absent when gated on `-fclang-compat=22`).
            if std == "c++26" {
                for &(name, min_date, compat22_only) in KILN_CXX26_AHEAD_MACROS {
                    let got = km.get(name).map(String::as_str);
                    if compat22_only && compat < 22 {
                        assert!(
                            got.is_none(),
                            "{compat_flag} {std_flag}: expected {name} to be absent, got {got:?}"
                        );
                        continue;
                    }
                    let parsed = got.and_then(parse_cpp_feature_date);
                    assert!(
                        parsed.is_some_and(|d| d >= min_date),
                        "{compat_flag} {std_flag}: expected {name} >= {min_date}L, got {got:?}"
                    );
                }
            }
            let mut keys: BTreeSet<&str> = km.keys().chain(cm.keys()).map(String::as_str).collect();
            if let Some(m22) = map22 {
                keys.extend(m22.keys().filter(|k| k.starts_with("__cpp_")).map(String::as_str));
            }
            let unexpected: Vec<String> = keys
                .into_iter()
                .filter_map(|name| {
                    let kv = km.get(name).map(String::as_str);
                    let cv = cm.get(name).map(String::as_str);
                    let val22 = map22.and_then(|m| m.get(name).map(String::as_str));
                    if name.starts_with("__cpp_") {
                        let m22 = map22?;
                        let val22 = m22.get(name).map(String::as_str);
                        return (kv != val22
                            && !is_intended_predef_diff(name, compat, std, kv, cv, val22))
                        .then(|| format!("{name}: kiln={kv:?} clang++-22={val22:?}"));
                    }
                    (kv != cv && !is_intended_predef_diff(name, compat, std, kv, cv, val22))
                        .then(|| format!("{name}: kiln={kv:?} {clang_bin}={cv:?}"))
                })
                .collect();
            assert!(
                unexpected.is_empty(),
                "unexpected -E -dM diffs for {compat_flag} {std_flag} vs {clang_bin}:\n{}",
                unexpected.join("\n")
            );
        }
    }
    if checked == 0 {
        eprintln!("skipping WP-4221 predefines diff: neither clang++-19 nor clang++-22 installed");
    }
}

/// WP-5911: the extended floating-point macros that clang does not define
/// (`__FLT32_*__`, `__FLT64_*__`, `__FLT128_*__`, `__FLT32X_*__`,
/// `__FLT64X_*__`, `__BFLT16_*__`, `__FLT16_IS_IEC_60559__` and, from C++23,
/// `__STDCPP_FLOATN_T__` and `__STDCPP_BFLOAT16_T__`) have g++ 13.3's values.
/// libstdc++ 13's `<limits>`, `<cmath>`, `<charconv>` and `<format>` choose
/// their `_FloatN` parts by them. The fixture is those lines of
/// `g++-13 -std=gnu++23 -dM -E` on x86-64; on aarch64 `_Float64x` is another
/// format, so its macros are left out there.
#[test]
fn extended_float_predefines_have_gcc_13_values() {
    let expected =
        parse_dm_defines(include_str!("fixtures/extended_float_predefines_gcc13_x86_64.txt"));
    assert_eq!(expected.len(), 102);
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        for compat in ["19", "22"] {
            for std in ["c++17", "gnu++17", "c++20", "gnu++20", "c++23", "gnu++23"] {
                let flags = [
                    format!("--target={target}"),
                    format!("-fclang-compat={compat}"),
                    format!("-std={std}"),
                ];
                let mut args: Vec<&str> = flags.iter().map(String::as_str).collect();
                args.extend(["-E", "-dM", "-x", "c++", "/dev/null"]);
                let output = kiln(&args, "");
                assert_eq!(output.code, 0, "{flags:?}: {}", output.stderr);
                let actual = parse_dm_defines(&output.stdout);
                for (name, value) in &expected {
                    if target.starts_with("aarch64") && name.starts_with("__FLT64X_") {
                        continue;
                    }
                    let expected_here =
                        (!name.starts_with("__STDCPP_") || std.ends_with("23")).then_some(value);
                    assert_eq!(actual.get(name), expected_here, "{name} at {flags:?}");
                }
            }
        }
    }
}
