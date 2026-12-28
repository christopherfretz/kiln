//! spec/driver.md "GCC installation" and "Compiler launchers" (WP-5681):
//! a command whose program is a GCC driver uses that driver's own
//! installation. Every tree here is made by the test and its drivers
//! cannot run, so an answer proves that none was started.

mod gcc_driver_file;
mod scratch;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use gcc_driver_file::{
    configured_gcc_driver, gcc_driver, headers, install, installation, other_program,
    packaged_gcc_driver,
};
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

/// Links to a driver that stores no version: the name the links end in
/// gives it, whatever the invoked name is.
#[test]
fn version_and_name_come_from_the_resolved_file() {
    let (_guard, root) = root("gcc-selection-resolved");
    let args = ["--target=x86_64-linux-gnu"];
    let two = root.join("two");
    let two_gccs = ["13", "14"].map(|v| installation(&two, X86, v, 0));
    install(&two.join("bin/g++-13"), &gcc_driver("", X86));
    for name in ["g++", "g++-14", "mycxx"] {
        link("g++-13", &two.join("bin").join(name));
        let want = (Some(two_gccs[0].clone()), GccOrigin::Program, None);
        assert_eq!(Command::new(two.join("bin").join(name), &args, &root).answer(), want, "{name}");
    }

    // `14` names the directory `14.2.0`, and not `13.3.0`.
    let full = root.join("full");
    let full_gccs = ["14.2.0", "15.1.0"].map(|v| installation(&full, X86, v, 0));
    install(&full.join("bin/g++-14"), &gcc_driver("", X86));
    let want = (Some(full_gccs[0].clone()), GccOrigin::Program, None);
    assert_eq!(Command::new(full.join("bin/g++-14"), &args, &root).answer(), want);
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
    installed("bare-metal");
    install(&prefix("bare-metal").join("bin/g++"), &gcc_driver("14.2.0", "arm-none-eabi"));
    installed("named");
    install(&prefix("named").join("bin/aarch64-linux-gnu-g++-14"), &gcc14);
    // The triple of the resolved name counts too.
    installed("renamed");
    install(&prefix("renamed").join("bin/aarch64-linux-gnu-g++"), &gcc14);
    link("aarch64-linux-gnu-g++", &prefix("renamed").join("bin/g++"));
    install(&prefix("empty").join("bin/g++"), &gcc14);
    installed("missing");
    install(&prefix("missing").join("bin/g++"), &gcc_driver("15.1.0", X86));
    installed("clang");
    install(&prefix("clang").join("bin/clang++"), &other_program());

    let source = unit(&root, 12);
    let other_target = Some(ProgramGccUnused::TripleMismatch { triple: Some(ARM.to_owned()) });
    let other_target_note = "its target 'aarch64-linux-gnu' is not one kiln searches for";
    for (program, reason, note) in [
        ("script/bin/g++", Some(ProgramGccUnused::NotGcc), "its file is not a GCC driver"),
        ("other/bin/g++", Some(ProgramGccUnused::NotGcc), "its file is not a GCC driver"),
        ("masquerade/bin/g++", Some(ProgramGccUnused::Launcher), "it is a compiler launcher"),
        ("cross/bin/g++", other_target.clone(), other_target_note),
        (
            "bare-metal/bin/g++",
            Some(ProgramGccUnused::TripleMismatch { triple: None }),
            "not used: its target is not one kiln searches for\n",
        ),
        ("named/bin/aarch64-linux-gnu-g++-14", other_target.clone(), other_target_note),
        ("renamed/bin/g++", other_target, other_target_note),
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

    // A sysroot without a GCC: none is found, and the origin is still the
    // flag's. `program_unused` tells a client that the program was passed
    // over.
    let bare = format!("--sysroot={}", root.join("bare").display());
    let command = Command::new(root.join("script/bin/g++"), &[args[0], &bare], &root);
    assert_eq!(command.answer(), (None, GccOrigin::Flag, Some(ProgramGccUnused::NotGcc)));
    let (selection, _) = command.ask();
    assert_eq!((selection.libstdcxx_dir, selection.libgcc_dir), (None, None));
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
        // `s` has no GCC and `/` can have the host's.
        (&[target, "--sysroot=/"], &p_gcc, GccOrigin::Program, 16),
        (&[target, &toolchain], &q_gcc, GccOrigin::Flag, 14),
        (&[target, &s, &toolchain], &q_gcc, GccOrigin::Flag, 14),
        (&[target, &s, &install_dir], &q_gcc, GccOrigin::Flag, 14),
    ] {
        let command = Command::new(&program, args, &root);
        assert_eq!(command.answer(), (Some(installed.clone()), origin, None), "{args:?}");
        assert_eq!(command.run(&["-fsyntax-only", &unit(&root, mark)]).0, 0, "{args:?}");
        // Both directories are read back, and both are that installation's.
        let (selection, _) = command.ask();
        assert_eq!(selection.libgcc_dir, Some(PathBuf::from(installed)));
        let headers = fs::read_to_string(selection.libstdcxx_dir.unwrap().join("iostream"));
        assert_eq!(headers.unwrap(), format!("#define GCC_HEADERS {mark}\n"), "{args:?}");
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

/// The command's C++ directories.
fn cxx_dirs(command: &Command) -> Vec<PathBuf> {
    let list = kiln_driver::search_list(&command.parse());
    let cxx = list.dirs().iter().filter(|d| d.origin == kiln_pp::SearchDirOrigin::CxxStdlib);
    cxx.map(|d| fs::canonicalize(&d.path).unwrap()).collect()
}

/// `<iostream>`'s directory, the target's below it, and `backward`.
fn three_dirs(base: &Path) -> Vec<PathBuf> {
    vec![base.to_owned(), base.join(X86), base.join("backward")]
}

/// The options of a GCC that has its C++ headers in its sysroot.
const IN_SYSROOT: &str = "--with-sysroot=/R --with-gxx-include-dir=/R/usr/include/c++/13";

/// A GCC configured with its C++ headers inside its sysroot: `--sysroot`
/// moves them, and libgcc stays. The three directories are the ones that
/// GCC 13, 14 and 16.1 listed with that configuration in their `cc1plus`.
#[test]
fn cxx_headers_in_the_sysroot() {
    let (_guard, root) = root("gcc-selection-in-sysroot");
    let (s, bare) = (root.join("s"), root.join("bare"));
    for path in ["usr/include/c++/13", "a b/c++/13"] {
        headers(&s.join(path), X86, 77);
    }
    fs::create_dir_all(&bare).unwrap();
    let target = "--target=x86_64-linux-gnu";
    let flags = [&s, &bare].map(|dir| format!("--sysroot={}", dir.display()));
    let slash = format!("{}/", flags[0]);
    let toolchain = |p: &Path| format!("--gcc-toolchain={}", p.display());

    let usual = "usr/include/c++/13";
    for (i, (configured, path)) in [
        (format!("/src/gcc/configure --prefix=/P {IN_SYSROOT}"), Some(usual)),
        (
            "../configure -v --with-pkgversion='A B' --with-sysroot=/R/ \
             --with-gxx-include-dir=/R/usr/include/c++/13"
                .to_owned(),
            Some(usual),
        ),
        // `configure` started by a path without `/` or `.` in front.
        (format!("gcc-13.3.0/configure {IN_SYSROOT}"), Some(usual)),
        // Every directory is below `/`, as in Debian 7's GCC 4.7.
        (
            "../src/configure -v --prefix=/usr --with-gxx-include-dir=/usr/include/c++/13 \
             --with-sysroot=/"
                .to_owned(),
            Some(usual),
        ),
        (
            "../configure --with-sysroot= --with-gxx-include-dir=/usr/include/c++/13".to_owned(),
            Some(usual),
        ),
        // The last of a repeated option counts.
        (
            "../configure --with-sysroot=/Q --with-gxx-include-dir=/R/usr/include/c++/13 \
             --with-sysroot=/R"
                .to_owned(),
            Some(usual),
        ),
        // A build tree that was configured twice.
        (
            format!(
                "../configure --with-gxx-include-dir=/other --enable-version-specific-runtime-libs \
                 : (reconfigured) ../configure {IN_SYSROOT}"
            ),
            Some(usual),
        ),
        // Quoted as `configure` quotes it, and as a whole word.
        (
            "../configure --with-sysroot=/R --with-gxx-include-dir='/R/a b/c++/13'".to_owned(),
            Some("a b/c++/13"),
        ),
        (
            "../configure --with-sysroot=/R '--with-gxx-include-dir=/R/a b/c++/13'".to_owned(),
            Some("a b/c++/13"),
        ),
        // The control: a sysroot without the directory of the headers.
        ("../src/configure -v --prefix=/usr --with-sysroot=/R".to_owned(), None),
    ]
    .into_iter()
    .enumerate()
    {
        let moves = path.is_some();
        let p = root.join(format!("p{i}"));
        install(&p.join("bin/g++"), &configured_gcc_driver("13.3.0", X86, &configured));
        let gcc = installation(&p, X86, "13", 13);
        let own = p.join("include/c++/13");
        let ask = |flags: &[&str]| {
            let command = Command::new(p.join("bin/g++"), &[&[target], flags].concat(), &root);
            let ((selection, _), cxx) = (command.ask(), cxx_dirs(&command));
            (command, selection, cxx)
        };

        for flag in [&flags[0], &slash] {
            let (command, selection, cxx) = ask(&[flag]);
            let dir = path.map_or(own.clone(), |path| s.join(path));
            let mark = if moves { 77 } else { 13 };
            assert_eq!(selection.program_unused, None, "{configured}");
            assert_eq!(selection.origin, GccOrigin::Program, "{configured}");
            assert_eq!(cxx, three_dirs(&dir), "{configured}");
            assert_eq!(command.run(&["-fsyntax-only", &unit(&root, mark)]).0, 0, "{configured}");
            assert_eq!(selection.libgcc_dir, Some(PathBuf::from(&gcc)));
            let headers = selection.libstdcxx_dir.unwrap();
            assert_eq!(fs::canonicalize(&headers).unwrap(), dir);
            assert!(!moves || text(&headers) == text(&dir), "{}", headers.display());
            let (code, file, err) = command.run(&["-print-file-name=crtbegin.o"]);
            assert_eq!((code, file), (0, format!("{gcc}/crtbegin.o\n")), "{err}");
        }
        // A sysroot without them: there are none, as with the real driver.
        let (_, selection, cxx) = ask(&[&flags[1]]);
        assert_eq!(cxx, if moves { Vec::new() } else { three_dirs(&own) }, "{configured}");
        assert_eq!(selection.libstdcxx_dir.is_none(), moves);
        assert_eq!(selection.origin, GccOrigin::Program);
        // As with the real driver, `-isysroot` moves them too, and decides
        // over `--sysroot`.
        for more in [&[][..], &[&*flags[1]]] {
            let cxx = ask(&[more, &["-isysroot", s.to_str().unwrap()]].concat()).2;
            assert_eq!(cxx, three_dirs(&path.map_or(own.clone(), |path| s.join(path))));
        }
        // Without either, the driver looks in the sysroot it was built
        // with, and not below its prefix: the program falls back.
        let (_, selection, _) = ask(&[]);
        assert_eq!(selection.program_unused.is_some(), moves, "{configured}");
        assert_eq!(selection.origin == GccOrigin::Program, !moves, "{configured}");
        // The GCC of an explicit flag has its own.
        assert_eq!(ask(&[&flags[0], &toolchain(&p)]).2, three_dirs(&own));
    }
}

/// A `-MJ` fragment names kiln, which cannot see the driver: replaying it
/// searches the same directories in the same order.
#[test]
fn a_replayed_fragment_searches_the_same_directories() {
    let (_guard, root) = root("gcc-selection-fragment");
    let (s, bare) = (root.join("s"), root.join("bare"));
    headers(&s.join("usr/include/c++/13"), X86, 77);
    let line = format!("../src/configure {IN_SYSROOT}");
    install(&root.join("p/bin/g++"), &configured_gcc_driver("13.3.0", X86, &line));
    installation(&root.join("p"), X86, "13", 13);
    let flags = [&s, &bare].map(|dir| format!("--sysroot={}", dir.display()));
    let quoted = root.join("quoted");
    for dir in [&bare, &quoted] {
        fs::create_dir_all(dir).unwrap();
    }
    let source = unit(&root, 77);
    let empty = text(&root.join("empty.cpp"));
    fs::write(&empty, "").unwrap();
    for (flags, source) in [
        (&[&*flags[0]][..], &source),
        (&[&*flags[1]], &empty),
        (&[&*flags[0], "-iquote", quoted.to_str().unwrap()], &source),
        (&["-isysroot", s.to_str().unwrap()], &source),
    ] {
        let fragment = text(&root.join("fragment.json"));
        let object = text(&root.join("a.o"));
        let flags = [&["--target=x86_64-linux-gnu"], flags].concat();
        let command = Command::new(root.join("p/bin/g++"), &flags, &root);
        let (code, _, err) = command.run(&["-c", source, "-o", &object, "-MJ", &fragment]);
        assert_eq!(code, 0, "{err}");
        let written = fs::read_to_string(&fragment).unwrap();
        let arguments =
            written.split_once("\"arguments\": [").unwrap().1.split_once(']').unwrap().0;
        let words: Vec<&str> = arguments.split(", ").map(|w| w.trim_matches('"')).collect();
        let replay = Command::new("kiln++", &words[1..], &root);
        let (code, _, err) = replay.run(&["-fsyntax-only"]);
        assert_eq!(code, 0, "{written} {err}");
        let searched = |command: &Command| {
            let list = kiln_driver::search_list(&command.parse());
            let dirs = list.dirs().iter().map(|d| (d.path.clone(), d.characteristic));
            (dirs.collect::<Vec<_>>(), list.angled_start())
        };
        assert_eq!(searched(&replay), searched(&command), "{written}");
    }
}

/// The target's C++ directory in the sysroot: GCC has it below the
/// version's, Debian's GCC with `--enable-multiarch` beside `c++` (seen in
/// the packages of 4.6 to 4.9). A sysroot with the other directory is not
/// used, and `-v` says so.
#[test]
fn target_headers_in_the_sysroot() {
    const PC: &str = "x86_64-pc-linux-gnu";
    const DEBIAN: &str = "--with-gxx-include-dir=/usr/include/c++/13 --with-sysroot=/";
    let (_guard, root) = root("gcc-selection-multiarch");
    let multiarch = |options: &str| format!("{options} --enable-multiarch");
    for (i, (triple, name, options, package, beside)) in [
        (X86, X86, IN_SYSROOT.to_owned(), "(GCC) ", false),
        (PC, X86, multiarch(IN_SYSROOT), "(Vendor 13.3.0) ", false),
        (ARM, ARM, multiarch(IN_SYSROOT), "(GCC) ", false),
        (X86, X86, multiarch(IN_SYSROOT), "(Debian 13.3.0-16) ", true),
        (ARM, ARM, multiarch(IN_SYSROOT), "(Ubuntu/Linaro 13.3.0-6) ", true),
        (X86, X86, multiarch(DEBIAN) + " --disable-multiarch", "(Debian 13.3.0-16) ", false),
        // Debian 7's GCC 4.7, Debian 8's 4.9, and another packager's.
        (X86, X86, DEBIAN.to_owned(), "(Debian 13.3.0-16) ", false),
        (X86, X86, multiarch(DEBIAN), "(Debian 13.3.0-16) ", true),
        (X86, X86, multiarch(DEBIAN), "(Raspbian 13.3.0-16) ", true),
    ]
    .into_iter()
    .enumerate()
    {
        let at = root.join(i.to_string());
        let line = format!("../src/configure -v {options}");
        let driver = packaged_gcc_driver("13.3.0", triple, &line, package);
        install(&at.join("p/bin/g++"), &driver);
        let gcc = installation(&at.join("p"), triple, "13", 13);
        let sysroot = at.join("s");
        let searched = installation(&sysroot.join("usr"), triple, "12", 12);
        let base = sysroot.join("usr/include/c++/13");
        fs::create_dir_all(base.join("backward")).unwrap();
        fs::write(base.join("iostream"), "#include <config.h>\n").unwrap();
        let nested = base.join(triple);
        let multiarch = sysroot.join("usr/include").join(name).join("c++/13");
        let (place, other) = if beside { (multiarch, nested) } else { (nested, multiarch) };
        let target = format!("--target={name}");
        let args = [&*target, &format!("--sysroot={}", sysroot.display())];
        let command = Command::new(at.join("p/bin/g++"), &args, &root);
        let own = (Some(gcc), GccOrigin::Program, None);
        let unknown = Some(ProgramGccUnused::HeadersElsewhere { dir: None });
        let falls_back = (Some(searched), GccOrigin::Flag, unknown);

        // Neither: the driver lists the two others.
        assert_eq!(command.answer(), own);
        assert_eq!(cxx_dirs(&command), [base.clone(), base.join("backward")]);
        fs::create_dir_all(&other).unwrap();
        assert_eq!(command.answer(), falls_back, "{package}");
        fs::create_dir_all(&place).unwrap();
        assert_eq!(command.answer(), falls_back, "{package}");
        fs::remove_dir(&other).unwrap();
        assert_eq!(command.answer(), own, "{package}");
        assert_eq!(cxx_dirs(&command), [base.clone(), place.clone(), base.join("backward")]);
        fs::write(place.join("config.h"), "#define GCC_HEADERS 77\n").unwrap();
        assert_eq!(command.run(&["-fsyntax-only", &unit(&root, 77)]).0, 0, "{package}");
    }
}

/// GCC looks for its C++ headers in the sysroot from 4.7 on. Seen with the
/// same configuration in Debian 7's GCC 4.6 and 4.7.
#[test]
fn cxx_headers_before_gcc_4_7() {
    let (_guard, root) = root("gcc-selection-old");
    let sysroot = format!("--sysroot={}", root.join("s").display());
    for (version, dir, moves) in [("4.6.4", "4.6", false), ("4.7.0", "4.7", true)] {
        let p = root.join(dir);
        let line = format!(
            "../src/configure -v --prefix=/usr --with-gxx-include-dir=/usr/include/c++/{dir} \
             --with-sysroot=/"
        );
        install(&p.join("bin/g++"), &configured_gcc_driver(version, X86, &line));
        let gcc = installation(&p, X86, dir, 1);
        headers(&root.join("s/usr/include/c++").join(dir), X86, 77);
        let args = ["--target=x86_64-linux-gnu", &*sysroot];
        let command = Command::new(p.join("bin/g++"), &args, &root);
        assert_eq!(command.answer(), (Some(gcc), GccOrigin::Program, None), "{version}");
        let include = if moves { root.join("s/usr/include") } else { p.join("include") };
        assert_eq!(cxx_dirs(&command), three_dirs(&include.join("c++").join(dir)), "{version}");
    }
}

/// A driver whose C++ headers are not proven to be its installation's own
/// or in the command's sysroot falls back, and `-v` says why: they are in
/// another directory, or its configure line does not tell.
#[test]
fn cxx_headers_elsewhere() {
    let (_guard, root) = root("gcc-selection-elsewhere");
    let gcc = installation(&root.join("p"), X86, "13", 13);
    let searched = installation(&root.join("s/usr"), X86, "12", 12);
    let sysroot = format!("--sysroot={}", root.join("s").display());
    let own = root.join("p/include/c++/13").display().to_string();
    let args = ["--target=x86_64-linux-gnu", &*sysroot];
    let command = |line: &str| {
        install(&root.join("p/bin/g++"), &configured_gcc_driver("13.3.0", X86, line));
        Command::new(root.join("p/bin/g++"), &args, &root)
    };
    let used = || (Some(gcc.clone()), GccOrigin::Program, None);
    let falls_back = |line: &str, dir: Option<PathBuf>| {
        let command = command(line);
        let note = match &dir {
            Some(dir) => format!("configured to have its C++ headers in '{}'\n", dir.display()),
            None => "kiln cannot tell where its C++ headers are\n".to_owned(),
        };
        assert!(command.ask().1.contains(&note), "{line}");
        let reason = Some(ProgramGccUnused::HeadersElsewhere { dir });
        assert_eq!(command.answer(), (Some(searched.clone()), GccOrigin::Flag, reason), "{line}");
        assert_eq!(command.run(&["-fsyntax-only", &unit(&root, 12)]).0, 0, "{line}");
    };

    // Its own directory, also after it was moved.
    for options in [
        String::new(),
        format!("--with-gxx-include-dir={own}"),
        "--prefix=/old --with-gxx-include-dir=/old/include/c++/13".to_owned(),
        "--prefix=/old/ --with-gxx-include-dir=/old/include/c++/13".to_owned(),
        "--prefix /old --with-gxx-include-dir=/old/include/c++/13".to_owned(),
        "--pref=/old --with-gxx-include-dir=/old/include/c++/13/".to_owned(),
        "--with-gxx-include-dir=/usr/local/include/c++/13".to_owned(),
        // The last of a repeated option counts, and one dash is enough.
        "--with-gxx-include-dir=/other --with-gxx-include-dir=/usr/local/include/c++/13".to_owned(),
        "-prefix=/old -with-gxx-include-dir=/old/include/c++/13".to_owned(),
        "--with-gxx-include-dir=/other --without-gxx-include-dir".to_owned(),
        "--with-gxx-include-dir=/other : (reconfigured) ../src/configure".to_owned(),
        "--with-gxx-include-dir=no --with-sysroot".to_owned(),
        "--with-gxx-include-dir= --with-sysroot=/R".to_owned(),
        // `yes` and `no` are no directories.
        format!("--with-sysroot --with-gxx-include-dir={own}"),
        format!("--with-sysroot=/ --without-sysroot --with-gxx-include-dir={own}"),
        "--enable-version-specific-runtime-libs --disable-version-specific-runtime-libs".to_owned(),
    ] {
        let command = command(&format!("../src/configure {options}"));
        assert_eq!(command.answer(), used(), "{options}");
        assert_eq!(cxx_dirs(&command), three_dirs(Path::new(&own)), "{options}");
    }

    let gcc_dir = PathBuf::from(&gcc);
    for (options, dir) in [
        ("--with-gxx-include-dir=/other/c++/13", PathBuf::from("/other/c++/13")),
        ("--prefix=/old --with-gxx-include-dir=/old/c++", root.join("p/c++")),
        ("--prefix=/old --with-gxx-include-dir=/older/c++", PathBuf::from("/older/c++")),
        ("--with-sysroot=/R --with-gxx-include-dir=/R", PathBuf::from("/R")),
        ("--enable-version-specific-runtime-libs", gcc_dir.join("include/c++")),
    ] {
        falls_back(&format!("../src/configure {options}"), Some(dir));
    }

    // Undecidable: no line, a line that is not known to be one, a spelling
    // that is not understood, or a rule of `configure` that gives no
    // directory (`/Rest` begins with `/R`, and `.` matches any character).
    falls_back("", None);
    falls_back(&format!("configured {IN_SYSROOT}"), None);
    for options in [
        "--with-sysroot=/R --with-gxx-include-dir=/Rest/c++/13",
        "--with-sysroot=/R// --with-gxx-include-dir=/R/usr/include/c++/13",
        "--with-sysroot=/R. --with-gxx-include-dir=/R/usr/include/c++/13",
        "--with-sysroot='/R*' --with-gxx-include-dir=/R/usr/include/c++/13",
        "--with-sysroot=/R --with-gxx-include-dir=usr/include/c++/13",
        "--with-gxx-include-dir='${prefix}/include/c++/13'",
        "--with-gxx-include-dir='/usr/local/include/c++/$(version)'",
        "--with-gxx-include-dir",
        "--with-gxx-include-directory=/other/c++/13",
        "with_gxx_include_dir=/other/c++/13",
        "with_sysroot=/R --with-gxx-include-dir=/R/usr/include/c++/13",
        "--with-gxx-include-dir=/other/c++/13 --prefix",
    ] {
        falls_back(&format!("../src/configure {options}"), None);
    }
}

/// Without `--sysroot` a GCC with its C++ headers in its sysroot reads the
/// ones of the sysroot it was built with. That sysroot moves with the
/// driver only if it is below the configured prefix.
#[test]
fn cxx_headers_in_the_built_in_sysroot() {
    let (_guard, root) = root("gcc-selection-built-in-sysroot");
    let gcc = installation(&root.join("p"), X86, "13", 13);
    let own = root.join("p/include/c++/13");
    for (options, dir) in [
        (format!("--with-sysroot=/ --with-gxx-include-dir={}", own.display()), None),
        (
            format!("--with-sysroot={} --with-gxx-include-dir={}", root.display(), own.display()),
            None,
        ),
        (
            "--prefix=/old --with-sysroot=/old --with-gxx-include-dir=/old/include/c++/13"
                .to_owned(),
            None,
        ),
        (
            "--prefix=/old --with-sysroot=/ --with-gxx-include-dir=/old/include/c++/13".to_owned(),
            Some("/old/include/c++/13"),
        ),
        (IN_SYSROOT.to_owned(), Some("/R/usr/include/c++/13")),
    ] {
        let line = format!("../src/configure {options}");
        install(&root.join("p/bin/g++"), &configured_gcc_driver("13.3.0", X86, &line));
        let command = Command::new(root.join("p/bin/g++"), &["--target=x86_64-linux-gnu"], &root);
        // Which GCC the search finds depends on the host.
        let (found, origin, unused) = command.answer();
        let reason =
            dir.map(|dir| ProgramGccUnused::HeadersElsewhere { dir: Some(PathBuf::from(dir)) });
        assert_eq!(unused, reason, "{options}");
        let own_is_used = (found.as_ref() == Some(&gcc), origin == GccOrigin::Program);
        assert_eq!(own_is_used, (dir.is_none(), dir.is_none()), "{options}");
    }
}

/// An installation without C++ headers (only the C compiler's package).
#[test]
fn an_installation_without_cxx_headers() {
    let (_guard, root) = root("gcc-selection-c-only");
    let gcc = installation(&root.join("p"), X86, "13", 13);
    fs::remove_dir_all(root.join("p/include")).unwrap();
    let bare = format!("--sysroot={}", root.join("bare").display());
    let elsewhere = "/no/such/c++/13";
    let moved = root.join("p/include/c++/13");
    for (options, dir) in [
        ("--prefix=/usr".to_owned(), None),
        (format!("--with-gxx-include-dir={elsewhere}"), Some(PathBuf::from(elsewhere))),
        // Its own place, where there is nothing to compare with.
        ("--with-gxx-include-dir=/usr/local/include/c++/13".to_owned(), Some(moved)),
    ] {
        let line = format!("../src/configure {options}");
        install(&root.join("p/bin/gcc"), &configured_gcc_driver("13.3.0", X86, &line));
        let args = ["--target=x86_64-linux-gnu", &*bare];
        let answer = Command::new(root.join("p/bin/gcc"), &args, &root).answer();
        let want = match dir {
            None => (Some(gcc.clone()), GccOrigin::Program, None),
            Some(dir) => {
                let reason = ProgramGccUnused::HeadersElsewhere { dir: Some(dir) };
                (None, GccOrigin::Flag, Some(reason))
            }
        };
        assert_eq!(answer, want, "{options}");
    }
}

/// A vendor toolset layout (`gcc-toolset-13` on an Enterprise Linux 9
/// base) with the configure line of the shipped driver: a GCC 13 below
/// `/opt/rh/gcc-toolset-13/root/usr`, beside the base system's GCC 11. The
/// toolset has 13's headers and no shared libstdc++ of its own: its
/// `libstdc++.so` is a linker script that names the base system's.
#[test]
fn vendor_toolset_gcc_toolset_13_on_enterprise_linux_9() {
    const TRIPLE: &str = "x86_64-redhat-linux";
    const CONFIGURED: &str = "../configure --enable-bootstrap \
        --enable-languages=c,c++,fortran,lto --prefix=/opt/rh/gcc-toolset-13/root/usr \
        --mandir=/opt/rh/gcc-toolset-13/root/usr/share/man \
        --infodir=/opt/rh/gcc-toolset-13/root/usr/share/info \
        --with-bugurl=http://bugzilla.redhat.com/bugzilla --enable-shared \
        --enable-threads=posix --enable-checking=release --enable-multilib --with-system-zlib \
        --enable-__cxa_atexit --disable-libunwind-exceptions --enable-gnu-unique-object \
        --enable-linker-build-id --with-gcc-major-version-only --enable-libstdcxx-backtrace \
        --with-libstdcxx-zoneinfo=/usr/share/zoneinfo --with-linker-hash-style=gnu \
        --enable-plugin --enable-initfini-array --without-isl \
        --enable-offload-targets=nvptx-none --without-cuda-driver --enable-offload-defaulted \
        --enable-gnu-indirect-function --enable-cet --with-tune=generic \
        --with-arch_64=x86-64-v2 --with-arch_32=x86-64 --build=x86_64-redhat-linux \
        --with-build-config=bootstrap-lto --enable-link-serialization=1";
    const SCRIPT: &str = "/* GNU ld script */\nOUTPUT_FORMAT(elf64-x86-64)\n\
        INPUT ( /usr/lib64/libstdc++.so.6 -lstdc++_nonshared )\n";

    let (_guard, base) = root("gcc-selection-toolset");
    let toolset = base.join("opt/rh/gcc-toolset-13/root/usr");
    let bin = toolset.join("bin");
    let driver = configured_gcc_driver("13.3.1", TRIPLE, CONFIGURED);
    for name in ["g++", "c++", "gcc", "x86_64-redhat-linux-g++", "x86_64-redhat-linux-gcc-13"] {
        install(&bin.join(name), &driver);
    }
    link("gcc", &bin.join("cc"));
    let gcc = installation(&toolset, TRIPLE, "13", 13);
    let script = PathBuf::from(&gcc).join("libstdc++.so");
    fs::write(&script, SCRIPT).unwrap();
    installation(&base.join("usr"), TRIPLE, "11", 11);
    fs::create_dir_all(base.join("usr/lib64")).unwrap();
    fs::write(base.join("usr/lib64/libstdc++.so.6"), "").unwrap();
    fs::create_dir_all(base.join("usr/local/include")).unwrap();

    let sysroot = format!("--sysroot={}", base.display());
    let args = ["--target=x86_64-linux-gnu", &sysroot];
    let path = format!("{}:{}", bin.display(), base.join("usr/bin").display());
    // By the full path, and through the `PATH` that the toolset's `enable`
    // script sets.
    let by_path = ["g++", "c++", "x86_64-redhat-linux-g++"]
        .map(|name| Command::new(bin.join(name), &args, &base));
    let mut enabled = Command::new("g++", &args, &base);
    enabled.path = &path;
    let headers = toolset.join("include/c++/13");
    for command in by_path.iter().chain([&enabled]) {
        let program = &command.program;
        let (selection, _) = command.ask();
        assert_eq!(selection.origin, GccOrigin::Program, "{program}");
        assert_eq!(selection.program_unused, None, "{program}");
        assert_eq!(selection.gcc.as_ref().map(|g| &g.path), Some(&gcc), "{program}");
        // The directories are the toolset's: nothing here names the
        // library or follows the script.
        assert_eq!(selection.libgcc_dir, Some(PathBuf::from(&gcc)), "{program}");
        let libstdcxx = fs::canonicalize(selection.libstdcxx_dir.unwrap()).unwrap();
        assert_eq!(libstdcxx, headers, "{program}");

        // The toolset's C++ directories come before the base system's. The
        // real driver also lists the toolset's own `usr/include`, just
        // before the base system's; kiln does not (WP-5861).
        let list = kiln_driver::search_list(&command.parse());
        let dirs: Vec<PathBuf> = list
            .dirs()
            .iter()
            .filter_map(|d| fs::canonicalize(&d.path).ok())
            .filter(|d| d.starts_with(&base))
            .collect();
        let want = [
            headers.clone(),
            headers.join(TRIPLE),
            headers.join("backward"),
            base.join("usr/local/include"),
            base.join("usr/include"),
        ];
        assert_eq!(dirs, want, "{program}");
    }
    for name in ["cc", "gcc", "x86_64-redhat-linux-gcc-13"] {
        let answer = Command::new(bin.join(name), &args, &base).answer();
        assert_eq!(answer, (Some(gcc.clone()), GccOrigin::Program, None), "{name}");
    }

    let command = &by_path[0];
    let (code, _, err) = command.run(&["-fsyntax-only", &unit(&base, 13)]);
    assert_eq!(code, 0, "{err}");
    // The script is the answer, as from the real driver.
    let (code, file, err) = command.run(&["-print-file-name=libstdc++.so"]);
    assert_eq!((code, file), (0, format!("{}\n", script.display())), "{err}");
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
    let text_of = |path: &Path| fs::read_to_string(path).unwrap();
    let written = text_of(&fragment);
    assert!(written.contains(&format!("\"{flag}\"")), "{written}");

    // An explicit `--gcc-toolchain` is in the fragment as written, and the
    // installation it selects is not added.
    let q = root.join("q");
    installation(&q, X86, "14", 14);
    let toolchain = format!("--gcc-toolchain={}", q.display());
    for program in [PathBuf::from("kiln++"), root.join("bin/g++")] {
        let command = Command::new(&program, &["--target=x86_64-linux-gnu", &toolchain], &root);
        let (code, _, err) =
            command.run(&["-c", &source, "-o", &object, "-MJ", fragment.to_str().unwrap()]);
        assert_eq!(code, 0, "{err}");
        let written = text_of(&fragment);
        assert!(written.contains(&format!("\"{toolchain}\"")), "{written}");
        assert!(!written.contains("--gcc-install-dir="), "{written}");
    }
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
        ("ccache", &["a.a", "b.so"]),
        ("ccache", &["b.so", "a.a"]),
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
    let hash_of = |program: &str, flags: &[&str]| {
        let program = root.join(program);
        let scan = ["-format=experimental-full", "--", program.to_str().unwrap()];
        let compile = ["--target=x86_64-linux-gnu", "-c", source.to_str().unwrap()];
        let (code, out, err) =
            Command::new("kiln-scan-deps", &scan, &root).run(&[flags, &compile].concat());
        assert_eq!(code, 0, "{err}");
        let line = out.lines().find(|l| l.contains("\"clang-context-hash\"")).unwrap();
        line.trim().to_owned()
    };
    let hash = |program: &str| hash_of(program, &[]);
    let (a, b, kiln) = (hash("a/bin/g++"), hash("b/bin/g++"), hash("kiln++"));
    assert!(a != b && a != kiln && b != kiln, "{a} {b} {kiln}");
    for program in ["clang++", "empty/bin/g++"] {
        assert_eq!(hash(program), kiln, "{program}");
    }

    // The same arguments with another GCC in the tree they name: the hash
    // of a command without a program's installation does not change.
    let tree = root.join("tree");
    for flag in
        [format!("--sysroot={}", tree.display()), format!("--gcc-toolchain={}/usr", tree.display())]
    {
        let hashes = ["12", "13"].map(|version| {
            let installed = installation(&tree.join("usr"), X86, version, 0);
            let args = ["--target=x86_64-linux-gnu", &*flag];
            let (gcc, origin, _) = Command::new("kiln++", &args, &root).answer();
            assert_eq!((gcc, origin), (Some(installed), GccOrigin::Flag));
            let hash = hash_of("kiln++", &[&flag]);
            fs::remove_dir_all(&tree).unwrap();
            hash
        });
        assert_eq!(hashes[0], hashes[1], "{flag}");
    }
}

/// spec/pch.md "Identity": the program and its launcher are compared by
/// what they decide, not by their spelling.
#[test]
fn a_pch_does_not_depend_on_the_programs_spelling() {
    const USED: &str = "matches; restoring it";
    let (_guard, root) = root("gcc-selection-pch");
    for (name, version, dir, mark) in [("a", "13.3.0", "13", 13), ("b", "14.2.0", "14", 14)] {
        let bin = root.join(name).join("bin");
        install(&bin.join(format!("g++-{dir}")), &gcc_driver(version, X86));
        install(&bin.join(format!("gcc-{dir}")), &gcc_driver(version, X86));
        link(format!("g++-{dir}"), &bin.join("g++"));
        installation(&root.join(name), X86, dir, mark);
    }
    let header = root.join("h.h");
    fs::write(&header, "#include <iostream>\nconst int mark = GCC_HEADERS;\n").unwrap();
    let main = root.join("main.cpp");
    fs::write(&main, "static const int copy = mark;\n").unwrap();
    let (header, main, pch) = (text(&header), text(&main), text(&root.join("h.pch")));

    let program = |name: &str| text(&root.join(name));
    let (gxx13, gxx, gcc13) =
        (program("a/bin/g++-13"), program("a/bin/g++"), program("a/bin/gcc-13"));
    let gxx14 = program("b/bin/g++");
    let ccache: &[&str] = &["ccache", &gxx13];
    let distcc: &[&str] = &["/usr/bin/distcc", &gxx];
    // The snapshot's note in `-v`, after a run that must succeed.
    let note = |words: &[&str], more: &[&str]| {
        let mut args = words[1..].to_vec();
        args.extend(["--target=x86_64-linux-gnu", "-fkiln-pch-snapshot", "-v"]);
        let (code, _, err) = Command::new(words[0], &args, &root).run(more);
        assert_eq!(code, 0, "{words:?} {more:?}: {err}");
        let notes: Vec<&str> =
            err.lines().filter_map(|l| Some(l.split_once("': snapshot ")?.1)).collect();
        assert_eq!(notes.len(), 1, "{err}");
        assert_eq!(notes[0] != USED && notes[0] != "written", err.contains("warning:"), "{err}");
        notes[0].to_owned()
    };
    let write = |words: &[&str]| {
        assert_eq!(note(words, &["-x", "c++-header", &header, "-o", &pch]), "written");
    };
    let read = |words: &[&str], more: &[&str]| {
        note(words, &[&["-include-pch", &*pch, "-fsyntax-only"], more].concat())
    };

    for (writer, readers) in
        [(ccache, [&[&*gxx13][..], &[&gxx], distcc]), (&[&*gxx13], [ccache, &[&gxx], distcc])]
    {
        write(writer);
        for reader in readers {
            assert_eq!(read(reader, &[&main]), USED, "{writer:?} {reader:?}");
        }
    }

    // What the program decides is still compared: the GCC installation, the
    // driver mode, the language, and the Clang level of a versioned Clang name.
    let refused = |words: &[&str], why: &str| {
        let note = read(words, &[&main]);
        assert!(note.starts_with(&format!("not used: {why}")), "{words:?}: {note}");
    };
    refused(&[&gxx14], "include search path: lookup of <iostream> now finds");
    refused(&[&gcc13], "options differ at line");
    // `gcc` compiles a `.c` file as C, `g++` as C++.
    let c = text(&root.join("main.c"));
    fs::copy(&main, &c).unwrap();
    let args = ["--target=x86_64-linux-gnu", "-include-pch", &*pch, "-fsyntax-only", &*c];
    let (code, _, err) = Command::new(&gxx, &args, &root).run(&[]);
    assert_eq!(code, 0, "{err}");
    let (code, _, err) = Command::new(&gcc13, &args, &root).run(&[]);
    assert!(code != 0 && err.contains("C++ was enabled in precompiled file"), "{err}");
    let plain = root.join("plain.h");
    fs::write(&plain, "const int mark = 1;\n").unwrap();
    let args = ["-x", "c++-header", plain.to_str().unwrap(), "-o", &*pch];
    assert_eq!(note(&["clang++-19"], &args), "written");
    assert_eq!(read(&["/opt/llvm/bin/clang++-19"], &[&main]), USED);
    // Another level refuses the file itself, before its snapshot.
    let args = ["--target=x86_64-linux-gnu", "-include-pch", &*pch, "-fsyntax-only", &*main];
    let (code, _, err) = Command::new("clang++-22", &args, &root).run(&[]);
    assert!(code != 0 && err.contains("PCH file built from a different branch"), "{err}");
}
