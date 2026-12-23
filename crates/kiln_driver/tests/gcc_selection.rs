//! spec/driver.md "GCC installation" and "Compiler launchers" (WP-5681):
//! a command whose program is a GCC driver uses that driver's own
//! installation. Every tree here is made by the test and its drivers
//! cannot run, so an answer proves that none was started.

mod gcc_driver_file;
mod scratch;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use gcc_driver_file::{gcc_driver, install, installation, other_program};
use kiln_diag::SharedBuffer;
use kiln_driver::args::{Args, DriverMode};
use kiln_driver::compiler_identity::UnknownReason;
use kiln_driver::env::Environment;
use kiln_driver::front_end::{FrontEndOptions, run_front_end, run_preprocess};
use kiln_driver::gcc_selection::{GccOrigin, GccSelection, ProgramGccUnused, gcc_selection};
use kiln_driver::templ_opts::stack_size_of;
use kiln_driver::{Io, SharedWriter, run_as};
use kiln_sema::stack_guard::StackGuard;
use kiln_source::WorkDir;
use scratch::{ScratchDir, scratch};

const X86: &str = "x86_64-linux-gnu";
const ARM: &str = "aarch64-linux-gnu";

/// A scratch directory, and its path with every symbolic link followed.
fn root(name: &str) -> (ScratchDir, PathBuf) {
    let dir = scratch(name);
    let path = fs::canonicalize(&*dir).unwrap();
    (dir, path)
}

fn text(path: &Path) -> String {
    path.to_str().unwrap().to_owned()
}

fn link(target: impl AsRef<Path>, at: &Path) {
    fs::create_dir_all(at.parent().unwrap()).unwrap();
    symlink(target, at).unwrap();
}

/// A command as a compilation database has it.
struct Command<'a> {
    program: String,
    args: Vec<String>,
    path: &'a str,
    directory: &'a Path,
}

impl<'a> Command<'a> {
    fn new(program: impl AsRef<Path>, args: &[&str], directory: &'a Path) -> Self {
        let args = args.iter().map(|&a| a.to_owned()).collect();
        Self { program: text(program.as_ref()), args, path: "", directory }
    }

    fn options(&self, stderr: &SharedBuffer) -> FrontEndOptions {
        let mut options = FrontEndOptions::default();
        options.environment = Environment::fixed([("PATH", self.path)]);
        options.working_directory = Some(self.directory.to_owned());
        options.stderr = Some(SharedWriter::new(stderr.clone()));
        options
    }

    fn parse(&self) -> Args {
        let mut args = Args::parse_as(&self.program, &self.args);
        args.env = Environment::fixed([("PATH", self.path)]);
        args.resolve_work_dir(&WorkDir::at(self.directory).unwrap());
        args
    }

    /// The selection, after checking that a parse, a preprocessing run,
    /// the query without either and `-v` all give the same one. Also `-v`'s
    /// output.
    fn ask(&self) -> (GccSelection, String) {
        let unit = self.directory.join("empty.cpp");
        fs::write(&unit, "").unwrap();
        let words = |mode: &str| {
            let mut words = self.args.clone();
            words.extend([mode.to_owned(), "-v".to_owned(), text(&unit)]);
            words
        };
        let syntax = words("-fsyntax-only");

        let stderr = SharedBuffer::new();
        let report =
            run_front_end(&self.program, &syntax, self.options(&stderr), |fe| fe.gcc.clone());
        let parsed = report
            .unwrap()
            .value
            .unwrap_or_else(|| panic!("{} {syntax:?}: {}", self.program, stderr.contents()));
        let verbose = stderr.contents();
        let options = self.options(&SharedBuffer::new());
        let preprocessed =
            run_preprocess(&self.program, &words("-E"), options, |unit| unit.gcc.clone());
        assert_eq!(preprocessed.unwrap().value.as_ref(), Some(&parsed));
        assert_eq!(gcc_selection(&self.parse()), parsed);

        let line =
            |start: &str| verbose.lines().find_map(|l| l.strip_prefix(start)).map(str::to_owned);
        assert_eq!(
            line("Selected GCC installation: "),
            parsed.gcc.as_ref().map(|g| g.path.clone()),
            "{verbose}"
        );
        let compiler = self.parse().argv0;
        assert_eq!(
            line(&format!("GCC of the command's program '{compiler}' not used: ")),
            parsed.program_unused.as_ref().map(ToString::to_string),
            "{verbose}"
        );
        (parsed, verbose)
    }

    /// The path, origin and reason of [`Self::ask`].
    fn answer(&self) -> (Option<String>, GccOrigin, Option<ProgramGccUnused>) {
        let (s, _) = self.ask();
        (s.gcc.map(|g| g.path), s.origin, s.program_unused)
    }

    /// Runs the driver, in the process's environment and directory, on a
    /// thread as large as the executable's: a debug build needs more than
    /// the test harness's 2 MiB for a unit with standard headers.
    fn run(&self, more: &[&str]) -> (i32, String, String) {
        let (out, err) = (SharedBuffer::new(), SharedBuffer::new());
        let mut words = self.args.clone();
        words.extend(more.iter().map(|&a| a.to_owned()));
        let size = stack_size_of(&words);
        let compile = || {
            StackGuard::install(size);
            let io = Io {
                stdout: Box::new(out.clone()),
                stderr: SharedWriter::new(err.clone()),
                stdin: Box::new(std::io::empty()),
            };
            run_as(&self.program, &words, io)
        };
        let code = std::thread::scope(|scope| {
            let thread = std::thread::Builder::new().stack_size(size);
            thread.spawn_scoped(scope, compile).unwrap().join().unwrap()
        });
        (code, out.contents(), err.contents())
    }
}

/// A unit that compiles only with the headers of [`installation`]
/// `mark`.
fn unit(dir: &Path, mark: u32) -> String {
    let path = dir.join(format!("needs-{mark}.cpp"));
    let source = format!(
        "#include <iostream>\n#if GCC_HEADERS != {mark}\n#error other headers\n#endif\nint x;\n"
    );
    fs::write(&path, source).unwrap();
    text(&path)
}

/// The host this package was developed on, with GCC 13.3.0 and 14.2.0 in
/// `usr` and GCC 16.1.0 in `gcc16/usr/local`, and what each real driver
/// answered there: `install:` of `-print-search-dirs`, below the root and
/// without `bin/..`. `{t}` is the triple.
#[test]
fn real_drivers_answers() {
    const FILES: &[(&str, &str)] = &[
        ("usr/bin/{t}-g++-13", "13.3.0"),
        ("usr/bin/{t}-gcc-13", "13.3.0"),
        ("usr/bin/{t}-g++-14", "14.2.0"),
        ("usr/bin/{t}-gcc-14", "14.2.0"),
        ("gcc16/usr/local/bin/g++", "16.1.0"),
        ("gcc16/usr/local/bin/c++", "16.1.0"),
        ("gcc16/usr/local/bin/gcc", "16.1.0"),
        ("gcc16/usr/local/bin/{t}-g++", "16.1.0"),
        ("gcc16/usr/local/bin/{t}-gcc-16.1.0", "16.1.0"),
        // A GCC 14 driver beside a newer installation.
        ("two/bin/g++", "14.2.0"),
    ];
    const LINKS: &[(&str, &str)] = &[
        ("bin", "usr/bin"),
        ("usr/bin/g++", "g++-14"),
        ("usr/bin/g++-13", "{t}-g++-13"),
        ("usr/bin/g++-14", "{t}-g++-14"),
        ("usr/bin/gcc", "gcc-14"),
        ("usr/bin/gcc-13", "{t}-gcc-13"),
        ("usr/bin/gcc-14", "{t}-gcc-14"),
        ("usr/bin/{t}-g++", "{t}-g++-14"),
        ("usr/bin/c++", "../../etc/alternatives/c++"),
        ("etc/alternatives/c++", "../../usr/bin/g++"),
        ("usr/bin/cc", "../../etc/alternatives/cc"),
        ("etc/alternatives/cc", "../../usr/bin/gcc"),
        ("links/g++", "../gcc16/usr/local/bin/g++"),
        ("links/c++", "../usr/bin/g++-13"),
        ("gcc16link", "gcc16/usr/local"),
    ];
    const ANSWERS: &[(&str, &str)] = &[
        ("usr/bin/g++", "usr/lib/gcc/{t}/14"),
        ("usr/bin/g++-13", "usr/lib/gcc/{t}/13"),
        ("usr/bin/g++-14", "usr/lib/gcc/{t}/14"),
        ("usr/bin/gcc", "usr/lib/gcc/{t}/14"),
        ("usr/bin/gcc-13", "usr/lib/gcc/{t}/13"),
        ("usr/bin/c++", "usr/lib/gcc/{t}/14"),
        ("usr/bin/cc", "usr/lib/gcc/{t}/14"),
        ("usr/bin/{t}-g++", "usr/lib/gcc/{t}/14"),
        ("bin/g++", "usr/lib/gcc/{t}/14"),
        ("links/g++", "gcc16/usr/local/lib/gcc/{t}/16.1.0"),
        ("links/c++", "usr/lib/gcc/{t}/13"),
        ("gcc16link/bin/g++", "gcc16/usr/local/lib/gcc/{t}/16.1.0"),
        ("gcc16/usr/local/bin/g++", "gcc16/usr/local/lib/gcc/{t}/16.1.0"),
        ("gcc16/usr/local/bin/c++", "gcc16/usr/local/lib/gcc/{t}/16.1.0"),
        ("gcc16/usr/local/bin/gcc", "gcc16/usr/local/lib/gcc/{t}/16.1.0"),
        ("gcc16/usr/local/bin/{t}-g++", "gcc16/usr/local/lib/gcc/{t}/16.1.0"),
        ("gcc16/usr/local/bin/{t}-gcc-16.1.0", "gcc16/usr/local/lib/gcc/{t}/16.1.0"),
        ("two/bin/g++", "two/lib/gcc/{t}/14"),
    ];
    assert_eq!(ANSWERS.len(), 18);
    for triple in [X86, ARM] {
        let (_guard, root) = root("gcc-selection-real");
        let at = |p: &str| root.join(p.replace("{t}", triple));
        for (file, version) in FILES {
            install(&at(file), &gcc_driver(version, triple));
        }
        for (name, target) in LINKS {
            link(target.replace("{t}", triple), &at(name));
        }
        for (prefix, version) in [
            ("usr", "13"),
            ("usr", "14"),
            ("gcc16/usr/local", "16.1.0"),
            ("two", "14"),
            ("two", "16"),
        ] {
            installation(&root.join(prefix), triple, version, 0);
        }
        let target = format!("--target={triple}");
        for (program, installed) in ANSWERS {
            let command = Command::new(at(program), &[&target], &root);
            let want = (Some(text(&at(installed))), GccOrigin::Program, None);
            assert_eq!(command.answer(), want, "{program}");
        }
    }
}

/// A prefix outside `/usr` with one driver: its headers are read, for
/// `-fsyntax-only` and `-c`.
#[test]
fn headers_of_the_programs_gcc() {
    let (_guard, root) = root("gcc-selection-headers");
    for triple in [X86, ARM] {
        let prefix = root.join(triple);
        install(&prefix.join("bin/g++-14"), &gcc_driver("14.2.0", triple));
        link("g++-14", &prefix.join("bin/g++"));
        installation(&prefix, triple, "14", 14);
        let target = format!("--target={triple}");
        let source = unit(&root, 14);
        let object = text(&root.join("out.o"));
        let command = Command::new(prefix.join("bin/g++"), &[&target, "-std=c++23"], &root);
        for mode in [&["-fsyntax-only", &source][..], &["-c", &source, "-o", &object]] {
            assert_eq!(command.run(mode), (0, String::new(), String::new()), "{mode:?}");
        }
        // kiln under its own name does not read them. `-E`: the headers it
        // finds instead can be the host's real ones.
        let kiln = Command::new("kiln++", &[&target, "-std=c++23"], &root);
        assert_eq!(kiln.run(&["-E", &source]).0, 1);
    }
}

/// GCC 13 and GCC 16.1 commands of one database, in one process, one
/// after the other and at the same time.
#[test]
fn commands_of_two_gccs_in_one_process() {
    let (_guard, root) = root("gcc-selection-two");
    let mut commands = Vec::new();
    for (name, version, dir, mark) in [("a", "13.3.0", "13", 13), ("b", "16.1.0", "16.1.0", 16)] {
        let prefix = root.join(name);
        install(&prefix.join("bin/g++"), &gcc_driver(version, X86));
        let installed = installation(&prefix, X86, dir, mark);
        commands.push((prefix.join("bin/g++"), installed, unit(&root, mark)));
    }
    let run = |(program, installed, source): &(PathBuf, String, String)| {
        let command =
            Command::new(program, &["--target=x86_64-linux-gnu", "-fsyntax-only", source], &root);
        let options = command.options(&SharedBuffer::new());
        let report =
            run_front_end(&command.program, &command.args, options, |fe| fe.gcc.clone()).unwrap();
        let gcc = report.value.expect("the unit reads its own headers");
        assert_eq!(gcc.gcc.unwrap().path, *installed);
        assert_eq!(gcc.origin, GccOrigin::Program);
    };
    for _ in 0..2 {
        commands.iter().for_each(run);
    }
    std::thread::scope(|scope| {
        for command in commands.iter().cycle().take(8) {
            scope.spawn(|| run(command));
        }
    });
}

/// The program is found as the shell of the command finds it: a relative
/// one from the command's directory, a bare name on the command's `PATH`.
#[test]
fn relative_and_bare_programs() {
    let (_guard, root) = root("gcc-selection-path");
    let prefix = root.join("opt/gcc");
    install(&prefix.join("bin/g++"), &gcc_driver("14.2.0", X86));
    let installed = installation(&prefix, X86, "14", 0);
    let build = root.join("build");
    fs::create_dir(&build).unwrap();
    let args = ["--target=x86_64-linux-gnu"];
    let found = (Some(installed), GccOrigin::Program, None);

    let mut command = Command::new("../opt/gcc/bin/g++", &args, &build);
    assert_eq!(command.answer(), found);
    // `-working-directory` is the compiler's, not the shell's.
    command.args.push(format!("-working-directory={}", root.display()));
    assert_eq!(command.answer(), found);

    let bin = text(&prefix.join("bin"));
    for path in [&*bin, "/nonexistent:../opt/gcc/bin"] {
        let command = Command { path, ..Command::new("g++", &args, &build) };
        assert_eq!(command.answer(), found, "{path}");
    }
    let (gcc, origin, reason) = Command::new("g++", &args, &build).answer();
    assert_eq!(reason, Some(ProgramGccUnused::NotResolved(UnknownReason::NotFound)));
    assert_eq!(origin, GccOrigin::Search);
    assert_ne!(gcc, found.0);
}

/// The version comes from the driver's file, then from the name the links
/// end in, then it is the newest one.
#[test]
fn version_without_a_stored_one() {
    let (_guard, root) = root("gcc-selection-version");
    let installed: Vec<String> = ["13", "14", "15"].map(|v| installation(&root, X86, v, 0)).into();
    for (name, stored, want) in [
        ("g++-14", "", Ok(1)),
        ("g++-14.2.0", "", Ok(1)),
        ("g++", "", Ok(2)),
        ("g++-16", "", Err("16")),
        // The file wins over its name.
        ("gcc-15", "13.3.0", Ok(0)),
        ("gcc-14", "16.1.0", Err("16.1.0")),
    ] {
        let program = root.join("bin").join(name);
        install(&program, &gcc_driver(stored, X86));
        let args = ["--target=x86_64-linux-gnu"];
        let (gcc, origin, reason) = Command::new(&program, &args, &root).answer();
        match want {
            Ok(i) => assert_eq!(
                (gcc, origin, reason),
                (Some(installed[i].clone()), GccOrigin::Program, None),
                "{name}"
            ),
            Err(version) => {
                let (prefix, version) = (root.clone(), version.to_owned());
                assert_eq!(reason, Some(ProgramGccUnused::VersionMissing { prefix, version }));
                assert_ne!(origin, GccOrigin::Program);
            }
        }
    }
}

/// Every reason, and that `--sysroot` then means what it means for kiln
/// under its own name.
#[test]
fn a_program_that_falls_back() {
    let (_guard, root) = root("gcc-selection-unused");
    let sysroot = root.join("sysroot");
    let searched = installation(&sysroot.join("usr"), X86, "12", 12);
    let sysroot_flag = format!("--sysroot={}", sysroot.display());
    let args = ["--target=x86_64-linux-gnu", &sysroot_flag];
    let ran = root.join("ran");
    let script = format!("#!/bin/sh\n: > '{}'\n", ran.display());
    let gcc14 = gcc_driver("14.2.0", X86);

    let prefix = |name: &str| root.join(name);
    let installed = |name: &str| installation(&prefix(name), X86, "14", 14);
    installed("script");
    install(&prefix("script").join("bin/g++"), script.as_bytes());
    installed("other");
    install(&prefix("other").join("bin/g++"), &other_program());
    installed("masquerade");
    install(&prefix("masquerade").join("bin/ccache"), &gcc14);
    link("ccache", &prefix("masquerade").join("bin/g++"));
    installed("cross");
    install(&prefix("cross").join("bin/g++"), &gcc_driver("14.2.0", ARM));
    installed("named");
    install(&prefix("named").join("bin/aarch64-linux-gnu-g++-14"), &gcc14);
    install(&prefix("empty").join("bin/g++"), &gcc14);
    installed("missing");
    install(&prefix("missing").join("bin/g++"), &gcc_driver("15.1.0", X86));
    installed("clang");
    install(&prefix("clang").join("bin/clang++"), &other_program());

    let source = unit(&root, 12);
    for (program, reason, note) in [
        ("script/bin/g++", Some(ProgramGccUnused::NotGcc), "its file is not a GCC driver"),
        ("other/bin/g++", Some(ProgramGccUnused::NotGcc), "its file is not a GCC driver"),
        ("masquerade/bin/g++", Some(ProgramGccUnused::Launcher), "it is a compiler launcher"),
        ("cross/bin/g++", Some(ProgramGccUnused::TripleMismatch), "it compiles for another target"),
        (
            "named/bin/aarch64-linux-gnu-g++-14",
            Some(ProgramGccUnused::TripleMismatch),
            "it compiles for another target",
        ),
        (
            "empty/bin/g++",
            Some(ProgramGccUnused::NoInstallation { prefix: prefix("empty") }),
            "no GCC installation below '{root}/empty'",
        ),
        (
            "missing/bin/g++",
            Some(ProgramGccUnused::VersionMissing {
                prefix: prefix("missing"),
                version: "15.1.0".to_owned(),
            }),
            "GCC 15.1.0 is not installed below '{root}/missing'",
        ),
        (
            "nothing/g++",
            Some(ProgramGccUnused::NotResolved(UnknownReason::NotFound)),
            "no such executable file",
        ),
        // Not a GCC driver's name: no reason and no note.
        ("clang/bin/clang++", None, ""),
        ("kiln++", None, ""),
    ] {
        let command = Command::new(root.join(program), &args, &root);
        let (selection, verbose) = command.ask();
        assert_eq!(selection.gcc.unwrap().path, searched, "{program}");
        assert_eq!(selection.origin, GccOrigin::Flag, "{program}");
        assert_eq!(selection.program_unused, reason, "{program}");
        let note = note.replace("{root}", root.to_str().unwrap());
        assert_eq!(verbose.contains(" not used: "), !note.is_empty(), "{verbose}");
        assert!(verbose.contains(&note), "{verbose}");
        assert_eq!(command.run(&["-fsyntax-only", &source]).0, 0, "{program}");
    }
    assert!(!ran.exists());
}

/// `--sysroot` alone does not replace the installation of a GCC driver:
/// its C++ headers come first, then the sysroot's directories, as GCC
/// 16.1's `g++ --sysroot=<S> -v` lists them. `--gcc-toolchain` and
/// `--gcc-install-dir` replace it.
#[test]
fn sysroot_and_explicit_installations() {
    let (_guard, root) = root("gcc-selection-sysroot");
    let (p, q, sysroot) = (root.join("p"), root.join("q"), root.join("s"));
    install(&p.join("bin/g++"), &gcc_driver("16.1.0", X86));
    let p_gcc = installation(&p, X86, "16.1.0", 16);
    let q_gcc = installation(&q, X86, "14", 14);
    for dir in ["usr/local/include", "usr/include/x86_64-linux-gnu"] {
        fs::create_dir_all(sysroot.join(dir)).unwrap();
    }
    let target = "--target=x86_64-linux-gnu";
    let s = format!("--sysroot={}", sysroot.display());
    let toolchain = format!("--gcc-toolchain={}", q.display());
    let install_dir = format!("--gcc-install-dir={q_gcc}");
    let program = p.join("bin/g++");
    for (args, installed, origin, mark) in [
        (&[target, &*s][..], &p_gcc, GccOrigin::Program, 16),
        (&[target, &toolchain], &q_gcc, GccOrigin::Flag, 14),
        (&[target, &s, &toolchain], &q_gcc, GccOrigin::Flag, 14),
        (&[target, &s, &install_dir], &q_gcc, GccOrigin::Flag, 14),
    ] {
        let command = Command::new(&program, args, &root);
        assert_eq!(command.answer(), (Some(installed.clone()), origin, None), "{args:?}");
        assert_eq!(command.run(&["-fsyntax-only", &unit(&root, mark)]).0, 0, "{args:?}");
    }

    // The directories the real driver listed, without its own `include`
    // and `include-fixed`, whose place kiln's resource directory takes.
    let list = kiln_driver::search_list(&Command::new(&program, &[target, &s], &root).parse());
    let dirs: Vec<PathBuf> =
        list.dirs().iter().map(|d| fs::canonicalize(&d.path).unwrap()).collect();
    let below = |base: &Path| -> Vec<String> {
        dirs.iter().filter_map(|d| Some(text(d.strip_prefix(base).ok()?))).collect()
    };
    assert_eq!(
        below(&p),
        [
            "include/c++/16.1.0",
            "include/c++/16.1.0/x86_64-linux-gnu",
            "include/c++/16.1.0/backward"
        ]
    );
    assert_eq!(
        below(&sysroot),
        ["usr/local/include", "usr/include/x86_64-linux-gnu", "usr/include"]
    );
    let first_of_s = dirs.iter().position(|d| d.starts_with(&sysroot)).unwrap();
    assert!(dirs[..3].iter().all(|d| d.starts_with(&p)));
    assert!(dirs[first_of_s..].iter().all(|d| d.starts_with(&sysroot)));
}

/// What asks the linking `clang++` gets the installation of the headers,
/// and so does a `-MJ` fragment, which names kiln as the program.
#[test]
fn link_and_probes_use_the_same_installation() {
    let (_guard, root) = root("gcc-selection-link");
    install(&root.join("bin/g++"), &gcc_driver("14.2.0", X86));
    let installed = installation(&root, X86, "14", 14);
    let flag = format!("--gcc-install-dir={installed}");
    let sysroot = format!("--sysroot={}", root.display());
    let object = text(&root.join("a.o"));
    fs::write(&object, "").unwrap();
    for args in [&["--target=x86_64-linux-gnu"][..], &["--target=x86_64-linux-gnu", &sysroot]] {
        let command = Command::new(root.join("bin/g++"), args, &root);
        assert_eq!(command.answer().0.as_deref(), Some(&*installed));
        let (code, _, link) = command.run(&["-###", &object]);
        assert_eq!(code, 0, "{link}");
        assert!(link.contains(&flag), "{link}");
        assert_eq!(link.contains(&sysroot), args.len() == 2, "{link}");

        let (code, dirs, err) = command.run(&["-print-search-dirs"]);
        assert_eq!(code, 0, "{err}");
        let libraries = dirs.lines().find(|l| l.starts_with("libraries:")).unwrap();
        assert!(libraries.contains(&installed), "{dirs}");
        let (code, file, err) = command.run(&["-print-file-name=crtbegin.o"]);
        assert_eq!((code, file), (0, format!("{installed}/crtbegin.o\n")), "{err}");
    }

    let fragment = root.join("fragment.json");
    let source = unit(&root, 14);
    let command = Command::new(root.join("bin/g++"), &["--target=x86_64-linux-gnu"], &root);
    let (code, _, err) =
        command.run(&["-c", &source, "-o", &object, "-MJ", fragment.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
    let fragment = fs::read_to_string(fragment).unwrap();
    assert!(fragment.contains(&format!("\"{flag}\"")), "{fragment}");
}

/// `ccache <compiler> ...`: the compiler is the program, for everything.
#[test]
fn launchers_are_skipped() {
    let (_guard, root) = root("gcc-selection-launcher");
    install(&root.join("bin/g++"), &gcc_driver("14.2.0", X86));
    let installed = installation(&root, X86, "14", 14);
    let compiler = text(&root.join("bin/g++"));
    let source = unit(&root, 14);
    for launcher in ["ccache", "/usr/bin/ccache", "sccache", "distcc", "/opt/icecc"] {
        let command = Command::new(launcher, &[&compiler, "--target=x86_64-linux-gnu"], &root);
        let (selection, _) = command.ask();
        assert_eq!(selection.gcc.unwrap().path, installed);
        assert_eq!(selection.origin, GccOrigin::Program);
        assert_eq!(selection.launcher.as_deref(), Some(launcher));
        assert_eq!(command.run(&["-fsyntax-only", &source]).0, 0);
    }

    let parse = |program: &str, args: &[&str]| Command::new(program, args, &root).parse();
    let gcc = parse("ccache", &["/x/gcc", "-c", "a.c"]);
    assert_eq!((&*gcc.argv0, &*gcc.program, gcc.mode), ("/x/gcc", "gcc", DriverMode::Gcc));
    assert_eq!(gcc.argv, ["-c", "a.c"]);
    let clang = parse("ccache", &["clang++-19", "a.cpp"]);
    assert_eq!((clang.mode, clang.predef.clang_compat.major()), (DriverMode::Gxx, 19));

    // ccache's own settings come before the compiler; no other launcher
    // has them.
    let settings = ["debug=true", "compiler_check=string:a=b", &compiler, "-c", "a.cpp"];
    let args = parse("/usr/bin/ccache", &settings);
    assert_eq!((&args.launcher, &args.argv0), (&Some("/usr/bin/ccache".to_owned()), &compiler));
    assert_eq!(args.argv, ["-c", "a.cpp"]);
    assert_eq!(parse("ccache", &["/a=b/g++", "a.cpp"]).argv0, "/a=b/g++");
    assert_eq!(parse("distcc", &["debug=true", "g++"]).argv0, "debug=true");

    // No compiler follows, or the program is no known launcher.
    for (program, args) in [
        ("ccache", &["debug=true"][..]),
        ("ccache", &["debug=true", "-c", "a.cpp"]),
        ("ccache", &[]),
        ("ccache", &["-c", "a.cpp"]),
        ("ccache", &["a.cpp"]),
        ("ccache", &["a.o", "b.o"]),
        ("ccache", &["a.S"]),
        ("ccache", &["@args"]),
        ("time", &["g++", "a.cpp"]),
    ] {
        let args = parse(program, args);
        assert_eq!((&args.launcher, &*args.argv0), (&None, program));
    }
    let (code, _, err) = Command::new("time", &["g++", &source], &root).run(&["-fsyntax-only"]);
    assert_eq!((code, &*err), (1, "time: error: no such file or directory: 'g++'\n"));
}

/// Two installations give two `clang-context-hash`es for the same
/// arguments. A command without a GCC program's installation has the hash
/// of its arguments alone.
#[test]
fn scanner_context_hash_covers_the_installation() {
    let (_guard, root) = root("gcc-selection-hash");
    for (name, version, dir) in [("a", "13.3.0", "13"), ("b", "16.1.0", "16.1.0")] {
        install(&root.join(name).join("bin/g++"), &gcc_driver(version, X86));
        installation(&root.join(name), X86, dir, 0);
    }
    install(&root.join("empty/bin/g++"), &gcc_driver("14.2.0", X86));
    let source = root.join("x.cpp");
    fs::write(&source, "").unwrap();
    let hash = |program: &str| {
        let program = root.join(program);
        let scan = ["-format=experimental-full", "--", program.to_str().unwrap()];
        let (code, out, err) = Command::new("kiln-scan-deps", &scan, &root).run(&[
            "--target=x86_64-linux-gnu",
            "-c",
            source.to_str().unwrap(),
        ]);
        assert_eq!(code, 0, "{err}");
        let line = out.lines().find(|l| l.contains("\"clang-context-hash\"")).unwrap();
        line.trim().to_owned()
    };
    let (a, b, kiln) = (hash("a/bin/g++"), hash("b/bin/g++"), hash("kiln++"));
    assert!(a != b && a != kiln && b != kiln, "{a} {b} {kiln}");
    for program in ["clang++", "empty/bin/g++"] {
        assert_eq!(hash(program), kiln, "{program}");
    }
}
